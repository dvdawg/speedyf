//! Engine DTOs shared between the worker, commands, protocol handler, and the
//! TypeScript frontend (all serde-serialized as camelCase JSON).

use serde::{Deserialize, Serialize};

pub type DocId = u32;

/// Lower value = more urgent. Mirrors the spec's priority ladder.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Priority {
    VisiblePage = 0,
    VisibleTile = 1,
    HoverPreview = 2,
    AdjacentPage = 3,
    VisibleThumb = 4,
    NearThumb = 5,
    TextExtract = 6,
    Prefetch = 7,
    Idle = 8,
}

impl Priority {
    pub fn from_u8(v: u8) -> Priority {
        match v {
            0 => Priority::VisiblePage,
            1 => Priority::VisibleTile,
            2 => Priority::HoverPreview,
            3 => Priority::AdjacentPage,
            4 => Priority::VisibleThumb,
            5 => Priority::NearThumb,
            6 => Priority::TextExtract,
            7 => Priority::Prefetch,
            _ => Priority::Idle,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct TileRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum RenderKind {
    Page,
    Thumb,
    Tile,
    Preview,
}

/// Cache key for one rendered artifact.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct RenderKey {
    pub doc: DocId,
    pub src: u32,
    /// extra rotation applied on top of the page's own /Rotate (0/90/180/270)
    pub rot: u16,
    pub scale_milli: u32,
    pub kind: RenderKind,
    pub tile: Option<TileRect>,
    /// Rendered as a dark page. Part of the key rather than a post-process so
    /// both variants can sit in the cache at once - toggling the setting back
    /// and forth costs nothing after the first pass.
    pub invert: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DocMetaDto {
    pub doc_id: DocId,
    pub path: String,
    pub name: String,
    pub page_count: u32,
    /// `[w, h, cropX, cropY, baseRotation]` per page for the first N pages.
    /// Sizes are DISPLAY sizes (PDFium folds the page's /Rotate into them),
    /// so cropX/cropY/baseRotation are always reported as 0 here.
    pub sizes: Vec<[f32; 5]>,
    pub estimated_size: [f32; 2],
    /// Password protection, and what it allows this session.
    pub protection: crate::engine::protect::ProtectionDto,
    /// The file was read into memory, so this version can still be read
    /// once the file is another (`render::open_held`).
    pub held: bool,
}

/// A document opened again after its file changed.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReopenedDto {
    pub meta: DocMetaDto,
    /// Where the reader's place went: page, and how far down it (0 to 1).
    /// None when the text that was there is not found.
    pub place: Option<(u32, f32)>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageSizesDto {
    pub from: u32,
    pub sizes: Vec<[f32; 5]>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TextRun {
    pub text: String,
    /// index of the run's first character in the page's raw character stream
    pub start: u32,
    /// display-normalized page space (points, origin bottom-left, y-up)
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Where each character of `text` begins, from `x`, in points: one
    /// entry per UTF-16 unit (what the webview counts a selection in) and
    /// a last one where the run ends. From each glyph's advance, so a
    /// selection's ends fall where the glyphs really are. Empty when the
    /// characters could not be placed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<f32>,
    /// The stretches of `text` set in a math font, `[from, to)` in UTF-16
    /// units: a formula among the prose. Empty when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub math: Vec<[u32; 2]>,
}

/// One row of the formal-environment list: either a section heading or an
/// environment sitting under it, flattened into document order so the panel
/// renders exactly like the table of contents.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FormalEntryDto {
    /// true for a section or subsection heading, false for an environment.
    /// Depth alone cannot tell them apart: an environment indents to however
    /// many headings are standing above it, so it can sit at any depth.
    pub heading: bool,
    /// nesting level: section 0, subsection 1, environments below them
    pub depth: u8,
    /// as printed: "2 Results", "Theorem 3.1"
    pub label: String,
    pub page: u32,
    /// display-space y of the anchor (points, y-up) for precise scrolling
    pub y: f32,
    /// index of the anchor's first character in the page's character stream,
    /// so a search hit on the same page can be placed relative to it
    pub char_index: u32,
    /// display-space x of the anchor, when the destination carried one. Only
    /// the figure crop reads it, to tell which column a caption sits in.
    pub x: Option<f32>,
}

/// One row of the figure panel: a caption, and a crop of the artwork it
/// belongs to, ready to request through the render protocol.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FigureDto {
    /// as printed: "Figure 3", "Table 1"
    pub label: String,
    /// the caption text after the label, with LaTeX scripts restored
    pub title: String,
    pub page: u32,
    /// caption anchor (display space, y-up) - where clicking the row goes
    pub y: f32,
    /// the artwork above the caption, in device pixels at `scale_milli`
    pub tile: TileRect,
    pub scale_milli: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageTextDto {
    pub src: u32,
    pub runs: Vec<TextRun>,
    pub char_count: u32,
}

/// Where a real PDF link points. Internal destinations are resolved while the
/// source page is enumerated, keeping hover-time work to a single crop request.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LinkTarget {
    Internal {
        page: u32,
        x: Option<f32>,
        y: Option<f32>,
    },
    Uri {
        uri: String,
        citation: Option<CitationIdDto>,
    },
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "scheme", content = "value", rename_all = "camelCase")]
pub enum CitationIdDto {
    Doi(String),
    ArXiv(String),
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkDto {
    /// Display-normalized page space, y-up: [x, y, w, h].
    pub rect: [f32; 4],
    pub target: LinkTarget,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageLinksDto {
    pub src: u32,
    pub links: Vec<LinkDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSpecDto {
    pub doc_id: DocId,
    pub src: u32,
    pub tile: TileRect,
    pub scale_milli: u32,
    pub text: String,
    /// The pieces after the first, in reading order: a statement, footnote
    /// or reference running on at the top of the next column or page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<PreviewPartDto>,
    /// The linked row of a multi-line display, `[x, y, w, h]` as fractions
    /// of the first tile from its top-left corner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<[f32; 4]>,
    /// Where the link really goes, when its own destination does not carry
    /// the number its words name (a duplicate anchor): a click follows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goto: Option<PreviewGotoDto>,
}

/// A corrected link destination: a page in the file and a point on it.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewGotoDto {
    pub page: u32,
    pub x: Option<f32>,
    pub y: Option<f32>,
}

/// One further piece of a stitched preview.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPartDto {
    pub src: u32,
    pub tile: TileRect,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCitationDto {
    pub doc_id: DocId,
    pub title: Option<String>,
    pub page_count: u32,
    pub file_name: String,
    /// Canonical, root-contained path used by the normal guarded open flow.
    pub path: String,
    /// The cite key of the paper record holding this file, if there is one,
    /// so a caller that wants to cite what it resolved needs no second call.
    pub cite_key: Option<String>,
    pub preview: PreviewSpecDto,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatusDto {
    /// Every folder in the library. Was a single optional root.
    pub roots: Vec<String>,
    pub indexed: u32,
    pub total: u32,
    pub scanning: bool,
    /// Documents whose full text has been extracted for search. Separate from
    /// `indexed`, which counts metadata only - a document is findable by
    /// citation long before it is findable by its contents.
    pub text_indexed: u32,
    pub text_total: u32,
    /// Folders in the library that are gone from where they were, and
    /// could not be found elsewhere (`library::relocate`): kept, so the
    /// user can locate or remove them, and never scanned.
    pub missing: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MatchDto {
    pub start: u32,
    pub len: u32,
    pub snippet: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageMatchesDto {
    pub src: u32,
    pub matches: Vec<MatchDto>,
}

/// One document that matched a library-wide search.
///
/// Carries the file rather than a `DocId`: nothing is open when a library
/// search runs, and the point of the result is to decide what to open.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHitDto {
    pub path: String,
    pub name: String,
    /// first-page title heuristic from the library scan, when there is one
    pub title: Option<String>,
    pub total_matches: u32,
    pub pages: Vec<PageMatchesDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySearchDto {
    pub documents: Vec<LibraryHitDto>,
    /// true when the result set hit its cap, so the UI can say so rather than
    /// implying the library holds nothing more
    pub truncated: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchQueryDto {
    pub pages: Vec<PageMatchesDto>,
    /// True when the global/per-page safety bound omitted further matches.
    pub truncated: bool,
    pub limit: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchStatusDto {
    pub indexed: u32,
    pub total: u32,
    pub truncated: bool,
    pub chars_indexed: u64,
}

/// One fillable-looking glyph found on a page - a drawn bubble or checkbox
/// that carries no form field of its own. See `engine::bubbles`.
#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BubbleDto {
    /// Index of the glyph in the page's character stream. Stable for a given
    /// page, so the frontend can key a shading to the bubble it fills.
    pub char_index: u32,
    /// Display-normalized page space, y-up - the same space text runs use.
    pub rect: RectDto,
    /// Nominal point size of the glyph's font, used to scale the shading dot
    /// when the glyph box is a loose fit.
    pub font_size_pt: f32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageBubblesDto {
    pub src: u32,
    pub bubbles: Vec<BubbleDto>,
}

/// One place a printed form leaves to write in - a rule, an empty box, the
/// free part of a labelled cell, a comb row - found from what the page draws
/// (see `engine::blanks`).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BlankDto {
    /// Display-normalized page space, y-up. For a `line` the bottom edge is
    /// the rule itself, where the writing's baseline goes.
    pub rect: RectDto,
    /// `line`, `box`, `cell`, `comb` or `check`.
    pub kind: String,
    /// What to write in it at: the size of the label beside it, clamped to
    /// a readable range and to the room the blank has.
    pub font_size_pt: f32,
    /// For a comb: how many character cells it is divided into.
    pub cells: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageBlanksDto {
    pub src: u32,
    pub blanks: Vec<BlankDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FormFieldDto {
    pub name: String,
    pub kind: String,
    pub value: String,
    pub page: u32,
    pub read_only: bool,
    /// The widget's position in its page's annotation list.
    ///
    /// This, with `page`, is the only stable identity one *control* has.
    /// `name` is not: every button in a radio group shares its field's name,
    /// so a name alone cannot say which of them was clicked.
    pub index: u32,
    /// Display-normalized page space, y-up - the same space text runs use.
    pub rect: RectDto,
    /// The "on" state this widget turns its field to, for checkboxes and
    /// radio buttons. Empty for every other kind.
    pub export_value: String,
    /// Whether this particular widget is currently on.
    pub checked: bool,
    /// For a signature field: whether it already holds a signature.
    pub signed: bool,
    /// The field's tooltip (/TU), which forms use as the human label.
    pub tooltip: String,
    pub required: bool,
    pub multiline: bool,
    pub password: bool,
    /// Text fields divided into /MaxLen equally spaced cells.
    pub comb: bool,
    pub no_scroll: bool,
    /// List boxes that accept more than one selection.
    pub multi_select: bool,
    /// Combo boxes that also take typed text.
    pub editable: bool,
    /// Longest value a text field accepts; 0 when unlimited.
    pub max_len: u32,
    /// Font size from the default appearance string; 0 means auto-size.
    pub font_size: f32,
    /// Quadding: 0 left, 1 centred, 2 right.
    pub align: u8,
    /// Text colour from the default appearance string, `#rrggbb`.
    pub color: String,
    /// The choices of a combo or list box, in file order.
    pub options: Vec<FormOptionDto>,
    /// Indices into `options` currently selected.
    pub selected: Vec<u32>,
    /// What resetting the form restores: /DV for text and editable combos.
    pub default_value: String,
    /// Option indices /DV selects, for combo and list boxes.
    pub default_selected: Vec<u32>,
    /// Whether /DV turns this checkbox or radio widget on.
    pub default_checked: bool,
    /// JavaScript actions attached to the field or widget. Never run; counted
    /// so the UI can say what it did not do.
    pub script_count: u32,
    /// Position in the document's form order (Tab order), from 0.
    pub tab_order: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FormOptionDto {
    /// What the reader sees.
    pub label: String,
    /// What is stored in /V when it is chosen.
    pub export: String,
}

/// A document's form: its fields, and whether it also carries XFA.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormDto {
    pub fields: Vec<FormFieldDto>,
    /// The document has an XFA form. With no AcroForm widgets alongside, it
    /// is an XFA-only form, which PDFium (and so SpeedyF) cannot fill.
    pub xfa: bool,
    /// Per field name, the standard Acrobat helpers its scripts call.
    pub behaviours:
        std::collections::BTreeMap<String, crate::engine::forms::scripts::FieldBehaviour>,
    /// Fields with a calculation, in the order the form recalculates them.
    pub calc_order: Vec<String>,
    /// How many scripts the form carries and how many were recognised.
    pub scripts: crate::engine::forms::scripts::ScriptSummary,
}

/// One checkbox or radio button the user toggled, identified by the widget
/// itself rather than by its field's name.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanFormButton {
    pub page: u32,
    pub index: u32,
    pub checked: bool,
}

/// A combo or list box value. `selected` holds option indices; `text`, when
/// present, is free text typed into an editable combo and wins over them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanFormChoice {
    pub field: String,
    pub selected: Vec<u32>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OutlineNodeDto {
    pub title: String,
    /// destination page index, if the bookmark resolves to one (a GoTo dest
    /// or a GoTo action) - None for bookmarks pointing elsewhere (external
    /// URIs, unrecognized actions).
    pub page: Option<u32>,
    /// destination y in page space (points, y-up), when the destination
    /// specifies one - /Fit destinations do not
    pub y: Option<f32>,
    pub children: Vec<OutlineNodeDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SaveResultDto {
    pub path: String,
    pub bytes: u64,
    pub duration_ms: u64,
    /// What to reopen the saved file with, when it is password protected.
    pub reopen_password: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct EngineMetricsDto {
    pub rendered: u64,
    pub skipped_stale: u64,
    pub cache_hits: u64,
    pub cache_lookups: u64,
    pub page_cache_bytes: u64,
    pub page_cache_budget: u64,
    pub thumb_cache_bytes: u64,
    pub thumb_cache_budget: u64,
    pub preview_cache_bytes: u64,
    pub preview_cache_budget: u64,
    pub text_bytes: u64,
    pub text_budget: u64,
    pub pages_indexed: u64,
    pub queue_depth: u64,
}

// ---------- Edit plan (mirrors the TypeScript EditPlan exactly) ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RectDto {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct PointDto {
    pub x: f32,
    pub y: f32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct QuadDto {
    pub p1: PointDto,
    pub p2: PointDto,
    pub p3: PointDto,
    pub p4: PointDto,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanAnnot {
    pub kind: String,
    pub rect: RectDto,
    pub color: String,
    pub opacity: f32,
    #[serde(default)]
    pub stroke_width: Option<f32>,
    #[serde(default)]
    pub quads: Option<Vec<QuadDto>>,
    #[serde(default)]
    pub strokes: Option<Vec<Vec<PointDto>>>,
    #[serde(default)]
    pub text: Option<String>,
    /// The artwork of a visual signature (`kind: "signature"`).
    #[serde(default)]
    pub signature: Option<SignatureArt>,
    /// Write a signature into the page content instead of as an annotation.
    #[serde(default)]
    pub flatten: bool,
    /// Which Fill & Sign mark (`kind: "mark"`): check, cross, dot, line or
    /// circle. See `engine/marks.rs`.
    #[serde(default)]
    pub mark: Option<String>,
}

/// A visual signature's artwork, in its own box of `w` x `h` units, y down.
///
/// The same shape the frontend stores and draws, and the same JSON SpeedyF
/// keeps inside the Stamp it writes, so a saved signature reopens as the
/// signature it was rather than as a picture of one. See `engine/signature.rs`.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SignatureArt {
    /// Strokes drawn with a pointer, as smoothed polylines.
    Drawn {
        w: f32,
        h: f32,
        strokes: Vec<Vec<PointDto>>,
        /// Pen width, in the same units as the box.
        width: f32,
    },
    /// A name set in one of the bundled handwriting fonts. `d` is the outline
    /// as SVG path data, for display; saving regenerates it from the font.
    Typed {
        w: f32,
        h: f32,
        text: String,
        style: String,
        d: String,
    },
    /// An imported picture: base64 PNG with a transparent background.
    Image { w: f32, h: f32, png: String },
}

/// One annotation read back out of a PDF.
///
/// Mirrors the TypeScript `Annotation` model, plus `index` - the annotation's
/// position in PDFium's enumeration of its source page. That index is the
/// identity the save path uses to decide which annotations to replace and
/// which to leave exactly as they were imported.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationDto {
    pub index: u32,
    pub kind: String,
    pub rect: RectDto,
    pub color: String,
    pub opacity: f32,
    pub stroke_width: Option<f32>,
    pub quads: Option<Vec<QuadDto>>,
    pub strokes: Option<Vec<Vec<PointDto>>>,
    pub text: Option<String>,
    pub font_size_pt: Option<f32>,
    #[serde(flatten)]
    pub text_style: TextStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<SignatureArt>,
    /// A Fill & Sign mark's shape (`kind: "mark"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    /// A text box written one character a cell (a comb row on a form).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comb_cells: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextFontFamily {
    #[default]
    Helvetica,
    #[serde(rename = "Times-Roman")]
    TimesRoman,
    Courier,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TextStyle {
    pub font_family: TextFontFamily,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PageAnnotationsDto {
    pub src: u32,
    pub annots: Vec<AnnotationDto>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanText {
    pub rect: RectDto,
    pub text: String,
    pub font_size_pt: f32,
    pub color: String,
    pub opacity: f32,
    #[serde(flatten)]
    pub style: TextStyle,
    /// Write one character per cell across the box: text filled into a comb
    /// row on a printed form.
    #[serde(default)]
    pub comb_cells: Option<u32>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanImage {
    pub rect: RectDto,
    pub source_path: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanPage {
    pub src_index: Option<u32>,
    /// The open document `src_index` is a page of, when it is not the one
    /// being saved: a page inserted from another PDF. That document is read
    /// from its own file at save, with its own password.
    #[serde(default)]
    pub source: Option<DocId>,
    pub width_pt: f32,
    pub height_pt: f32,
    /// extra rotation to add on top of the page's existing /Rotate
    pub rotation: u16,
    pub annots: Vec<PlanAnnot>,
    pub texts: Vec<PlanText>,
    pub images: Vec<PlanImage>,
    /// Annotation indices on the *source* page to drop before writing this
    /// page's own annotations.
    ///
    /// Only annotations SpeedyF owns and the user actually touched appear
    /// here. Anything untouched is left exactly as imported, because a
    /// highlight made in another tool carries an author, dates, a popup and an
    /// appearance stream that this model does not hold - rewriting it through
    /// our own shape would quietly throw all of that away.
    #[serde(default)]
    pub drop_src_annots: Vec<u32>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EditPlan {
    pub pages: Vec<PlanPage>,
    /// Text field values, keyed by field name.
    pub form: Vec<(String, String)>,
    /// Checkbox and radio states, keyed by the widget's page and annotation
    /// index - see `PlanFormButton`.
    #[serde(default)]
    pub form_buttons: Vec<PlanFormButton>,
    /// Combo and list box selections, keyed by field name.
    #[serde(default)]
    pub form_choices: Vec<PlanFormChoice>,
    /// Apply redactions / remove hidden information (`engine::redact`).
    #[serde(default)]
    pub scrub: crate::engine::redact::ScrubPlan,
    /// Formatted page text for text fields whose /V stays raw: name, text,
    /// and the colour a red negative style asks for. See `forms::appearance`.
    #[serde(default)]
    pub form_display: Vec<(String, String, Option<bool>)>,
    /// Fields created, changed or deleted in Prepare form mode, and the
    /// flatten-form switch. See `forms::design`.
    #[serde(default)]
    pub form_design: Option<PlanFormDesign>,
}

/// What Prepare form mode changes in a document's AcroForm at save.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanFormDesign {
    /// New fields, and existing ones whose properties or place changed.
    #[serde(default)]
    pub fields: Vec<PlanDesignField>,
    /// Existing widgets to remove.
    #[serde(default)]
    pub deleted: Vec<PlanWidgetRef>,
    /// Pages whose Tab order was set by hand.
    #[serde(default)]
    pub tab_orders: Vec<PlanTabOrder>,
    /// Merge every widget's appearance into its page and remove the form.
    #[serde(default)]
    pub flatten: bool,
}

impl PlanFormDesign {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
            && self.deleted.is_empty()
            && self.tab_orders.is_empty()
            && !self.flatten
    }
}

/// A widget already in the file, as the frontend last read it: its output
/// page, its field's full name and its rect there (display space). Widgets
/// are found by name and nearest rect rather than by annotation index,
/// which other edits in the same save can shift.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanWidgetRef {
    pub page: u32,
    pub name: String,
    pub rect: RectDto,
}

/// One field as Prepare form mode describes it. A field with an `origin`
/// is an existing widget being changed; one without is created.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanDesignField {
    /// The frontend's id for it, which tab orders refer to.
    pub key: String,
    #[serde(default)]
    pub origin: Option<PlanWidgetRef>,
    /// Output page index.
    pub page: u32,
    /// Display space, y-up.
    pub rect: RectDto,
    /// text, checkbox, radio, combo, list or signature.
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub read_only: bool,
    /// Text, a choice's export value, or for a checkbox or radio its export
    /// value to start checked.
    #[serde(default)]
    pub default_value: String,
    /// 0 is auto.
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub align: u8,
    #[serde(default)]
    pub max_len: u32,
    #[serde(default)]
    pub comb: bool,
    #[serde(default)]
    pub multiline: bool,
    #[serde(default)]
    pub options: Vec<FormOptionDto>,
    /// The on-state of a checkbox or radio widget.
    #[serde(default)]
    pub export_value: String,
    /// Draw a thin border round the widget.
    #[serde(default)]
    pub border: bool,
    #[serde(default)]
    pub format: Option<PlanFieldFormat>,
    #[serde(default)]
    pub calc: Option<PlanFieldCalc>,
    /// For an existing field: `format` replaces its keystroke and format
    /// actions. Unset, those are left as they are - they may be scripts
    /// SpeedyF could not read, which must not be lost.
    #[serde(default)]
    pub format_set: bool,
    /// For an existing field: `calc` replaces its calculate action.
    #[serde(default)]
    pub calc_set: bool,
    /// For an existing field: draw a new appearance. Unset, the file's own
    /// is kept, moved with the widget.
    #[serde(default)]
    pub restyle: bool,
}

/// A field format, written as the standard Acrobat helper calls.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanFieldFormat {
    Number {
        decimals: u32,
        #[serde(default)]
        sep_style: u8,
        #[serde(default)]
        neg_style: u8,
        #[serde(default)]
        currency: String,
        #[serde(default = "default_true")]
        prepend: bool,
    },
    Percent {
        decimals: u32,
        #[serde(default)]
        sep_style: u8,
    },
    Date {
        format: String,
    },
    Time {
        format: String,
    },
    /// 0 zip, 1 zip+4, 2 phone, 3 SSN.
    Special {
        style: u8,
    },
    Mask {
        mask: String,
    },
}

fn default_true() -> bool {
    true
}

/// AFSimple_Calculate: SUM, PRD, AVG, MIN or MAX over `fields`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanFieldCalc {
    pub op: String,
    pub fields: Vec<String>,
}

/// A page's Tab order: design keys of new or changed fields, or refs to
/// untouched existing widgets.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanTabOrder {
    pub page: u32,
    /// The page's /Tabs: R rows, C columns, S as listed.
    #[serde(default)]
    pub mode: String,
    pub order: Vec<PlanTabEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanTabEntry {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub widget: Option<PlanWidgetRef>,
}

/// A field Prepare form mode proposes from a printed blank.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProposedFieldDto {
    pub page: u32,
    pub rect: RectDto,
    /// text or checkbox.
    pub kind: String,
    /// From the nearest label, unique in the document.
    pub name: String,
    /// The label text it was named from, for the tooltip; may be empty.
    pub label: String,
    pub font_size: f32,
    /// Comb cells; 0 when not a comb.
    pub max_len: u32,
    pub comb: bool,
    pub multiline: bool,
    /// The blank kind it came from.
    pub blank: String,
}
