//! One update, start to finish: check the checkout, fetch, fast-forward,
//! install packages, build, and stage the built app where a later build
//! can't change it. Runs on a worker thread; tells its caller what it is
//! doing through `report`.
use super::decide::{self, LocalFacts, Refusal, SyncAction};
use super::progress::{parse_commits, Commit};
use super::run::{capture, run, Cancel, RunError};
use super::{Phase, Step};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// How many of a failed step's last lines its message quotes.
const TAIL: usize = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEvent {
    Step(Step),
    /// Commits on GitHub the checkout didn't have, once fetched.
    NewCommits(u32),
    /// What those commits are, newest first (at most `COMMITS_KEPT`).
    Commits(Vec<Commit>),
    Pulled,
    Log(String),
}

/// Everything one update needs, so a test can point it at a scratch repo and
/// a fake build.
#[derive(Debug, Clone)]
pub struct JobConfig {
    pub checkout: PathBuf,
    /// The commit the running app was built from ("" when unknown).
    pub built_commit: String,
    /// The installed app the update will replace.
    pub app_bundle: PathBuf,
    /// PATH for every program the job runs.
    pub path: String,
    /// Commands run in the checkout to install packages, in order.
    pub packages: Vec<Vec<String>>,
    /// Commands run in the checkout to build, in order.
    pub build: Vec<Vec<String>>,
    /// Where the build leaves the app.
    pub built_bundle: PathBuf,
    /// Where the job copies it, out of reach of the next build.
    pub staged_bundle: PathBuf,
}

impl JobConfig {
    /// The real thing: pnpm and Tauri, building only the .app (the DMG that
    /// `"targets": "all"` would add is no use here). Packages and the build
    /// run under `nice -n 19`, so the app and everything else stay quick
    /// while they work; cargo's and rustc's children inherit it.
    pub fn standard(
        checkout: PathBuf,
        built_commit: String,
        app_bundle: PathBuf,
        state_dir: &Path,
        path: String,
    ) -> JobConfig {
        let argv = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let niced = |words: &[&str]| [argv(&["nice", "-n", "19"]), argv(words)].concat();
        JobConfig {
            built_bundle: checkout.join("src-tauri/target/release/bundle/macos/SpeedyF.app"),
            staged_bundle: state_dir.join("staged").join("SpeedyF.app"),
            packages: vec![
                niced(&["pnpm", "install", "--frozen-lockfile"]),
                niced(&["pnpm", "fetch-pdfium"]),
            ],
            build: vec![niced(&["pnpm", "tauri", "build", "--bundles", "app"])],
            checkout,
            built_commit,
            app_bundle,
            path,
        }
    }
}

/// Why the job ended early.
enum Stop {
    /// Before the first step, with nothing changed.
    Refused(String),
    Failed(Step, String),
    Cancelled,
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Stop::Refused(refusal.message())
    }
}

/// Runs one update and says how it ended: `UpToDate`, `Ready`, `Failed` or
/// `Cancelled`.
pub fn run_job(cfg: &JobConfig, cancel: &Cancel, report: &mut dyn FnMut(JobEvent)) -> Phase {
    match steps(cfg, cancel, report) {
        Ok(phase) => phase,
        Err(Stop::Refused(message)) => Phase::Failed {
            step: None,
            message,
        },
        Err(Stop::Failed(step, message)) => Phase::Failed {
            step: Some(step),
            message,
        },
        Err(Stop::Cancelled) => Phase::Cancelled,
    }
}

fn steps(
    cfg: &JobConfig,
    cancel: &Cancel,
    report: &mut dyn FnMut(JobEvent),
) -> Result<Phase, Stop> {
    let git = |args: &[&str]| capture("git", &argv(args), &cfg.checkout, &cfg.path);

    // Preflight: everything that can refuse, before anything changes.
    if !cfg.checkout.is_dir() {
        return Err(Refusal::NoCheckout(cfg.checkout.clone()).into());
    }
    match git(&["rev-parse", "--is-inside-work-tree"]) {
        Ok(answer) if answer == "true" => {}
        Err(RunError::NotFound(tool)) => return Err(Stop::Refused(not_found(&tool))),
        _ => return Err(Refusal::NotARepo(cfg.checkout.clone()).into()),
    }
    let folder = cfg.app_bundle.parent().unwrap_or(&cfg.app_bundle);
    // The installer swaps the whole app when it can write its folder, or
    // else the app's Contents, when the app is the user's own.
    if !writable(folder) && !writable(&cfg.app_bundle) {
        return Err(Refusal::NotWritable(folder.to_path_buf()).into());
    }
    let status = git(&["status", "--porcelain", "--untracked-files=no"])
        .map_err(|_| Refusal::NotARepo(cfg.checkout.clone()))?;
    let facts = LocalFacts {
        dirty: !status.is_empty(),
        branch: git(&["symbolic-ref", "--short", "-q", "HEAD"])
            .ok()
            .filter(|b| !b.is_empty()),
        upstream: git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
            .ok()
            .filter(|u| !u.is_empty()),
    };
    decide::preflight(&facts, &cfg.checkout)?;

    report(JobEvent::Step(Step::Check));
    step(
        cfg,
        cancel,
        report,
        Step::Check,
        &argv(&["git", "fetch", "--quiet"]),
    )?;
    let counts = git(&["rev-list", "--left-right", "--count", "HEAD...@{u}"])
        .map_err(|e| query_failed(Step::Check, e))?;
    let (ahead, behind) = parse_counts(&counts)
        .ok_or_else(|| Stop::Failed(Step::Check, format!("git said {counts:?}.")))?;
    report(JobEvent::NewCommits(behind));
    if behind > 0 {
        // Only for the panel's list: a failure here is no reason to stop.
        if let Ok(log) = git(&LOG_ARGS) {
            report(JobEvent::Commits(parse_commits(&log)));
        }
    }
    let action =
        decide::sync_action(ahead, behind).map_err(|r| Stop::Failed(Step::Check, r.message()))?;
    if action == SyncAction::FastForward {
        report(JobEvent::Step(Step::Pull));
        step(
            cfg,
            cancel,
            report,
            Step::Pull,
            &argv(&["git", "merge", "--ff-only", "--quiet", "@{u}"]),
        )?;
        report(JobEvent::Pulled);
    }
    let head = git(&["rev-parse", "HEAD"]).map_err(|e| query_failed(Step::Check, e))?;
    if decide::is_current(&head, &cfg.built_commit) {
        return Ok(Phase::UpToDate);
    }

    report(JobEvent::Step(Step::Packages));
    for command in &cfg.packages {
        step(cfg, cancel, report, Step::Packages, command)?;
    }
    report(JobEvent::Step(Step::Build));
    for command in &cfg.build {
        step(cfg, cancel, report, Step::Build, command)?;
    }

    report(JobEvent::Step(Step::Stage));
    // The checkout was clean at HEAD when the build began; it has to be
    // still, or the build may hold edits saved meanwhile that the recorded
    // commit doesn't (the authors develop in this checkout).
    let unchanged = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_ok_and(|s| s.is_empty())
        && git(&["rev-parse", "HEAD"]).is_ok_and(|now| now == head);
    if !unchanged {
        return Err(Stop::Failed(
            Step::Stage,
            format!(
                "The code in {} changed while SpeedyF was building it, so this build may not \
                 match what was committed. Commit or discard the changes, then try again.",
                cfg.checkout.display()
            ),
        ));
    }
    if !cfg.built_bundle.is_dir() {
        return Err(Stop::Failed(
            Step::Stage,
            format!(
                "The build finished, but the app wasn't where it should be: {}.",
                cfg.built_bundle.display()
            ),
        ));
    }
    let staged = &cfg.staged_bundle;
    if staged.exists() {
        std::fs::remove_dir_all(staged).map_err(|e| io_failed(Step::Stage, e))?;
    }
    if let Some(parent) = staged.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_failed(Step::Stage, e))?;
    }
    // ditto keeps a bundle's extended attributes and signature intact.
    let mut copy = if Path::new("/usr/bin/ditto").exists() {
        argv(&["ditto"])
    } else {
        argv(&["cp", "-Rp"])
    };
    copy.push(cfg.built_bundle.display().to_string());
    copy.push(staged.display().to_string());
    step(cfg, cancel, report, Step::Stage, &copy)?;
    Ok(Phase::Ready { commit: head })
}

/// Runs one command of `which`, logging its output; a failure quotes its
/// last lines.
fn step(
    cfg: &JobConfig,
    cancel: &Cancel,
    report: &mut dyn FnMut(JobEvent),
    which: Step,
    command: &[String],
) -> Result<(), Stop> {
    let Some((program, args)) = command.split_first() else {
        return Ok(());
    };
    report(JobEvent::Log(format!("$ {}", command.join(" "))));
    let mut tail = VecDeque::with_capacity(TAIL);
    let result = run(
        program,
        args,
        &cfg.checkout,
        &cfg.path,
        cancel,
        &mut |line| {
            if tail.len() == TAIL {
                tail.pop_front();
            }
            tail.push_back(line.clone());
            report(JobEvent::Log(line));
        },
    );
    match result {
        Ok(()) => Ok(()),
        Err(RunError::Cancelled) => Err(Stop::Cancelled),
        Err(RunError::NotFound(tool)) => Err(Stop::Failed(which, not_found(&tool))),
        Err(RunError::Io(e)) => Err(Stop::Failed(which, format!("{e}."))),
        Err(RunError::Failed(code)) => {
            let how = match code {
                Some(code) => format!(" (exit code {code})"),
                None => String::new(),
            };
            let mut message = format!("{} failed{how}.", title(which));
            if !tail.is_empty() {
                message.push_str("\n\n");
                message.push_str(&Vec::from(tail).join("\n"));
            }
            Err(Stop::Failed(which, message))
        }
    }
}

fn title(step: Step) -> &'static str {
    match step {
        Step::Check => "Checking GitHub",
        Step::Pull => "Pulling",
        Step::Packages => "Installing packages",
        Step::Build => "Building",
        Step::Stage => "Getting the update ready",
    }
}

fn not_found(tool: &str) -> String {
    format!(
        "SpeedyF couldn't find {tool}. It looks where your terminal does, using your shell's \
         setup files."
    )
}

fn query_failed(step: Step, e: RunError) -> Stop {
    match e {
        RunError::NotFound(tool) => Stop::Failed(step, not_found(&tool)),
        other => Stop::Failed(step, format!("git couldn't answer ({other:?}).")),
    }
}

fn io_failed(step: Step, e: std::io::Error) -> Stop {
    Stop::Failed(step, format!("{} failed: {e}.", title(step)))
}

/// The automatic check: fetch, then count the commits on GitHub that the
/// checkout doesn't have. Touches nothing but the remote-tracking refs, and
/// refuses nothing: whether the update can run is Install Update's to say.
pub fn check_only(checkout: &Path, path: &str) -> Result<(u32, Vec<Commit>), String> {
    let git = |args: &[&str]| {
        capture("git", &argv(args), checkout, path).map_err(|e| match e {
            RunError::NotFound(tool) => not_found(&tool),
            other => format!("git couldn't answer ({other:?})."),
        })
    };
    git(&["fetch", "--quiet"])?;
    let counts = git(&["rev-list", "--left-right", "--count", "HEAD...@{u}"])?;
    let (_, behind) = parse_counts(&counts).ok_or_else(|| format!("git said {counts:?}."))?;
    let commits = if behind > 0 {
        git(&LOG_ARGS)
            .map(|log| parse_commits(&log))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok((behind, commits))
}

/// The commits upstream has that HEAD doesn't, one "hash<TAB>subject" each,
/// as many as `progress::COMMITS_KEPT`.
const LOG_ARGS: [&str; 4] = ["log", "-n50", "--format=%h%x09%s", "HEAD..@{u}"];

/// `git rev-list --left-right --count` prints "<ahead>\t<behind>".
fn parse_counts(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.split_whitespace();
    let ahead = parts.next()?.parse().ok()?;
    let behind = parts.next()?.parse().ok()?;
    Some((ahead, behind))
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// Whether this user may create files in `folder`, as the installer will.
#[cfg(unix)]
fn writable(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: access(2) only reads the NUL-terminated path.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(folder: &Path) -> bool {
    std::fs::metadata(folder).is_ok_and(|m| !m.permissions().readonly())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct Repo {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        work: PathBuf,
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn commit(dir: &Path, file: &str, text: &str) -> String {
        std::fs::write(dir.join(file), text).unwrap();
        git(dir, &["add", file]);
        git(dir, &["commit", "-q", "-m", file]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// `origin.git` with one commit, cloned to `work`, under a folder whose
    /// name has a space in it.
    fn repo() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("with space");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "--bare", "origin.git"]);
        git(&root, &["clone", "-q", "origin.git", "work"]);
        let work = root.join("work");
        commit(&work, "a.txt", "a");
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        Repo {
            _tmp: tmp,
            root,
            work,
        }
    }

    /// A commit someone else pushed.
    fn push_elsewhere(repo: &Repo, file: &str) -> String {
        let other = repo.root.join(format!("other-{file}"));
        git(
            &repo.root,
            &["clone", "-q", "origin.git", other.to_str().unwrap()],
        );
        let sha = commit(&other, file, file);
        git(&other, &["push", "-q"]);
        sha
    }

    fn head(repo: &Repo) -> String {
        git(&repo.work, &["rev-parse", "HEAD"])
    }

    fn config(repo: &Repo, built_commit: &str) -> JobConfig {
        let apps = repo.root.join("Apps");
        std::fs::create_dir_all(apps.join("SpeedyF.app")).unwrap();
        JobConfig {
            checkout: repo.work.clone(),
            built_commit: built_commit.into(),
            app_bundle: apps.join("SpeedyF.app"),
            path: std::env::var("PATH").unwrap(),
            packages: vec![vec!["sh".into(), "-c".into(), "echo packages".into()]],
            build: vec![vec![
                "sh".into(),
                "-c".into(),
                "mkdir -p out/SpeedyF.app && echo built > out/SpeedyF.app/marker".into(),
            ]],
            built_bundle: repo.work.join("out/SpeedyF.app"),
            staged_bundle: repo.root.join("state/staged/SpeedyF.app"),
        }
    }

    fn go(cfg: &JobConfig) -> (Phase, Vec<JobEvent>) {
        let mut events = Vec::new();
        let phase = run_job(cfg, &Cancel::new(), &mut |e| events.push(e));
        (phase, events)
    }

    #[test]
    fn behind_pulls_builds_and_stages() {
        let repo = repo();
        let built = head(&repo);
        let new = push_elsewhere(&repo, "b.txt");
        let cfg = config(&repo, &built);
        let (phase, events) = go(&cfg);
        assert_eq!(
            phase,
            Phase::Ready {
                commit: new.clone()
            }
        );
        assert!(events.contains(&JobEvent::NewCommits(1)), "{events:?}");
        assert!(events.contains(&JobEvent::Pulled), "{events:?}");
        let listed = events.iter().find_map(|e| match e {
            JobEvent::Commits(list) => Some(list.clone()),
            _ => None,
        });
        let listed = listed.expect("commits listed");
        assert_eq!(listed.len(), 1);
        assert!(new.starts_with(&listed[0].hash), "{listed:?}");
        assert_eq!(listed[0].subject, "b.txt");
        for step in [
            Step::Check,
            Step::Pull,
            Step::Packages,
            Step::Build,
            Step::Stage,
        ] {
            assert!(
                events.contains(&JobEvent::Step(step)),
                "{step:?} in {events:?}"
            );
        }
        assert_eq!(head(&repo), new);
        let staged = std::fs::read_to_string(cfg.staged_bundle.join("marker")).unwrap();
        assert_eq!(staged.trim(), "built");
    }

    #[test]
    fn same_commit_is_up_to_date() {
        let repo = repo();
        let cfg = config(&repo, &head(&repo));
        let (phase, events) = go(&cfg);
        assert_eq!(phase, Phase::UpToDate);
        assert!(events.contains(&JobEvent::NewCommits(0)), "{events:?}");
        assert!(!repo.work.join("out").exists(), "built anyway");
    }

    #[test]
    fn pulled_by_hand_still_builds() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        git(&repo.work, &["pull", "-q", "--ff-only"]);
        let (phase, events) = go(&config(&repo, &built));
        assert_eq!(
            phase,
            Phase::Ready {
                commit: head(&repo)
            }
        );
        assert!(!events.contains(&JobEvent::Pulled), "{events:?}");
    }

    #[test]
    fn dirty_checkout_refuses_and_touches_nothing() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        std::fs::write(repo.work.join("a.txt"), "mine").unwrap();
        let (phase, _) = go(&config(&repo, &built));
        let Phase::Failed {
            step: None,
            message,
        } = phase
        else {
            panic!("{phase:?}");
        };
        assert!(message.contains(repo.work.to_str().unwrap()), "{message}");
        assert_eq!(
            std::fs::read_to_string(repo.work.join("a.txt")).unwrap(),
            "mine"
        );
        assert_eq!(head(&repo), built);
    }

    #[test]
    fn untracked_files_do_not_block() {
        let repo = repo();
        let built = head(&repo);
        let new = push_elsewhere(&repo, "b.txt");
        std::fs::write(repo.work.join("notes.txt"), "scratch").unwrap();
        let (phase, _) = go(&config(&repo, &built));
        assert_eq!(phase, Phase::Ready { commit: new });
    }

    #[test]
    fn diverged_refuses() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        let local = commit(&repo.work, "c.txt", "c");
        let (phase, _) = go(&config(&repo, &built));
        assert!(
            matches!(
                phase,
                Phase::Failed {
                    step: Some(Step::Check),
                    ..
                }
            ),
            "{phase:?}"
        );
        assert_eq!(head(&repo), local);
    }

    #[test]
    fn unreachable_remote_fails_at_check() {
        let repo = repo();
        let built = head(&repo);
        let missing = repo.root.join("gone.git");
        git(
            &repo.work,
            &["remote", "set-url", "origin", missing.to_str().unwrap()],
        );
        let started = std::time::Instant::now();
        let (phase, _) = go(&config(&repo, &built));
        assert!(
            matches!(
                phase,
                Phase::Failed {
                    step: Some(Step::Check),
                    ..
                }
            ),
            "{phase:?}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn check_counts_new_commits_and_changes_nothing() {
        let repo = repo();
        let before = head(&repo);
        assert_eq!(
            check_only(&repo.work, &std::env::var("PATH").unwrap()),
            Ok((0, Vec::new()))
        );
        let b = push_elsewhere(&repo, "b.txt");
        let c = push_elsewhere(&repo, "c.txt");
        let (behind, commits) = check_only(&repo.work, &std::env::var("PATH").unwrap()).unwrap();
        assert_eq!(behind, 2);
        // Newest first, short hashes, subjects.
        let listed: Vec<(bool, &str)> = commits
            .iter()
            .map(|commit| {
                (
                    c.starts_with(&commit.hash) || b.starts_with(&commit.hash),
                    commit.subject.as_str(),
                )
            })
            .collect();
        assert_eq!(listed, vec![(true, "c.txt"), (true, "b.txt")]);
        assert_eq!(head(&repo), before);
    }

    #[test]
    fn check_fails_quietly_without_the_remote() {
        let repo = repo();
        let missing = repo.root.join("gone.git");
        git(
            &repo.work,
            &["remote", "set-url", "origin", missing.to_str().unwrap()],
        );
        assert!(check_only(&repo.work, &std::env::var("PATH").unwrap()).is_err());
    }

    #[test]
    fn failed_build_reports_build_step() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        let mut cfg = config(&repo, &built);
        cfg.build = vec![vec![
            "sh".into(),
            "-c".into(),
            "echo boom >&2; exit 1".into(),
        ]];
        let (phase, _) = go(&cfg);
        let Phase::Failed {
            step: Some(Step::Build),
            message,
        } = phase
        else {
            panic!("{phase:?}");
        };
        assert!(message.contains("boom"), "{message}");
    }

    /// The authors develop in this checkout: what they save while it builds
    /// must not be installed under the clean commit's name.
    #[test]
    fn edits_saved_during_the_build_are_not_installed() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        let mut cfg = config(&repo, &built);
        cfg.build = vec![vec![
            "sh".into(),
            "-c".into(),
            "echo wip > a.txt && mkdir -p out/SpeedyF.app".into(),
        ]];
        let (phase, _) = go(&cfg);
        let Phase::Failed {
            step: Some(Step::Stage),
            message,
        } = phase
        else {
            panic!("{phase:?}");
        };
        assert!(message.contains("changed while"), "{message}");
        assert!(!cfg.staged_bundle.exists(), "staged anyway");
    }

    #[test]
    fn a_missing_tool_is_named() {
        let repo = repo();
        let built = head(&repo);
        push_elsewhere(&repo, "b.txt");
        let mut cfg = config(&repo, &built);
        cfg.packages = vec![vec!["no-such-pnpm-speedyf".into(), "install".into()]];
        let (phase, _) = go(&cfg);
        let Phase::Failed {
            step: Some(Step::Packages),
            message,
        } = phase
        else {
            panic!("{phase:?}");
        };
        assert!(
            message.contains("couldn't find no-such-pnpm-speedyf"),
            "{message}"
        );
    }
}
