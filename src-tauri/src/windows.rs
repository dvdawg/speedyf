//! Window ownership and transactional tab handoff. PDF handles stay on the
//! engine thread; only lightweight editor state crosses between webviews.
//!
//! Besides the documents each window owns (by engine id), the registry keeps
//! the *paths* each window shows, in tab order. Those answer the questions
//! that span windows and that a webview cannot answer about itself: which
//! other windows a tab can be moved to, and whether another window already
//! has a file open - nobody opens a second copy of a document, since that is
//! two PDFium handles, two dirty states, and a silent overwrite on save.
use crate::commands::EngineState;
use crate::engine::types::{DocId, Priority};
use crate::engine::Work;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Manager};

struct Transfer {
    source: String,
    doc: DocId,
    snapshot: Value,
    ready: mpsc::Sender<()>,
}

#[derive(Default)]
pub struct Windows(Mutex<Registry>);

#[derive(Default)]
struct Registry {
    sequence: u64,
    documents: HashMap<String, HashSet<DocId>>,
    transfers: HashMap<String, Transfer>,
    pending_opens: HashMap<String, Vec<String>>,
    ready: HashSet<String>,
    focused: Option<String>,
    /// What each window shows, as it last published it.
    tabs: HashMap<String, WindowTabs>,
    /// Tabs a window restored from the previous launch should reopen, handed
    /// to it once when it asks.
    restores: HashMap<String, WindowTabs>,
    /// Windows that have shown themselves after their first paint. A window
    /// is built hidden so the user never sees it white and empty; one whose
    /// webview never gets that far is shown anyway after a grace period.
    revealed: HashSet<String>,
    quit: QuitState,
}

/// Where a quit stands. However it was asked for - the app's own Quit, or on
/// macOS the system (Dock, logout, restart) - it goes through every window's
/// close guard.
#[derive(Default)]
struct QuitState {
    /// Quit was chosen: every window is closing, and each keeps its session
    /// for the next launch instead of forgetting it as a closed window does.
    quitting: bool,
    /// macOS asked to terminate and was told to wait: it is owed exactly one
    /// answer, yes once every window has closed, no if one refuses. Until it
    /// gets one a logout or restart waits on us.
    #[cfg(target_os = "macos")]
    owes_reply: bool,
}

impl QuitState {
    fn begin(&mut self) {
        self.quitting = true;
    }

    /// The system asked to terminate. Joins a quit already under way rather
    /// than starting a second one, so nobody is asked twice.
    #[cfg(target_os = "macos")]
    fn system_request(&mut self) {
        self.quitting = true;
        self.owes_reply = true;
    }

    /// A window refused to close. Answers whether the system is owed a no.
    fn cancel(&mut self) -> bool {
        self.quitting = false;
        #[cfg(target_os = "macos")]
        return std::mem::take(&mut self.owes_reply);
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// The last window has gone. Answers whether the system is owed a yes.
    #[cfg(target_os = "macos")]
    fn all_closed(&mut self) -> bool {
        std::mem::take(&mut self.owes_reply)
    }
}

/// One window's open documents, in tab-strip order.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowTabs {
    #[serde(default)]
    pub tabs: Vec<String>,
    #[serde(default)]
    pub active_path: Option<String>,
    /// Where the window was and how big, in logical pixels. Only a restored
    /// window carries one; the live registry never needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<WindowBounds>,
    /// The window's sidebar (open, width, panel) as it was left. Opaque
    /// here: only the webview reads it, and validates it when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<serde_json::Value>,
}

/// A window's frame as the previous launch left it. Already checked against
/// the monitors present now by the window that asks for it to be rebuilt.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub maximized: bool,
}

impl WindowBounds {
    /// Usable as a frame: finite, and no smaller than a window can be made.
    fn sane(&self) -> Option<WindowBounds> {
        let finite = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite());
        (finite && self.width >= 200.0 && self.height >= 150.0).then_some(*self)
    }
}

/// Whether `label` names a document window (the main one or a `speedyf-N`),
/// as opposed to the projector window a presentation opens, which holds no
/// documents and must never be the window a file opens in.
pub fn is_document_window(label: &str) -> bool {
    label == "main" || label.starts_with("speedyf-")
}

/// A window as another window's "move tab to..." menu sees it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSummaryDto {
    label: String,
    /// The active document's file name, or the first tab's - what the window
    /// is actually showing, which is the only way to tell two of them apart.
    title: String,
    tab_count: usize,
}

/// Stand-in for a window that has not published its tabs yet.
static EMPTY_TABS: WindowTabs = WindowTabs {
    tabs: Vec::new(),
    active_path: None,
    bounds: None,
    sidebar: None,
};

impl Windows {
    pub fn opened(&self, label: &str, doc: DocId) {
        self.0
            .lock()
            .unwrap()
            .documents
            .entry(label.into())
            .or_default()
            .insert(doc);
    }

    pub fn closed(&self, label: &str, doc: DocId) {
        if let Some(docs) = self.0.lock().unwrap().documents.get_mut(label) {
            docs.remove(&doc);
        }
    }
}

pub fn target_window(app: &tauri::AppHandle) -> Option<tauri::WebviewWindow> {
    let state = app.state::<Windows>();
    let registry = state.0.lock().unwrap();
    registry
        .focused
        .as_deref()
        .and_then(|label| app.get_webview_window(label))
        .or_else(|| app.get_webview_window("main"))
        .or_else(|| {
            app.webview_windows().into_values().find(|w| {
                is_document_window(w.label()) && !registry.transfers.contains_key(w.label())
            })
        })
}

impl Registry {
    /// The paths, if the window `label` is there to be told of them now.
    /// Otherwise they are kept until it asks.
    fn open_in(&mut self, label: &str, paths: Vec<String>) -> Option<Vec<String>> {
        if self.ready.contains(label) {
            return Some(paths);
        }
        let waiting = self.pending_opens.entry(label.into()).or_default();
        waiting.extend(paths);
        None
    }
}

pub fn deliver_opens(app: &tauri::AppHandle, paths: Vec<String>) {
    let window = target_window(app);
    // With no window yet the app is still starting: the first will be "main".
    let label = window.as_ref().map_or("main", |w| w.label());
    let now = {
        let state = app.state::<Windows>();
        let mut registry = state.0.lock().unwrap();
        registry.open_in(label, paths)
    };
    if let Some(paths) = now {
        let _ = app.emit_to(label, "file-open-requested", paths);
    }
    let Some(window) = window else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub fn take_pending_opens(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
) -> Vec<String> {
    let mut registry = state.0.lock().unwrap();
    registry.ready.insert(window.label().into());
    registry
        .pending_opens
        .remove(window.label())
        .unwrap_or_default()
}

/// Builds a document window, always hidden: either its webview shows it once
/// it has painted (`reveal_window`), or - for a window built to receive a
/// dragged-out tab - the handoff shows it when the tab has arrived.
pub fn build_window(
    app: &tauri::AppHandle,
    label: &str,
    position: Option<(f64, f64)>,
    bounds: Option<WindowBounds>,
    reveal_when_painted: bool,
) -> Result<tauri::WebviewWindow, String> {
    let mut config = app.config().app.windows[0].clone();
    config.label = label.into();
    config.visible = false;
    config.focus = false;
    // New windows start at Home, never by replaying the previous app session.
    config.url = tauri::WebviewUrl::App("index.html?window=new".into());
    let bounds = bounds.and_then(|b| b.sane());
    let position = bounds
        .map(|b| (b.x, b.y))
        .or(position)
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .or_else(|| cascade_position(app));
    if let Some((x, y)) = position {
        config.x = Some(x);
        config.y = Some(y);
    }
    if let Some(b) = bounds {
        config.width = b.width.max(config.min_width.unwrap_or(0.0));
        config.height = b.height.max(config.min_height.unwrap_or(0.0));
        config.maximized = b.maximized;
    }
    let window = tauri::WebviewWindowBuilder::from_config(app, &config)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    if reveal_when_painted {
        reveal_eventually(app, label);
    }
    Ok(window)
}

/// How long a window may stay hidden waiting for its first paint before it is
/// shown regardless. A webview that failed to load is better seen than lost.
const REVEAL_GRACE: Duration = Duration::from_millis(2500);

/// Shows `label` after the grace period unless its webview has done so.
pub fn reveal_eventually(app: &tauri::AppHandle, label: &str) {
    let app = app.clone();
    let label = label.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(REVEAL_GRACE).await;
        let Some(window) = app.get_webview_window(&label) else {
            return;
        };
        let Some(state) = app.try_state::<Windows>() else {
            return;
        };
        if !state.0.lock().unwrap().should_reveal(&label) {
            return;
        }
        log::warn!("window {label} did not paint in time; showing it anyway");
        show_and_focus(&window);
    });
}

fn show_and_focus(window: &tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

/// The window's webview has painted its first frame: show it. A window that
/// is being built to receive a tab stays hidden until the tab has arrived.
#[tauri::command]
pub fn reveal_window(window: tauri::WebviewWindow, state: tauri::State<'_, Windows>) {
    // A build Install Update has just opened proves it starts by painting.
    crate::update::window_painted(window.app_handle());
    if state.0.lock().unwrap().should_reveal(window.label()) {
        show_and_focus(&window);
    }
}

/// Quit, by way of each window's own close guard: every window is asked to
/// close, and each one with unsaved changes asks about them first. The app
/// ends when the last window has gone. Quitting this way, rather than ending
/// the process, is what keeps an unsaved document from being lost to Cmd+Q.
#[tauri::command]
pub fn request_quit(app: tauri::AppHandle, state: tauri::State<'_, Windows>) {
    state.0.lock().unwrap().quit.begin();
    close_all(&app);
}

/// Asks every window to close. A window already asking about unsaved changes
/// ignores the second request, so this never prompts twice.
fn close_all(app: &tauri::AppHandle) {
    for window in app.webview_windows().into_values() {
        let _ = window.close();
    }
}

/// macOS asked to terminate (Dock Quit, logout, restart, shut down, a quit
/// Apple event). Starts the same quit as Cmd+Q, or joins one under way, and
/// answers whether there was anything to wait for: with no windows open the
/// app may terminate at once.
#[cfg(target_os = "macos")]
pub fn system_quit(app: &tauri::AppHandle) -> bool {
    if app.webview_windows().is_empty() {
        return false;
    }
    let Some(state) = app.try_state::<Windows>() else {
        return false;
    };
    // A logout or a Dock Quit never installs an update.
    crate::update::quit_cancelled(app);
    state.0.lock().unwrap().quit.system_request();
    // After the AppKit delegate call has returned, not inside it.
    let app = app.clone();
    tauri::async_runtime::spawn(async move { close_all(&app) });
    true
}

/// The last window has closed. Answers whether a system terminate request
/// was waiting on it, in which case the system must be told yes.
#[cfg(target_os = "macos")]
pub fn take_system_quit(app: &tauri::AppHandle) -> bool {
    app.try_state::<Windows>()
        .is_some_and(|state| state.0.lock().unwrap().quit.all_closed())
}

/// Whether the windows closing now are closing because the app is quitting,
/// in which case each keeps its session for the next launch.
#[tauri::command]
pub fn is_quitting(state: tauri::State<'_, Windows>) -> bool {
    state.0.lock().unwrap().quit.quitting
}

/// A window refused to close (its user chose Cancel): the quit is off.
#[tauri::command]
pub fn cancel_quit(app: tauri::AppHandle, state: tauri::State<'_, Windows>) {
    // Restart to Update installs only on the quit it started.
    crate::update::quit_cancelled(&app);
    let owed = state.0.lock().unwrap().quit.cancel();
    #[cfg(target_os = "macos")]
    if owed {
        crate::system_quit::reply(false);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = owed;
}

/// How far a new window is offset from the one it was spawned from, so it
/// does not land exactly on top of it.
const CASCADE: f64 = 28.0;

/// Offset from whichever window is focused, so a new one lands beside its
/// parent rather than exactly on top of it. `None` leaves placement to the
/// window configuration when there is nothing to cascade from.
fn cascade_position(app: &tauri::AppHandle) -> Option<(f64, f64)> {
    let taken: Vec<(f64, f64)> = app
        .webview_windows()
        .values()
        .filter_map(logical_position)
        .collect();
    let (mut x, mut y) = target_window(app).and_then(|w| logical_position(&w))?;
    // Two windows spawned from the same parent would otherwise land on the
    // same spot and read as one window, so keep stepping until it is free.
    for _ in 0..16 {
        x += CASCADE;
        y += CASCADE;
        if !taken
            .iter()
            .any(|(tx, ty)| (tx - x).abs() < 2.0 && (ty - y).abs() < 2.0)
        {
            break;
        }
    }
    Some((x, y))
}

fn logical_position(window: &tauri::WebviewWindow) -> Option<(f64, f64)> {
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical = window.outer_position().ok()?.to_logical::<f64>(scale);
    Some((logical.x, logical.y))
}

fn next_label(state: &Windows) -> String {
    let mut registry = state.0.lock().unwrap();
    registry.sequence += 1;
    format!("speedyf-{}", registry.sequence)
}

/// Opens an empty window, or - at launch - one that reopens the tabs a window
/// had when the app last quit.
#[tauri::command]
pub async fn new_window(app: tauri::AppHandle, restore: Option<WindowTabs>) -> Result<(), String> {
    let state = app.state::<Windows>();
    let label = next_label(&state);
    let bounds = restore.as_ref().and_then(|r| r.bounds);
    if let Some(restore) = restore {
        state
            .0
            .lock()
            .unwrap()
            .restores
            .insert(label.clone(), restore);
    }
    if let Err(error) = build_window(&app, &label, None, bounds, true) {
        state.0.lock().unwrap().restores.remove(&label);
        return Err(error);
    }
    Ok(())
}

/// Opens `path` in a window of its own (quick open's Cmd+Enter, Cmd-click on
/// a file's Open). A path some window already shows, or one a window still
/// coming up was created for, raises that window instead: nobody opens a
/// second copy of a document. Answers whether a new window was made.
#[tauri::command]
pub async fn open_in_new_window(app: tauri::AppHandle, path: String) -> Result<bool, String> {
    let state = app.state::<Windows>();
    let label = next_label(&state);
    let existing = state
        .0
        .lock()
        .unwrap()
        .claim_new_window(&label, path.clone());
    if let Some(existing) = existing {
        let Some(other) = app.get_webview_window(&existing) else {
            return Ok(false);
        };
        let mut registry = state.0.lock().unwrap();
        if registry.ready.contains(&existing) {
            let _ = app.emit_to(existing.as_str(), "file-open-requested", vec![path]);
        } else {
            registry
                .pending_opens
                .entry(existing)
                .or_default()
                .push(path);
        }
        drop(registry);
        let _ = other.unminimize();
        let _ = other.show();
        let _ = other.set_focus();
        return Ok(false);
    }
    if let Err(error) = build_window(&app, &label, None, None, true) {
        state.0.lock().unwrap().restores.remove(&label);
        return Err(error);
    }
    Ok(true)
}

/// The tabs this window was created to restore, if any. Drained by the read.
#[tauri::command]
pub fn take_window_restore(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
) -> Option<WindowTabs> {
    state.0.lock().unwrap().restores.remove(window.label())
}

#[tauri::command]
pub async fn detach_tab(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    doc_id: DocId,
    snapshot: Value,
    position: Option<(f64, f64)>,
) -> Result<(), String> {
    let state = app.state::<Windows>();
    let label = next_label(&state);
    let (ready, receiver) = mpsc::channel();
    {
        let mut registry = state.0.lock().unwrap();
        if !registry
            .documents
            .get(window.label())
            .is_some_and(|docs| docs.contains(&doc_id))
        {
            return Err("This window no longer owns the document".into());
        }
        registry.transfers.insert(
            label.clone(),
            Transfer {
                source: window.label().into(),
                doc: doc_id,
                snapshot,
                ready,
            },
        );
    }
    let target = match build_window(&app, &label, position, None, false) {
        Ok(target) => target,
        Err(error) => {
            state.0.lock().unwrap().transfers.remove(&label);
            return Err(error);
        }
    };
    // Bounded wait on a blocking worker, never the UI or PDF engine thread.
    let received = tauri::async_runtime::spawn_blocking(move || {
        receiver.recv_timeout(Duration::from_secs(20))
    })
    .await;
    let failed = {
        let mut registry = state.0.lock().unwrap();
        // A ready signal racing the timeout has already committed ownership.
        if received.is_ok_and(|result| result.is_ok()) {
            false
        } else {
            registry.transfers.remove(&label).is_some()
        }
    };
    if failed {
        let _ = target.destroy();
        return Err("The new window did not finish opening. Your tab is still here.".into());
    }
    state.0.lock().unwrap().revealed.insert(label);
    show_and_focus(&target);
    Ok(())
}

/// Hands a tab to a window that already exists - the "Move to ..." half of the
/// tab menu. The same transaction as `detach_tab`: the target adopts the
/// snapshot and acknowledges, and only then does ownership move. Unsaved edits
/// travel with the snapshot, so nothing has to be saved first.
#[tauri::command]
pub async fn send_tab_to_window(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    doc_id: DocId,
    snapshot: Value,
    target: String,
) -> Result<(), String> {
    let state = app.state::<Windows>();
    let (ready, receiver) = mpsc::channel();
    {
        let mut registry = state.0.lock().unwrap();
        if target == window.label() {
            return Err("The tab is already in that window".into());
        }
        if !registry
            .documents
            .get(window.label())
            .is_some_and(|docs| docs.contains(&doc_id))
        {
            return Err("This window no longer owns the document".into());
        }
        if app.get_webview_window(&target).is_none() || !registry.ready.contains(&target) {
            return Err("That window is gone".into());
        }
        // One handoff per receiving window at a time: the snapshot is keyed
        // by the receiver, which asks for "its" transfer.
        if registry.transfers.contains_key(&target) {
            return Err("That window is busy receiving another tab".into());
        }
        registry.transfers.insert(
            target.clone(),
            Transfer {
                source: window.label().into(),
                doc: doc_id,
                snapshot,
                ready,
            },
        );
    }
    if let Err(error) = app.emit_to(target.as_str(), "tab-transfer-offered", ()) {
        state.0.lock().unwrap().transfers.remove(&target);
        return Err(error.to_string());
    }
    let received = tauri::async_runtime::spawn_blocking(move || {
        receiver.recv_timeout(Duration::from_secs(20))
    })
    .await;
    let failed = {
        let mut registry = state.0.lock().unwrap();
        if received.is_ok_and(|result| result.is_ok()) {
            false
        } else {
            registry.transfers.remove(&target);
            true
        }
    };
    if failed {
        return Err("The other window did not take the tab. It is still here.".into());
    }
    if let Some(target) = app.get_webview_window(&target) {
        let _ = target.unminimize();
        let _ = target.show();
        let _ = target.set_focus();
    }
    Ok(())
}

/// The receiving window cannot take the offered tab (it is full, or adopting
/// it failed). Dropping the transfer's sender wakes the source at once rather
/// than leaving it waiting out the timeout.
#[tauri::command]
pub fn decline_window_tab(window: tauri::WebviewWindow, state: tauri::State<'_, Windows>) {
    state.0.lock().unwrap().transfers.remove(window.label());
}

/// What this window has open, as of now. Every window republishes on any tab
/// change; the registry is what the other windows read.
#[tauri::command]
pub fn update_window_tabs(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
    tabs: Vec<String>,
    active_path: Option<String>,
) {
    state.0.lock().unwrap().tabs.insert(
        window.label().into(),
        WindowTabs {
            tabs,
            active_path,
            bounds: None,
            sidebar: None,
        },
    );
}

/// The other windows, for a "move tab to..." menu, in creation order.
#[tauri::command]
pub fn window_roster(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
) -> Vec<WindowSummaryDto> {
    state.0.lock().unwrap().roster(window.label())
}

/// If another window already has `path` open, hands it the path (it focuses
/// that tab) and raises it, and answers true. The caller then opens nothing.
#[tauri::command]
pub fn focus_window_for_path(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
) -> bool {
    let state = app.state::<Windows>();
    let mut registry = state.0.lock().unwrap();
    let Some(label) = registry.window_with_path(&path, window.label()) else {
        return false;
    };
    let Some(other) = app.get_webview_window(&label) else {
        return false;
    };
    if registry.ready.contains(&label) {
        let _ = app.emit_to(label.as_str(), "file-open-requested", vec![path]);
    } else {
        registry.pending_opens.entry(label).or_default().push(path);
    }
    drop(registry);
    let _ = other.unminimize();
    let _ = other.show();
    let _ = other.set_focus();
    true
}

#[tauri::command]
pub fn window_tab_snapshot(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
) -> Option<Value> {
    state
        .0
        .lock()
        .unwrap()
        .transfers
        .get(window.label())
        .map(|t| t.snapshot.clone())
}

/// Moves documents a tab depends on besides its own - the PDFs its pages
/// were inserted from - to this window, after the tab itself arrived here, so
/// closing the window it came from does not close them under it. Only
/// documents some window already owns can be claimed.
#[tauri::command]
pub fn claim_documents(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
    doc_ids: Vec<DocId>,
) {
    state.0.lock().unwrap().claim(window.label(), &doc_ids);
}

#[tauri::command]
pub fn accept_window_tab(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Windows>,
) -> Result<(), String> {
    state.0.lock().unwrap().accept_transfer(window.label())
}

impl Registry {
    /// Which window other than `exclude` shows `path`, if any.
    fn window_with_path(&self, path: &str, exclude: &str) -> Option<String> {
        let mut labels: Vec<&String> = self
            .tabs
            .iter()
            .filter(|(label, tabs)| {
                label.as_str() != exclude && tabs.tabs.iter().any(|p| p == path)
            })
            .map(|(label, _)| label)
            .collect();
        labels.sort_by_key(|label| window_order(label));
        labels.first().map(|label| (*label).clone())
    }

    /// Either the window that already has `path` (open, or waiting to be
    /// restored with it), or - when none does - `path` queued as the opening
    /// tab of the new window `label`, which takes it at startup the way a
    /// restored window takes its session.
    fn claim_new_window(&mut self, label: &str, path: String) -> Option<String> {
        let mut found = self.window_with_path(&path, label);
        if found.is_none() {
            let mut waiting: Vec<&String> = self
                .restores
                .iter()
                .filter(|(_, tabs)| tabs.tabs.contains(&path))
                .map(|(label, _)| label)
                .collect();
            waiting.sort_by_key(|label| window_order(label));
            found = waiting.first().map(|label| (*label).clone());
        }
        if found.is_some() {
            return found;
        }
        self.restores.insert(
            label.into(),
            WindowTabs {
                tabs: vec![path.clone()],
                active_path: Some(path),
                bounds: None,
                sidebar: None,
            },
        );
        None
    }

    fn roster(&self, exclude: &str) -> Vec<WindowSummaryDto> {
        let mut labels: Vec<&String> = self
            .ready
            .iter()
            .filter(|label| label.as_str() != exclude && !self.transfers.contains_key(*label))
            .collect();
        labels.sort_by_key(|label| window_order(label));
        let listed: Vec<(&String, &WindowTabs)> = labels
            .into_iter()
            .map(|label| (label, self.tabs.get(label).unwrap_or(&EMPTY_TABS)))
            .collect();
        let mut titles: Vec<(String, Option<&str>)> = listed
            .iter()
            .map(|(_, tabs)| (window_title(tabs), window_path(tabs)))
            .collect();
        disambiguate(&mut titles);
        listed
            .iter()
            .zip(titles)
            .map(|((label, tabs), (title, _))| WindowSummaryDto {
                label: (*label).clone(),
                title,
                tab_count: tabs.tabs.len(),
            })
            .collect()
    }

    /// Whether a window may be shown now: not yet shown, and not a window
    /// still being built to receive a tab (it is shown once the tab has
    /// arrived). Marks it shown when it may.
    fn should_reveal(&mut self, label: &str) -> bool {
        if self.transfers.contains_key(label) && !self.ready.contains(label) {
            return false;
        }
        self.revealed.insert(label.to_string())
    }

    fn claim(&mut self, label: &str, docs: &[DocId]) {
        for doc in docs {
            let mut owned = false;
            for set in self.documents.values_mut() {
                owned |= set.remove(doc);
            }
            if owned {
                self.documents.entry(label.into()).or_default().insert(*doc);
            }
        }
    }

    fn accept_transfer(&mut self, label: &str) -> Result<(), String> {
        let transfer = self
            .transfers
            .remove(label)
            .ok_or("The tab transfer expired")?;
        if let Some(docs) = self.documents.get_mut(&transfer.source) {
            docs.remove(&transfer.doc);
        }
        self.documents
            .entry(label.into())
            .or_default()
            .insert(transfer.doc);
        let _ = transfer.ready.send(());
        Ok(())
    }
}

pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let app = window.app_handle();
    let Some(state) = app.try_state::<Windows>() else {
        return;
    };
    // AppKit puts the traffic lights back in their stock place whenever it
    // lays the title bar out again.
    #[cfg(target_os = "macos")]
    if matches!(
        event,
        tauri::WindowEvent::Resized(_)
            | tauri::WindowEvent::Focused(_)
            | tauri::WindowEvent::ScaleFactorChanged { .. }
            | tauri::WindowEvent::ThemeChanged(_)
    ) {
        crate::desktop::place_traffic_lights(window);
    }
    match event {
        // Only document windows: a file opened from the Dock while the
        // presentation window has focus belongs in the document window
        // behind it.
        tauri::WindowEvent::Focused(true) if is_document_window(window.label()) => {
            state.0.lock().unwrap().focused = Some(window.label().into())
        }
        tauri::WindowEvent::Destroyed => {
            crate::present::on_destroyed(app, window.label());
            let mut registry = state.0.lock().unwrap();
            registry.ready.remove(window.label());
            registry.pending_opens.remove(window.label());
            registry.tabs.remove(window.label());
            registry.restores.remove(window.label());
            registry.revealed.remove(window.label());
            let docs = registry
                .documents
                .remove(window.label())
                .unwrap_or_default();
            drop(registry);
            let engine = &app.state::<EngineState>().0;
            for doc in docs {
                engine.bump_generation(doc);
                engine.submit(Priority::VisiblePage, doc, Work::Close { doc });
            }
        }
        _ => {}
    }
}

/// Creation order: "main" first, then `speedyf-N` by N.
fn window_order(label: &str) -> u64 {
    label
        .strip_prefix("speedyf-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// The path a window is named after: the document it is showing, or failing
/// that the first one it holds.
fn window_path(tabs: &WindowTabs) -> Option<&str> {
    tabs.active_path
        .as_deref()
        .or_else(|| tabs.tabs.first().map(String::as_str))
}

/// The name to show for a window in another window's menu.
fn window_title(tabs: &WindowTabs) -> String {
    match window_path(tabs) {
        Some(path) => Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string()),
        None => "Empty window".to_string(),
    }
}

/// Makes repeated titles tell each other apart.
///
/// A menu offering "Move to "main.pdf"" twice names no destination at all,
/// and papers arrive named that way in bulk - `1-s2.0-...-main.pdf` beside
/// `...-main.pdf`. The containing folder is what distinguishes those, so
/// duplicates take it; empty windows, which have no folder, are numbered.
fn disambiguate(entries: &mut [(String, Option<&str>)]) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (title, _) in entries.iter() {
        *seen.entry(title.clone()).or_default() += 1;
    }
    let mut nth: HashMap<String, usize> = HashMap::new();
    for (title, path) in entries.iter_mut() {
        if seen.get(title).copied().unwrap_or(0) < 2 {
            continue;
        }
        let index = nth.entry(title.clone()).or_default();
        *index += 1;
        match path
            .and_then(|p| Path::new(p).parent())
            .and_then(|p| p.file_name())
        {
            Some(folder) => *title = format!("{title} ({})", folder.to_string_lossy()),
            None => *title = format!("{title} {}", *index + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opened_before_its_window_is_there_waits_for_it() {
        let mut registry = Registry::default();
        let (a, b) = (vec!["/a.pdf".to_string()], vec!["/b.pdf".to_string()]);
        assert_eq!(registry.open_in("main", a.clone()), None);
        assert_eq!(registry.open_in("main", b.clone()), None);
        assert_eq!(registry.pending_opens["main"], ["/a.pdf", "/b.pdf"]);
        registry.ready.insert("main".into());
        assert_eq!(registry.open_in("main", b.clone()), Some(b));
        assert_eq!(registry.pending_opens["main"].len(), 2);
    }

    #[test]
    fn app_quit_cancelled_owes_the_system_nothing() {
        let mut quit = QuitState::default();
        quit.begin();
        assert!(quit.quitting);
        assert!(!quit.cancel());
        assert!(!quit.quitting);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn system_quit_is_answered_exactly_once() {
        let mut quit = QuitState::default();
        quit.system_request();
        assert!(quit.quitting);
        assert!(quit.all_closed());
        assert!(!quit.all_closed());

        let mut quit = QuitState::default();
        quit.system_request();
        assert!(quit.cancel());
        assert!(!quit.quitting);
        assert!(!quit.cancel());
        assert!(!quit.all_closed());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn system_quit_joins_a_quit_already_under_way() {
        // Cmd+Q first, then the Dock: one quit, answered when it ends.
        let mut quit = QuitState::default();
        quit.begin();
        quit.system_request();
        assert!(quit.quitting);
        assert!(quit.cancel());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn closing_without_a_system_request_owes_nothing() {
        let mut quit = QuitState::default();
        quit.begin();
        assert!(!quit.all_closed());
    }

    fn pending() -> (Windows, mpsc::Receiver<()>) {
        let windows = Windows::default();
        windows.opened("main", 42);
        windows.opened("main", 43);
        let (ready, receiver) = mpsc::channel();
        windows.0.lock().unwrap().transfers.insert(
            "speedyf-1".into(),
            Transfer {
                source: "main".into(),
                doc: 42,
                snapshot: serde_json::json!({"dirty": true}),
                ready,
            },
        );
        (windows, receiver)
    }

    #[test]
    fn accepting_moves_only_the_transferred_document_and_acknowledges() {
        let (windows, receiver) = pending();
        let mut registry = windows.0.lock().unwrap();
        registry.accept_transfer("speedyf-1").unwrap();
        assert!(receiver.try_recv().is_ok());
        assert_eq!(registry.documents["main"], HashSet::from([43]));
        assert_eq!(registry.documents["speedyf-1"], HashSet::from([42]));
        // Destroying the source can release its own PDFs without touching 42.
        assert_eq!(
            registry.documents.remove("main").unwrap(),
            HashSet::from([43])
        );
        assert!(registry.accept_transfer("speedyf-1").is_err());
    }

    #[test]
    fn failed_transfer_retains_source_ownership() {
        let (windows, receiver) = pending();
        let mut registry = windows.0.lock().unwrap();
        registry.transfers.remove("speedyf-1");
        assert!(receiver.try_recv().is_err());
        assert!(registry.accept_transfer("speedyf-1").is_err());
        assert_eq!(registry.documents["main"], HashSet::from([42, 43]));
        assert!(!registry.documents.contains_key("speedyf-1"));
    }

    fn tabs(paths: &[&str], active: Option<&str>) -> WindowTabs {
        WindowTabs {
            tabs: paths.iter().map(|p| p.to_string()).collect(),
            active_path: active.map(str::to_string),
            bounds: None,
            sidebar: None,
        }
    }

    #[test]
    fn a_window_is_named_by_the_document_it_is_showing() {
        assert_eq!(
            window_title(&tabs(
                &["/papers/a.pdf", "/papers/b.pdf"],
                Some("/papers/b.pdf")
            )),
            "b.pdf"
        );
        // No active tab (the home screen) still names the window by something
        // the user recognises rather than going blank.
        assert_eq!(window_title(&tabs(&["/papers/a.pdf"], None)), "a.pdf");
        assert_eq!(window_title(&tabs(&[], None)), "Empty window");
    }

    #[test]
    fn windows_showing_the_same_file_name_are_told_apart_by_their_folder() {
        let mut entries = vec![
            ("main.pdf".to_string(), Some("/papers/elsevier/main.pdf")),
            ("main.pdf".to_string(), Some("/papers/springer/main.pdf")),
            ("solo.pdf".to_string(), Some("/papers/solo.pdf")),
        ];
        disambiguate(&mut entries);
        assert_eq!(entries[0].0, "main.pdf (elsevier)");
        assert_eq!(entries[1].0, "main.pdf (springer)");
        assert_eq!(entries[2].0, "solo.pdf");
    }

    #[test]
    fn empty_windows_are_numbered_since_they_have_no_folder_to_name() {
        let mut entries = vec![
            ("Empty window".to_string(), None),
            ("Empty window".to_string(), None),
        ];
        disambiguate(&mut entries);
        assert_eq!(entries[0].0, "Empty window 2");
        assert_eq!(entries[1].0, "Empty window 3");
    }

    fn registry_with(windows: &[(&str, &[&str])]) -> Registry {
        let mut registry = Registry::default();
        for (label, paths) in windows {
            registry.ready.insert((*label).into());
            registry
                .tabs
                .insert((*label).into(), tabs(paths, paths.first().copied()));
        }
        registry
    }

    #[test]
    fn the_roster_lists_other_ready_windows_in_creation_order() {
        let mut registry = registry_with(&[
            ("speedyf-10", &["/c.pdf"]),
            ("main", &["/a.pdf"]),
            ("speedyf-2", &["/b.pdf", "/d.pdf"]),
        ]);
        // A window still being built to receive a dragged tab is no
        // destination yet.
        registry.ready.insert("speedyf-11".into());
        let (ready, _receiver) = mpsc::channel();
        registry.transfers.insert(
            "speedyf-11".into(),
            Transfer {
                source: "main".into(),
                doc: 1,
                snapshot: Value::Null,
                ready,
            },
        );
        let roster = registry.roster("speedyf-2");
        let labels: Vec<&str> = roster.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, vec!["main", "speedyf-10"]);
        assert_eq!(roster[0].title, "a.pdf");
        assert_eq!(roster[1].tab_count, 1);
    }

    #[test]
    fn a_path_open_elsewhere_is_found_but_never_in_the_asking_window() {
        let registry =
            registry_with(&[("main", &["/a.pdf"]), ("speedyf-1", &["/b.pdf", "/a.pdf"])]);
        assert_eq!(
            registry.window_with_path("/b.pdf", "main").as_deref(),
            Some("speedyf-1")
        );
        assert_eq!(
            registry.window_with_path("/a.pdf", "speedyf-1").as_deref(),
            Some("main")
        );
        assert_eq!(
            registry.window_with_path("/a.pdf", "main").as_deref(),
            Some("speedyf-1")
        );
        assert_eq!(registry.window_with_path("/b.pdf", "speedyf-1"), None);
        assert_eq!(registry.window_with_path("/z.pdf", "main"), None);
    }

    #[test]
    fn accepting_a_tab_into_an_existing_window_moves_ownership_there() {
        let windows = Windows::default();
        windows.opened("main", 7);
        windows.opened("speedyf-1", 8);
        let (ready, receiver) = mpsc::channel();
        let mut registry = windows.0.lock().unwrap();
        registry.transfers.insert(
            "speedyf-1".into(),
            Transfer {
                source: "main".into(),
                doc: 7,
                snapshot: Value::Null,
                ready,
            },
        );
        registry.accept_transfer("speedyf-1").unwrap();
        assert!(receiver.try_recv().is_ok());
        assert!(registry.documents["main"].is_empty());
        assert_eq!(registry.documents["speedyf-1"], HashSet::from([7, 8]));
    }

    #[test]
    fn declining_wakes_the_source_at_once() {
        let windows = Windows::default();
        let (ready, receiver) = mpsc::channel::<()>();
        windows.0.lock().unwrap().transfers.insert(
            "speedyf-1".into(),
            Transfer {
                source: "main".into(),
                doc: 1,
                snapshot: Value::Null,
                ready,
            },
        );
        windows.0.lock().unwrap().transfers.remove("speedyf-1");
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn a_new_window_for_a_path_takes_it_as_its_opening_tab() {
        let mut registry = registry_with(&[("main", &["/a.pdf"])]);
        assert_eq!(
            registry.claim_new_window("speedyf-1", "/b.pdf".into()),
            None
        );
        let restore = registry.restores.remove("speedyf-1").unwrap();
        assert_eq!(restore.tabs, vec!["/b.pdf".to_string()]);
        assert_eq!(restore.active_path.as_deref(), Some("/b.pdf"));
    }

    #[test]
    fn a_path_already_open_or_on_its_way_raises_that_window_instead() {
        let mut registry = registry_with(&[("main", &["/a.pdf"])]);
        // Open in a window (the asking one included): that window, no new one.
        assert_eq!(
            registry.claim_new_window("speedyf-1", "/a.pdf".into()),
            Some("main".to_string())
        );
        assert!(registry.restores.is_empty());
        // A second Cmd+Enter before the first new window has published its
        // tabs still finds it.
        assert_eq!(
            registry.claim_new_window("speedyf-2", "/b.pdf".into()),
            None
        );
        assert_eq!(
            registry.claim_new_window("speedyf-3", "/b.pdf".into()),
            Some("speedyf-2".to_string())
        );
        assert_eq!(registry.restores.len(), 1);
    }

    #[test]
    fn closing_a_tab_does_not_release_other_windows_documents() {
        let windows = Windows::default();
        windows.opened("main", 1);
        windows.opened("speedyf-1", 2);
        windows.closed("main", 1);
        let registry = windows.0.lock().unwrap();
        assert!(registry.documents["main"].is_empty());
        assert_eq!(registry.documents["speedyf-1"], HashSet::from([2]));
    }

    #[test]
    fn a_moved_tab_claims_the_documents_its_pages_came_from() {
        let windows = Windows::default();
        windows.opened("main", 1);
        windows.opened("main", 2);
        windows.opened("speedyf-1", 3);
        let mut registry = windows.0.lock().unwrap();
        // 9 is nobody's: claiming it opens nothing.
        registry.claim("speedyf-1", &[2, 9]);
        assert_eq!(registry.documents["main"], HashSet::from([1]));
        assert_eq!(registry.documents["speedyf-1"], HashSet::from([2, 3]));
    }

    #[test]
    fn a_window_is_shown_once_and_never_while_it_waits_for_a_tab() {
        let mut registry = Registry::default();
        assert!(registry.should_reveal("main"));
        // The fallback timer arriving after the webview showed itself.
        assert!(!registry.should_reveal("main"));

        let (ready, _receiver) = mpsc::channel();
        registry.transfers.insert(
            "speedyf-1".into(),
            Transfer {
                source: "main".into(),
                doc: 1,
                snapshot: Value::Null,
                ready,
            },
        );
        assert!(!registry.should_reveal("speedyf-1"));
        // An existing, ready window receiving a tab is already on screen.
        registry.ready.insert("speedyf-1".into());
        assert!(registry.should_reveal("speedyf-1"));
    }

    #[test]
    fn only_document_windows_take_files() {
        assert!(is_document_window("main"));
        assert!(is_document_window("speedyf-12"));
        assert!(!is_document_window(crate::present::AUDIENCE_LABEL));
    }

    #[test]
    fn a_saved_frame_is_used_only_when_it_could_be_a_window() {
        let frame = WindowBounds {
            x: -1440.0,
            y: 120.0,
            width: 1280.0,
            height: 840.0,
            maximized: false,
        };
        assert_eq!(frame.sane(), Some(frame));
        assert_eq!(
            WindowBounds {
                width: f64::NAN,
                ..frame
            }
            .sane(),
            None
        );
        assert_eq!(
            WindowBounds {
                height: 20.0,
                ..frame
            }
            .sane(),
            None
        );
        let restored: WindowTabs = serde_json::from_value(serde_json::json!({
            "tabs": ["/a.pdf"],
            "activePath": "/a.pdf",
            "bounds": { "x": 10, "y": 20, "width": 900, "height": 700, "maximized": true }
        }))
        .unwrap();
        assert_eq!(
            restored.bounds,
            Some(WindowBounds {
                x: 10.0,
                y: 20.0,
                width: 900.0,
                height: 700.0,
                maximized: true
            })
        );
        // Older restores without a frame still parse.
        let bare: WindowTabs = serde_json::from_value(serde_json::json!({ "tabs": [] })).unwrap();
        assert_eq!(bare.bounds, None);
        assert_eq!(bare.sidebar, None);
        // The sidebar travels through untouched, for the webview to check.
        let sidebar = serde_json::json!({ "open": false, "width": 240, "mode": "outline" });
        let with_sidebar: WindowTabs =
            serde_json::from_value(serde_json::json!({ "tabs": [], "sidebar": sidebar })).unwrap();
        assert_eq!(with_sidebar.sidebar, Some(sidebar));
    }
}
