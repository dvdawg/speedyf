//! The installer: a short shell script that outlives the app. The app can't
//! replace itself while it runs (its extensions and PDFium load from its
//! own Resources), so after Restart to Update it starts this and quits; the
//! script swaps the staged build in, opens it, and puts the old one back if
//! the new one never paints a window.
use super::InstallResult;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The script, shipped inside the app as text and written out when needed.
pub const SCRIPT: &str = include_str!("install.sh");

/// Starts the installer for this process to wait on, detached so it
/// outlives the app. Its paths go in as arguments, never pasted into the
/// script, so nothing in them can be read as shell.
pub fn spawn_installer(
    state_dir: &Path,
    staged: &Path,
    target: &Path,
    commit: &str,
) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let script = state_dir.join("install.sh");
    std::fs::write(&script, SCRIPT)?;
    let mut command = Command::new("/bin/sh");
    command
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(staged)
        .arg(target)
        .arg(state_dir)
        .arg(commit)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Its own group, so nothing aimed at the app's reaches it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // Never waited on: the app is about to exit, and launchd reaps it.
    command.spawn().map(drop)
}

/// The app's first window has painted. If the installer is waiting on that
/// (it just opened this build), tell it so; otherwise nothing.
pub fn mark_started(state_dir: &Path) -> bool {
    let waiting = state_dir.join("waiting");
    if !waiting.exists() {
        return false;
    }
    if std::fs::write(state_dir.join("started"), b"").is_err() {
        return false;
    }
    let _ = std::fs::remove_file(waiting);
    true
}

/// How the last install went, once: the file is taken (renamed away, which
/// only one caller can win) before it is read.
pub fn take_result(state_dir: &Path) -> Option<InstallResult> {
    let path = state_dir.join("result.json");
    let taken = state_dir.join(format!("result.{}.taken", std::process::id()));
    std::fs::rename(&path, &taken).ok()?;
    let text = std::fs::read_to_string(&taken).ok();
    let _ = std::fs::remove_file(&taken);
    serde_json::from_str(&text?).ok()
}

/// Waits up to `limit` for the installer's result. The build the installer
/// opened paints its first window before the installer has seen that and
/// written how it went.
pub fn wait_for_result(state_dir: &Path, limit: Duration) -> Option<InstallResult> {
    let started = Instant::now();
    loop {
        if let Some(result) = take_result(state_dir) {
            return Some(result);
        }
        if started.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::update::{InstallOutcome, InstallResult};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        state: PathBuf,
        staged: PathBuf,
        target: PathBuf,
        opened: PathBuf,
    }

    fn bundle(path: &Path, marker: &str) {
        std::fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
        std::fs::write(path.join("marker"), marker).unwrap();
    }

    fn marker(path: &Path) -> String {
        std::fs::read_to_string(path.join("marker")).unwrap()
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("with space");
        let state = root.join("state");
        let staged = state.join("staged/SpeedyF.app");
        let target = root.join("Applications/SpeedyF.app");
        bundle(&staged, "new");
        bundle(&target, "old");
        let opened = root.join("opened");
        Fixture {
            _tmp: tmp,
            root,
            state,
            staged,
            target,
            opened,
        }
    }

    /// A stand-in for `open`: notes what it was asked to open and, when the
    /// new build "starts", answers the way the app does.
    fn fake_open(f: &Fixture, starts: bool) -> PathBuf {
        let path = f.root.join("fake open");
        let started = if starts {
            format!(
                "[ -e '{0}/waiting' ] && : > '{0}/started'\n",
                f.state.display()
            )
        } else {
            String::new()
        };
        let script = format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\n{started}",
            f.opened.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn gone_pid() -> u32 {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    fn install(f: &Fixture, pid: u32, starts: bool) -> Option<InstallResult> {
        let script = f.root.join("install.sh");
        std::fs::write(&script, SCRIPT).unwrap();
        Command::new("/bin/sh")
            .arg(&script)
            .arg(pid.to_string())
            .arg(&f.staged)
            .arg(&f.target)
            .arg(&f.state)
            .arg("abc1234def")
            .env("SPEEDYF_OPEN", fake_open(f, starts))
            .env("SPEEDYF_WAIT_SECONDS", "2")
            .status()
            .unwrap();
        take_result(&f.state)
    }

    fn opened(f: &Fixture) -> Vec<String> {
        std::fs::read_to_string(&f.opened)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn sibling(f: &Fixture, suffix: &str) -> PathBuf {
        PathBuf::from(format!("{}{suffix}", f.target.display()))
    }

    #[test]
    fn installs_when_the_new_build_starts() {
        let f = fixture();
        let result = install(&f, gone_pid(), true).expect("a result");
        assert_eq!(result.outcome, InstallOutcome::Installed);
        assert_eq!(result.commit, "abc1234def");
        assert_eq!(marker(&f.target), "new");
        assert!(!sibling(&f, ".old").exists());
        assert!(!sibling(&f, ".new").exists());
        assert!(!f.staged.exists());
        assert_eq!(opened(&f), vec![f.target.display().to_string()]);
        // Read once: the next launch has nothing to say.
        assert_eq!(take_result(&f.state), None);
    }

    #[test]
    fn rolls_back_when_the_new_build_never_starts() {
        let f = fixture();
        let result = install(&f, gone_pid(), false).expect("a result");
        assert_eq!(result.outcome, InstallOutcome::RolledBack);
        assert_eq!(marker(&f.target), "old");
        assert!(!sibling(&f, ".old").exists());
        assert_eq!(opened(&f).len(), 2);
    }

    #[test]
    fn keeps_the_old_app_when_the_copy_fails() {
        let f = fixture();
        std::fs::remove_dir_all(&f.staged).unwrap();
        let result = install(&f, gone_pid(), true).expect("a result");
        assert_eq!(result.outcome, InstallOutcome::Failed);
        assert_eq!(marker(&f.target), "old");
        assert!(!sibling(&f, ".new").exists());
        assert_eq!(opened(&f), vec![f.target.display().to_string()]);
    }

    /// A non-admin account owns its app but can't write /Applications: the
    /// app's Contents are swapped inside it instead.
    fn locked_folder(f: &Fixture) -> PathBuf {
        std::fs::write(f.staged.join("Contents/marker"), "new").unwrap();
        std::fs::write(f.target.join("Contents/marker"), "old").unwrap();
        let folder = f.target.parent().unwrap().to_path_buf();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        folder
    }

    fn unlock(folder: &Path) {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn swaps_contents_when_the_folder_is_locked() {
        let f = fixture();
        let folder = locked_folder(&f);
        let result = install(&f, gone_pid(), true).expect("a result");
        unlock(&folder);
        assert_eq!(result.outcome, InstallOutcome::Installed);
        assert_eq!(marker(&f.target.join("Contents")), "new");
        assert!(!f.target.join("Contents.old").exists());
        assert!(!f.target.join("Contents.new").exists());
        assert_eq!(opened(&f), vec![f.target.display().to_string()]);
    }

    #[test]
    fn rolls_back_contents_when_the_folder_is_locked() {
        let f = fixture();
        let folder = locked_folder(&f);
        let result = install(&f, gone_pid(), false).expect("a result");
        unlock(&folder);
        assert_eq!(result.outcome, InstallOutcome::RolledBack);
        assert_eq!(marker(&f.target.join("Contents")), "old");
        assert!(!f.target.join("Contents.old").exists());
    }

    #[test]
    fn gives_up_when_speedyf_does_not_quit() {
        let f = fixture();
        let result = install(&f, std::process::id(), true).expect("a result");
        assert_eq!(result.outcome, InstallOutcome::Failed);
        assert_eq!(marker(&f.target), "old");
        assert!(opened(&f).is_empty());
    }

    /// The installer writes its result a moment after the new build paints;
    /// the build that paints has to wait for it, not ask once and miss it.
    #[test]
    fn wait_for_result_sees_a_result_written_later() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().to_path_buf();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::write(
                state.join("result.json"),
                r#"{"outcome":"installed","commit":"abc","message":"SpeedyF was updated."}"#,
            )
            .unwrap();
        });
        let result = wait_for_result(dir.path(), std::time::Duration::from_secs(3));
        writer.join().unwrap();
        assert_eq!(result.map(|r| r.outcome), Some(InstallOutcome::Installed));
        assert!(!dir.path().join("result.json").exists());
    }

    #[test]
    fn wait_for_result_gives_up() {
        let dir = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(
            wait_for_result(dir.path(), std::time::Duration::from_millis(500)),
            None
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn mark_started_needs_waiting() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!mark_started(dir.path()));
        assert!(!dir.path().join("started").exists());
        std::fs::write(dir.path().join("waiting"), "").unwrap();
        assert!(mark_started(dir.path()));
        assert!(dir.path().join("started").exists());
        assert!(!dir.path().join("waiting").exists());
    }
}
