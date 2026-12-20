//! Markup export: one annotated PDF to send back to an author.
//!
//! Everything happens on the SOURCE document itself, never on a rebuilt copy,
//! so its links, outline, metadata, structure tree and form all survive:
//!
//!   1. every page is widened on the right by `margin_pt`, in display space;
//!   2. each margin sheet (a one-page PDF captured from HTML, see
//!      `markup_capture`) is placed into its page's new strip as a form XObject,
//!      and the web and mail links the capture put on it are written again as
//!      URI links over where they now sit (a form XObject has no annotations);
//!   3. comment marks become real annotations (highlight, strikeout, square),
//!      and each comment's number is drawn into the page by its phrase
//!      (`MarkKind::Label`: a small tag with the number, page content, so it
//!      prints and matches its note's badge in the margin);
//!   4. feedback sheets (the frontend sends them only as a last resort, for
//!      notes a margin cannot hold) are appended as pages;
//!   5. PDFium saves all of that as an incremental update
//!      (`save::save_incremental`), so the original bytes are kept verbatim
//!      at the start of the output;
//!   6. a second incremental update, written with lopdf, adds what PDFium's API
//!      cannot express: internal GoTo links carrying a /Dest (sheet links, and
//!      each label's link to its note in the strip), and Caret
//!      annotations. If that pass fails the export still succeeds, without
//!      links and with carets downgraded to text notes.
//!
//! The output then goes through the same reopen-verify and atomic rename every
//! save does (`save::verified_atomic_replace`).
//!
//! Coordinates arrive in the display-normalized page space the annotation
//! tools use (y-up, origin at the displayed crop-box bottom-left, pt);
//! `save::PageSpace` maps them to user space. Widening keeps that display
//! origin fixed, so the original content does not move.

use crate::engine::render;
use crate::engine::save::{save_incremental, verified_atomic_replace, PageSpace};
use crate::engine::types::RectDto;
use crate::errors::{AppError, AppResult};
use pdfium_render::prelude::{
    Pdfium, PdfiumError, PdfiumInternalError, PdfiumLibraryBindings, FPDF_ANNOTATION,
    FPDF_DOCUMENT, FPDF_PAGE, FS_QUADPOINTSF, FS_RECTF,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::raw::{c_int, c_ulong, c_void};
use std::path::Path;

/// Widest margin accepted, in pt (20 inches).
pub const MAX_MARGIN_PT: f32 = 1440.0;
/// PDF's own page size limit.
const MAX_SHEET_PT: f32 = 14_400.0;
const MAX_SHEETS: usize = 5_000;
const MAX_MARKS: usize = 50_000;
const MAX_LINKS: usize = 50_000;
const MAX_HTML_BYTES: usize = 64 << 20;
const MAX_CONTENTS_CHARS: usize = 20_000;
/// A label is a comment number: a few characters at most.
const MAX_LABEL_CHARS: usize = 6;
/// How much of its ink is in a label's ground, and how round its corners
/// are, as a share of its height.
const LABEL_WASH: f32 = 0.16;
const LABEL_CORNER_SHARE: f32 = 0.2;
/// A label's number, as a share of its tag's height.
const LABEL_TEXT_SHARE: f32 = 0.78;
/// Helvetica's cap (and digit) height, as a share of the font size.
const HELVETICA_CAP: f32 = 0.718;

const ANNOT_TEXT: c_int = 1;
const ANNOT_LINK: c_int = 2;
const ANNOT_SQUARE: c_int = 5;
const ANNOT_HIGHLIGHT: c_int = 9;
const ANNOT_STRIKEOUT: c_int = 12;
const ANNOT_FLAG_PRINT: c_int = 4;
const COLORTYPE_COLOR: u32 = 0;
const FILL_ALTERNATE: c_int = 1;
/// The rule between the page and its margin: light grey, half a point.
const RULE_GREY: u32 = 208;
const RULE_WIDTH: f32 = 0.5;

// ---------------------------------------------------------------------------
// Request / result (camelCase on the wire; see the markup contract)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MarkupExportRequest {
    pub source: String,
    /// The open document it was laid out for, which `source` must still be.
    #[serde(default)]
    pub doc_id: Option<crate::engine::types::DocId>,
    pub dest: String,
    pub margin_pt: f32,
    #[serde(default)]
    pub marks: Vec<MarkupMark>,
    #[serde(default)]
    pub sheets: Vec<MarkupSheet>,
    /// Extra CSS for the print page; only the capture reads it.
    #[serde(default)]
    pub css: Option<String>,
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct MarkupQuad {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub x3: f32,
    pub y3: f32,
    pub x4: f32,
    pub y4: f32,
}

impl MarkupQuad {
    fn points(&self) -> [(f32, f32); 4] {
        [
            (self.x1, self.y1),
            (self.x2, self.y2),
            (self.x3, self.y3),
            (self.x4, self.y4),
        ]
    }

    /// The quad's axis-aligned display bounds as `[l, b, r, t]`.
    fn bounds(&self) -> [f32; 4] {
        let pts = self.points();
        let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in pts {
            out[0] = out[0].min(x);
            out[1] = out[1].min(y);
            out[2] = out[2].max(x);
            out[3] = out[3].max(y);
        }
        out
    }
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Highlight,
    Strikeout,
    Caret,
    Square,
    /// A comment's number by its phrase: a small filled pill in the mark's
    /// colour with the number (`contents`) in white, drawn into the page's
    /// content so it prints and needs no annotation support. `rect` is the
    /// pill, display space.
    Label,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MarkupMark {
    pub page: u32,
    pub kind: MarkKind,
    #[serde(default)]
    pub quads: Option<Vec<MarkupQuad>>,
    #[serde(default)]
    pub rect: Option<RectDto>,
    pub color: String,
    #[serde(default)]
    pub contents: String,
    /// Where a click on a label goes: its note in the margin strip. Only
    /// labels carry one; the link covers the pill.
    #[serde(default)]
    pub target: Option<LinkTarget>,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SheetKind {
    Margin,
    Feedback,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MarkupSheet {
    pub kind: SheetKind,
    /// The source page a margin sheet belongs to. Ignored for feedback.
    #[serde(default)]
    pub page: Option<u32>,
    pub width_pt: f32,
    pub height_pt: f32,
    pub html: String,
    #[serde(default)]
    pub links: Vec<SheetLink>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct SheetLink {
    /// Sheet-relative, CSS px == pt, top-left origin.
    pub rect: RectDto,
    pub target: LinkTarget,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LinkTarget {
    /// `y` is pt from the sheet's top.
    Sheet {
        sheet: usize,
        #[serde(default)]
        y: f32,
    },
    /// `y` is display pt from the page's top.
    Page {
        page: u32,
        #[serde(default)]
        y: f32,
    },
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MarkupExportResult {
    pub path: String,
    /// Pages in the written file.
    pub pages: u32,
    /// Internal links written. Fewer than requested only when the link pass
    /// could not run on this file (it is then 0).
    pub links: u32,
}

// ---------------------------------------------------------------------------
// Validation (pure apart from the same-file check)
// ---------------------------------------------------------------------------

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn rect_ok(r: &RectDto) -> bool {
    finite(&[r.x, r.y, r.w, r.h]) && r.w >= 0.0 && r.h >= 0.0
}

/// `#rrggbb` -> 0..255 channels.
pub(crate) fn parse_hex_color(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Whether two paths name one file: by identity when both exist (catches
/// symlinks and hard links), by canonical path otherwise.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return ma.dev() == mb.dev() && ma.ino() == mb.ino();
        }
    }
    let canon = |p: &Path| -> std::path::PathBuf {
        if let Ok(c) = p.canonicalize() {
            return c;
        }
        match (p.parent(), p.file_name()) {
            (Some(dir), Some(name)) => dir
                .canonicalize()
                .map(|d| d.join(name))
                .unwrap_or_else(|_| p.to_path_buf()),
            _ => p.to_path_buf(),
        }
    };
    canon(a) == canon(b)
}

/// Everything about a request that can be checked without opening the PDF.
/// Page indices are checked against the document on the worker.
pub fn validate(req: &MarkupExportRequest) -> AppResult<()> {
    let bad = |m: &str| Err(AppError::Unsupported(format!("markup export: {m}")));
    let source = Path::new(&req.source);
    let dest = Path::new(&req.dest);
    if !source.is_absolute() || !dest.is_absolute() {
        return bad("source and destination must be absolute paths");
    }
    if !source.is_file() {
        return Err(AppError::Io(format!("not a readable file: {}", req.source)));
    }
    if same_file(source, dest) {
        return bad("the destination must not be the source file");
    }
    if dest.is_dir() {
        return bad("the destination is a folder");
    }
    if !(req.margin_pt.is_finite() && req.margin_pt > 0.0 && req.margin_pt <= MAX_MARGIN_PT) {
        return bad("margin width out of range");
    }
    if req.sheets.len() > MAX_SHEETS || req.marks.len() > MAX_MARKS {
        return bad("too many sheets or marks");
    }
    let html_bytes: usize = req.sheets.iter().map(|s| s.html.len()).sum::<usize>()
        + req.css.as_ref().map_or(0, String::len);
    if html_bytes > MAX_HTML_BYTES {
        return bad("sheets too large");
    }
    let target_ok = |target: &LinkTarget| match *target {
        LinkTarget::Sheet { sheet, y } => sheet < req.sheets.len() && y.is_finite(),
        LinkTarget::Page { y, .. } => y.is_finite(),
    };
    let mut margin_pages = HashSet::new();
    let mut links = req.marks.iter().filter(|m| m.target.is_some()).count();
    for sheet in &req.sheets {
        let size_ok = |v: f32| (1.0..=MAX_SHEET_PT).contains(&v);
        if !size_ok(sheet.width_pt) || !size_ok(sheet.height_pt) {
            return bad("sheet size out of range");
        }
        if sheet.kind == SheetKind::Margin {
            let Some(page) = sheet.page else {
                return bad("a margin sheet needs a page");
            };
            if !margin_pages.insert(page) {
                return bad("two margin sheets for one page");
            }
        }
        links += sheet.links.len();
        for link in &sheet.links {
            if !rect_ok(&link.rect) {
                return bad("bad link rectangle");
            }
            if !target_ok(&link.target) {
                return bad("bad link target");
            }
        }
    }
    if links > MAX_LINKS {
        return bad("too many links");
    }
    for mark in &req.marks {
        if parse_hex_color(&mark.color).is_none() {
            return bad("mark color must be #rrggbb");
        }
        if mark.contents.chars().count() > MAX_CONTENTS_CHARS {
            return bad("mark text too long");
        }
        let quads_ok = mark
            .quads
            .as_ref()
            .is_some_and(|q| !q.is_empty() && q.iter().all(|q| finite(&q.bounds())));
        let rect_given = mark.rect.as_ref().is_some_and(rect_ok);
        if mark.quads.as_ref().is_some_and(|q| !q.is_empty()) && !quads_ok {
            return bad("bad mark quads");
        }
        if !quads_ok && !rect_given {
            return bad("a mark needs quads or a rect");
        }
        if mark.kind == MarkKind::Label
            && (!rect_given
                || mark.contents.is_empty()
                || mark.contents.chars().count() > MAX_LABEL_CHARS
                || !mark.contents.chars().all(|c| c.is_ascii_graphic()))
        {
            return bad("a label needs a rect and a short ASCII text");
        }
        if let Some(target) = &mark.target {
            if mark.kind != MarkKind::Label || !target_ok(target) {
                return bad("only a label links, to a page or a sheet");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Geometry (pure)
// ---------------------------------------------------------------------------

/// A box as `[left, bottom, right, top]` in user space.
pub(crate) type Bounds = [f32; 4];

/// Normalize `/Rotate` to 0, 90, 180 or 270.
pub(crate) fn normalize_rotation(deg: i64) -> u16 {
    (deg.rem_euclid(360) / 90 * 90) as u16
}

/// The box widened by `m` on the edge that DISPLAYS as its right edge.
///
/// Under `/Rotate` the displayed right edge is a different user-space edge:
/// 0 -> right, 90 -> top, 180 -> left, 270 -> bottom. The displayed origin
/// (bottom-left) is never on that edge, so nothing already on the page moves.
pub(crate) fn widen_display_right(b: Bounds, rot: u16, m: f32) -> Bounds {
    let [l, bo, r, t] = b;
    match rot {
        90 => [l, bo, r, t + m],
        180 => [l - m, bo, r, t],
        270 => [l, bo - m, r, t],
        _ => [l, bo, r + m, t],
    }
}

pub(crate) fn union(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Displayed (width, height) of a crop box under a rotation.
pub(crate) fn display_size(crop: Bounds, rot: u16) -> (f32, f32) {
    let (w, h) = (crop[2] - crop[0], crop[3] - crop[1]);
    if rot == 90 || rot == 270 {
        (h, w)
    } else {
        (w, h)
    }
}

/// A PDF matrix `[a b c d e f]`: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    /// The matrix of an affine map, sampled at three points.
    pub(crate) fn sample(map: impl Fn(f32, f32) -> (f32, f32)) -> Affine {
        let (e, f) = map(0.0, 0.0);
        let (x1, y1) = map(1.0, 0.0);
        let (x2, y2) = map(0.0, 1.0);
        Affine {
            a: x1 - e,
            b: y1 - f,
            c: x2 - e,
            d: y2 - f,
            e,
            f,
        }
    }

    pub(crate) fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
}

/// One output page's display geometry, after widening.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageGeo {
    /// The (widened) crop box.
    pub crop: Bounds,
    pub rot: u16,
    /// Display width of the original content (the margin strip starts here).
    pub content_w: f32,
    /// Display height.
    pub h: f32,
}

impl PageGeo {
    fn space(&self) -> PageSpace {
        PageSpace::from_box(self.crop, self.rot)
    }

    /// A display-space rect as user-space bounds.
    fn rect_to_user(&self, r: &RectDto) -> Bounds {
        let ur = self.space().rect_to_user(r);
        [
            ur.left().value,
            ur.bottom().value,
            ur.right().value,
            ur.top().value,
        ]
    }

    /// A rect given top-left-origin relative to a box whose top-left sits at
    /// display `(x0, top of page)`, as user-space bounds.
    fn top_left_rect_to_user(&self, x0: f32, r: &RectDto) -> Bounds {
        self.rect_to_user(&RectDto {
            x: x0 + r.x,
            y: self.h - r.y - r.h,
            w: r.w,
            h: r.h,
        })
    }

    /// `/XYZ` left and top for a display point `y` pt below the page top.
    fn xyz(&self, y_from_top: f32) -> (f32, f32) {
        let y = (self.h - y_from_top).clamp(0.0, self.h);
        self.space().disp_to_user(0.0, y)
    }
}

/// The matrix placing a sheet page (user-space box `sheet_box`, unrotated)
/// into the margin strip of a widened page: sheet top-left at the strip's
/// top-left, 1 sheet pt == 1 display pt, upright on screen whatever the
/// page's `/Rotate`.
pub(crate) fn sheet_matrix(geo: &PageGeo, sheet_box: Bounds) -> Affine {
    let space = geo.space();
    let (sl, st) = (sheet_box[0], sheet_box[3]);
    Affine::sample(|sx, sy| space.disp_to_user(geo.content_w + (sx - sl), geo.h - (st - sy)))
}

/// Display corners UL, UR, LL, LR of a display box, mapped to user space in
/// that order, so a strikeout's line runs along the text even on a rotated
/// page.
fn quad_to_user(space: &PageSpace, b: [f32; 4]) -> FS_QUADPOINTSF {
    let [l, bo, r, t] = b;
    let (x1, y1) = space.disp_to_user(l, t);
    let (x2, y2) = space.disp_to_user(r, t);
    let (x3, y3) = space.disp_to_user(l, bo);
    let (x4, y4) = space.disp_to_user(r, bo);
    FS_QUADPOINTSF {
        x1,
        y1,
        x2,
        y2,
        x3,
        y3,
        x4,
        y4,
    }
}

fn quad_bounds(q: &FS_QUADPOINTSF) -> Bounds {
    let xs = [q.x1, q.x2, q.x3, q.x4];
    let ys = [q.y1, q.y2, q.y3, q.y4];
    [
        xs.iter().cloned().fold(f32::MAX, f32::min),
        ys.iter().cloned().fold(f32::MAX, f32::min),
        xs.iter().cloned().fold(f32::MIN, f32::max),
        ys.iter().cloned().fold(f32::MIN, f32::max),
    ]
}

// ---------------------------------------------------------------------------
// PDFium plumbing
// ---------------------------------------------------------------------------

struct DocGuard<'b> {
    b: &'b dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
}

impl Drop for DocGuard<'_> {
    fn drop(&mut self) {
        self.b.FPDF_CloseDocument(self.doc);
    }
}

/// A borrowed document handle, closed by its owner.
struct RawDoc(FPDF_DOCUMENT);

struct PageGuard<'b> {
    b: &'b dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
}

impl Drop for PageGuard<'_> {
    fn drop(&mut self) {
        self.b.FPDF_ClosePage(self.page);
    }
}

struct AnnotGuard<'b> {
    b: &'b dyn PdfiumLibraryBindings,
    annot: FPDF_ANNOTATION,
}

impl Drop for AnnotGuard<'_> {
    fn drop(&mut self) {
        self.b.FPDFPage_CloseAnnot(self.annot);
    }
}

fn load_page<'b>(
    b: &'b dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    index: usize,
) -> AppResult<PageGuard<'b>> {
    let page = b.FPDF_LoadPage(doc, index as c_int);
    if page.is_null() {
        return Err(AppError::Malformed(format!(
            "cannot load page {}",
            index + 1
        )));
    }
    Ok(PageGuard { b, page })
}

type BoxGetter = fn(
    &dyn PdfiumLibraryBindings,
    FPDF_PAGE,
    *mut f32,
    *mut f32,
    *mut f32,
    *mut f32,
) -> pdfium_render::prelude::FPDF_BOOL;

type BoxSetter = fn(&dyn PdfiumLibraryBindings, FPDF_PAGE, f32, f32, f32, f32);

fn read_box(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, get: BoxGetter) -> Option<Bounds> {
    let (mut l, mut bo, mut r, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let ok = get(b, page, &mut l, &mut bo, &mut r, &mut t) != 0;
    // Normalized: some writers store boxes with swapped corners.
    (ok && finite(&[l, bo, r, t]) && (r - l).abs() > 0.0 && (t - bo).abs() > 0.0)
        .then(|| [l.min(r), bo.min(t), l.max(r), bo.max(t)])
}

fn media_box(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> Option<Bounds> {
    read_box(b, page, |b, p, l, bo, r, t| {
        b.FPDFPage_GetMediaBox(p, l, bo, r, t)
    })
}

fn crop_box(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> Option<Bounds> {
    read_box(b, page, |b, p, l, bo, r, t| {
        b.FPDFPage_GetCropBox(p, l, bo, r, t)
    })
}

/// PDFium's effective page box: inherited boxes resolved.
fn bbox(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> Option<Bounds> {
    let mut rect = FS_RECTF {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
    if b.FPDF_GetPageBoundingBox(page, &mut rect) == 0 {
        return None;
    }
    let v = [rect.left, rect.bottom, rect.right, rect.top];
    (finite(&v) && v[2] > v[0] && v[3] > v[1]).then_some(v)
}

/// The box display coordinates are measured from: the page's own crop box,
/// else its media box (as `save::PageSpace::of` reads them), else PDFium's
/// effective box for pages that inherit theirs.
fn display_box(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> AppResult<Bounds> {
    crop_box(b, page)
        .or_else(|| media_box(b, page))
        .or_else(|| bbox(b, page))
        .ok_or_else(|| AppError::Malformed("page has no usable box".into()))
}

fn page_rotation(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> u16 {
    normalize_rotation(b.FPDFPage_GetRotation(page).clamp(0, 3) as i64 * 90)
}

fn page_geo(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> AppResult<PageGeo> {
    let crop = display_box(b, page)?;
    let rot = page_rotation(b, page);
    let (w, h) = display_size(crop, rot);
    Ok(PageGeo {
        crop,
        rot,
        content_w: w,
        h,
    })
}

/// Widen one page and return its new geometry. Media and crop box are both
/// written explicitly, so an inherited box can no longer disagree; trim,
/// bleed and art boxes the page carries are widened alike.
fn widen_page(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, m: f32) -> AppResult<PageGeo> {
    let crop = display_box(b, page)?;
    let rot = page_rotation(b, page);
    let media = media_box(b, page).unwrap_or(crop);
    let new_crop = widen_display_right(crop, rot, m);
    let new_media = union(media, new_crop);
    b.FPDFPage_SetMediaBox(page, new_media[0], new_media[1], new_media[2], new_media[3]);
    b.FPDFPage_SetCropBox(page, new_crop[0], new_crop[1], new_crop[2], new_crop[3]);
    let boxes: [(BoxGetter, BoxSetter); 3] = [
        (
            |b, p, l, bo, r, t| b.FPDFPage_GetTrimBox(p, l, bo, r, t),
            |b, p, l, bo, r, t| b.FPDFPage_SetTrimBox(p, l, bo, r, t),
        ),
        (
            |b, p, l, bo, r, t| b.FPDFPage_GetBleedBox(p, l, bo, r, t),
            |b, p, l, bo, r, t| b.FPDFPage_SetBleedBox(p, l, bo, r, t),
        ),
        (
            |b, p, l, bo, r, t| b.FPDFPage_GetArtBox(p, l, bo, r, t),
            |b, p, l, bo, r, t| b.FPDFPage_SetArtBox(p, l, bo, r, t),
        ),
    ];
    for (get, set) in boxes {
        if let Some(bx) = read_box(b, page, get) {
            let w = widen_display_right(bx, rot, m);
            set(b, page, w[0], w[1], w[2], w[3]);
        }
    }
    let (w, h) = display_size(crop, rot);
    Ok(PageGeo {
        crop: new_crop,
        rot,
        content_w: w,
        h,
    })
}

/// A filled, unstroked rectangle, in user space, inserted on top.
fn fill_rect(
    b: &dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    r: Bounds,
    rgb: [u32; 3],
) -> AppResult<()> {
    let obj = b.FPDFPageObj_CreateNewRect(r[0], r[1], r[2] - r[0], r[3] - r[1]);
    if obj.is_null() {
        return Err(AppError::Internal("cannot create a rectangle".into()));
    }
    b.FPDFPageObj_SetFillColor(obj, rgb[0], rgb[1], rgb[2], 255);
    b.FPDFPath_SetDrawMode(obj, FILL_ALTERNATE, 0);
    b.FPDFPage_InsertObject(page, obj);
    Ok(())
}

/// Paint the strip white (a crop box widened into a larger media box would
/// otherwise reveal whatever the original crop hid), then the sheet, then
/// the rule.
fn decorate_page(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    page: FPDF_PAGE,
    geo: &PageGeo,
    m: f32,
    sheet: Option<FPDF_DOCUMENT>,
) -> AppResult<()> {
    let strip = geo.rect_to_user(&RectDto {
        x: geo.content_w,
        y: 0.0,
        w: m,
        h: geo.h,
    });
    fill_rect(b, page, strip, [255, 255, 255])?;
    if let Some(sheet_doc) = sheet {
        let sheet_box = {
            let sp = load_page(b, sheet_doc, 0)?;
            media_box(b, sp.page)
                .or_else(|| bbox(b, sp.page))
                .ok_or_else(|| AppError::Malformed("sheet page has no box".into()))?
        };
        let xobject = b.FPDF_NewXObjectFromPage(doc, sheet_doc, 0);
        if xobject.is_null() {
            return Err(AppError::Internal("cannot import a margin sheet".into()));
        }
        let form = b.FPDF_NewFormObjectFromXObject(xobject);
        b.FPDF_CloseXObject(xobject);
        if form.is_null() {
            return Err(AppError::Internal("cannot place a margin sheet".into()));
        }
        let mx = sheet_matrix(geo, sheet_box);
        b.FPDFPageObj_Transform(
            form,
            mx.a as f64,
            mx.b as f64,
            mx.c as f64,
            mx.d as f64,
            mx.e as f64,
            mx.f as f64,
        );
        b.FPDFPage_InsertObject(page, form);
        for (uri, r) in sheet_uris(b, sheet_doc) {
            add_uri_link(b, page, map_bounds(&mx, r), &uri)?;
        }
    }
    let rule = geo.rect_to_user(&RectDto {
        x: geo.content_w,
        y: 0.0,
        w: RULE_WIDTH,
        h: geo.h,
    });
    fill_rect(b, page, rule, [RULE_GREY; 3])
}

/// Whether a link WebKit wrote into a captured sheet may stay: only links
/// out to the web or to mail. Every `<a>` in the sheet becomes a URI link,
/// and anything else (`#`, a relative href) resolves against the hidden
/// print page's own address, which means nothing to the reader.
pub(crate) fn keeps_sheet_uri(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if lower.starts_with("mailto:") {
        return true;
    }
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    !(host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host == "127.0.0.1"
        || host == "[::1]")
}

/// The URI a link annotation opens, or "" for any other kind of link.
fn annot_uri(b: &dyn PdfiumLibraryBindings, doc: FPDF_DOCUMENT, annot: FPDF_ANNOTATION) -> String {
    let link = b.FPDFAnnot_GetLink(annot);
    let action = if link.is_null() {
        std::ptr::null_mut()
    } else {
        b.FPDFLink_GetAction(link)
    };
    if action.is_null() {
        return String::new();
    }
    let len = b.FPDFAction_GetURIPath(doc, action, std::ptr::null_mut(), 0) as usize;
    let mut buf = vec![0u8; len];
    if len > 0 {
        b.FPDFAction_GetURIPath(doc, action, buf.as_mut_ptr() as *mut c_void, len as c_ulong);
    }
    String::from_utf8_lossy(&buf)
        .trim_end_matches('\0')
        .to_string()
}

/// Remove the link annotations of an appended sheet page that point back
/// into the app (see `keeps_sheet_uri`). The sheet's own links come from the
/// request and are written by the lopdf pass.
fn drop_capture_links(b: &dyn PdfiumLibraryBindings, doc: FPDF_DOCUMENT, page: FPDF_PAGE) {
    let count = b.FPDFPage_GetAnnotCount(page);
    for index in (0..count).rev() {
        let annot = b.FPDFPage_GetAnnot(page, index);
        if annot.is_null() {
            continue;
        }
        let guard = AnnotGuard { b, annot };
        if b.FPDFAnnot_GetSubtype(guard.annot) != ANNOT_LINK {
            continue;
        }
        let uri = annot_uri(b, doc, guard.annot);
        drop(guard);
        if !keeps_sheet_uri(&uri) {
            b.FPDFPage_RemoveAnnot(page, index);
        }
    }
}

/// The web and mail links of a captured margin sheet (`keeps_sheet_uri`),
/// as (URI, rect in the sheet's user space). A form XObject carries no
/// annotations, so these are written again on the page the sheet lands on.
fn sheet_uris(b: &dyn PdfiumLibraryBindings, sheet_doc: FPDF_DOCUMENT) -> Vec<(String, Bounds)> {
    let Ok(page) = load_page(b, sheet_doc, 0) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for index in 0..b.FPDFPage_GetAnnotCount(page.page) {
        let annot = b.FPDFPage_GetAnnot(page.page, index);
        if annot.is_null() {
            continue;
        }
        let guard = AnnotGuard { b, annot };
        if b.FPDFAnnot_GetSubtype(guard.annot) != ANNOT_LINK {
            continue;
        }
        let uri = annot_uri(b, sheet_doc, guard.annot);
        let mut r = FS_RECTF {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        if !keeps_sheet_uri(&uri) || b.FPDFAnnot_GetRect(guard.annot, &mut r) == 0 {
            continue;
        }
        let v = [
            r.left.min(r.right),
            r.bottom.min(r.top),
            r.left.max(r.right),
            r.bottom.max(r.top),
        ];
        if finite(&v) {
            out.push((uri.trim().to_string(), v));
        }
    }
    out
}

/// Bounds of a user-space box after an affine map.
fn map_bounds(m: &Affine, r: Bounds) -> Bounds {
    let corners = [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])];
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (x, y) in corners {
        let (x, y) = m.apply(x, y);
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

/// A borderless link annotation opening `uri`, in user space.
fn add_uri_link(
    b: &dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    rect: Bounds,
    uri: &str,
) -> AppResult<()> {
    let a = create_annot(b, page, ANNOT_LINK)?;
    set_rect(b, a.annot, rect);
    if b.FPDFAnnot_SetURI(a.annot, uri) == 0 {
        return Err(AppError::Internal("cannot write a web link".into()));
    }
    b.FPDFAnnot_SetBorder(a.annot, 0.0, 0.0, 0.0);
    Ok(())
}

fn create_annot<'b>(
    b: &'b dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    subtype: c_int,
) -> AppResult<AnnotGuard<'b>> {
    let annot = b.FPDFPage_CreateAnnot(page, subtype as _);
    if annot.is_null() {
        return Err(AppError::Internal("cannot create an annotation".into()));
    }
    Ok(AnnotGuard { b, annot })
}

fn set_rect(b: &dyn PdfiumLibraryBindings, annot: FPDF_ANNOTATION, r: Bounds) {
    let rect = FS_RECTF {
        left: r[0],
        bottom: r[1],
        right: r[2],
        top: r[3],
    };
    b.FPDFAnnot_SetRect(annot, &rect);
}

/// A caret the lopdf pass writes, in user space.
#[derive(Clone, Debug)]
struct PendingCaret {
    page: usize,
    rect: Bounds,
    rgb: [u8; 3],
    contents: String,
}

/// A GoTo link the lopdf pass writes.
#[derive(Clone, Debug)]
struct PendingLink {
    page: usize,
    rect: Bounds,
    dest_page: usize,
    left: f32,
    top: f32,
}

/// The mark's display box: its quads' union, else its rect.
fn mark_display_box(mark: &MarkupMark) -> Option<Bounds> {
    let from_quads = mark
        .quads
        .as_ref()
        .filter(|q| !q.is_empty())
        .map(|qs| qs.iter().map(MarkupQuad::bounds).reduce(union).unwrap());
    from_quads.or_else(|| mark.rect.as_ref().map(|r| [r.x, r.y, r.x + r.w, r.y + r.h]))
}

#[allow(clippy::too_many_arguments)]
fn add_mark(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    page: FPDF_PAGE,
    page_index: usize,
    geo: &PageGeo,
    mark: &MarkupMark,
    carets_as_notes: bool,
    carets: &mut Vec<PendingCaret>,
) -> AppResult<()> {
    let space = geo.space();
    let rgb = parse_hex_color(&mark.color).unwrap_or([0, 0, 0]);
    let Some(display) = mark_display_box(mark) else {
        return Ok(());
    };
    let to_user = |d: Bounds| {
        geo.rect_to_user(&RectDto {
            x: d[0],
            y: d[1],
            w: d[2] - d[0],
            h: d[3] - d[1],
        })
    };
    let annot = match mark.kind {
        MarkKind::Label => {
            let Some(r) = mark.rect.as_ref() else {
                return Ok(());
            };
            return draw_label(b, doc, page, geo, r, rgb, &mark.contents);
        }
        MarkKind::Caret if !carets_as_notes => {
            // A caret marks a point, not a span: a small box at the end of
            // the marked text, as Acrobat draws one.
            let user = to_user(caret_box(display));
            carets.push(PendingCaret {
                page: page_index,
                rect: user,
                rgb,
                contents: mark.contents.clone(),
            });
            return Ok(());
        }
        MarkKind::Caret => {
            let a = create_annot(b, page, ANNOT_TEXT)?;
            let tip = caret_box(display);
            set_rect(
                b,
                a.annot,
                to_user([tip[0], tip[3] - 18.0, tip[0] + 18.0, tip[3]]),
            );
            a
        }
        MarkKind::Square => {
            let a = create_annot(b, page, ANNOT_SQUARE)?;
            set_rect(b, a.annot, to_user(display));
            b.FPDFAnnot_SetBorder(a.annot, 0.0, 0.0, 1.5);
            a
        }
        MarkKind::Highlight | MarkKind::Strikeout => {
            let subtype = if mark.kind == MarkKind::Highlight {
                ANNOT_HIGHLIGHT
            } else {
                ANNOT_STRIKEOUT
            };
            let a = create_annot(b, page, subtype)?;
            let boxes: Vec<Bounds> = match mark.quads.as_ref().filter(|q| !q.is_empty()) {
                Some(qs) => qs.iter().map(MarkupQuad::bounds).collect(),
                None => vec![display],
            };
            let mut user: Option<Bounds> = None;
            for d in boxes {
                let q = quad_to_user(&space, d);
                b.FPDFAnnot_AppendAttachmentPoints(a.annot, &q);
                let qb = quad_bounds(&q);
                user = Some(user.map_or(qb, |u| union(u, qb)));
            }
            set_rect(b, a.annot, user.unwrap_or_else(|| to_user(display)));
            a
        }
    };
    b.FPDFAnnot_SetColor(
        annot.annot,
        COLORTYPE_COLOR as _,
        rgb[0] as u32,
        rgb[1] as u32,
        rgb[2] as u32,
        255,
    );
    if !mark.contents.is_empty() {
        b.FPDFAnnot_SetStringValue_str(annot.annot, "Contents", &mark.contents);
    }
    b.FPDFAnnot_SetFlags(annot.annot, ANNOT_FLAG_PRINT);
    Ok(())
}

/// A number by a phrase (`MarkKind::Label`): a small tag, `text`
/// in `rgb` on a pale wash of it (`wash` in kindColors.ts), as the badge of
/// its note is. Both are
/// built in display space and mapped to user space with the page's own
/// display-to-user matrix, so they sit upright on screen on a rotated page.
pub(crate) fn draw_label(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    page: FPDF_PAGE,
    geo: &PageGeo,
    r: &RectDto,
    rgb: [u8; 3],
    text: &str,
) -> AppResult<()> {
    let space = geo.space();
    let to_user = Affine::sample(|x, y| space.disp_to_user(x, y));
    let transform = |obj, m: &Affine| {
        b.FPDFPageObj_Transform(
            obj, m.a as f64, m.b as f64, m.c as f64, m.d as f64, m.e as f64, m.f as f64,
        );
    };
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let rad = r.h.min(r.w) * LABEL_CORNER_SHARE;
    // Bezier handle for a quarter circle.
    let k = rad * 0.552_284_8;
    let path = b.FPDFPageObj_CreateNewPath(x0 + rad, y0);
    if path.is_null() {
        return Err(AppError::Internal("cannot create a label".into()));
    }
    b.FPDFPath_LineTo(path, x1 - rad, y0);
    b.FPDFPath_BezierTo(path, x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    b.FPDFPath_LineTo(path, x1, y1 - rad);
    b.FPDFPath_BezierTo(path, x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    b.FPDFPath_LineTo(path, x0 + rad, y1);
    b.FPDFPath_BezierTo(path, x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    b.FPDFPath_LineTo(path, x0, y0 + rad);
    b.FPDFPath_BezierTo(path, x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    b.FPDFPath_Close(path);
    let wash = rgb.map(|c| (255.0 - (255.0 - c as f32) * LABEL_WASH).round() as u32);
    b.FPDFPageObj_SetFillColor(path, wash[0], wash[1], wash[2], 255);
    b.FPDFPath_SetDrawMode(path, FILL_ALTERNATE, 0);
    transform(path, &to_user);
    b.FPDFPage_InsertObject(page, path);

    let size = r.h * LABEL_TEXT_SHARE;
    let obj = b.FPDFPageObj_NewTextObj(doc, "Helvetica-Bold", size);
    if obj.is_null() {
        return Err(AppError::Internal("cannot create a label's text".into()));
    }
    b.FPDFText_SetText_str(obj, text);
    b.FPDFPageObj_SetFillColor(obj, rgb[0] as u32, rgb[1] as u32, rgb[2] as u32, 255);
    let (mut l, mut bo, mut ri, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let width = if b.FPDFPageObj_GetBounds(obj, &mut l, &mut bo, &mut ri, &mut t) != 0 {
        ri - l
    } else {
        l = 0.0;
        size * 0.556 * text.chars().count() as f32
    };
    let tx = x0 + (r.w - width) / 2.0 - l;
    let ty = y0 + (r.h - size * HELVETICA_CAP) / 2.0;
    transform(
        obj,
        &Affine {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: tx,
            f: ty,
        },
    );
    transform(obj, &to_user);
    b.FPDFPage_InsertObject(page, obj);
    Ok(())
}

/// A caret's box in display space: at the right end of the marked span,
/// along its baseline.
fn caret_box(display: Bounds) -> Bounds {
    let h = (display[3] - display[1]).clamp(4.0, 14.0);
    let w = h * 0.7;
    let x = display[2];
    [
        x - w / 2.0,
        display[1] - h * 0.35,
        x + w / 2.0,
        display[1] + h * 0.65,
    ]
}

/// What the PDFium pass wrote, plus the work left for the lopdf pass.
struct PdfiumPass {
    pages: u32,
    links: Vec<PendingLink>,
    carets: Vec<PendingCaret>,
}

/// Edit the source in memory and save it to `out` as an incremental update
/// (`save::save_incremental`).
fn pdfium_pass(
    pdfium: &Pdfium,
    req: &MarkupExportRequest,
    sheet_pdfs: &[Vec<u8>],
    carets_as_notes: bool,
    out: &Path,
) -> AppResult<PdfiumPass> {
    let b = pdfium.bindings();
    if sheet_pdfs.len() != req.sheets.len() {
        return Err(AppError::Internal(format!(
            "{} sheets captured for {} requested",
            sheet_pdfs.len(),
            req.sheets.len()
        )));
    }
    let document = pdfium
        .load_pdf_from_file(&req.source, None)
        .map_err(|e| match e {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                AppError::PasswordRequired
            }
            other => AppError::Malformed(format!("cannot open the source: {other:?}")),
        })?;
    // Raw handle for the calls the wrapper has no API for. `document` owns it
    // and closes it; nothing here does.
    let doc = RawDoc(b.get_handle_from_document(&document));
    let page_count = b.FPDF_GetPageCount(doc.0).max(0) as usize;
    if page_count == 0 {
        return Err(AppError::Malformed("the document has no pages".into()));
    }
    let in_range = |p: u32| (p as usize) < page_count;
    let target_in_range = |t: &LinkTarget| match *t {
        LinkTarget::Page { page, .. } => in_range(page),
        LinkTarget::Sheet { .. } => true,
    };
    if req
        .marks
        .iter()
        .any(|m| !in_range(m.page) || !m.target.as_ref().is_none_or(target_in_range))
        || req.sheets.iter().any(|s| {
            (s.kind == SheetKind::Margin && !s.page.is_some_and(in_range))
                || s.links.iter().any(|l| !target_in_range(&l.target))
        })
    {
        return Err(AppError::Unsupported(
            "markup export: a page index is past the end of the document".into(),
        ));
    }

    let mut sheet_docs: Vec<DocGuard> = Vec::with_capacity(sheet_pdfs.len());
    for (i, bytes) in sheet_pdfs.iter().enumerate() {
        let sd = b.FPDF_LoadMemDocument(bytes, None);
        if sd.is_null() {
            return Err(AppError::Malformed(format!("sheet {} is not a PDF", i + 1)));
        }
        let guard = DocGuard { b, doc: sd };
        if b.FPDF_GetPageCount(sd) < 1 {
            return Err(AppError::Malformed(format!("sheet {} is empty", i + 1)));
        }
        sheet_docs.push(guard);
    }

    let margin_for: HashMap<usize, usize> = req
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == SheetKind::Margin)
        .filter_map(|(i, s)| s.page.map(|p| (p as usize, i)))
        .collect();
    let mut marks_for: BTreeMap<usize, Vec<&MarkupMark>> = BTreeMap::new();
    for mark in &req.marks {
        marks_for.entry(mark.page as usize).or_default().push(mark);
    }

    let mut geos: Vec<PageGeo> = Vec::with_capacity(page_count);
    let mut carets = Vec::new();
    // (page, user-space rect, target) of each label that links to its note.
    let mut label_links: Vec<(usize, Bounds, LinkTarget)> = Vec::new();
    for index in 0..page_count {
        let page = load_page(b, doc.0, index)?;
        let geo = widen_page(b, page.page, req.margin_pt)?;
        let sheet = margin_for.get(&index).map(|&s| sheet_docs[s].doc);
        decorate_page(b, doc.0, page.page, &geo, req.margin_pt, sheet)?;
        for mark in marks_for.get(&index).into_iter().flatten() {
            add_mark(
                b,
                doc.0,
                page.page,
                index,
                &geo,
                mark,
                carets_as_notes,
                &mut carets,
            )?;
            if let (MarkKind::Label, Some(r), Some(target)) = (mark.kind, &mark.rect, mark.target) {
                label_links.push((index, geo.rect_to_user(r), target));
            }
        }
        if b.FPDFPage_GenerateContent(page.page) == 0 {
            return Err(AppError::Internal(format!(
                "cannot write page {}",
                index + 1
            )));
        }
        geos.push(geo);
    }

    // Feedback sheets, appended in request order.
    let mut out_page_of_sheet: HashMap<usize, usize> = margin_for
        .iter()
        .map(|(&page, &sheet)| (sheet, page))
        .collect();
    for (i, sheet) in req.sheets.iter().enumerate() {
        if sheet.kind != SheetKind::Feedback {
            continue;
        }
        let at = b.FPDF_GetPageCount(doc.0).max(0);
        if b.FPDF_ImportPages(doc.0, sheet_docs[i].doc, "1", at) == 0 {
            return Err(AppError::Internal("cannot append a feedback sheet".into()));
        }
        let page = load_page(b, doc.0, at as usize)?;
        drop_capture_links(b, doc.0, page.page);
        geos.push(page_geo(b, page.page)?);
        out_page_of_sheet.insert(i, at as usize);
    }
    drop(sheet_docs);

    // Links: rect on the sheet's output page (or over a label), destination
    // wherever it points.
    let resolve = |target: LinkTarget| match target {
        LinkTarget::Page { page, y } => Some((page as usize, y)),
        LinkTarget::Sheet { sheet, y } => out_page_of_sheet.get(&sheet).map(|&p| (p, y)),
    };
    let mut links = Vec::new();
    for (page, rect, target) in label_links {
        let Some((dest_page, y)) = resolve(target) else {
            continue;
        };
        let (left, top) = geos[dest_page].xyz(y);
        links.push(PendingLink {
            page,
            rect,
            dest_page,
            left,
            top,
        });
    }
    for (i, sheet) in req.sheets.iter().enumerate() {
        let Some(&from) = out_page_of_sheet.get(&i) else {
            continue;
        };
        let from_geo = geos[from];
        let x0 = if sheet.kind == SheetKind::Margin {
            from_geo.content_w
        } else {
            0.0
        };
        for link in &sheet.links {
            let Some((dest_page, y)) = resolve(link.target) else {
                continue;
            };
            let (left, top) = geos[dest_page].xyz(y);
            links.push(PendingLink {
                page: from,
                rect: from_geo.top_left_rect_to_user(x0, &link.rect),
                dest_page,
                left,
                top,
            });
        }
    }

    let pages = b.FPDF_GetPageCount(doc.0).max(0) as u32;
    save_incremental(&document, out)?;
    Ok(PdfiumPass {
        pages,
        links,
        carets,
    })
}

// ---------------------------------------------------------------------------
// The lopdf pass: GoTo links and carets, as a second incremental update
// ---------------------------------------------------------------------------

fn real_array(v: &[f32]) -> lopdf::Object {
    lopdf::Object::Array(v.iter().map(|&x| lopdf::Object::Real(x)).collect())
}

/// A PDF text string: PDFDocEncoding when ASCII, else UTF-16BE with a BOM.
fn text_string(s: &str) -> lopdf::Object {
    if s.is_ascii() {
        return lopdf::Object::string_literal(s.as_bytes().to_vec());
    }
    let mut bytes = vec![0xFE, 0xFF];
    for unit in s.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    lopdf::Object::String(bytes, lopdf::StringFormat::Hexadecimal)
}

fn lopdf_err(e: lopdf::Error) -> String {
    e.to_string()
}

fn lopdf_pass(
    bytes: &[u8],
    links: &[PendingLink],
    carets: &[PendingCaret],
) -> Result<Vec<u8>, String> {
    use lopdf::{dictionary, Object};
    let mut inc: lopdf::IncrementalDocument = bytes.try_into().map_err(lopdf_err)?;
    // New objects must be numbered past the previous trailer's /Size. lopdf
    // counts only the objects it parsed, and an xref STREAM is not among
    // them: on a stream-xref file it would hand out the xref stream's own
    // number again, and stricter readers then resolve the new annotation to
    // the cross-reference stream.
    let declared = inc
        .get_prev_documents()
        .trailer
        .get(b"Size")
        .and_then(lopdf::Object::as_i64)
        .unwrap_or(0)
        .clamp(0, u32::MAX as i64) as u32;
    let next = inc.new_document.max_id.max(declared.saturating_sub(1));
    inc.new_document.max_id = next;
    let page_ids: Vec<lopdf::ObjectId> = inc
        .get_prev_documents()
        .get_pages()
        .values()
        .copied()
        .collect();
    let page_id = |i: usize| {
        page_ids
            .get(i)
            .copied()
            .ok_or_else(|| format!("page {i} not found by the link pass"))
    };

    let mut added: BTreeMap<usize, Vec<lopdf::ObjectId>> = BTreeMap::new();
    for link in links {
        let dict = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Link",
            "Rect" => real_array(&link.rect),
            "Border" => vec![0.into(), 0.into(), 0.into()],
            "Dest" => vec![
                Object::Reference(page_id(link.dest_page)?),
                "XYZ".into(),
                Object::Real(link.left),
                Object::Real(link.top),
                Object::Null,
            ],
            "P" => Object::Reference(page_id(link.page)?),
        };
        let id = inc.new_document.add_object(dict);
        added.entry(link.page).or_default().push(id);
    }
    for caret in carets {
        let rgb: Vec<f32> = caret.rgb.iter().map(|&c| c as f32 / 255.0).collect();
        let mut dict = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Caret",
            "Rect" => real_array(&caret.rect),
            "C" => real_array(&rgb),
            "F" => 4,
            "Sy" => "None",
            "P" => Object::Reference(page_id(caret.page)?),
        };
        if !caret.contents.is_empty() {
            dict.set("Contents", text_string(&caret.contents));
        }
        let id = inc.new_document.add_object(dict);
        added.entry(caret.page).or_default().push(id);
    }

    for (page, ids) in added {
        let pid = page_id(page)?;
        inc.opt_clone_object_to_new_document(pid)
            .map_err(lopdf_err)?;
        let existing = inc
            .new_document
            .get_object(pid)
            .and_then(Object::as_dict)
            .map_err(lopdf_err)?
            .get(b"Annots")
            .ok()
            .cloned();
        let refs = ids.into_iter().map(Object::Reference);
        match existing {
            Some(Object::Reference(array_id)) => {
                inc.opt_clone_object_to_new_document(array_id)
                    .map_err(lopdf_err)?;
                inc.new_document
                    .get_object_mut(array_id)
                    .and_then(Object::as_array_mut)
                    .map_err(lopdf_err)?
                    .extend(refs);
            }
            Some(Object::Array(mut array)) => {
                array.extend(refs);
                set_annots(&mut inc, pid, Object::Array(array))?;
            }
            _ => set_annots(&mut inc, pid, Object::Array(refs.collect()))?,
        }
    }

    let mut out = Vec::with_capacity(bytes.len() + 4096);
    inc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn set_annots(
    inc: &mut lopdf::IncrementalDocument,
    page: lopdf::ObjectId,
    annots: lopdf::Object,
) -> Result<(), String> {
    inc.new_document
        .get_object_mut(page)
        .and_then(lopdf::Object::as_dict_mut)
        .map_err(lopdf_err)?
        .set("Annots", annots);
    Ok(())
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Write the finished file to `out`; answers (pages, links written).
fn build(
    pdfium: &Pdfium,
    req: &MarkupExportRequest,
    sheet_pdfs: &[Vec<u8>],
    out: &Path,
) -> AppResult<(u32, u32)> {
    let pass = pdfium_pass(pdfium, req, sheet_pdfs, false, out)?;
    if pass.links.is_empty() && pass.carets.is_empty() {
        return Ok((pass.pages, 0));
    }
    let bytes = std::fs::read(out)?;
    match lopdf_pass(&bytes, &pass.links, &pass.carets) {
        Ok(bytes) => {
            std::fs::write(out, &bytes)
                .map_err(|e| AppError::Io(format!("cannot write the export: {e}")))?;
            Ok((pass.pages, pass.links.len() as u32))
        }
        Err(e) => {
            log::warn!("markup export: link pass skipped: {e}");
            let fallback = pdfium_pass(pdfium, req, sheet_pdfs, true, out)?;
            Ok((fallback.pages, 0))
        }
    }
}

/// Export `req` (with its sheets already captured, one PDF per sheet in
/// request order) to `req.dest`.
pub fn export(
    pdfium: &Pdfium,
    req: &MarkupExportRequest,
    sheet_pdfs: &[Vec<u8>],
) -> AppResult<MarkupExportResult> {
    export_if(pdfium, req, sheet_pdfs, || Ok(()))
}

/// `export`, unless `allowed` says otherwise once the copy is built.
pub fn export_if(
    pdfium: &Pdfium,
    req: &MarkupExportRequest,
    sheet_pdfs: &[Vec<u8>],
    allowed: impl FnOnce() -> AppResult<()>,
) -> AppResult<MarkupExportResult> {
    validate(req)?;
    let b = pdfium.bindings();
    let dest = Path::new(&req.dest);
    let summary = std::cell::Cell::new((0u32, 0u32));
    verified_atomic_replace(
        dest,
        |temp| {
            summary.set(build(pdfium, req, sheet_pdfs, temp)?);
            // The temp file is created owner-only; this one is meant to be
            // sent to someone, so give it an ordinary document's mode.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(temp, std::fs::Permissions::from_mode(0o644))?;
            }
            Ok(())
        },
        |temp| {
            let path = temp
                .to_str()
                .ok_or_else(|| AppError::Io("bad temp path".into()))?;
            let check = DocGuard {
                b,
                doc: render::open_document(b, path, None)?,
            };
            let count = b.FPDF_GetPageCount(check.doc).max(0) as u32;
            let expected = summary.get().0;
            if count != expected {
                return Err(AppError::Internal(format!(
                    "verification failed: wrote {count} pages, expected {expected}"
                )));
            }
            Ok(())
        },
        allowed,
    )?;
    let (pages, links) = summary.get();
    Ok(MarkupExportResult {
        path: req.dest.clone(),
        pages,
        links,
    })
}

/// The document's permanent identifier (trailer `/ID[0]`) as lowercase hex,
/// when it has a usable one.
pub fn permanent_id(b: &dyn PdfiumLibraryBindings, path: &str) -> Option<(String, usize)> {
    let doc = DocGuard {
        b,
        doc: render::open_document(b, path, None).ok()?,
    };
    let len = b.FPDF_GetFileIdentifier(doc.doc, 0, std::ptr::null_mut(), 0) as usize;
    if len <= 1 {
        return None;
    }
    let mut buf = vec![0u8; len];
    b.FPDF_GetFileIdentifier(doc.doc, 0, buf.as_mut_ptr() as *mut c_void, len as c_ulong);
    buf.truncate(len - 1);
    let pages = b.FPDF_GetPageCount(doc.doc).max(0) as usize;
    // An identifier of one repeated byte is a writer's placeholder, shared by
    // every file it ever made; it identifies nothing.
    let degenerate = buf.len() < 4 || buf.iter().all(|&x| x == buf[0]);
    if degenerate {
        return None;
    }
    Some((buf.iter().map(|x| format!("{x:02x}")).collect(), pages))
}

#[cfg(test)]
mod tests;
