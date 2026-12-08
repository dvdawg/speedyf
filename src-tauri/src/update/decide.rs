//! What an update may do, decided from facts about the checkout and where
//! the app is running. Pure: the job gathers the facts, this says yes or why
//! not, in words for the person reading the update panel.
use std::path::{Path, PathBuf};

/// Why an update stopped before changing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoCheckout(PathBuf),
    NotARepo(PathBuf),
    RunningFromBuild,
    NotABundle,
    NotWritable(PathBuf),
    Dirty(PathBuf),
    NoBranch,
    NoUpstream(String),
    Diverged,
}

impl Refusal {
    pub fn message(&self) -> String {
        match self {
            Refusal::NoCheckout(path) => format!(
                "SpeedyF can't find the code it was built from. It expected it at {}.",
                path.display()
            ),
            Refusal::NotARepo(path) => format!(
                "The folder SpeedyF was built from, {}, isn't a git repository any more.",
                path.display()
            ),
            Refusal::RunningFromBuild => "SpeedyF is running from its build folder. Copy it to \
                 Applications and open that copy to install updates."
                .into(),
            Refusal::NotABundle => {
                "SpeedyF isn't running from an installed app, so there is nothing to replace."
                    .into()
            }
            Refusal::NotWritable(path) => format!(
                "SpeedyF can't write to {}, where it is installed, so it couldn't put the update there.",
                path.display()
            ),
            Refusal::Dirty(path) => format!(
                "Your copy of SpeedyF's code at {} has uncommitted changes. Commit or discard \
                 them, then try again.",
                path.display()
            ),
            Refusal::NoBranch => "Your copy of SpeedyF's code isn't on a branch. Check out \
                 main, then try again."
                .into(),
            Refusal::NoUpstream(branch) => format!(
                "The branch {branch} doesn't follow a branch on GitHub, so there is nothing to \
                 pull. Check out main, then try again."
            ),
            Refusal::Diverged => "Your copy of the code has commits that aren't on GitHub, and \
                 GitHub has new ones too. Sort that out in the repository, then try again."
                .into(),
        }
    }
}

/// The checkout as found before fetching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFacts {
    /// Uncommitted changes to tracked files. Untracked files don't count:
    /// they never stop a fast-forward.
    pub dirty: bool,
    /// The checked-out branch; None for a detached HEAD.
    pub branch: Option<String>,
    /// The branch it follows, such as `origin/main`.
    pub upstream: Option<String>,
}

/// Whether the checkout may be updated at all. Nothing anyone wrote is ever
/// stashed, reset or overwritten: a checkout that isn't plainly following
/// GitHub is left for its owner to sort out.
pub fn preflight(facts: &LocalFacts, checkout: &Path) -> Result<(), Refusal> {
    if facts.dirty {
        return Err(Refusal::Dirty(checkout.to_path_buf()));
    }
    let Some(branch) = &facts.branch else {
        return Err(Refusal::NoBranch);
    };
    if facts.upstream.is_none() {
        return Err(Refusal::NoUpstream(branch.clone()));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    FastForward,
    Nothing,
}

/// What to do about the upstream, from how many commits the branch has that
/// it lacks (`ahead`) and the reverse (`behind`). Only a fast-forward ever
/// moves the branch; a branch that is only ahead builds its own commits.
pub fn sync_action(ahead: u32, behind: u32) -> Result<SyncAction, Refusal> {
    match (ahead, behind) {
        (_, 0) => Ok(SyncAction::Nothing),
        (0, _) => Ok(SyncAction::FastForward),
        _ => Err(Refusal::Diverged),
    }
}

/// Whether the running app was built from `head`. An unknown build commit
/// (built outside git) never is.
pub fn is_current(head: &str, built: &str) -> bool {
    !built.is_empty() && head == built
}

/// The app bundle to replace: the one `exe` runs from. Refused when the app
/// isn't a bundle, or runs from inside the checkout (its build folder),
/// where the build would write over the running app.
pub fn install_target(exe: &Path, checkout: &Path) -> Result<PathBuf, Refusal> {
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|b| b.extension().is_some_and(|e| e == "app"))
        .ok_or(Refusal::NotABundle)?;
    if bundle.starts_with(checkout) {
        return Err(Refusal::RunningFromBuild);
    }
    Ok(bundle.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn facts(dirty: bool, branch: Option<&str>, upstream: Option<&str>) -> LocalFacts {
        LocalFacts {
            dirty,
            branch: branch.map(str::to_string),
            upstream: upstream.map(str::to_string),
        }
    }

    const CHECKOUT: &str = "/src/speedyf";

    #[test]
    fn a_clean_tracking_branch_passes() {
        let ok = facts(false, Some("main"), Some("origin/main"));
        assert_eq!(preflight(&ok, Path::new(CHECKOUT)), Ok(()));
    }

    #[test]
    fn uncommitted_changes_refuse_and_name_the_checkout() {
        let dirty = facts(true, Some("main"), Some("origin/main"));
        let refusal = preflight(&dirty, Path::new(CHECKOUT)).unwrap_err();
        assert_eq!(refusal, Refusal::Dirty(PathBuf::from(CHECKOUT)));
        assert!(refusal.message().contains(CHECKOUT));
    }

    #[test]
    fn a_detached_head_refuses() {
        let detached = facts(false, None, None);
        assert_eq!(
            preflight(&detached, Path::new(CHECKOUT)),
            Err(Refusal::NoBranch)
        );
    }

    #[test]
    fn a_branch_without_upstream_refuses_by_name() {
        let local = facts(false, Some("main"), None);
        let refusal = preflight(&local, Path::new(CHECKOUT)).unwrap_err();
        assert_eq!(refusal, Refusal::NoUpstream("main".into()));
        assert!(refusal.message().contains("main"));
    }

    #[test]
    fn sync_follows_ahead_and_behind() {
        assert_eq!(sync_action(0, 0), Ok(SyncAction::Nothing));
        assert_eq!(sync_action(2, 0), Ok(SyncAction::Nothing));
        assert_eq!(sync_action(0, 3), Ok(SyncAction::FastForward));
        assert_eq!(sync_action(1, 1), Err(Refusal::Diverged));
    }

    #[test]
    fn current_only_when_the_build_commit_is_known_and_equal() {
        assert!(is_current("abc", "abc"));
        assert!(!is_current("abc", "def"));
        assert!(!is_current("abc", ""));
    }

    #[test]
    fn the_target_is_the_running_bundle() {
        let exe = Path::new("/Applications/SpeedyF.app/Contents/MacOS/speedyf");
        assert_eq!(
            install_target(exe, Path::new(CHECKOUT)),
            Ok(PathBuf::from("/Applications/SpeedyF.app"))
        );
    }

    #[test]
    fn running_from_the_build_folder_refuses() {
        let exe = Path::new(
            "/src/speedyf/src-tauri/target/release/bundle/macos/SpeedyF.app/Contents/MacOS/speedyf",
        );
        assert_eq!(
            install_target(exe, Path::new(CHECKOUT)),
            Err(Refusal::RunningFromBuild)
        );
    }

    #[test]
    fn a_bare_binary_refuses() {
        let exe = Path::new("/usr/local/bin/speedyf");
        assert_eq!(
            install_target(exe, Path::new(CHECKOUT)),
            Err(Refusal::NotABundle)
        );
    }

    #[test]
    fn every_refusal_reads_as_plain_ascii() {
        let path = PathBuf::from(CHECKOUT);
        for refusal in [
            Refusal::NoCheckout(path.clone()),
            Refusal::NotARepo(path.clone()),
            Refusal::RunningFromBuild,
            Refusal::NotABundle,
            Refusal::NotWritable(path.clone()),
            Refusal::Dirty(path.clone()),
            Refusal::NoBranch,
            Refusal::NoUpstream("main".into()),
            Refusal::Diverged,
        ] {
            let message = refusal.message();
            assert!(message.is_ascii(), "{message}");
            assert!(message.ends_with('.'), "{message}");
            if matches!(
                refusal,
                Refusal::NoCheckout(_)
                    | Refusal::NotARepo(_)
                    | Refusal::NotWritable(_)
                    | Refusal::Dirty(_)
            ) {
                assert!(message.contains(CHECKOUT), "{message}");
            }
        }
    }
}
