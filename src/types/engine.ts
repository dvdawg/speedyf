/** DTOs mirrored from the Rust engine (serde camelCase). */
import type { PdfPoint, PdfQuad, PdfRect, SignatureArt, TextFormat } from './model';

export interface DocMeta {
  docId: number;
  path: string;
  name: string;
  pageCount: number;
  /** [w, h, cropX, cropY, baseRotation] — display sizes; base rotation is
   * folded into them engine-side, so cropX/cropY/baseRotation arrive as 0. */
  sizes: [number, number, number, number, number][];
  estimatedSize: [number, number];
  /** Password protection; absent from fixtures that predate it. */
  protection?: ProtectionInfo;
  /** The engine has the whole file in memory, so the document stays what it
   * is when the file is written over. */
  held?: boolean;
}

export interface TextRunDto {
  text: string;
  start: number;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Where each character begins, from `x`, in points (one per UTF-16
   * unit, then where the run ends), from the glyphs' own advances. Absent
   * when the engine could not place them. */
  edges?: number[];
  /** The stretches of `text` set in a math font, `[from, to)` in UTF-16
   * units. Absent when there are none. */
  math?: [number, number][];
}

/** One document that matched a library-wide search. Carries the file, not a
 * docId — nothing is open when a library search runs. */
export interface LibraryHit {
  path: string;
  name: string;
  title: string | null;
  totalMatches: number;
  pages: PageMatches[];
}

export interface LibrarySearchResult {
  documents: LibraryHit[];
  truncated: boolean;
}

export interface Printer {
  name: string;
  isDefault: boolean;
}

/** One thing a printer can vary, as the printer itself reports it. */
export interface PrintOption {
  /** what CUPS calls it: "Duplex" */
  key: string;
  /** what a person calls it: "2-Sided Printing" */
  label: string;
  choices: string[];
  default: string;
}

export interface PrintJob {
  printer: string;
  copies: number;
  /** null prints everything */
  range: string | null;
  /** chosen values as [key, value] */
  options: [string, string][];
  /** what the print queue calls the job: the document's name */
  title: string;
}

/** A figure, table or algorithm, with a crop of the artwork above its caption. */
export interface Figure {
  label: string;
  /** caption text after the label, with LaTeX scripts restored */
  title: string;
  page: number;
  y: number;
  tile: { x: number; y: number; w: number; h: number };
  scaleMilli: number;
}

export interface PageTextLayout {
  src: number;
  runs: TextRunDto[];
  charCount: number;
}

export type CitationId = { scheme: 'doi'; value: string } | { scheme: 'arXiv'; value: string };

export type LinkTarget =
  | { kind: 'internal'; page: number; x: number | null; y: number | null }
  | { kind: 'uri'; uri: string; citation: CitationId | null }
  | { kind: 'unknown' };

export interface PageLink {
  rect: [number, number, number, number];
  target: LinkTarget;
}

export interface PageLinks {
  src: number;
  links: PageLink[];
}

/** A fillable-looking glyph a page *draws* — a LaTeX `\bigcirc`, a printed
 * checkbox — as opposed to an AcroForm widget, which `FormFieldInfo` covers.
 * See src-tauri/src/engine/bubbles.rs. */
export interface Bubble {
  /** Index of the glyph in the page's character stream; stable per page, so
   * a shading can be keyed to the bubble it fills. */
  charIndex: number;
  /** Normalized PDF page space, y-up — the same space text runs use. */
  rect: { x: number; y: number; w: number; h: number };
  fontSizePt: number;
}

export interface PageBubbles {
  src: number;
  bubbles: Bubble[];
}

/** What a printed form leaves to write in (see src-tauri/src/engine/blanks.rs). */
export type BlankKind = 'line' | 'box' | 'cell' | 'comb' | 'check';

/** One blank a printed form draws, for the Fill tool. */
export interface Blank {
  /** Normalized PDF page space, y-up. For a `line`, the bottom edge is the
   * rule the writing stands on. */
  rect: { x: number; y: number; w: number; h: number };
  kind: BlankKind;
  /** The size to write at: the label beside it, clamped to fit. */
  fontSizePt: number;
  /** For a comb: how many character cells. */
  cells: number;
}

/** A field Prepare form mode proposes from a printed blank (see
 * src-tauri/src/engine/forms/detect.rs). */
export interface ProposedField {
  /** Source page index. */
  page: number;
  rect: { x: number; y: number; w: number; h: number };
  kind: 'text' | 'checkbox';
  /** From the nearest label, unique in the document. */
  name: string;
  /** The label it was named from; may be empty. */
  label: string;
  fontSize: number;
  maxLen: number;
  comb: boolean;
  multiline: boolean;
  blank: BlankKind;
}

/** One field's values in a form data file (FDF, XFDF, JSON, CSV). */
export interface FormDataField {
  name: string;
  /** The field kind, on export; how FDF writes the value. */
  kind?: string;
  values: string[];
}

export interface PageBlanks {
  src: number;
  blanks: Blank[];
}

/** A further piece of a preview that runs on: the rest of a statement,
 * footnote or reference at the top of the next column or page. */
export interface PreviewPart {
  src: number;
  tile: { x: number; y: number; w: number; h: number };
}

export interface PreviewSpec {
  docId: number;
  src: number;
  tile: { x: number; y: number; w: number; h: number };
  scaleMilli: number;
  text: string;
  /** The pieces after the first, in reading order, drawn under it. */
  more?: PreviewPart[];
  /** The linked row of a multi-line display, as `[x, y, w, h]` fractions
   * of the first tile from its top-left corner. */
  mark?: [number, number, number, number] | null;
  /** Where the link really goes, when its own destination does not carry
   * the number its words name (a duplicate anchor): a click follows it. */
  goto?: { page: number; x: number | null; y: number | null } | null;
}

export interface ResolvedCitation {
  docId: number;
  title: string | null;
  pageCount: number;
  fileName: string;
  path: string;
  /** The cite key of the paper record holding the file, when there is one. */
  citeKey?: string | null;
  preview: PreviewSpec;
}

export interface LibraryStatus {
  /** every folder in the library; was a single optional root */
  roots: string[];
  indexed: number;
  total: number;
  scanning: boolean;
  /** documents whose full text is searchable, which lags metadata indexing */
  textIndexed: number;
  textTotal: number;
  /** folders in the library that are gone from where they were and could
   * not be found elsewhere: kept, never scanned, until located or removed */
  missing: string[];
}

export interface MatchDto {
  start: number;
  len: number;
  snippet: string;
}

export interface PageMatches {
  src: number;
  matches: MatchDto[];
}

export interface SearchQueryResult {
  pages: PageMatches[];
  truncated: boolean;
  limit: number;
}

export interface FormFieldInfo {
  name: string;
  kind: string;
  value: string;
  page: number;
  readOnly: boolean;
  /** The widget's position in its page's annotation list. With `page`, the
   * only stable identity one *control* has — `name` is shared by every button
   * in a radio group, so it cannot say which one was clicked. */
  index: number;
  /** Normalized PDF page space, y-up. */
  rect: { x: number; y: number; w: number; h: number };
  /** The "on" state a checkbox or radio turns its field to; empty otherwise. */
  exportValue: string;
  /** Whether this particular widget is currently on. */
  checked: boolean;
  /** For a signature field: whether it already holds a signature. */
  signed?: boolean;
  /** The field's tooltip (/TU): the label forms give a human. */
  tooltip: string;
  required: boolean;
  multiline: boolean;
  password: boolean;
  /** Text split into `maxLen` equal cells. */
  comb: boolean;
  noScroll: boolean;
  /** A list box that takes more than one selection. */
  multiSelect: boolean;
  /** A combo box that also takes typed text. */
  editable: boolean;
  /** Longest value a text field takes; 0 when unlimited. */
  maxLen: number;
  /** Point size from the field's default appearance; 0 means auto-size. */
  fontSize: number;
  /** 0 left, 1 centred, 2 right. */
  align: number;
  /** Text colour from the default appearance, `#rrggbb`. */
  color: string;
  /** A combo or list box's choices, in file order. */
  options: FormOption[];
  /** Indices into `options` currently selected. */
  selected: number[];
  /** What Reset Form restores to a text field or editable combo. */
  defaultValue: string;
  /** What Reset Form selects in a combo or list box. */
  defaultSelected: number[];
  /** Whether Reset Form turns this checkbox or radio on. */
  defaultChecked: boolean;
  /** JavaScript actions on the field. Never run; counted. */
  scriptCount: number;
  /** Position in the document's Tab order. */
  tabOrder: number;
}

export interface FormOption {
  label: string;
  export: string;
}

/** How a field shows its value or what typing it takes: the standard
 * Acrobat helper its script calls (see engine/forms/scripts.rs). */
export type FieldFormat =
  | {
      kind: 'number';
      decimals: number;
      /** 0 `1,234.56`, 1 `1234.56`, 2 `1.234,56`, 3 `1234,56`, 4 `1'234.56`. */
      sepStyle: number;
      /** 0 minus, 1 red, 2 parentheses, 3 red parentheses. */
      negStyle: number;
      currency: string;
      prepend: boolean;
    }
  | { kind: 'percent'; decimals: number; sepStyle: number; prepend: boolean }
  /** An empty format means the reader's own date format. */
  | { kind: 'date'; format: string }
  | { kind: 'time'; format: string }
  /** 0 zip, 1 zip+4, 2 phone, 3 SSN. */
  | { kind: 'special'; style: number }
  /** 9 digit, A letter, O letter or digit, X any character. */
  | { kind: 'mask'; mask: string };

/** AFRange_Validate bounds, inclusive; null where unbounded. */
export interface FieldRange {
  min: number | null;
  max: number | null;
}

/** AFSimple_Calculate. */
export interface FieldCalc {
  op: string;
  fields: string[];
}

/** A field's recognised keystroke, format, validate and calculate scripts. */
export interface FieldBehaviour {
  keystroke?: FieldFormat;
  format?: FieldFormat;
  validate?: FieldRange;
  calculate?: FieldCalc;
}

/** JavaScript the form carries, none of which is run. */
export interface ScriptSummary {
  /** Field and widget actions. */
  total: number;
  /** Of those, the ones SpeedyF does itself (standard helpers). */
  recognised: number;
  /** Document-level scripts. */
  document: number;
}

/** A document's form: its widgets, and whether it carries XFA. */
export interface FormInfo {
  fields: FormFieldInfo[];
  /** With no fields alongside, an XFA-only form SpeedyF cannot fill. */
  xfa: boolean;
  /** Per field name. */
  behaviours?: Record<string, FieldBehaviour>;
  /** Fields with a calculation, in the order the form recalculates them. */
  calcOrder?: string[];
  scripts?: ScriptSummary;
}

/** A theorem, lemma, definition or caption recovered from a LaTeX PDF.
 * `kind` is the word as printed, which is not the LaTeX counter it was
 * anchored on — see src-tauri/src/engine/formal.rs. */
/** One row of the formal-environment list: a section heading (depth 0) or an
 * environment under it (depth 1), already in document order. */
/** One annotation read out of the file, ready to become an editable
 * `Annotation`. `index` is its position in the source page's annotation list —
 * the identity the save path uses to replace it. */
export interface StoredAnnotation extends TextFormat {
  index: number;
  kind: string;
  rect: PdfRect;
  color: string;
  opacity: number;
  strokeWidth: number | null;
  quads: PdfQuad[] | null;
  strokes: PdfPoint[][] | null;
  text: string | null;
  fontSizePt: number | null;
  /** Present on SpeedyF's own visual signatures. */
  signature?: SignatureArt;
  /** Present on Fill & Sign marks. */
  mark?: string;
  /** Present on text written into a comb row. */
  combCells?: number;
}

export interface PageAnnotations {
  src: number;
  annots: StoredAnnotation[];
}

export interface FormalEntry {
  /** true for a section/subsection heading, false for an environment. Depth
   * alone cannot tell them apart — an environment indents to however many
   * headings stand above it, so it can sit at any depth. */
  heading: boolean;
  depth: number;
  label: string;
  page: number;
  y: number;
  /** index of the anchor's first character in the page's character stream */
  charIndex: number;
}

export interface OutlineNode {
  title: string;
  page: number | null;
  /** destination y in page space, when the destination specifies one */
  y: number | null;
  children: OutlineNode[];
}

/** One slice of an outline generated from the document's headings, for a
 * PDF that ships none. `done` false means: ask again. */
export interface GeneratedOutline {
  done: boolean;
  outline: OutlineNode[];
  pagesDone: number;
  pageCount: number;
}

export interface SaveResult {
  path: string;
  bytes: number;
  durationMs: number;
  /** What to reopen the saved file with, when it is password protected. */
  reopenPassword?: string | null;
}

/* ---------- password protection (mirrors src-tauri/src/engine/protect.rs) ---------- */

export type PrintLevel = 'none' | 'low' | 'high';

/** What a protected document allows without its permissions password. */
export interface PermissionSet {
  print: PrintLevel;
  copy: boolean;
  /** Change the content beyond the three below. */
  edit: boolean;
  /** Add and change comments (and fill forms). */
  annotate: boolean;
  fillForms: boolean;
  /** Insert, delete and rotate pages. */
  assemble: boolean;
  accessibility: boolean;
}

export interface ProtectionInfo {
  encrypted: boolean;
  revision: number;
  /** "AES-256", "RC4 128-bit", ...; empty when not encrypted. */
  method: string;
  /** Opening the file asks for a password. */
  openPassword: boolean;
  /** Nothing is withheld from this session. */
  ownerUnlocked: boolean;
  permissions: PermissionSet;
  /** Digital signatures, which any change of protection invalidates. */
  signatures: number;
}

/** What a save does about protection. Empty passwords mean none of that kind. */
export type ProtectRequest =
  | { kind: 'keep' }
  | { kind: 'remove' }
  | {
      kind: 'set';
      openPassword: string;
      permissionsPassword: string;
      permissions: PermissionSet;
    };

/* ---------- projects and paper records (mirrors src-tauri/src/library/types.rs) ---------- */

/** Where a metadata value came from. A value never loses to a weaker source:
 * user > crossref > arxiv > openalex > pdf-info > first-page > filename. */
export type MetaSource =
  | 'user'
  | 'crossref'
  | 'inspire'
  | 'datacite'
  | 'arxiv'
  | 'semantic-scholar'
  | 'dblp'
  | 'openalex'
  | 'open-library'
  | 'xmp'
  | 'identifier'
  | 'pdf-info'
  | 'citations'
  | 'first-page'
  | 'filename';

export interface MetaField<T> {
  value: T;
  source: MetaSource;
}

export interface Author {
  family: string;
  given: string;
}

export type PaperKind = 'article' | 'inproceedings' | 'book' | 'thesis' | 'misc';

export interface PaperMeta {
  title: MetaField<string> | null;
  authors: MetaField<Author[]> | null;
  year: MetaField<number> | null;
  venue: MetaField<string> | null;
  volume: MetaField<string> | null;
  issue: MetaField<string> | null;
  pages: MetaField<string> | null;
  publisher: MetaField<string> | null;
  abstract: MetaField<string> | null;
  kind: MetaField<PaperKind> | null;
}

export interface PaperFile {
  path: string;
  name: string;
  size: number;
  mtimeMs: number;
  fingerprint: string | null;
  missing: boolean;
  /** When the file was first found missing (RFC 3339). */
  missingSince?: string | null;
  /** Set when this file is a byte-identical copy of another file of the
   * item: the path of the copy that stands for both in the list. */
  duplicateOf?: string | null;
}

/** The full record, for the detail column and the Paper panel. */
export interface Paper {
  id: string;
  files: PaperFile[];
  doi: string | null;
  arxiv: string | null;
  /** for books: the ISBN found on the first pages, digits only */
  isbn: string | null;
  meta: PaperMeta;
  citeKey: string;
  citeKeyPinned: boolean;
  projectIds: string[];
  addedAt: string;
  updatedAt: string;
  /** What a BibTeX entry needs and this paper lacks, by the type it goes
   * out as: 'authors', 'year', 'title', 'venue', 'publisher'. Empty when
   * the entry would be complete. */
  incomplete: string[];
  /** when a lookup last ran for it (RFC 3339), whatever it found */
  lookedUpAt?: string | null;
  /** the user's override when there is one, else the scan's verdict */
  isPaper: boolean;
  /** why, in a few words: the scan's reason, or "marked by you" */
  paperReason: string;
  /** null means the scan decides */
  paperOverride: boolean | null;
  /** title-search matches parked for the user to pick from */
  candidates: LookupCandidate[];
  /** how many records were merged into this one; non-zero means it can be split */
  mergedCount: number;
  /** why records were merged into this one automatically ("same arXiv id
   * 2606.13614"); empty when none were */
  autoMerged: string[];
  /** for each field whose value came from citing papers ('citations'),
   * how many independent citing items vouched for it */
  vouched?: Record<string, number>;
  /** with no year: the year its references say it is at least as new as */
  yearFloor?: number | null;
  /** "cites work from 2021; year may be wrong" */
  yearHint?: string | null;
  /** where the DOI and arXiv id came from; 'citations' when citing papers
   * agreed on it (`vouched.doi` / `vouched.arxiv` say how many) */
  doiSource?: MetaSource | null;
  arxivSource?: MetaSource | null;
  /** the person of each author, by position, when that person has other
   * items in the library; null otherwise */
  authorPersons?: (string | null)[];
}

/** A person (name variants of one author clustered) and their items. */
export interface PersonItems {
  id: string;
  /** the fullest given name seen, with the most support: "John A. Smith" */
  name: string;
  /** the other forms printed, most frequent first: "J. Smith" */
  variants: string[];
  rows: PaperRow[];
}

/** One row of the paper list: display strings, already resolved. */
export interface PaperRow {
  id: string;
  title: string;
  authors: string;
  year: number | null;
  venue: string | null;
  citeKey: string;
  /** BibTeX alpha-style label from every author and the year: "Jar97",
   * "ZD24", "ABC+19". Not unique; the graph suffixes repeats. */
  alphaLabel: string;
  projectIds: string[];
  /** every file is missing */
  missing: boolean;
  hasIdentifier: boolean;
  incompleteCount: number;
  /** which fields those are, as on the full record */
  incomplete?: string[];
  isPaper: boolean;
  /** parked title-search matches waiting for the user */
  candidateCount: number;
  /** files of the item that are on disk */
  fileCount: number;
  /** with no year: the year its references say it is at least as new as,
   * shown as "2019+" */
  yearFloor?: number | null;
  /** the first author's family name */
  firstAuthor?: string | null;
  /** keys it answered to before: renamed, or of records merged into it */
  keyHistory?: string[];
  /** the DOI as stored: lower-case, no prefix */
  doi?: string | null;
  /** the arXiv id without its version */
  arxiv?: string | null;
}

/** What Export bundle wrote (`library_export_bundle`). */
export interface BundleReport {
  path: string;
  bibName: string;
  /** Names inside the zip (`pdfs/<key>.pdf`), in project order. */
  pdfs: string[];
  /** Cite keys of the items whose main file is not on disk. */
  missing: string[];
}

export interface Project {
  id: string;
  name: string;
  order: number;
  paperCount: number;
  bibPath: string | null;
  /** the folder whose PDFs, subfolders included, join it as they are found */
  folder?: string | null;
  incompleteCount: number;
  createdAt: string;
}

export interface PaperFilter {
  /** only papers in this project */
  project?: string | null;
  /** only papers in no project; ignored when `project` is set */
  unfiled?: boolean;
  /** only records that are not papers; ignored when `project` is set.
   * Without it, and without `project`, non-papers are left out. */
  others?: boolean;
  /** matched against title, authors, year and cite key */
  query?: string;
}

export interface PaperList {
  rows: PaperRow[];
  total: number;
}

/** A user edit. A field left out is untouched; `null` clears it. Every field
 * set here is recorded as `user` and never overwritten afterwards. */
export interface MetaPatch {
  title?: string | null;
  authors?: Author[] | null;
  year?: number | null;
  venue?: string | null;
  volume?: string | null;
  issue?: string | null;
  pages?: string | null;
  publisher?: string | null;
  abstract?: string | null;
  kind?: PaperKind | null;
  doi?: string | null;
  arxiv?: string | null;
  isbn?: string | null;
  /** setting a key pins it; `null` unpins and regenerates */
  citeKey?: string | null;
  /** true/false overrides the scan's verdict; null hands it back */
  isPaper?: boolean | null;
}

export interface LookupCandidate {
  source: MetaSource;
  title: string;
  authors: Author[];
  year: number | null;
  venue: string | null;
  volume: string | null;
  issue: string | null;
  pages: string | null;
  publisher: string | null;
  abstract: string | null;
  kind: PaperKind | null;
  doi: string | null;
  arxiv: string | null;
  isbn: string | null;
}

export type LookupResult =
  | { kind: 'applied'; paper: Paper }
  | { kind: 'candidates'; candidates: LookupCandidate[] }
  | { kind: 'nothing' };

export type LookupMode = 'id' | 'title';

export interface CitationLinks {
  cites: PaperRow[];
  citedBy: PaperRow[];
  /** identifiers this paper cites that match no paper in the library */
  unresolved: number;
}

export interface LibraryDataInfo {
  dir: string;
  isDefault: boolean;
}

/** One backup of library.json, newest first in a listing. */
export interface LibraryBackup {
  /** The file name in the backups folder; what a restore takes. */
  file: string;
  /** When it was written, RFC 3339 UTC. */
  at: string;
  /** Size on disk, compressed. */
  bytes: number;
  papers: number;
  projects: number;
}

/** How BibTeX is written: the clipboard, exports and synced .bib files. */
export interface BibtexOptions {
  includeAbstract: boolean;
  /** doi.org link, else the arXiv abstract page */
  includeUrl: boolean;
  /** the main file's path */
  includeFile: boolean;
  /** double braces around titles */
  protectTitle: boolean;
  abbreviateJournals: boolean;
}

/** Counts for the two fixed rows of the projects column. */
export interface LibraryCounts {
  all: number;
  unfiled: number;
  /** records the scan does not take for papers (and the user has not) */
  others: number;
}

/** What a whole-project lookup did. Papers without an identifier are
 * skipped, never searched by title. */
/** One step of library undo (`library_undo_state`). `seq` rises with each
 * new action; a redone step keeps its own. */
export interface LibraryUndoEntry {
  seq: number;
  description: string;
}

export interface LibraryUndoState {
  undo: LibraryUndoEntry | null;
  redo: LibraryUndoEntry | null;
}

export interface LookupBatch {
  attempted: number;
  applied: number;
  skipped: number;
  failed: number;
  /** title searches that found something but nothing sure enough to apply */
  parked: number;
}

/** Whether an open PDF looks like a paper. The reader only offers to file
 * what does; a manual or a scan gets a quiet note instead. */
export type PapernessVerdict = 'paper' | 'likely' | 'unknown';

export interface Paperness {
  verdict: PapernessVerdict;
  /** why, in a few words; empty for 'unknown' */
  reason: string;
  /** what kind of item it looks like, when the signals say */
  kind: PaperKind | null;
  doi: string | null;
  arxiv: string | null;
  isbn: string | null;
}

/** One citation between two items: `from` cites `to`. */
export interface GraphEdge {
  from: string;
  to: string;
}

/** The citation graph of a project, or of the whole library. */
export interface Graph {
  nodes: PaperRow[];
  /** edges between nodes only; citations leaving the set are counted in `external` */
  edges: GraphEdge[];
  external: number;
  /** nodes whose text is not indexed yet, so their citations are unknown */
  unindexed: number;
  /** for a project with a folder: node id to the subfolder its main file
   * is in (first level under the project's folder) */
  folders?: Record<string, string>;
}

/** Records the engine suspects are one work. */
export interface DuplicateGroup {
  paperIds: string[];
  /** why, in a few words */
  reason: string;
}

/** A work cited by items in the view but not in the library. */
export interface MissingWork {
  /** stable within one answer; the ghost node's id */
  key: string;
  /** the reference as printed */
  text: string | null;
  year: number | null;
  doi: string | null;
  arxiv: string | null;
  /** the items in the view that cite it, in list order */
  citedBy: string[];
}

/** A work the library often cites alongside a project's members that is
 * not in the project: a library item (`paperId`) or a missing work. */
export interface CoCitedWork {
  /** `item:<id>` for a library item, else the missing-works key */
  key: string;
  paperId: string | null;
  /** the item's title */
  title: string | null;
  /** a missing work's reference as printed */
  text: string | null;
  year: number | null;
  doi: string | null;
  arxiv: string | null;
  /** the members it is cited with, in list order */
  members: string[];
  /** distinct citing works that cite it with a member */
  citers: number;
  /** distinct citing works in the library that cite it at all */
  citedInLibrary: number;
  score: number;
}

/** A project the item might belong in, read off the citation graph. */
export interface ProjectSuggestion {
  projectId: string;
  name: string;
  /** higher is stronger; normalized by the project's size */
  score: number;
  /** members the item cites */
  cites: number;
  /** members citing the item */
  citedBy: number;
  /** works the item and at least one member both cite */
  sharedRefs: number;
  /** in plain words: "cites 2 papers in it, shares 4 references with it" */
  reason: string;
}

/** Another item the citation graph ties to one: works both cite, items
 * citing both. */
/** An item outside a project that the citation graph ties to its members. */
export interface ItemSuggestion {
  row: PaperRow;
  /** higher is stronger */
  score: number;
  /** members the item cites */
  cites: number;
  /** members citing the item */
  citedBy: number;
  /** works the item and at least one member both cite */
  sharedRefs: number;
  /** in plain words: "cites 2 members, shares 4 references" */
  reason: string;
  /** the members it ties to, in list order */
  linked: string[];
  /** those of `linked` the item cites */
  cited: string[];
}

export interface RelatedItem {
  row: PaperRow;
  /** higher is more related; normalized so size alone does not win */
  score: number;
  /** works both cite */
  sharedRefs: number;
  /** items citing both */
  coCited: number;
  /** in plain words: "shares 6 references, cited together by 3 items" */
  reason: string;
}

/** What a library health finding is about (`library_health`). */
export type HealthKind = 'duplicate' | 'year' | 'missing' | 'weak' | 'title';

export interface HealthFinding {
  kind: HealthKind;
  /** the item; the one an Ignore is recorded on */
  paperId: string;
  /** for a duplicate, every record of the group, this one first */
  paperIds: string[];
  title: string;
  /** one muted line: why */
  reason: string;
  /** what the one-click fix writes: a year, or the first page's title */
  suggestion: string | null;
}

export interface HealthGroup {
  kind: HealthKind;
  label: string;
  findings: HealthFinding[];
}

/* ---- versions (versions.md) ---- */

/** `[x0, y0, x1, y1]` in points from the top-left corner of the page as the
 * file displays it, y down. */
export type TopBox = [number, number, number, number];

/** A line of text on one side of a change: the strip to cut from the page. */
export interface ChangeLine {
  /** page in the file */
  page: number;
  /** The line's whole column across; its own height down. */
  at: TopBox;
  /** the words on it that differ */
  words: TopBox[];
}

export interface DocChange {
  kind: 'changed' | 'added' | 'removed' | 'moved';
  /** Where it is in the new version: its first line. For a removal, the line
   * it went on from, or the one it stood before when it began a paragraph. */
  page: number;
  at: TopBox;
  /** Lines of the new version it is on; empty for a removal. */
  newLines: ChangeLine[];
  /** Lines of the old version it replaced; empty for an addition. */
  oldLines: ChangeLine[];
  newText: string;
  oldText: string;
  /** Now holds an unresolved reference ("??"). */
  broken: boolean;
  /** A figure as a whole, its label in the texts: its picture changed, or
   * it came or went. Its one line on each side spans the figure. */
  figure: boolean;
}

export interface Comparison {
  /** In reading order of the new version. */
  changes: DocChange[];
  /** References and numbers that only moved up or down, left out above. */
  renumbered: number;
  /** Sides with no text to compare; `changes` is then empty. */
  noText: ('old' | 'new')[];
}

/** What a comment's place is known by (engine/anchors.rs), kept with it. */
export interface AnchorPlace {
  text: string;
  before: string;
  after: string;
  above: string;
  aboveDy: number;
  below: string;
  belowDy: number;
}

/** A comment's anchor for the engine. Boxes are `[x0, y0, x1, y1]`, y up. */
export interface PlacedAnchor {
  page: number;
  quads: TopBox[];
  rect: TopBox | null;
  quote: string;
  place: AnchorPlace | null;
}
