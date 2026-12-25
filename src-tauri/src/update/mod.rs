//! Check for Updates: pull this app's own checkout, rebuild it in the
//! background, and swap the new build in after a restart
//! (docs/superpowers/specs/2026-12-07-install-update-design.md).

/// The checkout this app was built from: `build.rs` records the parent of
/// `CARGO_MANIFEST_DIR`, so anyone who builds from their own clone gets
/// their own path.
pub const SOURCE_DIR: &str = env!("SPEEDYF_SOURCE_DIR");

/// The commit HEAD pointed at when this app was built, or empty when git or
/// the repository was not there to ask.
pub const BUILD_COMMIT: &str = env!("SPEEDYF_BUILD_COMMIT");

mod decide;
mod helper;
mod job;
mod progress;
mod run;
mod toolpath;

use job::{JobConfig, JobEvent};
use parking_lot::Mutex;
use progress::{BuildWatch, Commit, Stage, StageRecord, StageSecs};
use run::Cancel;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

/// How many lines of output the job keeps for a panel opened mid-build.
const LOG_LINES: usize = 4000;

/// The steps of an update, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Check,
    Pull,
    Packages,
    Build,
    Stage,
}

/// Where the update job stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Idle,
    /// The automatic check found commits on GitHub; nothing is pulled yet.
    Available {
        new_commits: u32,
    },
    Running {
        step: Step,
    },
    UpToDate,
    Ready {
        commit: String,
    },
    /// `step` is None when it stopped before the first step (a refusal).
    Failed {
        step: Option<Step>,
        message: String,
    },
    Cancelled,
}

/// What every window shows of the update: the menu item's title, the status
/// bar, the panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    pub phase: Phase,
    /// Commits GitHub had that the checkout didn't, once checked.
    pub new_commits: Option<u32>,
    pub pulled: bool,
    /// What those commits are, newest first, at most `progress::COMMITS_KEPT`.
    pub commits: Vec<Commit>,
    /// The stage under way while a job runs: a step, or a part of the build.
    pub stage: Option<Stage>,
    /// When that stage began, in ms since the Unix epoch, so every window
    /// can count it up live.
    pub stage_started_at: Option<u64>,
    /// What this job's finished stages took, in seconds.
    pub stage_secs: StageSecs,
    /// Crates the Rust compile has built so far, and the one it is on.
    pub crates: u32,
    pub current_crate: Option<String>,
    /// What the last finished update took per stage, and how many crates it
    /// compiled: the estimate for this one. Empty until one has finished.
    pub last_stage_secs: StageSecs,
    pub last_crates: Option<u32>,
    /// How long the last finished build took on this machine, in seconds:
    /// the estimate for the next one. None until one has finished.
    pub last_build_secs: Option<u64>,
}

/// The status and the output so far, for a window that opens the panel late.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSnapshot {
    pub status: UpdateStatus,
    pub log: Vec<String>,
}

/// What the installer needs once the app is on its way out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitPlan {
    pub staged: PathBuf,
    pub target: PathBuf,
    pub commit: String,
}

/// How long after launch, or after the setting is turned on, the first
/// automatic check waits, and how often the ticker looks again.
const AUTO_TICK: Duration = Duration::from_secs(60);
/// How often the automatic check goes to GitHub while the setting is on.
const AUTO_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The one update job the app has, whichever window started it, and the
/// automatic check, which is off until the Settings page turns it on.
#[derive(Default)]
pub struct Updater(Mutex<Inner>, AutoCheck);

#[derive(Default)]
struct AutoCheck {
    enabled: AtomicBool,
    /// The ticker thread is running (it is started once, on first enable).
    ticking: AtomicBool,
    last: Mutex<Option<Instant>>,
}

impl AutoCheck {
    /// Whether a check is due now: on, and never checked or long enough ago.
    fn due(&self, now: Instant) -> bool {
        self.enabled.load(Ordering::Relaxed)
            && self
                .last
                .lock()
                .is_none_or(|at| now.duration_since(at) >= AUTO_EVERY)
    }
}

#[derive(Default)]
struct Inner {
    phase: Phase,
    new_commits: Option<u32>,
    pulled: bool,
    commits: Vec<Commit>,
    /// The stage under way, and when it began (as the status says it, and
    /// to time it).
    stage: Option<Stage>,
    stage_began: Option<Instant>,
    stage_started_at: Option<u64>,
    stage_secs: StageSecs,
    /// Reads the build step's output.
    watch: BuildWatch,
    /// When the build step began, to time it.
    build_began: Option<Instant>,
    /// See `UpdateStatus::last_build_secs`; kept across jobs.
    last_build_secs: Option<u64>,
    /// A build just finished: its seconds, for the caller to write down.
    timed_build: Option<u64>,
    /// The last finished update's stages; kept across jobs. Read from disk
    /// once (`history_loaded`).
    last_record: StageRecord,
    history_loaded: bool,
    /// An update just finished: its stages, for the caller to write down.
    timed_record: Option<StageRecord>,
    log: VecDeque<String>,
    /// Set while a job runs.
    cancel: Option<Arc<Cancel>>,
    /// The installed app this job's build replaces, and where it is staged.
    target: Option<PathBuf>,
    staged: Option<PathBuf>,
    /// Restart to Update was chosen and its quit is under way. Only this
    /// installs: an ordinary quit leaves the ready build for later.
    install_on_exit: bool,
    /// How the install that opened this launch went, until a window asks.
    result: Option<InstallResult>,
}

impl Inner {
    fn begin(&mut self, cancel: Arc<Cancel>, target: PathBuf, staged: PathBuf) {
        *self = Inner {
            phase: Phase::Running { step: Step::Check },
            cancel: Some(cancel),
            target: Some(target),
            staged: Some(staged),
            result: self.result.take(),
            last_build_secs: self.last_build_secs,
            last_record: std::mem::take(&mut self.last_record),
            history_loaded: self.history_loaded,
            // What the automatic check found, until this job's check says.
            commits: std::mem::take(&mut self.commits),
            ..Inner::default()
        };
        self.enter(Stage::Check);
    }

    /// The next stage has begun: the one before it is done, and timed.
    fn enter(&mut self, stage: Stage) {
        self.close_stage();
        self.stage = Some(stage);
        self.stage_began = Some(Instant::now());
        self.stage_started_at = Some(now_ms());
    }

    fn close_stage(&mut self) {
        if let (Some(stage), Some(began)) = (self.stage.take(), self.stage_began.take()) {
            self.stage_secs.insert(stage, began.elapsed().as_secs());
        }
        self.stage_started_at = None;
    }

    /// Answers whether the status changed: every event but most lines of
    /// output does.
    fn apply(&mut self, event: JobEvent) -> bool {
        match event {
            JobEvent::Step(step) => {
                if let Some(began) = self.build_began.take() {
                    // Build is always followed by Stage: it finished.
                    let secs = began.elapsed().as_secs();
                    self.last_build_secs = Some(secs);
                    self.timed_build = Some(secs);
                }
                if step == Step::Build {
                    self.build_began = Some(Instant::now());
                    self.watch = BuildWatch::default();
                }
                self.phase = Phase::Running { step };
                self.enter(match step {
                    Step::Check => Stage::Check,
                    Step::Pull => Stage::Pull,
                    Step::Packages => Stage::Packages,
                    Step::Build => Stage::Interface,
                    Step::Stage => Stage::Copy,
                });
            }
            JobEvent::NewCommits(n) => {
                self.new_commits = Some(n);
                if n == 0 {
                    self.commits.clear();
                }
            }
            JobEvent::Commits(list) => self.commits = list,
            JobEvent::Pulled => self.pulled = true,
            JobEvent::Log(line) => {
                let building = self.phase == Phase::Running { step: Step::Build };
                let changed = building && self.watch.line(&line);
                if self.log.len() == LOG_LINES {
                    self.log.pop_front();
                }
                self.log.push_back(line);
                if changed && self.stage != Some(self.watch.stage) {
                    self.enter(self.watch.stage);
                }
                return changed;
            }
        }
        true
    }

    fn finish(&mut self, phase: Phase) {
        if matches!(phase, Phase::Ready { .. }) {
            self.close_stage();
            let record = StageRecord {
                stages: self.stage_secs.clone(),
                // A build that compiled nothing says nothing about the next.
                crates: Some(self.watch.crates)
                    .filter(|&n| n > 0)
                    .or(self.last_record.crates),
            };
            self.last_record = record.clone();
            self.timed_record = Some(record);
        }
        self.phase = phase;
        self.cancel = None;
        self.build_began = None;
        self.stage = None;
        self.stage_began = None;
        self.stage_started_at = None;
    }

    /// An automatic update the checkout refused: back to what the check
    /// found, with nothing to read.
    fn refused_quietly(&mut self, found: Option<u32>) {
        let new_commits = found.or(self.new_commits).unwrap_or(1).max(1);
        self.finish(Phase::Available { new_commits });
        self.new_commits = Some(new_commits);
    }

    /// Restart to Update: answers whether there is a build to install.
    fn request_install(&mut self) -> bool {
        self.install_on_exit = matches!(self.phase, Phase::Ready { .. });
        self.install_on_exit
    }

    fn quit_cancelled(&mut self) {
        self.install_on_exit = false;
    }

    /// Whether the automatic check may change the phase: nothing is running,
    /// built, or failed and waiting to be read.
    fn checkable(&self) -> bool {
        matches!(
            self.phase,
            Phase::Idle | Phase::UpToDate | Phase::Cancelled | Phase::Available { .. }
        )
    }

    /// What a check found. Answers whether the phase changed.
    fn checked(&mut self, behind: u32, commits: Vec<Commit>) -> bool {
        if !self.checkable() {
            return false;
        }
        let next = if behind > 0 {
            Phase::Available {
                new_commits: behind,
            }
        } else if matches!(self.phase, Phase::Available { .. }) {
            // Pulled some other way since the last check.
            Phase::Idle
        } else {
            return false;
        };
        if self.phase == next && self.commits == commits {
            return false;
        }
        self.phase = next;
        self.new_commits = Some(behind);
        self.commits = commits;
        true
    }

    /// The panel was closed on a finished job: back to Check for Updates...
    fn dismiss(&mut self) {
        if matches!(
            self.phase,
            Phase::Failed { .. } | Phase::UpToDate | Phase::Cancelled
        ) {
            self.phase = Phase::Idle;
        }
    }

    /// The app is exiting: stop a running job, and say what to install if
    /// Restart to Update is why.
    fn exit_plan(&mut self) -> Option<ExitPlan> {
        if let Some(cancel) = self.cancel.take() {
            // The process ends right after this: kill the build now.
            cancel.abort();
            return None;
        }
        let Phase::Ready { commit } = &self.phase else {
            return None;
        };
        if !self.install_on_exit {
            return None;
        }
        Some(ExitPlan {
            staged: self.staged.clone()?,
            target: self.target.clone()?,
            commit: commit.clone(),
        })
    }

    /// The install result, once: the one this launch was told about, else
    /// one the installer left on disk.
    fn take_result(&mut self, state_dir: Option<&Path>) -> Option<InstallResult> {
        self.result
            .take()
            .or_else(|| state_dir.and_then(helper::take_result))
    }

    fn status(&self, support: &Result<(), String>) -> UpdateStatus {
        UpdateStatus {
            supported: support.is_ok(),
            unsupported_reason: support.clone().err(),
            phase: self.phase.clone(),
            new_commits: self.new_commits,
            pulled: self.pulled,
            commits: self.commits.clone(),
            stage: self.stage,
            stage_started_at: self.stage_started_at,
            stage_secs: self.stage_secs.clone(),
            crates: self.watch.crates,
            current_crate: self.watch.current.clone(),
            last_stage_secs: self.last_record.stages.clone(),
            last_crates: self.last_record.crates,
            last_build_secs: self.last_build_secs,
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Where the last build's duration is kept between launches.
fn build_secs_file(dir: &Path) -> PathBuf {
    dir.join("last-build-seconds")
}

fn read_build_secs(dir: Option<&Path>) -> Option<u64> {
    let text = std::fs::read_to_string(build_secs_file(dir?)).ok()?;
    text.trim().parse().ok()
}

/// Reads the last update's times from disk the first time anyone asks.
fn load_history(app: &tauri::AppHandle, inner: &mut Inner) {
    if inner.history_loaded {
        return;
    }
    inner.history_loaded = true;
    let dir = state_dir(app);
    if inner.last_build_secs.is_none() {
        inner.last_build_secs = read_build_secs(dir.as_deref());
    }
    if let Some(record) = dir.as_deref().and_then(progress::read_record) {
        inner.last_record = record;
    }
}

/// Whether this copy of SpeedyF can update itself, or why not.
fn support() -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Installing updates works only on macOS for now.".into());
    }
    if cfg!(debug_assertions) {
        return Err("This is a development build. Pull and rebuild it the usual way.".into());
    }
    if BUILD_COMMIT.is_empty() {
        return Err("This copy of SpeedyF wasn't built from a git checkout.".into());
    }
    Ok(())
}

/// Where the update keeps its staged build, the installer and its notes.
fn state_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|dir| dir.join("update"))
}

fn emit_status(app: &tauri::AppHandle, status: &UpdateStatus) {
    let _ = app.emit("update:changed", status);
}

#[derive(Clone, Serialize)]
struct LogLines {
    lines: Vec<String>,
}

#[tauri::command]
pub fn update_status(app: tauri::AppHandle, updater: tauri::State<'_, Updater>) -> UpdateSnapshot {
    let mut inner = updater.0.lock();
    load_history(&app, &mut inner);
    UpdateSnapshot {
        status: inner.status(&support()),
        log: inner.log.iter().cloned().collect(),
    }
}

/// Starts an update, unless one is running or built already (then the
/// panel just shows it). A refusal before the first step is a failure the
/// panel explains.
#[tauri::command]
pub fn update_start(app: tauri::AppHandle, updater: tauri::State<'_, Updater>) -> UpdateStatus {
    start_job(&app, &updater, false)
}

/// Starts an update: Check for Updates, or the automatic check that found
/// new commits (`auto`). An automatic one the checkout refuses (changes
/// not yet committed, no branch to follow) goes back to saying the update
/// is available, rather than raising a failure nobody asked for.
fn start_job(app: &tauri::AppHandle, updater: &Updater, auto: bool) -> UpdateStatus {
    let app = app.clone();
    let support = support();
    let mut inner = updater.0.lock();
    load_history(&app, &mut inner);
    if matches!(inner.phase, Phase::Running { .. } | Phase::Ready { .. }) {
        return inner.status(&support);
    }
    let checkout = PathBuf::from(SOURCE_DIR);
    let prepared = support.clone().and_then(|()| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let target = decide::install_target(&exe, &checkout).map_err(|r| r.message())?;
        let dir = state_dir(&app).ok_or("SpeedyF couldn't find its data folder.")?;
        Ok((target, dir))
    });
    let (target, dir) = match prepared {
        Ok(found) => found,
        Err(message) => {
            *inner = Inner {
                last_build_secs: inner.last_build_secs,
                last_record: std::mem::take(&mut inner.last_record),
                history_loaded: inner.history_loaded,
                result: inner.result.take(),
                ..Inner::default()
            };
            inner.finish(Phase::Failed {
                step: None,
                message,
            });
            let status = inner.status(&support);
            emit_status(&app, &status);
            return status;
        }
    };
    let cancel = Cancel::new();
    let staged = dir.join("staged").join("SpeedyF.app");
    let found = inner.new_commits;
    inner.begin(cancel.clone(), target.clone(), staged);
    let status = inner.status(&support);
    drop(inner);
    emit_status(&app, &status);

    std::thread::spawn(move || {
        let cfg = JobConfig::standard(
            checkout,
            BUILD_COMMIT.to_string(),
            target,
            &dir,
            toolpath::tool_path(),
        );
        let updater = app.state::<Updater>();
        let phase = job::run_job(&cfg, &cancel, &mut |event| {
            if let JobEvent::Log(line) = &event {
                // A few hundred lines over minutes: each goes out as it comes.
                let _ = app.emit(
                    "update:log",
                    LogLines {
                        lines: vec![line.clone()],
                    },
                );
            }
            let (status, timed) = {
                let mut inner = updater.0.lock();
                // A new stage or crate changes the status, one "Compiling"
                // line at a time: a few hundred over the build.
                if !inner.apply(event) {
                    return;
                }
                (inner.status(&support), inner.timed_build.take())
            };
            if let Some(secs) = timed {
                let _ = std::fs::write(build_secs_file(&dir), secs.to_string());
            }
            emit_status(&app, &status);
        });
        let (status, record) = {
            let mut inner = updater.0.lock();
            match (auto, phase) {
                (true, Phase::Failed { step: None, .. }) => inner.refused_quietly(found),
                (_, phase) => inner.finish(phase),
            }
            (inner.status(&support), inner.timed_record.take())
        };
        if let Some(record) = record {
            progress::write_record(&dir, &record);
        }
        emit_status(&app, &status);
    });
    status
}

#[tauri::command]
pub fn update_cancel(updater: tauri::State<'_, Updater>) {
    if let Some(cancel) = &updater.0.lock().cancel {
        cancel.cancel();
    }
}

#[tauri::command]
pub fn update_dismiss(app: tauri::AppHandle, updater: tauri::State<'_, Updater>) {
    let status = {
        let mut inner = updater.0.lock();
        inner.dismiss();
        inner.status(&support())
    };
    emit_status(&app, &status);
}

/// The Settings page's "Check for updates automatically". Every window
/// sends it at launch and on change; the ticker starts on the first "on".
#[tauri::command]
pub fn update_set_auto(app: tauri::AppHandle, updater: tauri::State<'_, Updater>, enabled: bool) {
    let auto = &updater.1;
    auto.enabled.store(enabled, Ordering::Relaxed);
    if !enabled || auto.ticking.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(AUTO_TICK);
        let updater = app.state::<Updater>();
        if !updater.1.due(Instant::now()) {
            continue;
        }
        *updater.1.last.lock() = Some(Instant::now());
        auto_check(&app, &updater);
    });
}

/// One quiet check: no log, no panel, and a failure (offline, say) says
/// nothing; the next one tries again.
fn auto_check(app: &tauri::AppHandle, updater: &Updater) {
    let support = support();
    if support.is_err() || !updater.0.lock().checkable() {
        return;
    }
    let (behind, commits) = match job::check_only(Path::new(SOURCE_DIR), &toolpath::tool_path()) {
        Ok(found) => found,
        Err(e) => {
            log::info!("automatic update check: {e}");
            return;
        }
    };
    let status = {
        let mut inner = updater.0.lock();
        if !inner.checked(behind, commits) {
            return;
        }
        inner.status(&support)
    };
    if matches!(status.phase, Phase::Available { .. }) {
        // Pull and build it now, in the background: the status bar says
        // when it is ready to restart into.
        start_job(app, updater, true);
        return;
    }
    emit_status(app, &status);
}

/// Restart to Update: quit the usual way, every unsaved-changes prompt
/// included, and install on the way out.
#[tauri::command]
pub fn update_restart(
    app: tauri::AppHandle,
    updater: tauri::State<'_, Updater>,
    windows: tauri::State<'_, crate::windows::Windows>,
) -> Result<(), String> {
    if !updater.0.lock().request_install() {
        return Err("There is no update ready to install.".into());
    }
    crate::windows::request_quit(app, windows);
    Ok(())
}

/// How the last install went, said once by the first window to ask.
#[tauri::command]
pub fn update_take_result(
    app: tauri::AppHandle,
    updater: tauri::State<'_, Updater>,
) -> Option<InstallResult> {
    let dir = state_dir(&app);
    updater.0.lock().take_result(dir.as_deref())
}

/// The app is exiting: stop a running job; after Restart to Update, start
/// the installer.
pub fn on_exit(app: &tauri::AppHandle) {
    let Some(updater) = app.try_state::<Updater>() else {
        return;
    };
    let Some(plan) = updater.0.lock().exit_plan() else {
        return;
    };
    let Some(dir) = state_dir(app) else {
        return;
    };
    if let Err(e) = helper::spawn_installer(&dir, &plan.staged, &plan.target, &plan.commit) {
        log::error!("could not start the update installer: {e}");
    }
}

/// A window refused to close, or the system asked to quit: either way this
/// quit is not Restart to Update's.
pub fn quit_cancelled(app: &tauri::AppHandle) {
    if let Some(updater) = app.try_state::<Updater>() {
        updater.0.lock().quit_cancelled();
    }
}

/// A window has painted its first frame. The installer waits for that from
/// a build it has just opened; that build then waits for the installer's
/// result and has a window say it.
pub fn window_painted(app: &tauri::AppHandle) {
    let Some(dir) = state_dir(app) else {
        return;
    };
    if !helper::mark_started(&dir) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // The installer's own wait, and then some.
        let Some(result) = helper::wait_for_result(&dir, Duration::from_secs(90)) else {
            return;
        };
        if let Some(updater) = app.try_state::<Updater>() {
            updater.0.lock().result = Some(result);
        }
        let _ = app.emit("update:result", ());
    });
}

/// How the installer's last run went, which the reopened app reports once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallOutcome {
    Installed,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub outcome: InstallOutcome,
    pub commit: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn ready() -> Inner {
        let mut inner = Inner::default();
        inner.begin(
            Cancel::new(),
            PathBuf::from("/Applications/SpeedyF.app"),
            PathBuf::from("/state/staged/SpeedyF.app"),
        );
        inner.finish(Phase::Ready {
            commit: "abc".into(),
        });
        inner
    }

    #[test]
    fn a_check_marks_new_commits_available_and_clears_after_a_pull() {
        let mut inner = Inner::default();
        assert!(!inner.checked(0, Vec::new()));
        assert!(inner.checked(3, Vec::new()));
        assert_eq!(inner.phase, Phase::Available { new_commits: 3 });
        assert!(!inner.checked(3, Vec::new()));
        assert!(inner.checked(4, Vec::new()));
        assert!(inner.checked(0, Vec::new()));
        assert_eq!(inner.phase, Phase::Idle);
    }

    #[test]
    fn a_check_leaves_a_running_ready_or_failed_job_alone() {
        let mut inner = ready();
        assert!(!inner.checked(2, Vec::new()));
        assert!(matches!(inner.phase, Phase::Ready { .. }));
        inner.finish(Phase::Failed {
            step: None,
            message: "no".into(),
        });
        assert!(!inner.checked(2, Vec::new()));
    }

    #[test]
    fn an_automatic_update_the_checkout_refuses_stays_available() {
        let mut inner = Inner::default();
        inner.checked(2, Vec::new());
        let found = inner.new_commits;
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.refused_quietly(found);
        assert_eq!(inner.phase, Phase::Available { new_commits: 2 });
        assert!(inner.cancel.is_none());
        // and the next check may look again
        assert!(inner.checkable());
    }

    #[test]
    fn dismiss_keeps_an_available_update() {
        let mut inner = Inner::default();
        inner.checked(1, Vec::new());
        inner.dismiss();
        assert_eq!(inner.phase, Phase::Available { new_commits: 1 });
    }

    #[test]
    fn the_automatic_check_is_due_only_when_on_and_stale() {
        let auto = AutoCheck::default();
        let now = Instant::now();
        assert!(!auto.due(now));
        auto.enabled.store(true, Ordering::Relaxed);
        assert!(auto.due(now));
        *auto.last.lock() = Some(now);
        assert!(!auto.due(now + Duration::from_secs(60)));
        assert!(auto.due(now + AUTO_EVERY));
    }

    #[test]
    fn a_build_is_timed_from_its_start_to_the_next_step() {
        let mut inner = Inner {
            last_build_secs: Some(500),
            ..Inner::default()
        };
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        assert_eq!(inner.last_build_secs, Some(500));
        assert!(inner.stage_started_at.is_some());
        inner.apply(JobEvent::Step(Step::Packages));
        assert_eq!(inner.timed_build, None);
        inner.apply(JobEvent::Step(Step::Build));
        inner.build_began = Some(Instant::now() - Duration::from_secs(42));
        inner.apply(JobEvent::Step(Step::Stage));
        assert_eq!(inner.timed_build, Some(42));
        assert_eq!(inner.status(&Ok(())).last_build_secs, Some(42));
    }

    /// Pretends the stage under way began `secs` ago.
    fn age_stage(inner: &mut Inner, secs: u64) {
        inner.stage_began = Some(Instant::now() - Duration::from_secs(secs));
    }

    #[test]
    fn the_build_output_splits_the_build_into_stages() {
        let mut inner = Inner::default();
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        assert_eq!(inner.stage, Some(Stage::Check));
        inner.apply(JobEvent::Step(Step::Packages));
        age_stage(&mut inner, 20);
        assert!(inner.apply(JobEvent::Step(Step::Build)));
        assert_eq!(inner.stage, Some(Stage::Interface));
        assert_eq!(inner.stage_secs.get(&Stage::Packages), Some(&20));
        // Vite's output changes nothing shown.
        assert!(!inner.apply(JobEvent::Log("vite v6.0.7 building".into())));
        age_stage(&mut inner, 30);
        assert!(inner.apply(JobEvent::Log("   Compiling serde v1.0.215".into())));
        assert!(inner.apply(JobEvent::Log("   Compiling pdfium-render v0.8.27".into())));
        let status = inner.status(&Ok(()));
        assert_eq!(status.stage, Some(Stage::Rust));
        assert_eq!(status.crates, 2);
        assert_eq!(
            status.current_crate.as_deref(),
            Some("pdfium-render v0.8.27")
        );
        assert_eq!(status.stage_secs.get(&Stage::Interface), Some(&30));
        age_stage(&mut inner, 500);
        inner.apply(JobEvent::Log("    Finished `release` profile".into()));
        assert_eq!(inner.stage, Some(Stage::Bundle));
        inner.apply(JobEvent::Step(Step::Stage));
        assert_eq!(inner.stage, Some(Stage::Copy));
        inner.finish(Phase::Ready {
            commit: "abc".into(),
        });
        let record = inner.timed_record.take().expect("recorded");
        assert_eq!(record.crates, Some(2));
        assert_eq!(record.stages.get(&Stage::Rust), Some(&500));
        assert!(record.stages.contains_key(&Stage::Copy));
        let status = inner.status(&Ok(()));
        assert_eq!(status.last_crates, Some(2));
        assert_eq!(status.stage, None);
        assert_eq!(status.stage_started_at, None);
    }

    #[test]
    fn output_outside_the_build_is_not_read() {
        let mut inner = Inner::default();
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.apply(JobEvent::Step(Step::Packages));
        assert!(!inner.apply(JobEvent::Log("   Compiling x v1.0.0".into())));
        assert_eq!(inner.status(&Ok(())).crates, 0);
    }

    #[test]
    fn an_unfinished_update_records_nothing_and_keeps_the_last() {
        let mut inner = Inner {
            last_record: StageRecord {
                stages: [(Stage::Rust, 600)].into_iter().collect(),
                crates: Some(540),
            },
            ..Inner::default()
        };
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.apply(JobEvent::Step(Step::Build));
        inner.finish(Phase::Cancelled);
        assert_eq!(inner.timed_record, None);
        assert_eq!(inner.status(&Ok(())).last_crates, Some(540));
    }

    #[test]
    fn commits_follow_the_check() {
        let commit = |hash: &str| Commit {
            hash: hash.into(),
            subject: "s".into(),
        };
        let mut inner = Inner::default();
        assert!(inner.checked(1, vec![commit("a")]));
        assert!(inner.checked(1, vec![commit("b")]));
        // An update started from "available" keeps the list until its check.
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        assert_eq!(inner.commits, vec![commit("b")]);
        inner.apply(JobEvent::NewCommits(2));
        inner.apply(JobEvent::Commits(vec![commit("c"), commit("b")]));
        assert_eq!(inner.status(&Ok(())).commits.len(), 2);
        inner.apply(JobEvent::NewCommits(0));
        assert!(inner.commits.is_empty());
    }

    #[test]
    fn a_failed_build_is_not_timed() {
        let mut inner = Inner::default();
        inner.apply(JobEvent::Step(Step::Build));
        inner.finish(Phase::Cancelled);
        assert_eq!(inner.timed_build, None);
        assert_eq!(inner.last_build_secs, None);
        assert_eq!(inner.status(&Ok(())).stage_started_at, None);
    }

    #[test]
    fn restart_needs_a_ready_build() {
        let mut idle = Inner::default();
        assert!(!idle.request_install());
        assert!(ready().request_install());
    }

    #[test]
    fn restart_then_cancelled_quit_installs_nothing() {
        let mut inner = ready();
        assert!(inner.request_install());
        inner.quit_cancelled();
        assert_eq!(inner.exit_plan(), None);
        // Still ready: Restart to Update can be chosen again.
        assert_eq!(
            inner.phase,
            Phase::Ready {
                commit: "abc".into()
            }
        );
    }

    #[test]
    fn an_ordinary_quit_installs_nothing() {
        assert_eq!(ready().exit_plan(), None);
    }

    #[test]
    fn restart_then_exit_installs_the_ready_commit() {
        let mut inner = ready();
        inner.request_install();
        assert_eq!(
            inner.exit_plan(),
            Some(ExitPlan {
                staged: PathBuf::from("/state/staged/SpeedyF.app"),
                target: PathBuf::from("/Applications/SpeedyF.app"),
                commit: "abc".into(),
            })
        );
    }

    #[test]
    fn exit_while_running_cancels_and_installs_nothing() {
        let mut inner = Inner::default();
        let cancel = Cancel::new();
        inner.begin(cancel.clone(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.install_on_exit = true;
        assert_eq!(inner.exit_plan(), None);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn dismiss_only_clears_finished_states() {
        let mut inner = Inner::default();
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.dismiss();
        assert!(matches!(inner.phase, Phase::Running { .. }));
        for done in [
            Phase::UpToDate,
            Phase::Cancelled,
            Phase::Failed {
                step: None,
                message: "no".into(),
            },
        ] {
            inner.finish(done);
            inner.dismiss();
            assert_eq!(inner.phase, Phase::Idle);
        }
        let mut ready = ready();
        ready.dismiss();
        assert!(matches!(ready.phase, Phase::Ready { .. }));
    }

    #[test]
    fn events_move_the_status_along() {
        let mut inner = Inner::default();
        inner.begin(Cancel::new(), PathBuf::from("/a"), PathBuf::from("/b"));
        inner.apply(JobEvent::NewCommits(3));
        inner.apply(JobEvent::Step(Step::Pull));
        inner.apply(JobEvent::Pulled);
        let status = inner.status(&Ok(()));
        assert_eq!(status.phase, Phase::Running { step: Step::Pull });
        assert_eq!(status.new_commits, Some(3));
        assert!(status.pulled);
        assert!(status.supported);
    }

    #[test]
    fn a_result_is_kept_until_a_window_takes_it() {
        let mut inner = Inner::default();
        let result = InstallResult {
            outcome: InstallOutcome::Installed,
            commit: "abc".into(),
            message: "SpeedyF was updated.".into(),
        };
        inner.result = Some(result.clone());
        assert_eq!(inner.take_result(None), Some(result));
        assert_eq!(inner.take_result(None), None);
    }

    #[test]
    fn log_keeps_the_last_4000_lines() {
        let mut inner = Inner::default();
        for i in 0..4005 {
            inner.apply(JobEvent::Log(i.to_string()));
        }
        assert_eq!(inner.log.len(), 4000);
        assert_eq!(inner.log.front().map(String::as_str), Some("5"));
    }

    #[test]
    fn unsupported_status_says_why() {
        let status = Inner::default().status(&Err("macOS only".into()));
        assert!(!status.supported);
        assert_eq!(status.unsupported_reason.as_deref(), Some("macOS only"));
    }

    #[test]
    fn recorded_source_is_this_checkout() {
        assert!(Path::new(SOURCE_DIR).join("src-tauri/Cargo.toml").is_file());
        assert!(
            BUILD_COMMIT.is_empty()
                || (BUILD_COMMIT.len() == 40
                    && BUILD_COMMIT
                        .chars()
                        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))),
            "{BUILD_COMMIT:?}"
        );
    }
}
