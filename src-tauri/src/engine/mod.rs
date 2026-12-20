//! Engine facade: a single dedicated worker thread owns every PDFium call
//! (PDFium is not thread-safe). Callers talk to it through a priority queue
//! of `Work` items carrying generation stamps; results come back via boxed
//! responder callbacks (the pdfr:// protocol hands its responder straight
//! in, so no extra waiting threads exist anywhere).
//!
//! The message-based boundary is deliberate: a future crash-isolated helper
//! process pool can replace the thread without changing any caller.

pub mod anchors;
pub mod annots;
pub mod artwork;
#[cfg(test)]
mod artwork_eval;
pub mod blanks;
#[cfg(test)]
mod blanks_eval;
pub mod bubbles;
pub mod carry;
pub mod citation;
pub mod compare;
#[cfg(test)]
mod compare_eval;
#[cfg(test)]
mod display_eval;
pub mod doctext;
pub mod figure_changes;
pub mod figures;
pub mod floats;
pub mod formal;
pub mod forms;
pub mod glyphs;
pub mod hovers;
pub mod invert;
pub mod layout_text;
pub mod links;
pub mod marks;
pub mod markup_export;
pub mod minimal_update;
pub mod ocr;
pub mod ocr_layer;
pub mod ocr_thread;
pub mod open_watch;
pub mod outline_gen;
pub mod pdfium_init;
pub mod picture;
pub mod place;
pub mod preview;
pub mod protect;
pub mod queue;
#[cfg(test)]
mod quote_eval;
pub mod reader_ocr;
pub mod reading_order;
#[cfg(test)]
mod reading_order_eval;
pub mod redact;
pub mod render;
pub mod sanitize;
pub mod save;
pub mod signature;
pub mod signing;
pub mod table_changes;
pub mod tagged;
pub mod text;
pub mod types;
pub mod vision;
pub mod worker;

use crate::cache::ByteLru;
use crate::errors::{AppError, AppResult};
use crate::library::chain::ChainShared;
use crate::library::lookup::{self, LookupCache};
use crate::library::ratelimit::HostLimiter;
use crate::library::store::PaperStore;
use crate::library::types::{PaperDto, PapernessDto};
use crate::library::{CitationResolver, LibraryEntry, LibraryState, LocalLibraryResolver};
use crate::search::gramindex::GramIndex;
use crate::search::{query_pages, SearchStore, TextLayoutCache};
use parking_lot::Mutex;
use queue::{GenerationMap, JobMeta, PrioQueue};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use types::*;

/// Whether online metadata lookup may run, and whom to identify as to the
/// polite pools (projects.md sec. 4). Set from the frontend's settings at startup
/// and on every change, like low memory; off until the user turns it on.
pub use crate::library::lookup::LookupSettings;

pub type RespondBytes = Box<dyn FnOnce(AppResult<Arc<Vec<u8>>>) + Send>;
pub type Respond<T> = Box<dyn FnOnce(AppResult<T>) + Send>;
/// Fired after any write to papers or projects, so every window refreshes.
pub type LibraryChangedCallback = Box<dyn Fn() + Send + Sync>;
/// Fired when an open document's file was rewritten by something else.
pub type DocumentChangedCallback = Box<dyn Fn(DocId) + Send + Sync>;
/// What the status bar shows of online lookups: whether any is running,
/// and for a batch how far it has got (`done` of `total`; both zero for a
/// single lookup or none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookupProgress {
    pub active: bool,
    pub done: u32,
    pub total: u32,
}

/// Fired with `active: true` when the first online lookup starts, with each
/// step of a batch, and with `active: false` when the last one ends: the
/// status bar's indicator that something is leaving the machine
/// (projects.md sec. 4).
pub type LookupActivityCallback = Box<dyn Fn(LookupProgress) + Send + Sync>;

pub enum Work {
    Open {
        path: String,
        password: Option<String>,
        respond: Respond<DocMetaDto>,
    },
    /// Open a document's file again beside it, and find the reader's
    /// `place` (page, fraction down it) in the new version.
    Reopen {
        doc: DocId,
        place: Option<(u32, f32)>,
        respond: Respond<ReopenedDto>,
    },
    /// An open file was written to: say so for each document it changed.
    CheckOpenFile {
        path: PathBuf,
    },
    Close {
        doc: DocId,
    },
    /// Marks which document is foreground for citation-hover bookkeeping,
    /// decoupled from Open/Close so opening a background tab never tears
    /// down another tab's hover session.
    SetActiveDocument {
        doc: Option<DocId>,
    },
    Sizes {
        doc: DocId,
        from: u32,
        count: u32,
        respond: Respond<PageSizesDto>,
    },
    Render {
        key: RenderKey,
        respond: RespondBytes,
    },
    TextLayout {
        doc: DocId,
        src: u32,
        respond: Respond<PageTextDto>,
    },
    /// The whole document as words (`doctext`), read a page at a time.
    DocText {
        doc: DocId,
        respond: Respond<Arc<doctext::DocText>>,
    },
    DocTextNext {
        doc: DocId,
    },
    PageLinks {
        doc: DocId,
        src: u32,
        respond: Respond<PageLinksDto>,
    },
    /// What is drawn at a place on a page, for comparing (`picture`).
    Picture {
        doc: DocId,
        src: u32,
        /// From the page's top-left corner.
        at: [f32; 4],
        along: Option<f32>,
        respond: Respond<Option<picture::Raster>>,
    },
    PageBubbles {
        doc: DocId,
        src: u32,
        respond: Respond<PageBubblesDto>,
    },
    /// The blanks a printed form draws on one page, for the Fill tool.
    PageBlanks {
        doc: DocId,
        src: u32,
        respond: Respond<PageBlanksDto>,
    },
    /// A page's glyphs and rules inside `rects` (top-left `[x, y, w, h]`;
    /// none means the whole page), laid out on the page's raster, for
    /// `document:layout` extensions.
    PageGlyphs {
        doc: DocId,
        src: u32,
        rects: Vec<[f32; 4]>,
        /// An equation's block (`rects[0]`), grown to everything attached.
        grow: bool,
        respond: Respond<glyphs::GlyphLayoutDto>,
    },
    /// A tagged page's `Formula` elements.
    MathTags {
        doc: DocId,
        src: u32,
        respond: Respond<Vec<glyphs::MathTagDto>>,
    },
    /// A page's display equations, cached per page on the document.
    EquationBlocks {
        doc: DocId,
        src: u32,
        respond: Respond<Vec<glyphs::EquationBlockDto>>,
    },
    PreviewRect {
        doc: DocId,
        src: u32,
        x: Option<f32>,
        y: Option<f32>,
        /// The link's own page and rectangle, for its words.
        from: Option<(u32, [f32; 4])>,
        respond: Respond<PreviewSpecDto>,
    },
    ResolveCitation {
        id: CitationIdDto,
        main_epoch: u64,
        respond: Respond<Option<ResolvedCitationDto>>,
    },
    /// The first page of a library file for the Projects screen, through the
    /// same document pool and in the same shape as a citation hover, so it
    /// costs what a hover costs.
    LibraryPreview {
        path: PathBuf,
        main_epoch: u64,
        respond: Respond<Option<ResolvedCitationDto>>,
    },
    /// Whether the open document looks like a paper, from its first page and
    /// Info dictionary. The reader asks before offering to file a PDF that is
    /// not in the library; a manual gets no offer.
    ClassifyDocument {
        doc: DocId,
        respond: Respond<PapernessDto>,
    },
    /// Scan one file just copied into the inbox, now, so the caller gets its
    /// paper back rather than waiting for the next idle scan to reach it.
    LibraryScanFile {
        path: PathBuf,
        respond: Respond<PaperDto>,
    },
    /// Read one file as the library scan would, without OCR, and answer
    /// with what it found; nothing is indexed or recorded. For checking the
    /// scan against metadata a registry settled (`metaeval`).
    LibraryScanEntry {
        path: PathBuf,
        app_data_dir: PathBuf,
        respond: Respond<LibraryEntry>,
    },
    /// Register a document as wanting text indexing. The worker runs exactly
    /// one indexing chain at a time (foreground document first), so opening
    /// many tabs at once cannot stampede the engine thread.
    StartIndexing {
        doc: DocId,
    },
    /// Extract the next unindexed page, then requeue itself (yields between
    /// pages so visible work always wins). `chain` identifies the scheduling
    /// run that issued it; orphaned chains are dropped on arrival.
    IndexNext {
        doc: DocId,
        chain: u64,
    },
    LibraryScanNext,
    /// One step of the library watcher's queue: files that went marked
    /// missing, one settled file scanned and reconciled. Idle; requeues
    /// itself until the queue is empty (`library::watch`).
    LibraryWatchNext,
    /// Extract one library document's full text to its sidecar. Runs at Idle,
    /// one document per job, so a background library index can never outrank
    /// a page the reader is looking at.
    LibraryTextNext,
    /// Read the identifiers one already-indexed document cites back out of
    /// its sidecar (projects.md sec. 8). Only for entries indexed before cites
    /// were extracted alongside the text; no PDFium, one entry per job.
    LibraryCitesNext,
    /// A page the OCR thread has read (`ocr_thread`), back on the worker:
    /// cached, and the library job that waited for it resumed. Idle.
    OcrDone {
        done: ocr_thread::OcrDone,
    },
    /// Send the next page of an open document that needs OCR to the OCR
    /// thread (`reader_ocr`). Idle; one page at a time.
    ReaderOcrNext,
    /// How far an open document's OCR has got.
    OcrStatus {
        doc: DocId,
        respond: Respond<reader_ocr::OcrStatusDto>,
    },
    MatchRects {
        doc: DocId,
        src: u32,
        start: u32,
        len: u32,
        respond: Respond<Vec<[f32; 4]>>,
    },
    /// Build a print-ready PDF at a throwaway path. Same materialization as
    /// Save, but the destination is never the document's own file.
    BuildPrintPdf {
        doc: DocId,
        plan: EditPlan,
        dest: PathBuf,
        respond: Respond<()>,
    },
    /// Write a markup export (`markup_export`): the source widened and
    /// annotated, its captured comment sheets placed and appended.
    MarkupExport {
        request: Box<markup_export::MarkupExportRequest>,
        sheets: Vec<Vec<u8>>,
        respond: Respond<markup_export::MarkupExportResult>,
    },
    /// A file's permanent identifier (trailer /ID[0], hex) and page count,
    /// when it has a usable one: the key markup is stored under.
    MarkupKey {
        path: String,
        respond: Respond<Option<(String, usize)>>,
    },
    Save {
        doc: DocId,
        plan: EditPlan,
        dest: PathBuf,
        /// Whether the output keeps, drops or replaces the source's
        /// password protection (`protect`).
        protect: protect::ProtectRequest,
        /// Rewrite a signed document if the plan needs to (a confirmed
        /// "Save a copy"); otherwise such a save fails with `AppError::Signed`.
        allow_signed_rewrite: bool,
        /// Write the OCR'd pages' recognized text into the output, as
        /// invisible text (`save`, "Save with Recognized Text").
        recognized_text: bool,
        respond: Respond<SaveResultDto>,
    },
    /// Check a permissions password against an open document; on success
    /// the session holds every right the file can grant.
    UnlockPermissions {
        doc: DocId,
        password: String,
        respond: Respond<protect::ProtectionDto>,
    },
    /// The bytes at `path` to sign for `doc`: refused when the document's
    /// own file is no longer the version that is open.
    SignSource {
        doc: DocId,
        path: PathBuf,
        respond: Respond<Vec<u8>>,
    },
    /// Write a certificate-signed copy of `doc` (signing/sign.rs) to `dest`,
    /// verified and atomically, closing the document first when `dest` is
    /// its own file. Answers the bytes written.
    WriteSigned {
        doc: DocId,
        bytes: Vec<u8>,
        dest: PathBuf,
        respond: Respond<u64>,
    },
    FormFields {
        doc: DocId,
        respond: Respond<FormDto>,
    },
    /// Fields proposed from every page's printed blanks, for Prepare form.
    FormProposals {
        doc: DocId,
        respond: Respond<Vec<ProposedFieldDto>>,
    },
    /// Search-and-redact: every match of a phrase or pattern
    /// (`redact::find`).
    FindRedactions {
        doc: DocId,
        query: redact::find::FindQuery,
        respond: Respond<Vec<redact::find::RedactMatchDto>>,
    },
    /// What hidden information the document carries (`sanitize::scan`).
    ScanHiddenInfo {
        doc: DocId,
        respond: Respond<sanitize::HiddenInfoDto>,
    },
    Outline {
        doc: DocId,
        respond: Respond<Vec<OutlineNodeDto>>,
    },
    /// Every source page's label ("iv", "12", "A-3"), or None for a page
    /// the document gives none.
    PageLabels {
        doc: DocId,
        respond: Respond<Vec<Option<String>>>,
    },
    /// One idle slice of generating an outline from the document's headings,
    /// for PDFs that ship none (`outline_gen`).
    GeneratedOutline {
        doc: DocId,
        respond: Respond<outline_gen::GeneratedOutlineDto>,
    },
    FormalEnvs {
        doc: DocId,
        respond: Respond<Vec<FormalEntryDto>>,
    },
    Figures {
        doc: DocId,
        respond: Respond<Vec<FigureDto>>,
    },
    Annotations {
        doc: DocId,
        respond: Respond<Vec<PageAnnotationsDto>>,
    },
    ImageSize {
        path: String,
        respond: Respond<[u32; 2]>,
    },
    /// A page's hover spans: cross-references, footnotes, contributed
    /// terms. Answered once the document's hover index is read.
    PageHovers {
        doc: DocId,
        src: u32,
        respond: Respond<hovers::PageHoversDto>,
    },
    /// The formal statements and numbered equations a document's hover
    /// index found. Answered once the index is read.
    DocStatements {
        doc: DocId,
        respond: Respond<Vec<hovers::StatementDto>>,
    },
    /// Read a few more pages of a document's hover index; requeues itself.
    HoverIndexNext {
        doc: DocId,
    },
    /// Terms an extension contributed for a document (`termProvider`).
    SetHoverTerms {
        doc: DocId,
        terms: Vec<hovers::terms::TermInput>,
        respond: Respond<u32>,
    },
    /// The crop a hover span previews: its region, an equation's widened to
    /// the display the page raster finds there.
    HoverPreview {
        doc: DocId,
        src: u32,
        kind: String,
        region: [f32; 4],
        mark: Option<[f32; 4]>,
        respond: Respond<PreviewSpecDto>,
    },
}

#[derive(Default)]
pub struct Metrics {
    pub rendered: AtomicU64,
    pub skipped_stale: AtomicU64,
    pub pages_indexed: AtomicU64,
}

pub type ProgressCallback = Box<dyn Fn(DocId, SearchStatusDto) + Send + Sync>;
/// An open document's OCR moved on: a page was read (`Some`), or the
/// status changed without one.
pub type OcrProgressCallback =
    Box<dyn Fn(DocId, &reader_ocr::OcrStatusDto, Option<u32>) + Send + Sync>;

pub struct CacheBudgets {
    pub pages: u64,
    pub thumbs: u64,
    pub previews: u64,
    pub search: u64,
    pub text_layouts: u64,
    pub links: u64,
    /// The largest file an open document is held in memory for.
    pub held_file: u64,
}

impl CacheBudgets {
    pub fn normal() -> Self {
        CacheBudgets {
            pages: 256 * 1024 * 1024,
            thumbs: 32 * 1024 * 1024,
            previews: 24 * 1024 * 1024,
            search: 64 * 1024 * 1024,
            text_layouts: 32 * 1024 * 1024,
            links: 8 * 1024 * 1024,
            held_file: 64 * 1024 * 1024,
        }
    }
    pub fn low_memory() -> Self {
        CacheBudgets {
            pages: 96 * 1024 * 1024,
            thumbs: 16 * 1024 * 1024,
            previews: 8 * 1024 * 1024,
            search: 32 * 1024 * 1024,
            text_layouts: 16 * 1024 * 1024,
            links: 4 * 1024 * 1024,
            held_file: 16 * 1024 * 1024,
        }
    }
}

pub struct EngineShared {
    pub queue: PrioQueue<Work>,
    pub gens: GenerationMap,
    /// Per-document render-cancel stamps. Bumped when queued render work is
    /// known to be pointless (the page it was for scrolled away); unlike
    /// `gens` this never invalidates a URL or a cache entry.
    pub cancels: GenerationMap,
    pub page_cache: Mutex<ByteLru<RenderKey>>,
    pub thumb_cache: Mutex<ByteLru<RenderKey>>,
    pub preview_cache: Mutex<ByteLru<RenderKey>>,
    pub search: Mutex<SearchStore>,
    pub text_layouts: Mutex<TextLayoutCache>,
    /// Whole documents as words, for comparing versions.
    pub doc_texts: Arc<Mutex<doctext::DocTexts>>,
    pub link_cache: Mutex<links::LinkCache>,
    /// `CacheBudgets::held_file`, for documents opened from now on.
    pub hold_limit: AtomicU64,
    pub library: Arc<Mutex<LibraryState>>,
    /// Papers, projects and memberships: `library.json`. One owner for every
    /// window, since every write goes through here.
    pub papers: Arc<Mutex<PaperStore>>,
    pub library_changed: Mutex<Option<LibraryChangedCallback>>,
    pub document_changed: Mutex<Option<DocumentChangedCallback>>,
    /// Watches the open documents, once started (`start_open_watch`).
    pub open_watch: Mutex<Option<open_watch::OpenWatch>>,
    /// Read live by every running chain, so turning lookup off stops them.
    pub lookup_settings: Arc<Mutex<LookupSettings>>,
    /// One client for every lookup; `reqwest::Client` is an `Arc` inside.
    pub http: reqwest::Client,
    /// Paces every lookup request per host, so no service sees a burst and
    /// a rate-limit answer pauses the queue rather than failing the lookup.
    pub limiter: Arc<HostLimiter>,
    /// What the lookup services answered, so a repeated lookup costs
    /// nothing. Saved to `app_data_dir` after every insert; disposable.
    pub lookup_cache: Arc<Mutex<LookupCache>>,
    /// Papers whose citation edges a background task is fetching, so a
    /// second batch does not queue them again.
    pub edges_in_flight: Arc<Mutex<std::collections::HashSet<CitationIdDto>>>,
    /// Every document's parsed reference list, as last read from its refs
    /// sidecar, so a citation query does not re-read them all. The text
    /// pass and the backfill forget a document when they rewrite it.
    pub refs_cache: Mutex<crate::library::references::RefsCache>,
    /// The reference provider extension's side of the engine: which one is
    /// active, and the opaque tokens its documents were handed out under.
    pub refs_provider: Mutex<crate::library::references::RefsProvider>,
    /// Where the scan index, the sidecars and the lookup cache live.
    pub app_data_dir: PathBuf,
    pub lookup_activity: LookupGauge,
    pub citation_resolver: Mutex<Option<Box<dyn CitationResolver>>>,
    pub metrics: Metrics,
    /// Changes only when the user-facing main document changes. Citation
    /// resolves capture it so queued stale hovers cannot open library PDFs.
    pub main_epoch: AtomicU64,
    pub progress: Mutex<Option<ProgressCallback>>,
    pub ocr_progress: Mutex<Option<OcrProgressCallback>>,
    /// Whether open documents' scanned pages are recognized (the
    /// "Recognize text in scanned PDFs" setting). Readings already cached
    /// are used either way.
    pub reader_ocr: AtomicBool,
    pub last_metrics: Mutex<EngineMetricsDto>,
    /// The inverted gram index over the library, once it has been built for
    /// the current set of documents. Absent means "search by scanning" - a
    /// slower answer, never a wrong one.
    pub gram_index: Mutex<Option<Arc<GramIndex>>>,
    /// Whether a rebuild is already under way, so a burst of queries against a
    /// stale library starts one build rather than one each.
    pub gram_building: AtomicBool,
    /// The library folder watcher, once started (`start_library_watch`).
    pub library_watch: Mutex<Option<crate::library::watch::WatchHandle>>,
    /// Whether a search for moved folders is under way (`find_moved_folders`).
    relocating: AtomicBool,
}

impl EngineShared {
    /// A render job is worthless if either its URL generation has been
    /// superseded or its work has been explicitly cancelled since submission.
    pub fn is_render_stale(&self, meta: &JobMeta) -> bool {
        self.gens.is_stale(meta) || self.cancels.is_stale_at(meta.doc, meta.epoch)
    }

    /// Wait for a document's text; true when its reading is to be started.
    fn want_doc_text(&self, doc: DocId, respond: Respond<Arc<doctext::DocText>>) -> bool {
        let ready = {
            let mut texts = self.doc_texts.lock();
            match texts.get(doc) {
                Some(text) => text,
                None => return texts.wait(doc, respond),
            }
        };
        respond(Ok(ready));
        false
    }

    /// Read a document's text again for whoever asks next. Those waiting for
    /// it now still get it.
    fn forget_doc_text(&self, doc: DocId) {
        let mut texts = self.doc_texts.lock();
        for respond in texts.remove(doc) {
            texts.wait(doc, respond);
        }
    }

    fn close_doc_text(&self, doc: DocId) {
        let waiting = self.doc_texts.lock().remove(doc);
        for respond in waiting {
            respond(Err(AppError::DocumentNotFound));
        }
    }

    /// Tell every window that papers or projects changed. Called after the
    /// write has reached the disk, never while the store is locked: the
    /// windows answer by reading it back.
    pub fn notify_library_changed(&self) {
        crate::library::health::bump_generation();
        if let Some(cb) = self.library_changed.lock().as_ref() {
            cb();
        }
    }

    /// Fold one scanned file into the paper records. Saves and notifies at
    /// most once a second across a scan; `finish_library_scan` settles the
    /// rest when the scan ends.
    pub fn reconcile_library_entry(&self, entry: &LibraryEntry) {
        let flushed = {
            let mut papers = self.papers.lock();
            papers.reconcile_file(entry);
            papers.flush(false)
        };
        self.after_flush(flushed);
    }

    /// The index is complete: every paper file the index does not list is
    /// missing, and everything unsaved goes to disk now.
    pub fn finish_library_scan(&self) {
        let present = self.library.lock().paths();
        let flushed = {
            let mut papers = self.papers.lock();
            papers.mark_missing(&present);
            papers.flush(true)
        };
        self.after_flush(flushed);
    }

    /// The library's folders changed: the resolver follows, a scan starts
    /// (or, with nothing to scan, the paper records settle now), text
    /// extraction picks up, and the watcher watches the new set.
    pub(crate) fn roots_changed(self: &Arc<Self>, should_scan: bool) {
        let enabled = !self.library.lock().scan_roots().is_empty();
        *self.citation_resolver.lock() = enabled.then(|| {
            Box::new(LocalLibraryResolver::new(Arc::clone(&self.library)))
                as Box<dyn CitationResolver>
        });
        let idle = |work: Work| {
            let meta = JobMeta {
                doc: 0,
                gen: self.gens.current(0),
                epoch: self.cancels.current(0),
            };
            self.queue.push(Priority::Idle, meta, work);
        };
        // The scan's end marks a removed folder's papers missing. With
        // nothing left to scan there is no end to wait for, so do it now.
        if should_scan {
            idle(Work::LibraryScanNext);
        } else {
            self.finish_library_scan();
        }
        idle(Work::LibraryTextNext);
        if let Some(watch) = self.library_watch.lock().as_ref() {
            watch.rearm();
        }
    }

    /// The folder that was `from` is at `to` now, in the library's folders,
    /// the items' file paths and the projects' folders alike; then a scan
    /// reattaches whatever moved within it. Whether anything changed.
    pub(crate) fn relocate_folder(self: &Arc<Self>, from: &Path, to: &Path) -> bool {
        let root = {
            let mut library = self.library.lock();
            library.relocate_root(from, to) || library.relocate_file(from, to)
        };
        let to = to.canonicalize().unwrap_or_else(|_| to.to_path_buf());
        let flushed = {
            let mut papers = self.papers.lock();
            let moved = papers.relocate_folder(from, &to);
            papers.flush(true).map(|saved| saved || moved)
        };
        let moved = matches!(flushed, Ok(true));
        self.after_flush(flushed);
        if root {
            self.roots_changed(true);
        }
        root || moved
    }

    /// Look for the library's folders, the projects' linked folders and
    /// the library's single files that are gone from where they were, on a thread of its own (it
    /// walks folders and may ask Spotlight), and follow each one found
    /// (`library::relocate`). One search at a time; a second call while
    /// one runs is dropped.
    pub fn find_moved_folders(self: &Arc<Self>) {
        if self.relocating.swap(true, Ordering::AcqRel) {
            return;
        }
        let shared = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("speedyf-relocate".into())
            .spawn(move || {
                let mut lost = shared.library.lock().lost_folders();
                for folder in shared.papers.lock().lost_project_folders() {
                    if !lost.iter().any(|root| folder.starts_with(root)) {
                        lost.push(folder);
                    }
                }
                for folder in lost {
                    let known = shared.papers.lock().known_files_under(&folder);
                    let Some(found) = crate::library::relocate::find_moved_folder(&folder, &known)
                    else {
                        continue;
                    };
                    log::info!(
                        "library folder {} moved to {}",
                        folder.display(),
                        found.display()
                    );
                    shared.relocate_folder(&folder, &found);
                }
                let files = shared.library.lock().lost_files();
                for file in files {
                    let fingerprint = shared.papers.lock().fingerprint_of(&file);
                    let Some(found) =
                        crate::library::relocate::find_moved_file(&file, fingerprint.as_deref())
                    else {
                        continue;
                    };
                    log::info!(
                        "library file {} moved to {}",
                        file.display(),
                        found.display()
                    );
                    shared.relocate_folder(&file, &found);
                }
                shared.relocating.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.relocating.store(false, Ordering::Release);
        }
    }

    pub(crate) fn after_flush(&self, flushed: AppResult<bool>) {
        match flushed {
            Ok(true) => self.notify_library_changed(),
            Ok(false) => {}
            Err(error) => log::warn!("cannot save the paper library: {error}"),
        }
    }
}

/// The watcher thread's view of the engine. Weak, so the thread never
/// keeps an engine alive; it stops once the engine is gone.
struct EngineWatchSink(std::sync::Weak<EngineShared>);

impl crate::library::watch::WatchSink for EngineWatchSink {
    fn roots(&self) -> Option<Vec<PathBuf>> {
        Some(self.0.upgrade()?.library.lock().scan_roots())
    }

    fn skip_dirs(&self) -> Vec<PathBuf> {
        let Some(shared) = self.0.upgrade() else {
            return Vec::new();
        };
        let data = PathBuf::from(shared.papers.lock().data_info().dir);
        let mut dirs = vec![shared.app_data_dir.clone(), data];
        dirs.extend(
            dirs.clone()
                .iter()
                .filter_map(|dir| dir.canonicalize().ok()),
        );
        dirs
    }

    fn deliver(&self, files: Vec<PathBuf>, gone: Vec<PathBuf>) {
        let Some(shared) = self.0.upgrade() else {
            return;
        };
        // A library folder or single file itself went: moved, most likely.
        // Look for it.
        let root_gone = {
            let roots = shared.library.lock().scan_roots();
            gone.iter()
                .any(|g| roots.iter().any(|root| root.starts_with(g)))
        };
        if root_gone {
            shared.find_moved_folders();
        }
        if shared.library.lock().queue_watched(files, gone) {
            shared.queue.push(
                Priority::Idle,
                JobMeta {
                    doc: 0,
                    gen: shared.gens.current(0),
                    epoch: shared.cancels.current(0),
                },
                Work::LibraryWatchNext,
            );
        }
    }

    fn known_stamps(&self) -> Option<std::collections::HashMap<PathBuf, (u64, u64)>> {
        let shared = self.0.upgrade()?;
        let library = shared.library.lock();
        (!library.is_scanning()).then(|| library.stamps())
    }
}

/// Lookups in flight, and the status-bar indicator that follows them. The
/// indicator follows the count's edges, not the lookups: a project batch and
/// a single lookup overlapping light it once and put it out once. A batch
/// reports its progress through [`LookupGauge::progress`] while it runs.
#[derive(Default)]
pub struct LookupGauge {
    in_flight: Mutex<u32>,
    callback: Mutex<Option<LookupActivityCallback>>,
}

impl LookupGauge {
    pub fn set_callback(&self, cb: LookupActivityCallback) {
        *self.callback.lock() = Some(cb);
    }

    /// Count a lookup as running until the returned guard drops. A guard
    /// drops on an early return and on an error alike, so the indicator can
    /// never stick on.
    pub fn start(&self) -> LookupActivity<'_> {
        self.begin();
        LookupActivity { gauge: self }
    }

    /// Where a batch has got to: `done` of `total` papers. Sent as is, with
    /// the indicator lit; `(0, 0)` says only that something is running.
    pub fn progress(&self, done: u32, total: u32) {
        self.emit(LookupProgress {
            active: true,
            done,
            total,
        });
    }

    fn begin(&self) {
        let mut in_flight = self.in_flight.lock();
        *in_flight += 1;
        if *in_flight == 1 {
            self.emit(LookupProgress {
                active: true,
                done: 0,
                total: 0,
            });
        }
    }

    fn end(&self) {
        let mut in_flight = self.in_flight.lock();
        *in_flight = in_flight.saturating_sub(1);
        if *in_flight == 0 {
            self.emit(LookupProgress::default());
        }
    }

    fn emit(&self, progress: LookupProgress) {
        if let Some(cb) = self.callback.lock().as_ref() {
            cb(progress);
        }
    }
}

/// One running lookup, counted while it lives. See `LookupGauge::start`.
pub struct LookupActivity<'a> {
    gauge: &'a LookupGauge,
}

impl Drop for LookupActivity<'_> {
    fn drop(&mut self) {
        self.gauge.end();
    }
}

/// The same, owning its engine handle, for a lookup that outlives the
/// command that started it - the citation edges fetched in the background
/// after a lookup has answered. See `EngineHandle::hold_lookup`.
pub struct OwnedLookupActivity {
    engine: EngineHandle,
}

impl Drop for OwnedLookupActivity {
    fn drop(&mut self) {
        self.engine.0.lookup_activity.end();
    }
}

#[derive(Clone)]
pub struct EngineHandle(pub Arc<EngineShared>);

impl EngineHandle {
    /// Every document in the library.
    pub fn library_entries(&self) -> Vec<LibraryEntry> {
        self.0.library.lock().all_entries()
    }

    /// Spawn the engine thread. `hints` are extra directories to search for
    /// the PDFium dynamic library (e.g. the Tauri resource dir).
    pub fn start(hints: Vec<PathBuf>, low_memory: bool, app_data_dir: Option<PathBuf>) -> Self {
        let budgets = if low_memory {
            CacheBudgets::low_memory()
        } else {
            CacheBudgets::normal()
        };
        let app_data_dir = app_data_dir.unwrap_or_else(|| {
            std::env::temp_dir().join(format!("speedyf-library-{}", std::process::id()))
        });
        let papers = Arc::new(Mutex::new(PaperStore::load(app_data_dir.clone())));
        let library = Arc::new(Mutex::new(LibraryState::load(app_data_dir.clone())));
        let lookup_cache = LookupCache::load(&app_data_dir);
        if !lookup_cache.is_empty() {
            log::debug!("{} cached metadata lookups", lookup_cache.len());
        }
        let resolver: Option<Box<dyn CitationResolver>> = (!library.lock().scan_roots().is_empty())
            .then(|| Box::new(LocalLibraryResolver::new(Arc::clone(&library))) as Box<_>);
        let shared = Arc::new(EngineShared {
            queue: PrioQueue::new(),
            gens: GenerationMap::default(),
            cancels: GenerationMap::default(),
            page_cache: Mutex::new(ByteLru::new(budgets.pages)),
            thumb_cache: Mutex::new(ByteLru::new(budgets.thumbs)),
            preview_cache: Mutex::new(ByteLru::new(budgets.previews)),
            search: Mutex::new(SearchStore::new(budgets.search)),
            text_layouts: Mutex::new(TextLayoutCache::new(budgets.text_layouts)),
            doc_texts: Default::default(),
            link_cache: Mutex::new(links::LinkCache::new(budgets.links)),
            hold_limit: AtomicU64::new(budgets.held_file),
            library,
            papers,
            library_changed: Mutex::new(None),
            document_changed: Mutex::new(None),
            open_watch: Mutex::new(None),
            lookup_settings: Arc::new(Mutex::new(LookupSettings::default())),
            http: lookup::client(),
            limiter: Arc::new(HostLimiter::new()),
            lookup_cache: Arc::new(Mutex::new(lookup_cache)),
            edges_in_flight: Arc::new(Mutex::new(std::collections::HashSet::new())),
            refs_cache: Mutex::new(Default::default()),
            refs_provider: Mutex::new(Default::default()),
            app_data_dir,
            lookup_activity: LookupGauge::default(),
            citation_resolver: Mutex::new(resolver),
            metrics: Metrics::default(),
            main_epoch: AtomicU64::new(0),
            progress: Mutex::new(None),
            ocr_progress: Mutex::new(None),
            reader_ocr: AtomicBool::new(true),
            last_metrics: Mutex::new(EngineMetricsDto::default()),
            gram_index: Mutex::new(None),
            gram_building: AtomicBool::new(false),
            library_watch: Mutex::new(None),
            relocating: AtomicBool::new(false),
        });
        let worker_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("speedyf-engine".into())
            .spawn(move || worker::run(worker_shared, hints))
            .expect("failed to spawn engine thread");
        let handle = EngineHandle(shared);
        // Unconditionally: with nothing to scan the job only reconciles the
        // paper records against the index, marking files missing whose
        // folder is gone, which no later scan would otherwise do.
        handle.submit(Priority::Idle, 0, Work::LibraryScanNext);
        // Text extraction resumes from wherever it stopped: the sidecars from
        // previous runs are still on disk, so this only picks up what is new.
        // The job also hands over to the cites backfill once nothing is left
        // to extract, so it is submitted when only that remains too.
        let (text_work, cites_work) = {
            let library = handle.0.library.lock();
            (library.has_text_work(), library.has_cites_work())
        };
        if text_work || cites_work {
            handle.submit(Priority::Idle, 0, Work::LibraryTextNext);
        }
        // Folders gone since last time may only have moved.
        handle.0.find_moved_folders();
        handle
    }

    pub fn submit(&self, prio: Priority, doc: DocId, work: Work) {
        let meta = JobMeta {
            doc,
            gen: self.0.gens.current(doc),
            epoch: self.0.cancels.current(doc),
        };
        self.0.queue.push(prio, meta, work);
    }

    /// Submit pinned to a caller-known generation (used by the protocol so a
    /// URL minted for gen N can never be satisfied by gen N+1 state).
    pub fn submit_at_gen(&self, prio: Priority, doc: DocId, gen: u64, work: Work) {
        let epoch = self.0.cancels.current(doc);
        self.0.queue.push(prio, JobMeta { doc, gen, epoch }, work);
    }

    /// Invalidate every outstanding URL for `doc` and flag its cached rasters
    /// as first-choice eviction victims. Reserved for changes that make the
    /// cached pixels themselves wrong - it forces the webview to re-fetch and
    /// re-decode every mounted image, so it is far from free. To merely
    /// abandon queued work, use `cancel_renders`.
    pub fn bump_generation(&self, doc: DocId) -> u64 {
        let g = self.0.gens.bump(doc);
        // Rasters at the superseded scale are now eviction candidates before
        // anything else. Only the page cache: thumbnails and hover previews
        // are rendered at their own fixed scales, so a viewer zoom never makes
        // them wrong, and sweeping them here just evicted work the sidebar was
        // about to ask for again.
        self.0.page_cache.lock().mark_stale(|k| k.doc == doc);
        g
    }

    /// Abandon queued and in-flight render work for `doc`. Cached rasters and
    /// already-minted URLs stay valid, so this costs nothing to recover from:
    /// anything still on screen is served straight from cache.
    pub fn cancel_renders(&self, doc: DocId) {
        self.0.cancels.bump(doc);
    }

    pub fn current_generation(&self, doc: DocId) -> u64 {
        self.0.gens.current(doc)
    }

    pub fn main_epoch(&self) -> u64 {
        self.0.main_epoch.load(Ordering::Acquire)
    }

    pub fn cached_render(&self, key: &RenderKey) -> Option<Arc<Vec<u8>>> {
        let cache = match key.kind {
            RenderKind::Thumb => &self.0.thumb_cache,
            RenderKind::Preview => &self.0.preview_cache,
            _ => &self.0.page_cache,
        };
        cache.lock().get(key)
    }

    pub fn set_progress_callback(&self, cb: ProgressCallback) {
        *self.0.progress.lock() = Some(cb);
    }

    pub fn set_ocr_progress_callback(&self, cb: OcrProgressCallback) {
        *self.0.ocr_progress.lock() = Some(cb);
    }

    /// Turn recognizing open documents' scanned pages on or off. Turning it
    /// on picks up the pages found meanwhile.
    pub fn set_reader_ocr(&self, enabled: bool) {
        let was = self.0.reader_ocr.swap(enabled, Ordering::AcqRel);
        if enabled && !was {
            self.submit(Priority::Idle, 0, Work::ReaderOcrNext);
        }
    }

    pub fn set_library_changed_callback(&self, cb: LibraryChangedCallback) {
        *self.0.library_changed.lock() = Some(cb);
    }

    pub fn set_lookup_activity_callback(&self, cb: LookupActivityCallback) {
        self.0.lookup_activity.set_callback(cb);
    }

    /// Count a lookup as running until the returned guard drops, for work
    /// that runs on after its command has answered.
    pub fn hold_lookup(&self) -> OwnedLookupActivity {
        self.0.lookup_activity.begin();
        OwnedLookupActivity {
            engine: self.clone(),
        }
    }

    /// The lookup settings as last set, for a request about to be built.
    pub fn lookup_settings(&self) -> LookupSettings {
        self.0.lookup_settings.lock().clone()
    }

    /// What a lookup chain shares with the engine.
    pub fn chain_shared(&self) -> ChainShared {
        ChainShared {
            client: self.0.http.clone(),
            limiter: Arc::clone(&self.0.limiter),
            settings: Arc::clone(&self.0.lookup_settings),
            cache: Arc::clone(&self.0.lookup_cache),
            cache_dir: self.0.app_data_dir.clone(),
            edges_in_flight: Arc::clone(&self.0.edges_in_flight),
        }
    }

    pub fn set_lookup_settings(&self, enabled: bool, contact: String, s2_key: String) {
        *self.0.lookup_settings.lock() = LookupSettings {
            enabled,
            contact: contact.trim().to_owned(),
            s2_key: s2_key.trim().to_owned(),
        };
    }

    pub fn set_low_memory(&self, low: bool) {
        let budgets = if low {
            CacheBudgets::low_memory()
        } else {
            CacheBudgets::normal()
        };
        self.0.page_cache.lock().set_budget(budgets.pages);
        self.0.thumb_cache.lock().set_budget(budgets.thumbs);
        self.0.preview_cache.lock().set_budget(budgets.previews);
        self.0.search.lock().set_budget(budgets.search);
        self.0.text_layouts.lock().set_budget(budgets.text_layouts);
        self.0.link_cache.lock().set_budget(budgets.links);
        self.0
            .hold_limit
            .store(budgets.held_file, Ordering::Relaxed);
    }

    pub fn metrics_snapshot(&self) -> EngineMetricsDto {
        let mut snapshot = self.0.last_metrics.lock().clone();
        snapshot.rendered = self.0.metrics.rendered.load(Ordering::Relaxed);
        snapshot.skipped_stale = self.0.metrics.skipped_stale.load(Ordering::Relaxed);
        snapshot.pages_indexed = self.0.metrics.pages_indexed.load(Ordering::Relaxed);
        snapshot.queue_depth = self.0.queue.len() as u64;

        // Diagnostics must never make an interactive render/search wait. Keep
        // the last complete cache sample if any cache is currently busy.
        if let (
            Some(page_cache),
            Some(thumb_cache),
            Some(preview_cache),
            Some(search),
            Some(text_layouts),
        ) = (
            self.0.page_cache.try_lock(),
            self.0.thumb_cache.try_lock(),
            self.0.preview_cache.try_lock(),
            self.0.search.try_lock(),
            self.0.text_layouts.try_lock(),
        ) {
            snapshot.cache_hits = page_cache.hits + thumb_cache.hits + preview_cache.hits;
            snapshot.cache_lookups =
                page_cache.lookups + thumb_cache.lookups + preview_cache.lookups;
            snapshot.page_cache_bytes = page_cache.used();
            snapshot.page_cache_budget = page_cache.budget();
            snapshot.thumb_cache_bytes = thumb_cache.used();
            snapshot.thumb_cache_budget = thumb_cache.budget();
            snapshot.preview_cache_bytes = preview_cache.used();
            snapshot.preview_cache_budget = preview_cache.budget();
            snapshot.text_bytes = search.used() + text_layouts.used();
            snapshot.text_budget = search.budget() + text_layouts.budget();
            *self.0.last_metrics.lock() = snapshot.clone();
        }
        snapshot
    }

    /// Add a folder to the library, or remove one.
    pub fn change_library_root(&self, path: String, add: bool) -> AppResult<()> {
        let path = PathBuf::from(path);
        let should_scan = {
            let mut library = self.0.library.lock();
            if add {
                library.add_root(path)?
            } else {
                library.remove_root(&path)?
            }
        };
        self.0.roots_changed(should_scan);
        Ok(())
    }

    /// The user says where a library folder that went missing is now.
    pub fn relocate_library_root(&self, from: String, to: String) -> AppResult<()> {
        let to = PathBuf::from(to);
        if !to.is_dir() {
            return Err(AppError::Io(format!("not a folder: {}", to.display())));
        }
        if !self.0.relocate_folder(Path::new(&from), &to) {
            return Err(AppError::Internal(format!(
                "{from} is not a library folder"
            )));
        }
        Ok(())
    }

    /// Keep one PDF in the library where it is (`LibraryState::add_file`):
    /// watched from now on, with the resolver on if this is the library's
    /// first file. Answers with its canonical path, for the caller to scan.
    pub fn add_library_file(&self, path: &Path) -> AppResult<PathBuf> {
        let file = self.0.library.lock().add_file(path)?;
        let mut resolver = self.0.citation_resolver.lock();
        if resolver.is_none() {
            *resolver = Some(Box::new(LocalLibraryResolver::new(Arc::clone(
                &self.0.library,
            ))));
        }
        drop(resolver);
        if let Some(watch) = self.0.library_watch.lock().as_ref() {
            watch.rearm();
        }
        Ok(file)
    }

    /// Watch the files of open documents, calling `changed` for a document
    /// something else has rewritten. Once per engine.
    pub fn start_open_watch(&self, changed: DocumentChangedCallback) {
        *self.0.document_changed.lock() = Some(changed);
        let mut slot = self.0.open_watch.lock();
        if slot.is_none() {
            // Weak, so the thread never keeps an engine alive.
            let shared = Arc::downgrade(&self.0);
            *slot = Some(open_watch::spawn(move |path| {
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                shared.queue.push(
                    Priority::VisiblePage,
                    JobMeta {
                        doc: 0,
                        gen: shared.gens.current(0),
                        epoch: shared.cancels.current(0),
                    },
                    Work::CheckOpenFile { path },
                );
            }));
        }
    }

    /// Watch the library roots for PDFs that arrive, change, move or go
    /// while the app runs (`library::watch`), with a stat-only pass every
    /// 10 minutes for whatever the watcher misses. Once per engine.
    pub fn start_library_watch(&self) {
        let mut slot = self.0.library_watch.lock();
        if slot.is_none() {
            *slot = Some(crate::library::watch::spawn(
                EngineWatchSink(Arc::downgrade(&self.0)),
                Default::default(),
            ));
        }
    }

    /// Search every indexed document in the library, or, with `project_id`,
    /// only the files of that project's papers (`search_scope`).
    ///
    /// Off the engine thread entirely - it reads sidecars, never PDFium - so a
    /// query cannot stall rendering however large the library is.
    pub fn library_search(
        &self,
        query: &str,
        case_sensitive: bool,
        project_id: Option<&str>,
        per_document_limit: usize,
        document_limit: usize,
    ) -> LibrarySearchDto {
        let scope = search_scope(&self.0.papers.lock(), project_id);
        let (app_data_dir, documents) = {
            let library = self.0.library.lock();
            (
                library.app_data_dir(),
                library
                    .all_entries()
                    .into_iter()
                    .filter(|entry| entry.text_indexed)
                    .map(|entry| crate::search::librarytext::LibraryDocument {
                        path: entry.path,
                        title: entry.title,
                        mtime_ms: entry.mtime_ms,
                        size: entry.size,
                    })
                    .collect::<Vec<_>>(),
            )
        };
        // The index describes the whole library; a scope narrows the
        // documents it is asked about, never the set it is built for, so
        // switching scope does not invalidate it.
        let index = self.gram_index_for(&app_data_dir, &documents);
        let documents = in_scope(documents, scope.as_ref());
        let (documents, truncated) = crate::search::librarytext::search_library(
            &app_data_dir,
            &documents,
            index.as_deref(),
            query,
            case_sensitive,
            per_document_limit,
            document_limit,
        );
        LibrarySearchDto {
            documents,
            truncated,
        }
    }

    /// The gram index for this exact set of documents, if one is ready.
    ///
    /// A stale or missing index is rebuilt in the background rather than
    /// waited for: the query in hand is answered by scanning - the same answer,
    /// just slower - and the one after it gets the index. Building blocks on
    /// reading the library's whole folded text, which is not something a
    /// keystroke should wait on.
    fn gram_index_for(
        &self,
        app_data_dir: &std::path::Path,
        documents: &[crate::search::librarytext::LibraryDocument],
    ) -> Option<Arc<GramIndex>> {
        use crate::search::librarytext;

        let signature = librarytext::library_signature(documents);
        if let Some(index) = self.0.gram_index.lock().as_ref() {
            if index.signature() == signature {
                return Some(Arc::clone(index));
            }
        }
        // Not in memory, but a previous run may have left one on disk that
        // still describes this library.
        if let Some(index) = librarytext::load_gram_index(app_data_dir, signature) {
            let index = Arc::new(index);
            *self.0.gram_index.lock() = Some(Arc::clone(&index));
            return Some(index);
        }

        // Genuinely stale. Not worth building yet if the background text pass
        // is still running: every document it finishes changes the document
        // set, so an index built now would be stale before it was written.
        let status = self.0.library.lock().status();
        if status.scanning || status.text_indexed < status.text_total {
            return None;
        }

        // Start one rebuild, not one per query in a burst.
        if self
            .0
            .gram_building
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let shared = Arc::clone(&self.0);
            let app_data_dir = app_data_dir.to_path_buf();
            let fingerprints: Vec<_> = documents
                .iter()
                .map(|document| librarytext::LibraryDocument {
                    path: document.path.clone(),
                    title: None,
                    mtime_ms: document.mtime_ms,
                    size: document.size,
                })
                .collect();
            std::thread::spawn(move || {
                let index = librarytext::build_gram_index(&app_data_dir, &fingerprints);
                librarytext::save_gram_index(&app_data_dir, &index);
                *shared.gram_index.lock() = Some(Arc::new(index));
                shared.gram_building.store(false, Ordering::Release);
            });
        }
        None
    }

    pub fn library_status(&self) -> LibraryStatusDto {
        self.0.library.lock().status()
    }

    /// Query the pages currently present in the incremental search index.
    /// This is intentionally non-blocking: callers decide how aggressively
    /// to schedule extraction and can surface partial results immediately.
    pub fn search_indexed(
        &self,
        doc: DocId,
        query: &str,
        case_sensitive: bool,
        per_page_limit: usize,
        global_limit: usize,
    ) -> SearchQueryDto {
        // Clone cheap Arc entries, release the store mutex, then scan. This
        // prevents a broad query from blocking the background indexer.
        let pages = self.0.search.lock().snapshot(doc);
        query_pages(&pages, query, case_sensitive, per_page_limit, global_limit)
    }

    /// Submit work and await its callback without occupying the IPC caller.
    ///
    /// Tauri's synchronous command wrapper runs inline on the native IPC
    /// callback. Blocking that callback on PDFium can deadlock WebKit's main
    /// event loop when several page resources arrive together. A bounded
    /// async channel keeps the single-owner engine design while yielding the
    /// caller until the worker invokes the response closure.
    pub async fn call_async<T: Send + 'static>(
        &self,
        prio: Priority,
        doc: DocId,
        make: impl FnOnce(Respond<T>) -> Work + Send + 'static,
    ) -> AppResult<T> {
        let (tx, mut rx) = tauri::async_runtime::channel::<AppResult<T>>(1);
        let work = make(Box::new(move |result| {
            // There is exactly one response and one channel slot, so this
            // never waits on the PDFium owner thread. Failure only means the
            // invoking webview has already abandoned the request.
            let _ = tx.try_send(result);
        }));
        self.submit(prio, doc, work);
        rx.recv().await.ok_or(AppError::EngineUnavailable)?
    }

    /// Blocking adapter for the standalone benchmark runner only. UI command
    /// handlers must use `call_async()` so the native event loop never waits
    /// for the engine thread.
    pub fn call_blocking<T: Send + 'static>(
        &self,
        prio: Priority,
        doc: DocId,
        make: impl FnOnce(Respond<T>) -> Work,
    ) -> AppResult<T> {
        let (tx, rx) = crossbeam_channel::bounded::<AppResult<T>>(1);
        let work = make(Box::new(move |r| {
            let _ = tx.send(r);
        }));
        self.submit(prio, doc, work);
        rx.recv().map_err(|_| AppError::EngineUnavailable)?
    }
}

/// The files a library search may read: `None` for the whole library, or
/// the files on disk of the project's papers. An unknown project - deleted
/// while its scope was still selected - scopes to nothing rather than
/// widening to everything.
fn search_scope(
    papers: &PaperStore,
    project_id: Option<&str>,
) -> Option<std::collections::HashSet<PathBuf>> {
    project_id.map(|id| papers.project_files(id).unwrap_or_default())
}

/// `documents` narrowed to `scope`, order kept.
fn in_scope(
    documents: Vec<crate::search::librarytext::LibraryDocument>,
    scope: Option<&std::collections::HashSet<PathBuf>>,
) -> Vec<crate::search::librarytext::LibraryDocument> {
    match scope {
        None => documents,
        Some(scope) => documents
            .into_iter()
            .filter(|document| scope.contains(&document.path))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(path: &str) -> crate::search::librarytext::LibraryDocument {
        crate::search::librarytext::LibraryDocument {
            path: PathBuf::from(path),
            title: None,
            mtime_ms: 1,
            size: 1,
        }
    }

    fn paths(documents: &[crate::search::librarytext::LibraryDocument]) -> Vec<&str> {
        documents
            .iter()
            .map(|document| document.path.to_str().unwrap())
            .collect()
    }

    /// Membership itself is `PaperStore::project_files`'s, tested there;
    /// here, that a scope narrows the documents and an unknown project
    /// narrows them to nothing.
    #[test]
    fn a_project_scope_searches_its_members_files_only() {
        let library = || {
            vec![
                document("/lib/outsider.pdf"),
                document("/lib/member.pdf"),
                document("/lib/unfiled.pdf"),
            ]
        };
        let dir = tempfile::tempdir().expect("dir");
        let mut papers = PaperStore::load(dir.path().to_path_buf());

        let everything = search_scope(&papers, None);
        assert!(everything.is_none());
        assert_eq!(paths(&in_scope(library(), everything.as_ref())).len(), 3);

        let project = papers.create_project("Thesis").unwrap().id;
        let empty = search_scope(&papers, Some(&project));
        assert!(in_scope(library(), empty.as_ref()).is_empty(), "no members");

        let members: std::collections::HashSet<PathBuf> =
            [PathBuf::from("/lib/member.pdf")].into_iter().collect();
        assert_eq!(
            paths(&in_scope(library(), Some(&members))),
            vec!["/lib/member.pdf"]
        );

        let unknown = search_scope(&papers, Some("no-such-project"));
        assert_eq!(unknown, Some(Default::default()));
        assert!(in_scope(library(), unknown.as_ref()).is_empty());
    }

    /// A gauge whose callback appends to a shared log.
    fn gauge_with_log() -> (LookupGauge, Arc<Mutex<Vec<LookupProgress>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let gauge = LookupGauge::default();
        let sink = Arc::clone(&log);
        gauge.set_callback(Box::new(move |progress| sink.lock().push(progress)));
        (gauge, log)
    }

    fn on() -> LookupProgress {
        LookupProgress {
            active: true,
            done: 0,
            total: 0,
        }
    }

    fn off() -> LookupProgress {
        LookupProgress::default()
    }

    fn at(done: u32, total: u32) -> LookupProgress {
        LookupProgress {
            active: true,
            done,
            total,
        }
    }

    #[test]
    fn the_indicator_follows_the_first_start_and_the_last_end() {
        let (gauge, log) = gauge_with_log();
        {
            let _one = gauge.start();
            assert_eq!(*log.lock(), vec![on()], "0 → 1 lights it");
        }
        assert_eq!(*log.lock(), vec![on(), off()], "1 → 0 puts it out");
    }

    #[test]
    fn overlapping_lookups_emit_once_each_way() {
        let (gauge, log) = gauge_with_log();
        let outer = gauge.start();
        let inner = gauge.start();
        assert_eq!(*log.lock(), vec![on()], "a second start is silent");
        drop(inner);
        assert_eq!(*log.lock(), vec![on()], "still one running");
        drop(outer);
        assert_eq!(*log.lock(), vec![on(), off()]);
        // And it can go round again.
        drop(gauge.start());
        assert_eq!(*log.lock(), vec![on(), off(), on(), off()]);
    }

    #[test]
    fn a_batch_reports_each_step_between_the_edges() {
        let (gauge, log) = gauge_with_log();
        let batch = gauge.start();
        let total = 3;
        gauge.progress(0, total);
        for done in 1..=total {
            gauge.progress(done, total);
        }
        // The edge phase after the papers: lit, no count.
        gauge.progress(0, 0);
        drop(batch);
        assert_eq!(
            *log.lock(),
            vec![on(), at(0, 3), at(1, 3), at(2, 3), at(3, 3), on(), off()]
        );
        assert_eq!(
            log.lock().iter().filter(|p| p.total > 0).count(),
            4,
            "one report per step plus the start"
        );
    }

    #[test]
    fn a_gauge_without_a_callback_still_counts() {
        let gauge = LookupGauge::default();
        let first = gauge.start();
        assert_eq!(*gauge.in_flight.lock(), 1);
        drop(first);
        assert_eq!(*gauge.in_flight.lock(), 0);
    }
}
