//! Markup (`dev.speedyf.markup`): comments on someone else's paper, stored
//! per document, exported as one annotated PDF.
//!
//! The comment JSON is the frontend's; it is stored here opaquely under a key
//! that follows the document, not its path: the PDF's permanent identifier
//! (trailer `/ID[0]`) with its page count when it has one, else a hash of the
//! canonical path. Files live at `<app data>/markup/<key>.json`.
//!
//! LaTeX writes a new identifier on every compile, so a recompiled draft has
//! a new key. `paths.json` beside the reviews keeps the key last used at each
//! path: that is how the review of the version before is found again.

use super::EngineState;
use crate::engine::markup_export::{self, MarkupExportRequest, MarkupExportResult};
use crate::engine::types::Priority;
use crate::engine::Work;
use crate::errors::{AppError, AppResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use tauri::Manager;

const DIR: &str = "markup";
const INDEX: &str = "paths.json";
const DAMAGED_INDEX: &str = "paths.json.damaged";
const MAX_JSON_BYTES: usize = 32 << 20;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The storage key for a document. A long identifier is hashed so the key
/// stays a sane file name; the page count tells apart files from a writer
/// that stamps one identifier on everything it makes.
pub(crate) fn storage_key(id: Option<(String, usize)>, canonical: &Path) -> String {
    match id {
        Some((hex, pages)) if hex.len() <= 64 => format!("id-{hex}-{pages}"),
        Some((hex, pages)) => format!("id-{}-{pages}", sha256_hex(hex.as_bytes())),
        None => format!(
            "path-{}",
            sha256_hex(canonical.to_string_lossy().as_bytes())
        ),
    }
}

/// Keys and fingerprints already read, by canonical path, valid while the
/// file's size and modification time are unchanged.
/// (size, modified, key, fingerprint)
type KeyEntry = (u64, Option<SystemTime>, String, Option<String>);

#[derive(Default)]
pub struct MarkupKeys(Mutex<HashMap<PathBuf, KeyEntry>>);

/// The key of the file at `path`, and the fingerprint of its bytes: a file
/// compiled again without a new identifier has the same key.
async fn key_for(app: &tauri::AppHandle, path: &str) -> AppResult<(String, Option<String>)> {
    let canonical = Path::new(path)
        .canonicalize()
        .map_err(|e| AppError::Io(format!("cannot read {path}: {e}")))?;
    let meta = std::fs::metadata(&canonical)?;
    let stamp = (meta.len(), meta.modified().ok());
    let keys = app.state::<MarkupKeys>();
    if let Some((len, modified, key, content)) = keys
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&canonical)
    {
        if (*len, *modified) == stamp {
            return Ok((key.clone(), content.clone()));
        }
    }
    let content = crate::library::content_fingerprint(&canonical);
    let engine = &app.state::<EngineState>().0;
    let target = canonical.to_string_lossy().into_owned();
    let id = engine
        .call_async(Priority::AdjacentPage, 0, move |respond| Work::MarkupKey {
            path: target,
            respond,
        })
        .await?;
    let key = storage_key(id, &canonical);
    keys.0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(canonical, (stamp.0, stamp.1, key.clone(), content.clone()));
    Ok((key, content))
}

fn store_dir(app: &tauri::AppHandle) -> AppResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(DIR))
        .map_err(|e| AppError::Io(format!("no app data directory: {e}")))
}

pub(crate) fn read_stored(dir: &Path, key: &str) -> AppResult<Option<String>> {
    match std::fs::read_to_string(dir.join(format!("{key}.json"))) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::Io(format!("cannot read markup: {e}"))),
    }
}

pub(crate) fn write_stored(dir: &Path, key: &str, json: &str) -> AppResult<()> {
    if json.len() > MAX_JSON_BYTES {
        return Err(AppError::Unsupported("markup is too large to store".into()));
    }
    serde_json::from_str::<serde::de::IgnoredAny>(json)
        .map_err(|e| AppError::Unsupported(format!("markup is not JSON: {e}")))?;
    write_atomic(dir, &format!("{key}.json"), json)
}

/// A temp sibling, synced, renamed over the old file.
fn write_atomic(dir: &Path, name: &str, json: &str) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".markup-")
        .suffix(".json")
        .tempfile_in(dir)?;
    std::io::Write::write_all(&mut temp, json.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(dir.join(name))
        .map_err(|e| AppError::Io(format!("cannot save markup: {e}")))?;
    Ok(())
}

/// Held while the index is read and written back.
static INDEX_LOCK: Mutex<()> = Mutex::new(());

/// The key last used at each path. A damaged one is put aside and started
/// again. One that is there and cannot be read now is an error: taken as
/// empty, the next save would write over it.
fn read_index(dir: &Path) -> AppResult<BTreeMap<String, String>> {
    let path = dir.join(INDEX);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.into()),
    };
    Ok(serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        log::warn!("markup index damaged, started again: {e}");
        if let Err(e) = std::fs::copy(&path, dir.join(DAMAGED_INDEX)) {
            log::warn!("damaged markup index not kept: {e}");
        }
        BTreeMap::new()
    }))
}

fn remember_key(dir: &Path, canonical: &Path, key: &str) -> AppResult<()> {
    let _held = INDEX_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut index = read_index(dir)?;
    let path = canonical.to_string_lossy().into_owned();
    if index.get(&path).is_some_and(|known| known == key) {
        return Ok(());
    }
    index.insert(path, key.to_string());
    let json = serde_json::to_string(&index).map_err(|e| AppError::Io(e.to_string()))?;
    write_atomic(dir, INDEX, &json)
}

/// A key as `storage_key` makes them, and so a plain file name.
fn is_key(key: &str) -> bool {
    (key.starts_with("id-") || key.starts_with("path-"))
        && key.len() <= 128
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Where a file is, also while a compiler has it deleted.
fn canonical_or_parent(path: &str) -> PathBuf {
    let path = Path::new(path);
    path.canonicalize().unwrap_or_else(|_| {
        match (path.parent().map(Path::canonicalize), path.file_name()) {
            (Some(Ok(parent)), Some(name)) => parent.join(name),
            _ => path.to_path_buf(),
        }
    })
}

#[derive(Serialize, Debug, PartialEq)]
pub struct StoredMarkup {
    /// What to save this document's markup under, whatever becomes of the
    /// file meanwhile.
    pub key: String,
    pub json: Option<String>,
    /// With no markup of its own: that of the file last reviewed at its path.
    pub earlier: Option<String>,
    /// The fingerprint of the file's bytes, to tell whether the places in
    /// `json` are this file's.
    pub content: Option<String>,
}

fn load_from(
    dir: &Path,
    canonical: &Path,
    key: String,
    content: Option<String>,
) -> AppResult<StoredMarkup> {
    let json = read_stored(dir, &key)?;
    let mut earlier = None;
    if json.is_some() {
        // Reviews from before there was an index get into it here.
        if let Err(e) = remember_key(dir, canonical, &key) {
            log::warn!("markup index not written: {e}");
        }
    } else {
        // An older review that cannot be had is no reason not to start one.
        earlier = read_earlier(dir, canonical, &key).unwrap_or_else(|e| {
            log::warn!("earlier markup not read: {e}");
            None
        });
    }
    Ok(StoredMarkup {
        key,
        json,
        earlier,
        content,
    })
}

/// The markup of the file last reviewed at this path, when that was another.
fn read_earlier(dir: &Path, canonical: &Path, key: &str) -> AppResult<Option<String>> {
    match read_index(dir)?.get(canonical.to_string_lossy().as_ref()) {
        Some(last) if last != key && is_key(last) => read_stored(dir, last),
        _ => Ok(None),
    }
}

/// The markup stored for the PDF at `path`, and the key it goes by.
#[tauri::command]
pub async fn markup_load(app: tauri::AppHandle, path: String) -> AppResult<StoredMarkup> {
    let (key, content) = key_for(&app, &path).await?;
    load_from(&store_dir(&app)?, &canonical_or_parent(&path), key, content)
}

/// Store `json` for the PDF that was at `path` when `key` was given out. The
/// key is not worked out again: by now the file may be another version.
#[tauri::command]
pub async fn markup_save(
    app: tauri::AppHandle,
    path: String,
    key: String,
    json: String,
) -> AppResult<()> {
    if !is_key(&key) {
        return Err(AppError::Unsupported("not a markup key".into()));
    }
    let dir = store_dir(&app)?;
    write_stored(&dir, &key, &json)?;
    if let Err(e) = remember_key(&dir, &canonical_or_parent(&path), &key) {
        log::warn!("markup index not written: {e}");
    }
    Ok(())
}

/// Write the annotated copy: sheets rendered by WebKit, then the PDF work on
/// the engine thread.
#[tauri::command]
pub async fn markup_export(
    app: tauri::AppHandle,
    request: MarkupExportRequest,
) -> AppResult<MarkupExportResult> {
    run_export(&app, request).await
}

pub(crate) async fn run_export(
    app: &tauri::AppHandle,
    request: MarkupExportRequest,
) -> AppResult<MarkupExportResult> {
    markup_export::validate(&request)?;
    let sheets = crate::markup_capture::capture_sheets(app, &request).await?;
    app.state::<EngineState>()
        .0
        .call_async(Priority::VisiblePage, 0, move |respond| {
            Work::MarkupExport {
                request: Box::new(request),
                sheets,
                respond,
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_identifier_then_the_path() {
        let p = Path::new("/papers/a.pdf");
        assert_eq!(storage_key(Some(("00ff".into(), 12)), p), "id-00ff-12");
        let long = "ab".repeat(40);
        let k = storage_key(Some((long, 3)), p);
        assert!(k.starts_with("id-") && k.ends_with("-3") && k.len() == 3 + 64 + 2);
        let a = storage_key(None, p);
        assert!(a.starts_with("path-"));
        assert_eq!(a, storage_key(None, p));
        assert_ne!(a, storage_key(None, Path::new("/papers/b.pdf")));
    }

    #[test]
    fn a_recompiled_file_finds_the_review_of_the_one_before() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("markup");
        let (draft, other) = (Path::new("/a/draft.pdf"), Path::new("/a/other.pdf"));
        let review = r#"{"version":1,"summary":"x"}"#;
        let load = |path: &Path, key: &str| load_from(&store, path, key.into(), None).unwrap();

        let none = load(draft, "id-aa-3");
        assert_eq!((none.json, none.earlier), (None, None));
        write_stored(&store, "id-aa-3", review).unwrap();
        // Loading it is enough for the path to be known.
        assert_eq!(load(draft, "id-aa-3").json.as_deref(), Some(review));

        let next = load(draft, "id-bb-4");
        assert_eq!(next.key, "id-bb-4");
        assert_eq!((next.json, next.earlier.as_deref()), (None, Some(review)));
        assert_eq!(load(other, "id-bb-4").earlier, None);

        // Carried forward: the old file stays, and is no longer offered.
        write_stored(&store, "id-bb-4", "{}").unwrap();
        remember_key(&store, draft, "id-bb-4").unwrap();
        assert_eq!(load(draft, "id-bb-4").earlier, None);
        assert_eq!(load(draft, "id-cc-4").earlier.as_deref(), Some("{}"));
        assert!(store.join("id-aa-3.json").exists());
    }

    #[test]
    fn says_which_bytes_a_key_was_read_from() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("draft.pdf");
        let store = dir.path().join("markup");
        let load = |bytes: &str| {
            std::fs::write(&file, bytes).unwrap();
            let content = crate::library::content_fingerprint(&file);
            load_from(&store, &file, "id-aa-3".into(), content).unwrap()
        };
        let (one, two) = (load("one build"), load("two build"));
        assert_eq!(one.key, two.key);
        assert!(one.content.is_some() && one.content != two.content);
        assert_eq!(load("one build").content, one.content);
    }

    #[test]
    fn a_damaged_index_is_started_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let draft = Path::new("/a/draft.pdf");
        std::fs::write(store.join(INDEX), "{\"/a/dra").unwrap();
        assert!(read_index(store).unwrap().is_empty());
        assert!(store.join(DAMAGED_INDEX).exists());
        remember_key(store, draft, "id-aa-3").unwrap();
        assert_eq!(read_index(store).unwrap().len(), 1);
        // A key that is no file name of ours is never followed.
        std::fs::write(store.join(INDEX), r#"{"/a/draft.pdf":"../secret"}"#).unwrap();
        assert_eq!(
            load_from(store, draft, "id-bb-3".into(), None)
                .unwrap()
                .earlier,
            None
        );
        assert!(is_key(&storage_key(None, draft)) && is_key("id-00ff-12"));
        assert!(!is_key("id-../x") && !is_key("paths"));
    }

    #[test]
    fn an_index_that_cannot_be_read_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let draft = Path::new("/a/draft.pdf");
        // A folder in its place: there, and not readable.
        std::fs::create_dir(store.join(INDEX)).unwrap();
        assert!(read_index(store).is_err());
        assert!(remember_key(store, draft, "id-aa-3").is_err());
        assert!(store.join(INDEX).is_dir());
        // The document still opens, without its earlier review.
        let loaded = load_from(store, draft, "id-aa-3".into(), None).unwrap();
        assert_eq!((loaded.json, loaded.earlier), (None, None));
    }

    #[test]
    fn a_file_being_rewritten_keeps_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("draft.pdf");
        std::fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy().into_owned();
        let there = canonical_or_parent(&path);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(canonical_or_parent(&path), there);
    }

    #[test]
    fn stored_markup_round_trips_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("markup");
        assert_eq!(read_stored(&store, "id-1-1").unwrap(), None);
        write_stored(&store, "id-1-1", r#"{"version":1,"comments":[]}"#).unwrap();
        write_stored(&store, "id-1-1", r#"{"version":1,"summary":"x"}"#).unwrap();
        assert_eq!(
            read_stored(&store, "id-1-1").unwrap().as_deref(),
            Some(r#"{"version":1,"summary":"x"}"#)
        );
        assert!(write_stored(&store, "id-1-1", "not json").is_err());
        let names: Vec<_> = std::fs::read_dir(&store)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["id-1-1.json"]);
    }
}
