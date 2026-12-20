/**
 * Typed transport to the Rust engine. This is the ONLY module that talks to
 * Tauri invoke/events, so the rest of the app depends on `EngineApi` and can
 * be pointed at a different backend (or a mock) without touching features.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  AnchorPlace,
  Blank,
  Bubble,
  CitationId,
  Comparison,
  DocMeta,
  Figure,
  FormDataField,
  FormInfo,
  FormalEntry,
  GeneratedOutline,
  LibrarySearchResult,
  LibraryStatus,
  OutlineNode,
  PageAnnotations,
  PageBlanks,
  PageBubbles,
  PageLinks,
  PageTextLayout,
  PlacedAnchor,
  PreviewSpec,
  PrintJob,
  PrintOption,
  Printer,
  ProposedField,
  ProtectRequest,
  ProtectionInfo,
  ResolvedCitation,
  SaveResult,
  SearchQueryResult,
} from '../../types/engine';
import type { SignatureReport } from '../../features/signatures/types';
import type {
  BundleReport,
  CitationLinks,
  CoCitedWork,
  DuplicateGroup,
  Graph,
  HealthGroup,
  BibtexOptions,
  LibraryBackup,
  LibraryCounts,
  LibraryDataInfo,
  LibraryUndoState,
  LookupBatch,
  LookupCandidate,
  LookupMode,
  LookupResult,
  MetaPatch,
  MissingWork,
  Paper,
  PaperFilter,
  PaperList,
  PaperRow,
  Paperness,
  PersonItems,
  Project,
  ItemSuggestion,
  ProjectSuggestion,
  RelatedItem,
} from '../../types/engine';
import type { EditPlan } from '../../features/document/documentStore';
import type { FindQuery, HiddenInfo, RedactMatch } from '../../features/protect/types';

/** What the status bar shows while lookups run: whether any is in flight,
 * and for a batch, how far along it is (both 0 for a single lookup). */
export interface LookupActivity {
  active: boolean;
  done: number;
  total: number;
}

/** A graph around one item across the whole library: what it cites and what
 * cites it, `depth` steps out (1 or 2). Overrides the project. */
export interface GraphFocus {
  paperId: string;
  depth: 1 | 2;
}

export interface SearchProgress {
  docId: number;
  indexed: number;
  total: number;
  truncated: boolean;
}

/** How far an open document's OCR has got (macOS only; elsewhere nothing
 * is ever recognized). */
/** Another version of a document, as a file. */
export interface KnownVersion {
  path: string;
  name: string;
  /** it came after the document asked about */
  newer: boolean;
}

export interface OcrStatus {
  /** pages that needed OCR and have been read, or could not be */
  done: number;
  /** pages found so far that need OCR */
  total: number;
  /** pages whose text now comes from OCR */
  pages: number[];
}

/** One step of an open document's OCR: `page` was just recognized, or
 * null when only the counts changed. */
export interface OcrProgress {
  docId: number;
  done: number;
  total: number;
  page: number | null;
  /** how many pages have recognized text */
  recognized: number;
}

export interface EngineMetrics {
  rendered: number;
  skippedStale: number;
  cacheHits: number;
  cacheLookups: number;
  pageCacheBytes: number;
  pageCacheBudget: number;
  thumbCacheBytes: number;
  thumbCacheBudget: number;
  previewCacheBytes: number;
  previewCacheBudget: number;
  textBytes: number;
  textBudget: number;
  pagesIndexed: number;
  queueDepth: number;
}

export interface EngineApi {
  open(path: string, password?: string): Promise<DocMeta>;
  /** Opens a document's file again after something else rewrote it. The old
   * one stays open for the caller to close. `place` is where the reader is:
   * page in the file, and how far down it; it comes back as where that text
   * is now, or null when it is gone. */
  reopenDocument(
    docId: number,
    place: [number, number] | null
  ): Promise<{ meta: DocMeta; place: [number, number] | null }>;
  /** What changed from one open document to another. */
  compareDocuments(oldDocId: number, newDocId: number): Promise<Comparison>;
  /** Another version of an open document, among those opened before and those
   * in the library; null when none is known. */
  findVersion(docId: number, path: string): Promise<KnownVersion | null>;
  /** What each anchor is known by in the document it was made on; null when
   * there is no text to know it by. */
  describeAnchors(docId: number, anchors: PlacedAnchor[]): Promise<(AnchorPlace | null)[]>;
  /** Each anchor's place in another version of its document, or null when
   * that is not clear. */
  placeAnchors(docId: number, anchors: PlacedAnchor[]): Promise<(PlacedAnchor | null)[]>;
  close(docId: number): Promise<void>;
  /** Marks which doc is foreground for citation-hover bookkeeping; opening a
   * background tab does not implicitly change this. */
  setActiveDocument(docId: number | null): Promise<void>;
  /** Plain filesystem stat (not a PDFium operation) for the home screen's
   * recent-files list. */
  fileMetadata(path: string): Promise<{ sizeBytes: number; modifiedMs: number }>;
  requestPageSizes(
    docId: number,
    from: number,
    count: number
  ): Promise<{ from: number; sizes: [number, number, number, number, number][] }>;
  getTextLayout(docId: number, src: number): Promise<PageTextLayout>;
  getPageLinks(docId: number, src: number): Promise<PageLinks>;
  /** Bubbles and checkboxes the page draws as glyphs rather than declares as
   * form fields, for the shading tool. */
  getPageBubbles(docId: number, src: number): Promise<Bubble[]>;
  /** The blanks a printed form draws on a page (rules, empty boxes, cells,
   * comb rows), in reading order, for the Fill tool. */
  getPageBlanks(docId: number, src: number): Promise<Blank[]>;
  /** The crop a link's destination previews. `from` - the link's own page
   * and rectangle - lets the engine read the link's words ("Theorem 2",
   * "[12]") for a destination that is only a page or that many links
   * share. */
  getPreviewRect(
    docId: number,
    src: number,
    x: number | null,
    y: number | null,
    from?: { src: number; rect: [number, number, number, number] }
  ): Promise<PreviewSpec>;
  resolveCitation(id: CitationId): Promise<ResolvedCitation | null>;
  /** Adds a folder to the library, or removes one. */
  changeLibraryRoot(path: string, add: boolean): Promise<void>;
  /** Says where a library folder that went missing is now. */
  relocateLibraryRoot(from: string, to: string): Promise<void>;
  /** Searches every document whose text has been indexed — or, with a
   * project id, only the files of that project's papers. */
  librarySearch(
    query: string,
    caseSensitive: boolean,
    projectId?: string | null
  ): Promise<LibrarySearchResult>;
  libraryStatus(): Promise<LibraryStatus>;
  startIndexing(docId: number): Promise<void>;
  searchQuery(docId: number, query: string, caseSensitive: boolean): Promise<SearchQueryResult>;
  getMatchRects(
    docId: number,
    src: number,
    start: number,
    len: number
  ): Promise<[number, number, number, number][]>;
  /** `protect` defaults to keeping whatever protection the source has. */
  /** `allowSignedRewrite`: a "Save a copy" the user confirmed, which may
   * rewrite a signed document and break its signatures. Without it such a
   * save fails with the `signed` error code. */
  saveDocument(
    docId: number,
    plan: EditPlan,
    destPath: string,
    protect?: ProtectRequest,
    allowSignedRewrite?: boolean,
    /** write the OCR'd pages' text in as invisible text */
    recognizedText?: boolean
  ): Promise<SaveResult>;
  /** Check a permissions password; rejects with code `password` when wrong. */
  unlockPermissions(docId: number, password: string): Promise<ProtectionInfo>;
  /** Every digital signature in the PDF at `path`, checked offline. */
  checkSignatures(path: string): Promise<SignatureReport[]>;
  getFormFields(docId: number): Promise<FormInfo>;
  /** Fields proposed from every page's printed blanks (Prepare form). */
  getFormProposals(docId: number): Promise<ProposedField[]>;
  /** Write form values as FDF, XFDF, JSON or CSV, by the path's extension. */
  exportFormData(path: string, pdfName: string, fields: FormDataField[]): Promise<void>;
  importFormData(path: string): Promise<FormDataField[]>;
  /** Search-and-redact: every match of a phrase or pattern. */
  findRedactions(docId: number, query: FindQuery): Promise<RedactMatch[]>;
  /** What hidden information the document carries. */
  scanHiddenInfo(docId: number): Promise<HiddenInfo>;
  getOutline(docId: number): Promise<OutlineNode[]>;
  /** Each source page's label ("iv", "12"), or null where there is none. */
  getPageLabels(docId: number): Promise<(string | null)[]>;
  /** One idle slice of generating an outline from the page headings; call
   * again until `done`. */
  getGeneratedOutline(docId: number): Promise<GeneratedOutline>;
  /** Annotations already in the file, so they can be edited rather than
   * merely looked at. */
  getAnnotations(docId: number): Promise<PageAnnotations[]>;
  getFormalEnvs(docId: number): Promise<FormalEntry[]>;
  getFigures(docId: number): Promise<Figure[]>;
  imageSize(path: string): Promise<[number, number]>;
  metrics(): Promise<EngineMetrics>;
  setLowMemory(enabled: boolean): Promise<void>;
  /** The "Recognize text in scanned PDFs" setting. */
  setReaderOcr(enabled: boolean): Promise<void>;
  getOcrStatus(docId: number): Promise<OcrStatus>;
  onOcrProgress(cb: (p: OcrProgress) => void): Promise<() => void>;
  /** Invalidates every outstanding render URL for the document and flags its
   * cached rasters for eviction. Only for changes that make cached pixels
   * wrong — it forces the webview to re-decode every mounted image. */
  bumpGeneration(docId: number): Promise<number>;
  /** Drops queued render work without invalidating URLs or caches. */
  cancelRenders(docId: number): Promise<void>;
  /** Opens a document link in the user's browser. Rejects anything outside
   * the engine's scheme allowlist, whatever the frontend passed. */
  openExternalUrl(url: string): Promise<void>;
  /** Writes the document, including unsaved edits, to a temp file for
   * printing and returns its path. The user's own file is untouched. */
  buildPrintPdf(docId: number, plan: EditPlan): Promise<string>;
  /** Deletes a prepared print job. Refuses any path the engine did not make. */
  discardPrintPdf(path: string): Promise<void>;
  /** Saves a prepared print job where the user chose — "print to PDF". */
  exportPrintPdf(path: string, destPath: string): Promise<void>;
  listPrinters(): Promise<Printer[]>;
  printerOptions(printer: string): Promise<PrintOption[]>;
  /** Hands a prepared job to the printer. Re-validates every field. */
  submitPrint(job: PrintJob, path: string): Promise<void>;
  onSearchProgress(cb: (p: SearchProgress) => void): Promise<() => void>;

  /* ---- projects and paper records (see projects.md) ---- */
  libraryPapers(filter: PaperFilter): Promise<PaperList>;
  libraryCounts(): Promise<LibraryCounts>;
  libraryPaper(id: string): Promise<Paper>;
  /** A person and their items, for "Items by ...". */
  libraryPerson(id: string): Promise<PersonItems>;
  /** The paper whose file is at this path, or null when the path is not in
   * the library. */
  libraryPaperForPath(path: string): Promise<Paper | null>;
  libraryUpdatePaper(id: string, patch: MetaPatch): Promise<Paper>;
  libraryProjects(): Promise<Project[]>;
  libraryCreateProject(name: string): Promise<Project>;
  libraryRenameProject(id: string, name: string): Promise<void>;
  libraryDeleteProject(id: string): Promise<void>;
  libraryReorderProjects(ids: string[]): Promise<void>;
  librarySetMembership(paperId: string, projectId: string, member: boolean): Promise<void>;
  /** Opens the paper's first file as a library document for a first-page
   * render; the same shape a citation hover gets. Null when every file is
   * missing. */
  libraryPreview(paperId: string): Promise<ResolvedCitation | null>;
  /** Whether the open document looks like a paper, from its first page and
   * Info dictionary. */
  libraryClassifyDocument(docId: number): Promise<Paperness>;
  /** Copies a PDF from outside the library into `inboxDir`, scans the copy
   * and returns its paper. */
  libraryFileIntoInbox(path: string, inboxDir: string): Promise<Paper>;
  /** Keeps a PDF from outside the library folders where it is - no copy,
   * and its folder does not join - scans it and returns its item. */
  libraryAddFile(path: string): Promise<Paper>;
  /** BibTeX for these papers, in this order. */
  libraryBibtex(paperIds: string[]): Promise<string>;
  /** Pins these papers' cite keys, as copying BibTeX does, without
   * rendering anything: what a copied \cite{} calls after the write. */
  libraryPinKeys(paperIds: string[]): Promise<void>;
  libraryExportBib(projectId: string, path: string): Promise<void>;
  /** The project's .bib and each item's main PDF, as one .zip at `path`. */
  libraryExportBundle(projectId: string, path: string): Promise<BundleReport>;
  librarySetProjectBib(projectId: string, path: string | null): Promise<void>;
  /** Links the project to a folder, or unlinks it; answers how many items
   * joined now. */
  librarySetProjectFolder(projectId: string, folder: string | null): Promise<number>;
  libraryLookup(paperId: string, mode: LookupMode): Promise<LookupResult>;
  libraryApplyCandidate(paperId: string, candidate: LookupCandidate): Promise<Paper>;
  /** Looks up every paper in the project that has an identifier, by
   * identifier only, applying each result. Sequential and cache-first. */
  /** With `incompleteOnly`, just the items whose BibTeX entry has a gap. */
  libraryLookupProject(projectId: string, incompleteOnly?: boolean): Promise<LookupBatch>;
  /** Tells the engine whether online lookup is allowed and whom to identify
   * as. Called at startup and whenever the setting changes, like low memory. */
  librarySetLookup(enabled: boolean, contact: string, s2Key: string): Promise<void>;
  /** Looks up every paper in the library: by identifier where there is one,
   * by title otherwise. Sequential and cache-first; non-papers are skipped. */
  libraryLookupAll(): Promise<LookupBatch>;
  /** Drops the parked title-search candidates on a paper. */
  libraryDiscardCandidates(paperId: string): Promise<void>;
  libraryCitationLinks(paperId: string): Promise<CitationLinks>;
  /** The citation graph of a project (its members) or, with null, of every
   * item in the library. One call; edges only between the returned nodes. */
  libraryGraph(projectId: string | null, focus?: GraphFocus): Promise<Graph>;
  /** Works cited by at least `minCitedBy` items of the view (a project, the
   * library, or a focus neighbourhood) that are not in the library. */
  libraryMissingWorks(
    projectId: string | null,
    minCitedBy: number,
    focus?: GraphFocus
  ): Promise<MissingWork[]>;
  /** Works the library cites alongside the project's members, cited with
   * at least `minMembers` of them, less the missing works cited by at least
   * `minCitedBy` members. At most twenty, strongest first. */
  libraryCocitedWorks(
    projectId: string,
    minMembers: number,
    minCitedBy: number
  ): Promise<CoCitedWork[]>;
  /** Projects the item is not in that the citation graph ties it to: at
   * most three, strongest first. Empty for an id that names no item. */
  librarySuggestProjects(paperId: string): Promise<ProjectSuggestion[]>;
  /** The items most related to this one by the citation graph, offline: at
   * most five, strongest first. Empty for an id that names no item. */
  libraryRelatedItems(paperId: string): Promise<RelatedItem[]>;
  /** Items outside the project that the citation graph ties to its
   * members, at most eight, strongest first. Rejects for an unknown id. */
  librarySuggestItems(projectId: string): Promise<ItemSuggestion[]>;
  /** Groups of records the engine suspects are one work. */
  libraryDuplicates(): Promise<DuplicateGroup[]>;
  /** Merges `mergeIds` into `keepId`: files, memberships, identifiers, best
   * metadata. Returns the merged record. Files on disk are untouched. */
  libraryMergePapers(keepId: string, mergeIds: string[]): Promise<Paper>;
  /** Undoes every merge into this record, restoring the records as they were. */
  libraryUnmerge(paperId: string): Promise<Paper[]>;
  /** Makes one of an item's files its main one (first: opened, previewed,
   * read for fields). Kept across rescans. Returns the item. */
  librarySetPrimaryFile(paperId: string, path: string): Promise<Paper>;
  /** Records that these are not one work, so they are never suggested
   * (or joined through a third record) again. */
  libraryNotDuplicates(paperIds: string[]): Promise<void>;
  /** Puts items into a project as one undoable step; `reviewed` also
   * triages them (filing from New). */
  libraryFileItems(paperIds: string[], projectId: string, reviewed: boolean): Promise<void>;
  /** Puts back the last library action; resolves to what it was. */
  libraryUndo(): Promise<string>;
  /** Does again what the last undo put back; resolves to what it was. */
  libraryRedo(): Promise<string>;
  /** What undo and redo would do now. */
  libraryUndoState(): Promise<LibraryUndoState>;
  /** What the engine suspects about the items, grouped; empty groups are
   * left out, as are findings the user ignored. */
  libraryHealth(): Promise<HealthGroup[]>;
  /** Never show this finding about this item again. */
  libraryHealthIgnore(paperId: string, kind: string): Promise<void>;
  /** Items from the last week the user has not triaged, newest first. */
  libraryNewItems(query: string): Promise<PaperRow[]>;
  libraryMarkReviewed(paperIds: string[]): Promise<void>;
  /** Item id -> how many items of the scope cite it; uncited left out. */
  libraryCitedHere(filter: PaperFilter): Promise<Record<string, number>>;
  libraryDataDir(): Promise<LibraryDataInfo>;
  libraryMoveData(dir: string): Promise<LibraryDataInfo>;
  /** Backups of library.json, newest first. */
  libraryBackups(): Promise<LibraryBackup[]>;
  /** Restores a backup by file name, after backing up the current state. */
  libraryRestoreBackup(file: string): Promise<void>;
  libraryBibtexOptions(): Promise<BibtexOptions>;
  /** Saves the options; synced .bib files are rewritten with them. */
  librarySetBibtexOptions(options: BibtexOptions): Promise<BibtexOptions>;
  /** Fires after any write to papers or projects, in every window. */
  onLibraryChanged(cb: () => void): Promise<() => void>;
  /** Fires when something else rewrote the file of an open document. */
  onDocumentChanged(cb: (docId: number) => void): Promise<() => void>;
  /** Fires when an online metadata lookup starts (`true`) and when the last
   * one in flight finishes (`false`). The status bar shows an indicator for
   * as long as it is true, so the user can always tell the app is talking
   * to a server (projects.md §4). */
  onLookupActivity(cb: (status: LookupActivity) => void): Promise<() => void>;
}

export const engine: EngineApi = {
  open: (path, password) => invoke('open_document', { path, password: password ?? null }),
  reopenDocument: (docId, place) => invoke('reopen_document', { docId, place }),
  compareDocuments: (oldDocId, newDocId) => invoke('compare_documents', { oldDocId, newDocId }),
  findVersion: (docId, path) => invoke('find_version', { docId, path }),
  describeAnchors: (docId, anchors) => invoke('describe_anchors', { docId, anchors }),
  placeAnchors: (docId, anchors) => invoke('place_anchors', { docId, anchors }),
  close: (docId) => invoke('close_document', { docId }),
  setActiveDocument: (docId) => invoke('set_active_document', { docId }),
  fileMetadata: (path) => invoke('file_metadata', { path }),
  requestPageSizes: (docId, from, count) => invoke('request_page_sizes', { docId, from, count }),
  getTextLayout: (docId, src) => invoke('get_text_layout', { docId, src }),
  getPageLinks: (docId, src) => invoke('get_page_links', { docId, src }),
  getPageBubbles: async (docId, src) =>
    (await invoke<PageBubbles>('get_page_bubbles', { docId, src })).bubbles,
  getPageBlanks: async (docId, src) =>
    (await invoke<PageBlanks>('get_page_blanks', { docId, src })).blanks,
  getPreviewRect: (docId, src, x, y, from) =>
    invoke('get_preview_rect', {
      docId,
      src,
      x,
      y,
      fromSrc: from?.src ?? null,
      fromRect: from?.rect ?? null,
    }),
  resolveCitation: (id) => invoke('resolve_citation', { id }),
  changeLibraryRoot: (path, add) => invoke('change_library_root', { path, add }),
  relocateLibraryRoot: (from, to) => invoke('relocate_library_root', { from, to }),
  librarySearch: (query, caseSensitive, projectId) =>
    invoke('library_search', { query, caseSensitive, projectId: projectId ?? null }),
  libraryStatus: () => invoke('library_status'),
  startIndexing: (docId) => invoke('start_indexing', { docId }),
  searchQuery: (docId, query, caseSensitive) =>
    invoke('search_query', { docId, query, caseSensitive }),
  getMatchRects: (docId, src, start, len) => invoke('get_match_rects', { docId, src, start, len }),
  saveDocument: (docId, plan, destPath, protect, allowSignedRewrite, recognizedText) =>
    invoke('save_document', {
      docId,
      plan,
      destPath,
      protect: protect ?? null,
      allowSignedRewrite: allowSignedRewrite ?? false,
      recognizedText: recognizedText ?? false,
    }),
  unlockPermissions: (docId, password) => invoke('unlock_permissions', { docId, password }),
  checkSignatures: (path) => invoke('check_signatures', { path }),
  getFormFields: (docId) => invoke('get_form_fields', { docId }),
  getFormProposals: (docId) => invoke('get_form_proposals', { docId }),
  exportFormData: (path, pdfName, fields) => invoke('export_form_data', { path, pdfName, fields }),
  importFormData: (path) => invoke('import_form_data', { path }),
  findRedactions: (docId, query) => invoke('find_redactions', { docId, query }),
  scanHiddenInfo: (docId) => invoke('scan_hidden_info', { docId }),
  getOutline: (docId) => invoke('get_outline', { docId }),
  getPageLabels: (docId) => invoke('get_page_labels', { docId }),
  getGeneratedOutline: (docId) => invoke('get_generated_outline', { docId }),
  getAnnotations: (docId) => invoke('get_annotations', { docId }),
  getFormalEnvs: (docId) => invoke('get_formal_envs', { docId }),
  getFigures: (docId) => invoke('get_figures', { docId }),
  imageSize: (path) => invoke('image_size', { path }),
  metrics: () => invoke('engine_metrics'),
  setLowMemory: (enabled) => invoke('set_low_memory', { enabled }),
  setReaderOcr: (enabled) => invoke('set_reader_ocr', { enabled }),
  getOcrStatus: (docId) => invoke('ocr_status', { docId }),
  onOcrProgress: async (cb) => listen<OcrProgress>('ocr:progress', (e) => cb(e.payload)),
  bumpGeneration: (docId) => invoke('bump_generation', { docId }),
  cancelRenders: (docId) => invoke('cancel_renders', { docId }),
  openExternalUrl: (url) => invoke('open_external_url', { url }),
  buildPrintPdf: (docId, plan) => invoke('build_print_pdf', { docId, plan }),
  discardPrintPdf: (path) => invoke('discard_print_pdf', { path }),
  exportPrintPdf: (path, destPath) => invoke('export_print_pdf', { path, destPath }),
  listPrinters: () => invoke('list_printers'),
  printerOptions: (printer) => invoke('printer_options', { printer }),
  submitPrint: (job, path) => invoke('submit_print', { job, path }),
  onSearchProgress: async (cb) => listen<SearchProgress>('search:progress', (e) => cb(e.payload)),

  libraryPapers: (filter) => invoke('library_papers', { filter }),
  libraryCounts: () => invoke('library_counts'),
  libraryPaper: (id) => invoke('library_paper', { id }),
  libraryPerson: (id) => invoke('library_person', { id }),
  libraryPaperForPath: (path) => invoke('library_paper_for_path', { path }),
  libraryUpdatePaper: (id, patch) => invoke('library_update_paper', { id, patch }),
  libraryProjects: () => invoke('library_projects'),
  libraryCreateProject: (name) => invoke('library_create_project', { name }),
  libraryRenameProject: (id, name) => invoke('library_rename_project', { id, name }),
  libraryDeleteProject: (id) => invoke('library_delete_project', { id }),
  libraryReorderProjects: (ids) => invoke('library_reorder_projects', { ids }),
  librarySetMembership: (paperId, projectId, member) =>
    invoke('library_set_membership', { paperId, projectId, member }),
  libraryPreview: (paperId) => invoke('library_preview', { paperId }),
  libraryClassifyDocument: (docId) => invoke('library_classify_document', { docId }),
  libraryFileIntoInbox: (path, inboxDir) => invoke('library_file_into_inbox', { path, inboxDir }),
  libraryAddFile: (path) => invoke('library_add_file', { path }),
  libraryBibtex: (paperIds) => invoke('library_bibtex', { paperIds }),
  libraryPinKeys: (paperIds) => invoke('library_pin_keys', { paperIds }),
  libraryExportBib: (projectId, path) => invoke('library_export_bib', { projectId, path }),
  libraryExportBundle: (projectId, path) => invoke('library_export_bundle', { projectId, path }),
  librarySetProjectBib: (projectId, path) => invoke('library_set_project_bib', { projectId, path }),
  librarySetProjectFolder: (projectId, folder) =>
    invoke('library_set_project_folder', { projectId, folder }),
  libraryLookup: (paperId, mode) => invoke('library_lookup', { paperId, mode }),
  libraryApplyCandidate: (paperId, candidate) =>
    invoke('library_apply_candidate', { paperId, candidate }),
  libraryLookupProject: (projectId, incompleteOnly = false) =>
    invoke('library_lookup_project', { projectId, incompleteOnly }),
  librarySetLookup: (enabled, contact, s2Key) =>
    invoke('library_set_lookup', { enabled, contact, s2Key }),
  libraryLookupAll: () => invoke('library_lookup_all'),
  libraryDiscardCandidates: (paperId) => invoke('library_discard_candidates', { paperId }),
  libraryCitationLinks: (paperId) => invoke('library_citation_links', { paperId }),
  libraryGraph: (projectId, focus) =>
    invoke('library_graph', {
      projectId,
      focus: focus?.paperId ?? null,
      depth: focus?.depth ?? null,
    }),
  libraryCocitedWorks: (projectId, minMembers, minCitedBy) =>
    invoke('library_cocited_works', { projectId, minMembers, minCitedBy }),
  libraryMissingWorks: (projectId, minCitedBy, focus) =>
    invoke('library_missing_works', {
      projectId,
      minCitedBy,
      focus: focus?.paperId ?? null,
      depth: focus?.depth ?? null,
    }),
  librarySuggestProjects: (paperId) => invoke('library_suggest_projects', { paperId }),
  libraryRelatedItems: (paperId) => invoke('library_related_items', { paperId }),
  librarySuggestItems: (projectId) => invoke('library_suggest_items', { projectId }),
  libraryDuplicates: () => invoke('library_duplicates'),
  libraryMergePapers: (keepId, mergeIds) => invoke('library_merge_papers', { keepId, mergeIds }),
  libraryUnmerge: (paperId) => invoke('library_unmerge', { paperId }),
  librarySetPrimaryFile: (paperId, path) => invoke('library_set_primary_file', { paperId, path }),
  libraryNotDuplicates: (paperIds) => invoke('library_not_duplicates', { paperIds }),
  libraryFileItems: (paperIds, projectId, reviewed) =>
    invoke('library_file_items', { paperIds, projectId, reviewed }),
  libraryUndo: () => invoke('library_undo'),
  libraryRedo: () => invoke('library_redo'),
  libraryUndoState: () => invoke('library_undo_state'),
  libraryHealth: () => invoke('library_health'),
  libraryHealthIgnore: (paperId, kind) => invoke('library_health_ignore', { paperId, kind }),
  libraryNewItems: (query) => invoke('library_new_items', { query }),
  libraryMarkReviewed: (paperIds) => invoke('library_mark_reviewed', { paperIds }),
  libraryCitedHere: (filter) => invoke('library_cited_here', { filter }),
  libraryDataDir: () => invoke('library_data_dir'),
  libraryMoveData: (dir) => invoke('library_move_data', { dir }),
  libraryBackups: () => invoke('library_backups'),
  libraryRestoreBackup: (file) => invoke('library_restore_backup', { file }),
  libraryBibtexOptions: () => invoke('library_bibtex_options'),
  librarySetBibtexOptions: (options) => invoke('library_set_bibtex_options', { options }),
  onLibraryChanged: async (cb) => listen('library:changed', () => cb()),
  onDocumentChanged: async (cb) =>
    listen<{ docId: number }>('document:changed', (e) => cb(e.payload.docId)),
  onLookupActivity: async (cb) =>
    listen<LookupActivity>('library:lookup', (e) =>
      cb({ active: e.payload.active, done: e.payload.done ?? 0, total: e.payload.total ?? 0 })
    ),
};

/** Error shape produced by the Rust AppError serializer. */
export interface EngineError {
  code:
    | 'not_found'
    | 'engine'
    | 'password'
    | 'malformed'
    | 'io'
    | 'stale'
    | 'unsupported'
    | 'signed'
    | 'changed'
    | 'internal';
  message: string;
}

export function isEngineError(e: unknown): e is EngineError {
  return (
    typeof e === 'object' &&
    e !== null &&
    'code' in e &&
    'message' in e &&
    typeof (e as EngineError).message === 'string'
  );
}
