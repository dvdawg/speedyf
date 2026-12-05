//! Folders that moved. A library folder (or a project's linked folder)
//! that is gone from where it was is looked for, and when its files turn
//! up together somewhere else the library follows them there: the folder
//! is repointed, each item's file paths with it, and a rescan reattaches
//! the rest. Moving a folder of papers is something people do; it should
//! not leave a project full of missing files and an empty citation graph.
//!
//! Two ways to look, both local:
//!
//! - folders of the same name near where it was: under its nearest
//!   surviving ancestor, then under the home folder, a few levels deep and
//!   with a budget, skipping hidden folders and `~/Library`;
//! - on macOS, Spotlight by the names of the files it held, which finds a
//!   folder that was renamed as well as moved.
//!
//! A candidate counts only when a sample of the files the library knew
//! there are present at the same relative paths with the same content
//! fingerprints, so a different folder that happens to share the name
//! is never taken for it.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// A file the library knew under a folder that is gone: where it was,
/// relative to the folder, and its fingerprint when the scan took one.
#[derive(Clone, Debug)]
pub struct KnownFile {
    pub rel: PathBuf,
    pub fingerprint: Option<String>,
}

/// Files checked per candidate.
const SAMPLE: usize = 8;
/// How deep the same-name search goes under each starting folder.
const WALK_DEPTH: usize = 4;
/// Folders the same-name search may list in all, so a huge home folder
/// costs a bounded moment.
const WALK_BUDGET: usize = 20_000;
/// File names asked of Spotlight.
#[cfg(target_os = "macos")]
const SPOTLIGHT_NAMES: usize = 6;
/// Folders never searched: caches and app data, not papers.
const SKIP_NAMES: &[&str] = &["Library", "node_modules", "target", "Applications"];

/// Where the folder that was at `lost` is now, when its files can be
/// found together and confirmed; None otherwise. `known` are the files the
/// library had there.
pub fn find_moved_folder(lost: &Path, known: &[KnownFile]) -> Option<PathBuf> {
    search(lost, known, true)
}

/// Where the single file that was at `lost` is now: the same content
/// under the same name wherever it turns up, else (a deck or a draft
/// rebuilt as well as moved) the one file of that name in a folder of its
/// old folder's name. Searched as a folder is: near where it was, under
/// the home folder, and on macOS by Spotlight.
pub fn find_moved_file(lost: &Path, fingerprint: Option<&str>) -> Option<PathBuf> {
    find_file(lost, fingerprint, true)
}

fn find_file(lost: &Path, fingerprint: Option<&str>, wide: bool) -> Option<PathBuf> {
    let (folder, name) = (lost.parent()?, lost.file_name()?);
    let known = [KnownFile {
        rel: PathBuf::from(name),
        fingerprint: fingerprint.map(str::to_owned),
    }];
    if fingerprint.is_some() {
        if let Some(found) = search(folder, &known, wide) {
            return Some(found.join(name));
        }
    }
    let mut found = HashSet::new();
    let mut take = |candidate: &Path| {
        if let Ok(file) = candidate.join(name).canonicalize() {
            if file.is_file() && file != lost {
                found.insert(file);
            }
        }
    };
    let mut budget = WALK_BUDGET;
    let mut listed = HashSet::new();
    for start in starts(folder, wide) {
        for candidate in same_named(folder, &start, &mut budget, &mut listed) {
            take(&candidate);
        }
    }
    if wide {
        for candidate in spotlight(&known) {
            if candidate.file_name() == folder.file_name() {
                take(&candidate);
            }
        }
    }
    // Two of them: no telling which is the one, so neither.
    if found.len() == 1 {
        found.into_iter().next()
    } else {
        None
    }
}

/// `wide` adds the home folder and Spotlight to the nearest ancestor.
fn search(lost: &Path, known: &[KnownFile], wide: bool) -> Option<PathBuf> {
    let sample = sample(known);
    if sample.is_empty() {
        return None;
    }
    let mut seen = HashSet::new();
    let mut best: Option<(usize, PathBuf)> = None;
    let mut consider = |candidate: PathBuf, best: &mut Option<(usize, PathBuf)>| {
        let Ok(candidate) = candidate.canonicalize() else {
            return;
        };
        if candidate == lost || !seen.insert(candidate.clone()) {
            return;
        }
        let score = confirmed(&candidate, &sample);
        if accepts(score, sample.len()) && best.as_ref().is_none_or(|(top, _)| score > *top) {
            *best = Some((score, candidate));
        }
    };
    let mut budget = WALK_BUDGET;
    let mut listed = HashSet::new();
    for start in starts(lost, wide) {
        for candidate in same_named(lost, &start, &mut budget, &mut listed) {
            consider(candidate, &mut best);
        }
        if best
            .as_ref()
            .is_some_and(|(score, _)| *score == sample.len())
        {
            return best.map(|(_, folder)| folder);
        }
    }
    if wide {
        for candidate in spotlight(&sample) {
            consider(candidate, &mut best);
        }
    }
    best.map(|(_, folder)| folder)
}

/// Enough of the sample is there: at least two (or all of a smaller
/// sample), and at least half.
fn accepts(score: usize, sampled: usize) -> bool {
    score >= sampled.min(2) && score * 2 >= sampled
}

/// Up to SAMPLE files spread across `known`, fingerprinted ones first:
/// they are the ones a match can be confirmed by.
fn sample(known: &[KnownFile]) -> Vec<KnownFile> {
    let mut ranked: Vec<&KnownFile> = known.iter().filter(|f| f.fingerprint.is_some()).collect();
    if ranked.is_empty() {
        ranked = known.iter().collect();
    }
    if ranked.len() <= SAMPLE {
        return ranked.into_iter().cloned().collect();
    }
    (0..SAMPLE)
        .map(|k| ranked[k * ranked.len() / SAMPLE].clone())
        .collect()
}

/// How many of the sample are at `folder` with the same content.
fn confirmed(folder: &Path, sample: &[KnownFile]) -> usize {
    sample
        .iter()
        .filter(|file| {
            let path = folder.join(&file.rel);
            if !path.is_file() {
                return false;
            }
            match &file.fingerprint {
                Some(expected) => {
                    super::content_fingerprint(&path).as_deref() == Some(expected.as_str())
                }
                None => true,
            }
        })
        .count()
}

/// Where the same-name search starts: the nearest surviving ancestor of
/// `lost`, and with `wide` the home folder.
fn starts(lost: &Path, wide: bool) -> Vec<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Some(ancestor) = lost.ancestors().skip(1).find(|a| a.is_dir()) {
        starts.push(ancestor.to_path_buf());
    }
    if wide {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            if home.is_dir() && !starts.contains(&home) {
                starts.push(home);
            }
        }
    }
    starts
}

/// Folders named as `lost` was under `start`, a few levels deep, nearest
/// first. `listed` and `budget` are shared across starts, so a folder
/// under two of them is listed once and the whole search stays bounded.
fn same_named(
    lost: &Path,
    start: &Path,
    budget: &mut usize,
    listed: &mut HashSet<PathBuf>,
) -> Vec<PathBuf> {
    let Some(name) = lost.file_name() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(start.to_path_buf(), 0_usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if *budget == 0 {
            break;
        }
        if !listed.insert(dir.clone()) {
            continue;
        }
        *budget -= 1;
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    !n.starts_with('.') && !SKIP_NAMES.contains(&n) && !n.ends_with(".app")
                })
            })
            .collect();
        children.sort();
        for child in children {
            if child.file_name() == Some(name) {
                found.push(child.clone());
            }
            if depth + 1 < WALK_DEPTH {
                queue.push_back((child, depth + 1));
            }
        }
    }
    found
}

/// Folders Spotlight finds the sample's files in, at the same relative
/// paths: each hit, less its relative path, is a candidate.
#[cfg(target_os = "macos")]
fn spotlight(sample: &[KnownFile]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for file in sample.iter().take(SPOTLIGHT_NAMES) {
        let Some(name) = file.rel.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(output) = std::process::Command::new("/usr/bin/mdfind")
            .arg("-name")
            .arg(name)
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some(folder) = strip_rel(Path::new(line), &file.rel) {
                if !found.contains(&folder) {
                    found.push(folder);
                }
            }
        }
    }
    found
}

#[cfg(not(target_os = "macos"))]
fn spotlight(_sample: &[KnownFile]) -> Vec<PathBuf> {
    Vec::new()
}

/// `path` less its trailing `rel`, when it ends with it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn strip_rel(path: &Path, rel: &Path) -> Option<PathBuf> {
    if !path.ends_with(rel) {
        return None;
    }
    let mut folder = path.to_path_buf();
    for _ in rel.components() {
        folder = folder.parent()?.to_path_buf();
    }
    Some(folder)
}

/// `path` moved from under `from` to under `to`, when it was under `from`.
pub fn rebase(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rel = path.strip_prefix(from).ok()?;
    // Joining an empty path would leave a trailing separator.
    Some(if rel.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rel)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn known(root: &Path, rel: &str) -> KnownFile {
        KnownFile {
            rel: PathBuf::from(rel),
            fingerprint: crate::library::content_fingerprint(&root.join(rel)),
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn finds_a_folder_moved_one_level_down() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("lit");
        write(&old.join("a.pdf"), b"%PDF a");
        write(&old.join("sub/b.pdf"), b"%PDF b");
        write(&old.join("c.pdf"), b"%PDF c");
        let files = vec![
            known(&old, "a.pdf"),
            known(&old, "sub/b.pdf"),
            known(&old, "c.pdf"),
        ];
        let new = dir.path().join("writing/lit");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::rename(&old, &new).unwrap();
        assert_eq!(
            search(&old, &files, false),
            Some(new.canonicalize().unwrap())
        );
    }

    #[test]
    fn finds_a_single_file_whose_folder_moved() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("talk/talk.pdf");
        write(&old, b"%PDF talk");
        let fingerprint = crate::library::content_fingerprint(&old);
        let new = dir.path().join("writing/talk");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::rename(old.parent().unwrap(), &new).unwrap();
        let known = [KnownFile {
            rel: PathBuf::from("talk.pdf"),
            fingerprint,
        }];
        let found = search(old.parent().unwrap(), &known, false).map(|f| f.join("talk.pdf"));
        assert_eq!(found, Some(new.join("talk.pdf").canonicalize().unwrap()));
        let fp = known[0].fingerprint.as_deref();
        assert_eq!(
            find_file(&old, fp, false),
            Some(new.join("talk.pdf").canonicalize().unwrap())
        );

        // Rebuilt as well as moved: still the one talk.pdf in a talk folder.
        fs::write(new.join("talk.pdf"), b"%PDF talk, rebuilt").unwrap();
        assert_eq!(
            find_file(&old, fp, false),
            Some(new.join("talk.pdf").canonicalize().unwrap())
        );
        // But not when there are two to choose from.
        write(
            &dir.path().join("other/talk/talk.pdf"),
            b"%PDF another talk",
        );
        assert_eq!(find_file(&old, fp, false), None);
    }

    #[test]
    fn a_same_named_folder_with_other_files_is_not_it() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("lit");
        write(&old.join("a.pdf"), b"%PDF a");
        write(&old.join("b.pdf"), b"%PDF b");
        let files = vec![known(&old, "a.pdf"), known(&old, "b.pdf")];
        fs::remove_dir_all(&old).unwrap();
        let other = dir.path().join("elsewhere/lit");
        write(&other.join("a.pdf"), b"%PDF a, another edition");
        write(&other.join("b.pdf"), b"%PDF b, another edition");
        assert_eq!(search(&old, &files, false), None);
    }

    #[test]
    fn nothing_known_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(search(&dir.path().join("gone"), &[], false), None);
    }

    #[test]
    fn strips_and_rebases() {
        assert_eq!(
            strip_rel(Path::new("/x/y/lit/sub/b.pdf"), Path::new("sub/b.pdf")),
            Some(PathBuf::from("/x/y/lit"))
        );
        assert_eq!(
            strip_rel(Path::new("/x/b.pdf"), Path::new("sub/b.pdf")),
            None
        );
        assert_eq!(
            rebase(
                Path::new("/a/lit/s/b.pdf"),
                Path::new("/a/lit"),
                Path::new("/c/lit")
            ),
            Some(PathBuf::from("/c/lit/s/b.pdf"))
        );
        assert_eq!(
            rebase(
                Path::new("/a/lit"),
                Path::new("/a/lit"),
                Path::new("/c/lit")
            ),
            Some(PathBuf::from("/c/lit"))
        );
    }

    #[test]
    fn accepts_most_of_the_sample() {
        assert!(accepts(1, 1));
        assert!(accepts(2, 3));
        assert!(!accepts(1, 3));
        assert!(accepts(4, 8));
        assert!(!accepts(3, 8));
    }
}
