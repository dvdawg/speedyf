//! Running one step of an update: a program with the user's tool PATH, its
//! output streamed line by line, and a way to stop it and everything it
//! started. A build is pnpm starting node starting cargo starting rustc;
//! stopping only pnpm would leave the rest compiling for minutes.
use parking_lot::Mutex;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a cancelled step gets to stop on its own before it is killed.
const GRACE: Duration = Duration::from_secs(5);

/// Asks the step running now, and every one after it, to stop. Signals the
/// running step's process group itself rather than leaving it to the
/// runner's next poll: on the app's exit there is no next poll.
#[derive(Debug, Default)]
pub struct Cancel {
    cancelled: AtomicBool,
    /// The running step's process group (its leader's pid), while it runs.
    group: Mutex<Option<u32>>,
}

impl Cancel {
    pub fn new() -> Arc<Cancel> {
        Arc::new(Cancel::default())
    }

    /// Asks the running step to stop (SIGTERM to its group); the runner
    /// kills it if it is still there `GRACE` later.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.signal(false);
    }

    /// The app is exiting: kill the running step's group now, since nothing
    /// will be left to follow up.
    pub fn abort(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.signal(true);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// A step has started as the leader of its own group.
    pub(crate) fn attach(&self, pid: u32) {
        *self.group.lock() = Some(pid);
        // A cancel that came between the spawn and now.
        if self.is_cancelled() {
            self.signal(false);
        }
    }

    fn detach(&self) {
        *self.group.lock() = None;
    }

    fn signal(&self, force: bool) {
        if let Some(pid) = *self.group.lock() {
            signal_group(pid, force);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// The program is not on the tool PATH.
    NotFound(String),
    /// It ran and exited unsuccessfully (no code: ended by a signal).
    Failed(Option<i32>),
    Cancelled,
    Io(String),
}

/// Runs `program args...` in `cwd`, handing each line it writes to stdout or
/// stderr to `on_line` as it arrives, until it exits or `cancel` is set.
pub fn run(
    program: &str,
    args: &[String],
    cwd: &Path,
    path: &str,
    cancel: &Cancel,
    on_line: &mut dyn FnMut(String),
) -> Result<(), RunError> {
    if cancel.is_cancelled() {
        return Err(RunError::Cancelled);
    }
    let mut command = command(program, args, cwd, path);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // Its own process group, so stopping it reaches everything it started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| spawn_error(program, e))?;
    cancel.attach(child.id());
    let result = follow(&mut child, cancel, on_line);
    cancel.detach();
    result
}

/// Streams a running step's output until it exits, stopping it if asked.
fn follow(
    child: &mut Child,
    cancel: &Cancel,
    on_line: &mut dyn FnMut(String),
) -> Result<(), RunError> {
    let (tx, rx) = mpsc::channel::<String>();
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ];
    for pipe in pipes.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(pipe);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                let line = String::from_utf8_lossy(&buf);
                if tx
                    .send(line.trim_end_matches(['\n', '\r']).to_string())
                    .is_err()
                {
                    break;
                }
                buf.clear();
            }
        });
    }
    drop(tx);

    let mut stopping_since: Option<Instant> = None;
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => on_line(line),
            Err(RecvTimeoutError::Timeout) => {}
            // Both pipes closed: nothing left to read, only the exit to see.
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Err(RunError::Io(e.to_string())),
        }
        if cancel.is_cancelled() {
            match stopping_since {
                None => {
                    stop(child, false);
                    stopping_since = Some(Instant::now());
                }
                Some(since) if since.elapsed() > GRACE => stop(child, true),
                Some(_) => {}
            }
        }
    };
    // Lines still in flight from the pipes. Something it left running may
    // hold them open, so wait only briefly rather than for them to close.
    while let Ok(line) = rx.recv_timeout(Duration::from_millis(50)) {
        on_line(line);
    }
    finish(child, status, cancel)
}

/// Runs a short query (git) and gives back its trimmed stdout.
pub fn capture(program: &str, args: &[String], cwd: &Path, path: &str) -> Result<String, RunError> {
    let output = command(program, args, cwd, path)
        .output()
        .map_err(|e| spawn_error(program, e))?;
    if !output.status.success() {
        return Err(RunError::Failed(output.status.code()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// What every step runs with: the tool PATH, no stdin, and git told never to
/// ask for credentials (a prompt nobody can see would hang the update).
fn command(program: &str, args: &[String], cwd: &Path, path: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .env("PATH", path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .stdin(Stdio::null());
    command
}

fn spawn_error(program: &str, e: std::io::Error) -> RunError {
    if e.kind() == std::io::ErrorKind::NotFound {
        RunError::NotFound(program.to_string())
    } else {
        RunError::Io(format!("could not run {program}: {e}"))
    }
}

/// The step has exited. A cancelled one also takes down whatever it left
/// behind in its group.
fn finish(child: &mut Child, status: ExitStatus, cancel: &Cancel) -> Result<(), RunError> {
    if cancel.is_cancelled() {
        stop(child, true);
        return Err(RunError::Cancelled);
    }
    if status.success() {
        Ok(())
    } else {
        Err(RunError::Failed(status.code()))
    }
}

/// Asks the step's whole process group to stop (`force`: kills it).
#[cfg(unix)]
fn stop(child: &mut Child, force: bool) {
    signal_group(child.id(), force);
}

#[cfg(not(unix))]
fn stop(child: &mut Child, _force: bool) {
    let _ = child.kill();
}

#[cfg(unix)]
fn signal_group(leader: u32, force: bool) {
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    if let Ok(pid) = i32::try_from(leader) {
        // SAFETY: a negative pid signals the process group the step leads
        // (process_group(0) made its pid the group id). The group id cannot
        // be reused while any member is alive, and an empty group is ESRCH.
        unsafe {
            libc::kill(-pid, signal);
        }
    }
}

/// No process groups here; the runner kills the step on its next poll.
#[cfg(not(unix))]
fn signal_group(_leader: u32, _force: bool) {}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sh(script: &str) -> Vec<String> {
        vec!["-c".into(), script.into()]
    }

    fn path() -> String {
        std::env::var("PATH").unwrap()
    }

    #[test]
    fn run_streams_stdout_and_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let mut lines = Vec::new();
        let result = run(
            "sh",
            &sh("echo one; echo two >&2"),
            dir.path(),
            &path(),
            &Cancel::new(),
            &mut |line| lines.push(line),
        );
        assert!(result.is_ok(), "{result:?}");
        assert!(lines.contains(&"one".to_string()), "{lines:?}");
        assert!(lines.contains(&"two".to_string()), "{lines:?}");
    }

    #[test]
    fn run_reports_a_missing_program_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let result = run(
            "no-such-tool-speedyf",
            &[],
            dir.path(),
            &path(),
            &Cancel::new(),
            &mut |_| {},
        );
        assert_eq!(
            result,
            Err(RunError::NotFound("no-such-tool-speedyf".into()))
        );
    }

    #[test]
    fn run_reports_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let result = run(
            "sh",
            &sh("exit 3"),
            dir.path(),
            &path(),
            &Cancel::new(),
            &mut |_| {},
        );
        assert_eq!(result, Err(RunError::Failed(Some(3))));
    }

    #[test]
    fn capture_trims_stdout() {
        let dir = tempfile::tempdir().unwrap();
        let out = capture("sh", &sh("echo '  hi  '"), dir.path(), &path());
        assert_eq!(out, Ok("hi".to_string()));
    }

    /// The app's exit can't wait for the job thread's next poll: tao ends
    /// the process right after RunEvent::Exit. So stopping must reach the
    /// running step's group from the call itself.
    #[test]
    fn abort_stops_the_running_group_without_the_runner() {
        use std::os::unix::process::CommandExt;
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let mut child = std::process::Command::new("sh")
            .args(["-c", &script])
            .process_group(0)
            .spawn()
            .unwrap();
        let cancel = Cancel::new();
        cancel.attach(child.id());
        let started = Instant::now();
        while !pid_file.exists() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let grandchild: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        cancel.abort();
        assert!(cancel.is_cancelled());
        child.wait().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        // SAFETY: signal 0 only asks whether the process exists.
        assert_ne!(
            unsafe { libc::kill(grandchild, 0) },
            0,
            "grandchild {grandchild} still running"
        );
    }

    #[test]
    fn cancel_stops_the_whole_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!(
            "sleep 30 & echo $! > '{}'; sleep 30; wait",
            pid_file.display()
        );
        let cancel = Cancel::new();
        let stopper = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stopper.cancel();
        });
        let started = Instant::now();
        let result = run(
            "sh",
            &sh(&script),
            dir.path(),
            &path(),
            &cancel,
            &mut |_| {},
        );
        assert_eq!(result, Err(RunError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(6));
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // Give the kernel a moment to reap it.
        std::thread::sleep(Duration::from_millis(200));
        // SAFETY: signal 0 only asks whether the process exists.
        assert_ne!(
            unsafe { libc::kill(pid, 0) },
            0,
            "grandchild {pid} still running"
        );
    }
}
