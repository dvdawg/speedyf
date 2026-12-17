//! Presenting a document: the window it is open in goes full screen as the
//! presenter's view, and a second, borderless window covers the projector.
//!
//! "Full screen" here is the simple kind on macOS: the window takes its
//! screen's frame in place, with no new Space and no animation, so switching
//! displays is instant and the laptop's other windows stay where they were.
//! Elsewhere it is the platform's ordinary full screen on the window's
//! current monitor.
//!
//! The projector window holds no document and takes no keys: it shows what
//! the presenter's window tells it to (`present:frame` events, sent from the
//! webview), which keeps every decision about slides in one place.

use std::sync::Mutex;
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, Position, Size};

/// The label of the one projector window.
pub const AUDIENCE_LABEL: &str = "present-audience";

/// One display, as the presenter's window picks between them.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayDto {
    /// Position in the system's list, which is what the other commands take.
    pub index: usize,
    pub name: String,
    /// The display's frame in logical pixels.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Whether the presenting window is on this display now.
    pub current: bool,
}

/// The window presenting, and how it was before: where, and whether it was
/// already full screen (then it stays so afterwards).
struct Session {
    owner: String,
    frame: Option<(LogicalPosition<f64>, LogicalSize<f64>)>,
    was_fullscreen: bool,
}

/// Puts `window` into or out of the system's full screen and waits for it to
/// get there. On macOS that is an animated move to a Space of its own; a
/// window cannot be moved, or sent back, halfway through it, so this waits
/// for AppKit to say the animation is over.
#[cfg(target_os = "macos")]
fn set_fullscreen_and_wait(window: &tauri::WebviewWindow, on: bool) {
    mac::set_fullscreen_and_wait(window, on);
}

#[cfg(not(target_os = "macos"))]
fn set_fullscreen_and_wait(window: &tauri::WebviewWindow, on: bool) {
    if window.is_fullscreen().unwrap_or(!on) == on {
        return;
    }
    let _ = window.set_fullscreen(on);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if window.is_fullscreen().unwrap_or(on) == on {
            // AppKit reports the new state before the animation settles.
            std::thread::sleep(std::time::Duration::from_millis(150));
            return;
        }
    }
}

#[derive(Default)]
pub struct Presenting(Mutex<Option<Session>>);

fn logical_frame(monitor: &tauri::Monitor) -> (f64, f64, f64, f64) {
    let scale = monitor.scale_factor();
    let pos = monitor.position();
    let size = monitor.size();
    (
        pos.x as f64 / scale,
        pos.y as f64 / scale,
        size.width as f64 / scale,
        size.height as f64 / scale,
    )
}

fn displays(window: &tauri::WebviewWindow) -> Vec<(tauri::Monitor, DisplayDto)> {
    let current = window.current_monitor().ok().flatten();
    let current_frame = current.as_ref().map(logical_frame);
    window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| {
            let (x, y, width, height) = logical_frame(&monitor);
            let dto = DisplayDto {
                index,
                name: monitor.name().cloned().unwrap_or_default(),
                x,
                y,
                width,
                height,
                current: current_frame == Some((x, y, width, height)),
            };
            (monitor, dto)
        })
        .collect()
}

/// The displays attached now, for choosing where each window goes.
#[tauri::command]
pub fn present_displays(window: tauri::WebviewWindow) -> Vec<DisplayDto> {
    displays(&window).into_iter().map(|(_, dto)| dto).collect()
}

/// Puts `window` inside `frame`, small and central, so that the monitor full
/// screen picks is that one. Positions are only reliable as a point inside a
/// display on every platform; the size is the full-screen mode's business.
/// On macOS Tauri's moves and resizes land later, after anything AppKit is
/// told directly, so the frame is set on the main thread and waited for.
#[cfg(target_os = "macos")]
fn place_on(window: &tauri::WebviewWindow, frame: &DisplayDto) {
    let frame = frame.clone();
    mac::with_ns_window(window, move |w| mac::place_centered(w, &frame));
}

#[cfg(not(target_os = "macos"))]
fn place_on(window: &tauri::WebviewWindow, frame: &DisplayDto) {
    let (w, h) = (frame.width / 2.0, frame.height / 2.0);
    let _ = window.set_size(Size::Logical(LogicalSize::new(w, h)));
    let _ = window.set_position(Position::Logical(LogicalPosition::new(
        frame.x + frame.width / 4.0,
        frame.y + frame.height / 4.0,
    )));
}

fn find(window: &tauri::WebviewWindow, index: Option<usize>) -> Option<DisplayDto> {
    let index = index?;
    displays(window)
        .into_iter()
        .map(|(_, dto)| dto)
        .find(|d| d.index == index)
}

/// Makes `window` cover the display `frame`. On macOS: borderless, exactly
/// the screen's frame, above the menu bar and Dock, in the Space it opens in
/// (swiping to another desktop there leaves it, as with any window), without
/// touching the app's presentation options (the presenter's window has its
/// own full screen) and without a queued move to undo it afterwards.
#[cfg(target_os = "macos")]
fn cover(window: &tauri::WebviewWindow, frame: &DisplayDto) -> Result<(), String> {
    let frame = frame.clone();
    mac::with_ns_window(window, move |w| mac::cover(w, &frame))
        .ok_or_else(|| "the projector window did not answer".to_string())
}

#[cfg(not(target_os = "macos"))]
fn cover(window: &tauri::WebviewWindow, frame: &DisplayDto) -> Result<(), String> {
    let _ = window.set_fullscreen(false);
    place_on(window, frame);
    window.set_fullscreen(true).map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())
}

fn open_audience(app: &tauri::AppHandle, frame: &DisplayDto) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window(AUDIENCE_LABEL) {
        return cover(&existing, frame);
    }
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        AUDIENCE_LABEL,
        tauri::WebviewUrl::App("index.html?window=audience".into()),
    )
    .title("Presentation")
    .decorations(false)
    .focused(false)
    // Clicks on the projector must never take the keys from the presenter.
    .focusable(false)
    .skip_taskbar(true)
    .background_color(tauri::window::Color(0, 0, 0, 255))
    // Shown by `cover` once it is in place, never half-placed.
    .visible(false);
    // On macOS `cover` sets the frame. A position given here is applied
    // again after the window is built, late, and would undo it.
    #[cfg(not(target_os = "macos"))]
    let builder = builder
        .inner_size(frame.width / 2.0, frame.height / 2.0)
        .position(frame.x + frame.width / 4.0, frame.y + frame.height / 4.0);
    let window = builder.build().map_err(|e| e.to_string())?;
    cover(&window, frame)
}

fn close_audience(app: &tauri::AppHandle) {
    let Some(audience) = app.get_webview_window(AUDIENCE_LABEL) else {
        return;
    };
    let _ = audience.destroy();
}

/// Closes the projector window and waits until it is gone for good, so that
/// nothing reaches the dying one under the same label. Never on the main
/// thread, which is what removes it.
fn close_audience_and_wait(app: &tauri::AppHandle) {
    close_audience(app);
    for _ in 0..40 {
        if app.get_webview_window(AUDIENCE_LABEL).is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Starts presenting from `window`, or rearranges a presentation under way:
/// the presenter's view full screen on display `presenter` (or wherever the
/// window is), the slides on display `audience` (or nowhere, with one
/// display). Async so the main thread is free to animate while this waits.
#[tauri::command]
pub async fn present_start(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Presenting>,
    presenter: Option<usize>,
    audience: Option<usize>,
) -> Result<(), String> {
    let app = window.app_handle().clone();
    // The window's frame, read before the lock: each read is a round trip
    // to the main thread, whose Destroyed handler (`on_destroyed`) takes
    // the same lock - holding it across them could deadlock.
    let frame = match (
        window.outer_position(),
        window.inner_size(),
        window.scale_factor(),
    ) {
        (Ok(pos), Ok(size), Ok(scale)) => Some((pos.to_logical(scale), size.to_logical(scale))),
        _ => None,
    };
    let was_fullscreen = window.is_fullscreen().unwrap_or(false);
    let mut session = state.0.lock().unwrap();
    // One presentation at a time: another window's ends here.
    if let Some(other) = session.as_ref().filter(|s| s.owner != window.label()) {
        let owner = other.owner.clone();
        let frame = other.frame;
        let was_fullscreen = other.was_fullscreen;
        drop(session);
        if let Some(previous) = app.get_webview_window(&owner) {
            finish(&app, &previous, frame, was_fullscreen);
        }
        session = state.0.lock().unwrap();
        *session = None;
    }
    if session.is_none() {
        *session = Some(Session {
            owner: window.label().into(),
            frame,
            was_fullscreen,
        });
    }
    drop(session);

    let presenter = find(&window, presenter);
    let audience = find(&window, audience);
    // The projector window first leaves the display the presenter may be
    // moving to.
    close_audience_and_wait(&app);
    if let Some(frame) = presenter.as_ref().filter(|d| !d.current) {
        set_fullscreen_and_wait(&window, false);
        place_on(&window, frame);
    }
    set_fullscreen_and_wait(&window, true);
    match audience {
        Some(frame) => open_audience(&app, &frame)?,
        None => close_audience(&app),
    }
    let _ = window.set_focus();
    Ok(())
}

fn finish(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    frame: Option<(LogicalPosition<f64>, LogicalSize<f64>)>,
    was_fullscreen: bool,
) {
    close_audience(app);
    if !was_fullscreen {
        set_fullscreen_and_wait(window, false);
        if let Some((position, size)) = frame {
            let _ = window.set_size(Size::Logical(size));
            let _ = window.set_position(Position::Logical(position));
        }
    }
    #[cfg(target_os = "macos")]
    crate::desktop::place_traffic_lights(&window.as_ref().window());
    let _ = window.set_focus();
}

/// Ends the presentation `window` is giving: the projector window closes and
/// this one goes back to the frame it had.
#[tauri::command]
pub async fn present_stop(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Presenting>,
) -> Result<(), String> {
    let session = state.0.lock().unwrap().take();
    let (frame, was_fullscreen) = match session {
        Some(s) if s.owner == window.label() => (s.frame, s.was_fullscreen),
        Some(other) => {
            // Not ours: leave it running.
            *state.0.lock().unwrap() = Some(other);
            return Ok(());
        }
        None => (None, false),
    };
    finish(window.app_handle(), &window, frame, was_fullscreen);
    Ok(())
}

/// A presenting window that closes takes the projector window with it.
pub fn on_destroyed(app: &tauri::AppHandle, label: &str) {
    if label == AUDIENCE_LABEL {
        // Closed by the presenter, or from outside (a display unplugged):
        // either way the presenter's window carries on alone.
        let _ = app.emit("present:audience-gone", ());
        return;
    }
    let Some(state) = app.try_state::<Presenting>() else {
        return;
    };
    let mut session = state.0.lock().unwrap();
    if session.as_ref().is_some_and(|s| s.owner == label) {
        *session = None;
        drop(session);
        close_audience(app);
    }
}

/// How far this window reaches into the top of its screen that is out of
/// bounds: the camera housing on a notched MacBook. The system's full screen
/// already keeps a window below it, which this then reports as zero; the
/// projector window's borderless full screen does not. Zero on any other
/// screen and platform.
#[tauri::command]
pub async fn present_safe_top(window: tauri::WebviewWindow) -> f64 {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = window.clone();
        let posted = window.run_on_main_thread(move || {
            let _ = tx.send(safe_top_on_main(&target));
        });
        if posted.is_err() {
            return 0.0;
        }
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or(0.0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        0.0
    }
}

#[cfg(target_os = "macos")]
fn safe_top_on_main(window: &tauri::WebviewWindow) -> f64 {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Sel};
    use objc2_foundation::{NSEdgeInsets, NSRect};
    let Ok(pointer) = window.ns_window() else {
        return 0.0;
    };
    // SAFETY: on the main thread; `pointer` is this window's live NSWindow
    // or null, and its screen is an NSScreen or nil.
    unsafe {
        let Some(ns_window) = (pointer as *const AnyObject).as_ref() else {
            return 0.0;
        };
        let screen: *mut AnyObject = msg_send![ns_window, screen];
        let Some(screen) = screen.as_ref() else {
            return 0.0;
        };
        // safeAreaInsets arrived in macOS 12.
        let responds: bool =
            msg_send![screen, respondsToSelector: Sel::register(c"safeAreaInsets")];
        if !responds {
            return 0.0;
        }
        let insets: NSEdgeInsets = msg_send![screen, safeAreaInsets];
        let screen_frame: NSRect = msg_send![screen, frame];
        let window_frame: NSRect = msg_send![ns_window, frame];
        // AppKit's y runs upward: the unsafe band is the top `insets.top` of
        // the screen, and the window's top edge may or may not reach into it.
        let safe_line = screen_frame.origin.y + screen_frame.size.height - insets.top;
        let window_top = window_frame.origin.y + window_frame.size.height;
        let overlap = window_top - safe_line;
        if overlap.is_finite() {
            overlap.clamp(0.0, insets.top.max(0.0))
        } else {
            0.0
        }
    }
}

/// The AppKit side of placing the two windows, done directly and in order
/// on the main thread: tao queues its own moves and resizes behind anything
/// said to AppKit directly, and reports full screen as reached the moment it
/// is asked for, so neither can be relied on mid-transition.
#[cfg(target_os = "macos")]
mod mac {
    use super::DisplayDto;
    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use std::time::Duration;

    /// NSWindowStyleMaskFullScreen.
    const FULL_SCREEN_MASK: usize = 1 << 14;
    /// NSStatusWindowLevel: above the menu bar (24) and the Dock (20).
    const ABOVE_MENU_BAR: isize = 25;

    /// Runs `f` with this window's NSWindow on the main thread and waits for
    /// its answer. Never call it from the main thread itself.
    pub fn with_ns_window<T: Send + 'static>(
        window: &tauri::WebviewWindow,
        f: impl FnOnce(&AnyObject) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = window.clone();
        window
            .run_on_main_thread(move || {
                let Ok(pointer) = target.ns_window() else {
                    return;
                };
                // SAFETY: on the main thread; this window's live NSWindow
                // or null.
                if let Some(ns_window) = unsafe { (pointer as *const AnyObject).as_ref() } {
                    let _ = tx.send(f(ns_window));
                }
            })
            .ok()?;
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1.0
    }

    /// The NSScreen frame (AppKit's coordinates, y up from the bottom of the
    /// primary screen) of the display `frame` describes in Tauri's (y down
    /// from its top): the exact match, else the one holding its centre.
    fn screen_frame(frame: &DisplayDto) -> Option<NSRect> {
        // SAFETY: main thread (every caller is inside `with_ns_window`);
        // `screens` is an NSArray of NSScreen.
        unsafe {
            let class = objc2::class!(NSScreen);
            let screens: *mut AnyObject = msg_send![class, screens];
            let screens = screens.as_ref()?;
            let count: usize = msg_send![screens, count];
            let frames: Vec<NSRect> = (0..count)
                .filter_map(|i| {
                    let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                    let screen = screen.as_ref()?;
                    let rect: NSRect = msg_send![screen, frame];
                    Some(rect)
                })
                .collect();
            let top = frames.first()?.size.height;
            let flipped_y = |r: &NSRect| top - (r.origin.y + r.size.height);
            let exact = frames.iter().find(|r| {
                near(r.origin.x, frame.x)
                    && near(flipped_y(r), frame.y)
                    && near(r.size.width, frame.width)
                    && near(r.size.height, frame.height)
            });
            let (cx, cy) = (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
            let holding = || {
                frames.iter().find(|r| {
                    let y = flipped_y(r);
                    r.origin.x <= cx
                        && cx < r.origin.x + r.size.width
                        && y <= cy
                        && cy < y + r.size.height
                })
            };
            exact.or_else(holding).copied()
        }
    }

    /// Half the display's size, in its middle: somewhere full screen will
    /// then pick that display.
    pub fn place_centered(ns_window: &AnyObject, frame: &DisplayDto) {
        let Some(screen) = screen_frame(frame) else {
            return;
        };
        let size = NSSize::new(screen.size.width / 2.0, screen.size.height / 2.0);
        let origin = NSPoint::new(
            screen.origin.x + size.width / 2.0,
            screen.origin.y + size.height / 2.0,
        );
        // SAFETY: main thread; a live NSWindow.
        unsafe {
            let _: () = msg_send![ns_window, setFrame: NSRect::new(origin, size), display: true];
        }
    }

    /// The whole display, over the menu bar and Dock, and shown.
    pub fn cover(ns_window: &AnyObject, frame: &DisplayDto) {
        let Some(screen) = screen_frame(frame) else {
            return;
        };
        // SAFETY: main thread; a live NSWindow.
        unsafe {
            let _: () = msg_send![ns_window, setLevel: ABOVE_MENU_BAR];
            let _: () = msg_send![ns_window, setMovable: false];
            let _: () = msg_send![ns_window, setFrame: screen, display: true];
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
    }

    fn is_fullscreen(ns_window: &AnyObject) -> bool {
        // SAFETY: main thread; a live NSWindow.
        let mask: usize = unsafe { msg_send![ns_window, styleMask] };
        mask & FULL_SCREEN_MASK != 0
    }

    /// An observer token, carried back from the main thread to remove it.
    struct Token(usize);
    // SAFETY: only ever dereferenced on the main thread, in `with_ns_window`.
    unsafe impl Send for Token {}

    /// Asks for full screen on or off and waits for AppKit's "did enter" or
    /// "did exit", which come once the animation has finished.
    pub fn set_fullscreen_and_wait(window: &tauri::WebviewWindow, on: bool) {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let name = if on {
            "NSWindowDidEnterFullScreenNotification"
        } else {
            "NSWindowDidExitFullScreenNotification"
        };
        let token = with_ns_window(window, move |ns_window| {
            if is_fullscreen(ns_window) == on {
                return None;
            }
            let block = RcBlock::new(move |_note: *mut AnyObject| {
                let _ = tx.send(());
            });
            let name = NSString::from_str(name);
            let nothing: *const AnyObject = std::ptr::null();
            // SAFETY: main thread; the centre copies the block and keeps
            // the observer it returns until it is removed below.
            unsafe {
                let class = objc2::class!(NSNotificationCenter);
                let centre: *mut AnyObject = msg_send![class, defaultCenter];
                let observer: *mut AnyObject = msg_send![
                    centre,
                    addObserverForName: &*name,
                    object: ns_window,
                    queue: nothing,
                    usingBlock: &*block
                ];
                Some(Token(observer as usize))
            }
        });
        let Some(Some(token)) = token else {
            return;
        };
        let _ = window.set_fullscreen(on);
        let _ = rx.recv_timeout(Duration::from_secs(4));
        with_ns_window(window, move |_| {
            let token = token;
            // SAFETY: main thread; the observer added above, still live.
            unsafe {
                let class = objc2::class!(NSNotificationCenter);
                let centre: *mut AnyObject = msg_send![class, defaultCenter];
                let observer = token.0 as *mut AnyObject;
                let _: () = msg_send![centre, removeObserver: observer];
            }
        });
    }
}

/// Speaker notes live beside the PDF in pdfpc's format (`talk.pdfpc` for
/// `talk.pdf`), so they travel with the file and are shared with pdfpc.
/// Only ever the sidecar of a `.pdf`: nothing else can be named this way.
fn notes_path(pdf: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(pdf);
    let is_pdf = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    (path.is_absolute() && is_pdf).then(|| path.with_extension("pdfpc"))
}

/// Far more than any talk's notes; a bigger file is not one we wrote.
const MAX_NOTES_BYTES: u64 = 2 * 1024 * 1024;

/// The notes file beside `path`, or None when there is none.
#[tauri::command]
pub fn present_notes_read(path: String) -> Result<Option<String>, String> {
    let Some(file) = notes_path(&path) else {
        return Ok(None);
    };
    match std::fs::metadata(&file) {
        Ok(meta) if meta.len() > MAX_NOTES_BYTES => {
            Err(format!("{} is too large to be notes", file.display()))
        }
        Ok(_) => std::fs::read_to_string(&file)
            .map(Some)
            .map_err(|e| format!("cannot read {}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

/// Replaces the notes file beside `path`, atomically.
#[tauri::command]
pub fn present_notes_write(path: String, contents: String) -> Result<(), String> {
    let file = notes_path(&path).ok_or_else(|| "notes belong beside a PDF".to_string())?;
    if contents.len() as u64 > MAX_NOTES_BYTES {
        return Err("notes are limited to 2 MB".into());
    }
    crate::library::projectfiles::write_atomic(&file, contents.as_bytes())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_sit_beside_a_pdf_and_nothing_else() {
        let dir = std::env::temp_dir();
        let pdf = dir.join("freya.pdf");
        assert_eq!(
            notes_path(pdf.to_str().unwrap()),
            Some(dir.join("freya.pdfpc"))
        );
        let upper = dir.join("FREYA.PDF");
        assert_eq!(
            notes_path(upper.to_str().unwrap()),
            Some(dir.join("FREYA.pdfpc"))
        );
        assert_eq!(notes_path("relative.pdf"), None);
        assert_eq!(notes_path(dir.join("freya.txt").to_str().unwrap()), None);
        assert_eq!(notes_path(dir.join("freya").to_str().unwrap()), None);
    }
}
