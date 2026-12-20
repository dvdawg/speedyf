//! Telling that two PDFs are versions of one document, from their words
//! (versions.md sec. 4.6).
//!
//! Of each document opened a small sketch is kept: the least of its phrases
//! under each of a fixed set of hash functions (MinHash). The share of places
//! where two sketches agree estimates the share of phrases the documents have
//! in common, so another version is known by any name and without opening the
//! files again. The text itself is not kept. The library's documents are
//! sketched from the text its search already has.

use super::identifiers::strip_version;
use super::mainfile::version_from_name;
use super::LibraryEntry;
use crate::errors::{AppError, AppResult};
use crate::search::librarytext::scan_path;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE: &str = "seen.json";
const FORMAT: u32 = 1;
/// Documents remembered, the last seen first.
const MAX_SEEN: usize = 400;
/// Hash functions in a sketch.
const HASHES: usize = 128;
/// Words in a phrase.
const PHRASE: usize = 4;
/// Fewer phrases than this say too little: a form, a slide, a receipt.
const MIN_PHRASES: usize = 200;
/// Phrases in common, of all of both, that make two documents one. Of 395
/// papers the closest two by the same authors share 0.20, and a preprint and
/// its rewritten journal version 0.30.
const ALIKE: f32 = 0.27;
/// The same when both carry the same arXiv number.
const ALIKE_BY_ID: f32 = 0.08;

type Sketch = Vec<u32>;

/// A document as it is remembered.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seen {
    pub path: PathBuf,
    /// `library::content_fingerprint`.
    pub content: String,
    pub sketch: Sketch,
    /// The arXiv number without its version, and the version.
    pub arxiv: Option<String>,
    pub version: Option<u32>,
    /// When the file was written, in ms.
    pub modified: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct SeenFile {
    version: u32,
    documents: Vec<Seen>,
}

/// Another version of a document.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kin {
    pub path: PathBuf,
    pub name: String,
    /// It came after the document asked about.
    pub newer: bool,
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The sketch of a text, or None when it is too short to be known by. Only
/// its words count: numbers differ between two filled-in forms, and change
/// place with every version.
pub fn sketch(text: &str) -> Option<Sketch> {
    let words: Vec<u64> = text
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().nth(1).is_some())
        .map(|w| {
            w.chars()
                .flat_map(char::to_lowercase)
                .fold(0xcbf2_9ce4_8422_2325, |hash, c| mix(hash ^ u64::from(c)))
        })
        .collect();
    let phrases: HashSet<u64> = words
        .windows(PHRASE)
        .map(|w| w.iter().fold(7, |hash, word| mix(hash ^ word)))
        .collect();
    if phrases.len() < MIN_PHRASES {
        return None;
    }
    let least = |k: u64| phrases.iter().map(|p| mix(p ^ mix(k)) as u32).min();
    (1..=HASHES as u64).map(least).collect()
}

/// A page's text from its runs: a space where the file has one, or where the
/// next run does not follow on. Text up the side of a page comes a letter at
/// a time.
pub fn joined<'a>(runs: impl Iterator<Item = (u32, &'a str)>) -> String {
    let (mut out, mut end) = (String::new(), None);
    for (start, text) in runs {
        if end.is_some_and(|end| end != start) {
            out.push(' ');
        }
        out.push_str(text);
        end = Some(start + text.encode_utf16().count() as u32);
    }
    out
}

/// About how much of two documents' phrases they share, 0 to 1.
fn alike(a: &Sketch, b: &Sketch) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let same = a.iter().zip(b).filter(|(a, b)| a == b).count();
    same as f32 / a.len() as f32
}

fn same_work(a: &Seen, b: &Seen) -> bool {
    let by_id = a.arxiv.is_some() && a.arxiv == b.arxiv;
    alike(&a.sketch, &b.sketch) >= if by_id { ALIKE_BY_ID } else { ALIKE }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Which came first: by the versions they print or are named by when both
/// say, else by when the files were written.
fn order(a: &Seen, b: &Seen) -> std::cmp::Ordering {
    let named = |s: &Seen| version_from_name(&name_of(&s.path));
    let printed = (a.arxiv == b.arxiv).then_some((a.version, b.version));
    for pair in [printed.unwrap_or_default(), (named(a), named(b))] {
        if let (Some(a), Some(b)) = pair {
            if a != b {
                return a.cmp(&b);
            }
        }
    }
    a.modified.cmp(&b.modified)
}

/// The version to tell the reader of `this` about: the latest one after it,
/// or else the last before it.
pub fn pick<'a>(this: &Seen, others: impl Iterator<Item = &'a Seen>) -> Option<Kin> {
    let kin: Vec<&Seen> = others
        .filter(|o| o.path != this.path && o.content != this.content && same_work(this, o))
        .collect();
    let last = kin.into_iter().max_by(|a, b| order(a, b))?;
    let newer = order(last, this).is_gt();
    Some(Kin {
        path: last.path.clone(),
        name: name_of(&last.path),
        newer,
    })
}

/// Held while the file is read and written back.
static SEEN: Mutex<()> = Mutex::new(());

fn read_seen(dir: &Path) -> AppResult<Vec<Seen>> {
    let bytes = match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    // Only a help: a damaged one is started again.
    let file: SeenFile = serde_json::from_slice(&bytes).unwrap_or_default();
    Ok(if file.version == FORMAT {
        file.documents
    } else {
        Vec::new()
    })
}

/// Remember `this`, and give the documents remembered before it.
fn remember(dir: &Path, this: &Seen) -> AppResult<Vec<Seen>> {
    let _held = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    let mut documents = read_seen(dir)?;
    let at = documents.iter().position(|s| s.path == this.path);
    let known = at.is_some_and(|at| documents[at].content == this.content);
    let before = documents.clone();
    if at == Some(0) && known {
        return Ok(before);
    }
    if let Some(at) = at {
        documents.remove(at);
    }
    documents.insert(0, this.clone());
    documents.truncate(MAX_SEEN);
    let file = SeenFile {
        version: FORMAT,
        documents,
    };
    let json = serde_json::to_vec(&file).map_err(|e| AppError::Io(e.to_string()))?;
    super::store::write_atomically(&dir.join(FILE), &json)?;
    Ok(before)
}

/// The library's documents, sketched once each while the app runs.
/// By path: (modified, size, sketch).
type Sketches = HashMap<PathBuf, (u64, u64, Option<Sketch>)>;
static LIBRARY: Mutex<Option<Sketches>> = Mutex::new(None);

fn library_seen(dir: &Path, entries: Vec<LibraryEntry>) -> Vec<Seen> {
    let mut held = LIBRARY.lock().unwrap_or_else(|p| p.into_inner());
    let known = held.get_or_insert_with(HashMap::new);
    entries
        .into_iter()
        .filter(|e| e.text_indexed)
        .filter_map(|e| {
            let content = e.fingerprint?;
            let fresh = known
                .get(&e.path)
                .filter(|(modified, size, _)| (*modified, *size) == (e.mtime_ms, e.size));
            let sketch = match fresh {
                Some((_, _, sketch)) => sketch.clone(),
                None => {
                    let text = std::fs::read_to_string(scan_path(dir, &e.path)).ok();
                    let sketch = text.as_deref().and_then(sketch);
                    known.insert(e.path.clone(), (e.mtime_ms, e.size, sketch.clone()));
                    sketch
                }
            };
            Some(Seen {
                content,
                sketch: sketch?,
                arxiv: e.arxiv.as_deref().map(|id| strip_version(id).to_owned()),
                version: None,
                modified: e.mtime_ms,
                path: e.path,
            })
        })
        .collect()
}

/// Another version of `this` among the documents opened before and those in
/// the library, if its file is still there. `this` is remembered.
pub fn find(dir: &Path, this: &Seen, library: Vec<LibraryEntry>) -> AppResult<Option<Kin>> {
    let mut others = remember(dir, this)?;
    let opened: HashSet<PathBuf> = others.iter().map(|s| s.path.clone()).collect();
    others.extend(
        library_seen(dir, library)
            .into_iter()
            .filter(|s| !opened.contains(&s.path)),
    );
    // What was at a path may be another file by now, or gone.
    others.retain(|s| {
        same_work(this, s)
            && super::content_fingerprint(&s.path).as_deref() == Some(s.content.as_str())
    });
    Ok(pick(this, others.iter()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text of `n` words, all its own by `salt`.
    fn words(salt: &str, n: usize) -> String {
        let letters = |mut k: usize| {
            let mut out = String::from(salt);
            for _ in 0..4 {
                out.push((b'a' + (k % 26) as u8) as char);
                k /= 26;
            }
            out
        };
        (0..n).map(letters).collect::<Vec<_>>().join(" ")
    }

    fn seen(path: &str, text: &str, modified: u64) -> Seen {
        Seen {
            path: path.into(),
            content: format!("{path}-{modified}"),
            sketch: sketch(text).expect("long enough"),
            arxiv: None,
            version: None,
            modified,
        }
    }

    #[test]
    fn a_version_is_known_by_its_words_whatever_its_name() {
        let (first, other) = (words("a", 900), words("b", 900));
        // A fifth of it rewritten, and a section put in.
        let second = format!(
            "{} {} {}",
            words("a", 720),
            words("c", 180),
            words("d", 200)
        );
        let old = seen("/x/thesis.pdf", &first, 10);
        let new = seen("/y/final FINAL.pdf", &second, 20);
        let apart = seen("/x/thesis2.pdf", &other, 30);
        let all = [old.clone(), new.clone(), apart.clone()];
        let found = pick(&new, all.iter()).expect("the first version");
        assert_eq!((found.name.as_str(), found.newer), ("thesis.pdf", false));
        assert!(pick(&old, all.iter()).expect("the second").newer);
        assert_eq!(pick(&apart, all.iter()), None);
        // The same file somewhere else is not another version.
        let mut copy = old.clone();
        copy.path = "/z/copy.pdf".into();
        assert_eq!(pick(&copy, [old].iter()), None);
    }

    #[test]
    fn versions_are_put_in_order_by_number_before_date() {
        let text = words("a", 600);
        // Downloaded the other way round.
        let (v1, v2) = (
            seen("/x/1706.03762v1.pdf", &text, 90),
            seen("/x/1706.03762v2.pdf", &text, 10),
        );
        assert!(!pick(&v2, [v1.clone()].iter()).unwrap().newer);
        assert!(pick(&v1, [v2.clone()].iter()).unwrap().newer);
        // As printed, when the names do not say.
        let printed = |mut s: Seen, path: &str, version| {
            s.path = path.into();
            s.arxiv = Some("1706.03762".into());
            s.version = Some(version);
            s
        };
        let (a, b) = (printed(v1, "/x/a.pdf", 1), printed(v2, "/x/b.pdf", 5));
        assert!(!pick(&b, [a].iter()).unwrap().newer);
    }

    #[test]
    fn of_several_the_latest_is_told_of() {
        let text = words("a", 600);
        let all: Vec<Seen> = (1..=4)
            .map(|v| seen(&format!("/x/paper_v{v}.pdf"), &text, 50 - v))
            .collect();
        let told = |k: usize| pick(&all[k], all.iter()).map(|kin| (kin.name, kin.newer));
        assert_eq!(told(3), Some(("paper_v3.pdf".into(), false)));
        assert_eq!(told(1), Some(("paper_v4.pdf".into(), true)));
    }

    #[test]
    fn letters_one_by_one_are_words() {
        let runs = [(0, "ar"), (2, "X"), (3, "iv:"), (7, "[cs"), (10, "]")];
        assert_eq!(joined(runs.into_iter()), "arXiv: [cs]");
    }

    #[test]
    fn little_text_says_nothing() {
        assert_eq!(sketch(&words("a", 100)), None);
        // Two statements that differ in their figures are one text.
        let one = format!("{} 12 345.60", words("a", 400));
        assert_eq!(sketch(&one), sketch(&words("a", 400)));
    }

    #[test]
    fn what_was_opened_is_remembered_while_its_file_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = |name: &str, text: &str, modified: u64| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let mut s = seen(path.to_str().unwrap(), text, modified);
            s.content = super::super::content_fingerprint(&path).unwrap();
            s
        };
        let text = words("a", 600);
        let old = file("one.pdf", &text, 1);
        let new = file("two.pdf", &format!("{text} {}", words("b", 60)), 2);
        assert_eq!(find(&data, &old, Vec::new()).unwrap(), None);
        let found = find(&data, &new, Vec::new()).unwrap().expect("the first");
        assert_eq!((found.name.as_str(), found.newer), ("one.pdf", false));
        // Written over since: what was there is gone.
        std::fs::write(&old.path, "something else").unwrap();
        assert_eq!(find(&data, &new, Vec::new()).unwrap(), None);
        std::fs::write(data.join(FILE), "{ damaged").unwrap();
        assert_eq!(find(&data, &new, Vec::new()).unwrap(), None);
        assert_eq!(read_seen(&data).unwrap().len(), 1);
    }
}
