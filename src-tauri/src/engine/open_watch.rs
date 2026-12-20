//! Noticing that an open document was rewritten (versions.md sec. 3.1).
//!
//! One thread watches the folder of every open document, not the file, so a
//! replace by rename is seen as well as a write in place. A path is reported
//! once it has gone quiet and looks the same twice, as in the library's
//! watcher. Whether the file really changed is the engine's to say: it knows
//! what it opened (`worker::FileMark`), and so never takes SpeedyF's own save
//! for someone else's.

use crate::library::watch::{relevant, stat, Debouncer};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Shorter than the library's: someone is waiting for their compile.
const QUIET: Duration = Duration::from_millis(300);
const RECHECK: Duration = Duration::from_millis(200);

enum Msg {
    Event(notify::Result<notify::Event>),
    /// The open documents, all of them.
    Open(Vec<PathBuf>),
    /// Look at this one again, event or not.
    Look(PathBuf),
    Stop,
}

/// Owner's handle on the thread. Dropping it stops the thread.
pub struct OpenWatch {
    tx: Sender<Msg>,
}

impl OpenWatch {
    pub fn set_open(&self, paths: Vec<PathBuf>) {
        let _ = self.tx.send(Msg::Open(paths));
    }

    /// For what events miss: a network volume, or the machine asleep.
    pub fn look(&self, path: PathBuf) {
        let _ = self.tx.send(Msg::Look(path));
    }
}

impl Drop for OpenWatch {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

/// `settled` gets a path as it was opened, once whatever happened to the file
/// is over. It may have changed or not. A file that is gone is not reported:
/// the old view stays, and the next write is seen.
pub fn spawn(settled: impl Fn(PathBuf) + Send + 'static) -> OpenWatch {
    let (tx, rx) = mpsc::channel::<Msg>();
    let events = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("speedyf-open-watch".into())
        .spawn(move || run(settled, events, rx));
    if let Err(error) = spawned {
        log::warn!("cannot start watching open documents: {error}");
    }
    OpenWatch { tx }
}

/// Where events for `path` arrive: FSEvents names files by their real path.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn run(settled: impl Fn(PathBuf), events: Sender<Msg>, rx: mpsc::Receiver<Msg>) {
    use notify::Watcher;
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = events.send(Msg::Event(event));
    })
    .map_err(|error| log::warn!("open documents are not watched: {error}"))
    .ok();
    // Real path -> the paths it was opened by.
    let mut open: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut folders: HashSet<PathBuf> = HashSet::new();
    let mut debouncer = Debouncer::new(QUIET, RECHECK);

    loop {
        let message = match debouncer.next_due() {
            // Nothing pending: sleep until there is something to do.
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(due) => rx.recv_timeout(
                due.saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(10)),
            ),
        };
        let now = Instant::now();
        match message {
            Ok(Msg::Event(Ok(event))) => {
                if event.need_rescan() {
                    for path in open.keys() {
                        debouncer.touch(path.clone(), now);
                    }
                } else if relevant(&event.kind) {
                    for path in event.paths {
                        if open.contains_key(&path) {
                            debouncer.touch(path, now);
                        }
                    }
                }
            }
            Ok(Msg::Event(Err(error))) => log::debug!("open document watcher: {error}"),
            Ok(Msg::Open(paths)) => {
                let before = std::mem::take(&mut open);
                for path in paths {
                    // A file being replaced right now has no real path; keep
                    // the one it had.
                    let known = before.iter().find(|(_, by)| by.contains(&path));
                    let at = known.map_or_else(|| real(&path), |(at, _)| at.clone());
                    if known.is_none() {
                        // It may have changed before its folder was watched.
                        debouncer.touch(at.clone(), now);
                    }
                    let by = open.entry(at).or_default();
                    if !by.contains(&path) {
                        by.push(path);
                    }
                }
                let wanted: HashSet<PathBuf> = open
                    .keys()
                    .filter_map(|path| path.parent().map(Path::to_path_buf))
                    .collect();
                if let Some(watcher) = watcher.as_mut() {
                    for gone in folders.difference(&wanted) {
                        let _ = watcher.unwatch(gone);
                    }
                    for new in wanted.difference(&folders) {
                        if let Err(error) = watcher.watch(new, notify::RecursiveMode::NonRecursive)
                        {
                            log::warn!("cannot watch {}: {error}", new.display());
                        }
                    }
                }
                folders = wanted;
            }
            Ok(Msg::Look(path)) => {
                if let Some((at, _)) = open.iter().find(|(_, by)| by.contains(&path)) {
                    debouncer.touch(at.clone(), now);
                }
            }
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        for file in debouncer.poll(Instant::now(), stat).files {
            for path in open.get(&file).into_iter().flatten() {
                settled(path.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(rx: &mpsc::Receiver<PathBuf>, secs: u64) -> Option<PathBuf> {
        rx.recv_timeout(Duration::from_secs(secs)).ok()
    }

    /// The look taken as a file is opened needs no events.
    #[cfg(unix)]
    #[test]
    fn a_file_open_by_two_names_is_reported_by_both() {
        let dir = tempfile::tempdir().unwrap();
        let draft = dir.path().join("draft.pdf");
        let link = dir.path().join("link.pdf");
        std::fs::write(&draft, b"%PDF one").unwrap();
        std::os::unix::fs::symlink(&draft, &link).unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = spawn(move |path| {
            let _ = tx.send(path);
        });
        watch.set_open(vec![draft.clone(), link.clone(), draft.clone()]);
        let mut told = [next(&rx, 20), next(&rx, 20)];
        told.sort();
        assert_eq!(told, [Some(draft.clone()), Some(link.clone())]);
        // Either name is enough to look again.
        watch.look(link.clone());
        let mut told = [next(&rx, 20), next(&rx, 20)];
        told.sort();
        assert_eq!(told, [Some(draft), Some(link)]);
    }

    /// The real watcher: a write in place, a replace by rename, a file gone
    /// and back, and a neighbour that is nobody's business.
    #[test]
    fn an_open_file_is_reported_however_it_is_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        // As opened, which on macOS is not the real path (/var).
        let draft = dir.path().join("draft.pdf");
        std::fs::write(&draft, b"%PDF one").unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = spawn(move |path| {
            let _ = tx.send(path);
        });
        watch.set_open(vec![draft.clone()]);
        // The look taken as it is opened needs no events.
        assert_eq!(next(&rx, 20).as_ref(), Some(&draft));
        watch.look(draft.clone());
        assert_eq!(next(&rx, 20).as_ref(), Some(&draft));

        std::fs::write(&draft, b"%PDF two, in place").unwrap();
        if next(&rx, 20).is_none() {
            eprintln!("skipped: this environment delivers no file events");
            return;
        }
        while next(&rx, 2).is_some() {}

        let temp = dir.path().join("draft.tmp");
        std::fs::write(&temp, b"%PDF three, renamed over it").unwrap();
        std::fs::rename(&temp, &draft).unwrap();
        assert_eq!(next(&rx, 20).as_ref(), Some(&draft));
        while next(&rx, 2).is_some() {}

        std::fs::write(dir.path().join("other.pdf"), b"%PDF").unwrap();
        std::fs::remove_file(&draft).unwrap();
        assert_eq!(next(&rx, 2), None, "gone is not changed");
        std::fs::write(&draft, b"%PDF four, built again").unwrap();
        assert_eq!(next(&rx, 20).as_ref(), Some(&draft));
        while next(&rx, 2).is_some() {}

        watch.set_open(Vec::new());
        std::fs::write(&draft, b"%PDF five, closed").unwrap();
        assert_eq!(next(&rx, 2), None);
    }
}
