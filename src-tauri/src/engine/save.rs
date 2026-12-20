//! EditPlan materialization + safe atomic save.
//!
//! Uses the high-level pdfium-render wrapper (editing happens once per save,
//! so wrapper ergonomics beat raw FFI here). A plan that keeps the page list
//! edits the source in place and appends an incremental update; one that
//! restructures pages goes:
//!   new doc -> import kept/reordered/duplicated pages (FPDF_ImportPages under
//!   the hood) -> blank pages -> true PDF annotations (Highlight/Square/Text
//!   note/ink/stamp) with explicit text/image appearances -> AcroForm edits ->
//!   write to a temp sibling -> reopen-verify -> atomic rename.
//!
//! Annotation coordinates arrive in display-normalized page space (y-up,
//! origin at the displayed crop-box bottom-left); `disp_to_user` maps them
//! back into raw PDF user space honoring crop box + /Rotate.

use crate::engine::ocr_layer::{InvisibleWord, BASELINE_OF_BOX, SIZE_OF_BOX};
use crate::engine::types::{EditPlan, RectDto, TextFontFamily};
use crate::engine::{carry, forms};
use crate::errors::{AppError, AppResult};
use pdfium_render::prelude::*;
use std::collections::HashMap;
use std::io::Write;
use std::os::raw::{c_int, c_ulong, c_void};
use std::path::Path;

type TextFonts = HashMap<(TextFontFamily, bool, bool), PdfFontToken>;

/// Write a replacement to a temporary sibling, verify it, perform any
/// last-moment handle cleanup, then atomically persist it over `dest`.
///
/// `TempPath` removes the sibling on every early-return path, so a writer or
/// verifier failure cannot modify the destination or leave save debris.
pub fn verified_atomic_replace(
    dest: &Path,
    write: impl FnOnce(&Path) -> AppResult<()>,
    verify: impl FnOnce(&Path) -> AppResult<()>,
    before_replace: impl FnOnce() -> AppResult<()>,
) -> AppResult<u64> {
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| AppError::Io("destination has no parent directory".into()))?;
    let temp = tempfile::Builder::new()
        .prefix(".speedyf-save-")
        .suffix(".pdf")
        .tempfile_in(dir)
        .map_err(|e| AppError::Io(format!("cannot create temp file: {e}")))?;
    let temp_path = temp.into_temp_path();

    write(&temp_path)?;
    verify(&temp_path)?;
    before_replace()?;

    let bytes = std::fs::metadata(&temp_path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    temp_path
        .persist(dest)
        .map_err(|e| AppError::Io(format!("cannot replace destination: {e}")))?;
    Ok(bytes)
}

// `FPDF_SaveAsCopy` flags from fpdf_save.h. pdfium-render does not re-export
// them. REMOVE_SECURITY is a value, not a bit to combine with the others.
const FPDF_INCREMENTAL: c_ulong = 1;
const FPDF_REMOVE_SECURITY: c_ulong = 3;

/// How a document already open in PDFium is written back out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveMode {
    /// The original bytes, untouched, followed by an appended update holding
    /// what changed. Everything the editor does not model - links, outline,
    /// metadata, signatures, structure tree - stays byte-identical.
    Incremental,
    /// A complete rewrite of the same document. Still the same object graph,
    /// so nothing is lost, but the bytes are PDFium's own.
    Rewrite,
    /// A complete rewrite with the encryption removed.
    RewriteDecrypted,
}

impl SaveMode {
    pub(crate) fn flags(self) -> c_ulong {
        match self {
            SaveMode::Incremental => FPDF_INCREMENTAL,
            SaveMode::Rewrite => 0,
            SaveMode::RewriteDecrypted => FPDF_REMOVE_SECURITY,
        }
    }
}

/// Pick the safest way to write the document behind `handle` back out.
///
/// An incremental update is only appended to a file PDFium parsed cleanly.
/// When it had to rebuild a broken cross-reference table on load, the offsets
/// an update would chain back into are exactly the ones that were wrong, so
/// the file is rewritten instead.
///
/// Encrypted sources are rewritten without their encryption. That is what
/// every save of one produced before (a document assembled from imported pages
/// never carried the source's security handler), and the save path reopens
/// its output without a password to verify it. The protection is put back
/// on the finished file afterwards (`protect::encrypt_file`), unless the
/// save removes it.
///
/// A document created in memory has no parser, which PDFium reports as an
/// invalid cross-reference table - so it is rewritten too, as it must be.
pub(crate) fn save_mode(bindings: &dyn PdfiumLibraryBindings, handle: FPDF_DOCUMENT) -> SaveMode {
    if bindings.FPDF_GetSecurityHandlerRevision(handle) != -1 {
        SaveMode::RewriteDecrypted
    } else if bindings.is_true(bindings.FPDF_DocumentHasValidCrossReferenceTable(handle)) {
        SaveMode::Incremental
    } else {
        SaveMode::Rewrite
    }
}

/// Streams what PDFium writes during `FPDF_SaveAsCopy` into a file.
///
/// `inner` must stay the first field: PDFium is handed a pointer to it and
/// hands that same pointer back to `sink_write_block`, which casts it back to
/// the whole struct. That only holds while the two share an address.
#[repr(C)]
struct FileSink {
    inner: FPDF_FILEWRITE,
    out: std::io::BufWriter<std::fs::File>,
    error: Option<std::io::Error>,
}

unsafe extern "C" fn sink_write_block(
    this: *mut FPDF_FILEWRITE,
    data: *const c_void,
    size: c_ulong,
) -> c_int {
    if this.is_null() {
        return 0;
    }
    // Safe by construction: `inner` is the first field of `FileSink`, and the
    // only pointer PDFium ever receives came from one.
    let sink = unsafe { &mut *(this as *mut FileSink) };
    if size == 0 {
        return 1;
    }
    if data.is_null() || sink.error.is_some() {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size as usize) };
    match sink.out.write_all(bytes) {
        Ok(()) => 1,
        Err(error) => {
            sink.error = Some(error);
            0
        }
    }
}

/// Write `document` to `path` in the given mode, flushed and synced.
fn write_document(document: &PdfDocument<'_>, path: &Path, mode: SaveMode) -> AppResult<()> {
    let bindings = document.bindings();
    let handle = bindings.get_handle_from_document(document);
    let file = std::fs::File::create(path)?;
    let mut sink = FileSink {
        inner: FPDF_FILEWRITE {
            version: 1,
            WriteBlock: Some(sink_write_block),
        },
        out: std::io::BufWriter::new(file),
        error: None,
    };
    let ok = bindings.FPDF_SaveAsCopy(handle, &mut sink.inner, mode.flags());
    if let Some(error) = sink.error.take() {
        return Err(AppError::Io(format!("write failed: {error}")));
    }
    if !bindings.is_true(ok) {
        return Err(AppError::Io("write failed: PDFium refused to save".into()));
    }
    let file = sink
        .out
        .into_inner()
        .map_err(|e| AppError::Io(format!("write failed: {}", e.error())))?;
    file.sync_all()?;
    Ok(())
}

/// Save an edited, loaded-from-disk document to `path`, keeping everything
/// it does not know it changed.
///
/// Appends an incremental update to the original bytes whenever that is safe
/// (see `save_mode`), and otherwise rewrites the same document in full. Either
/// way the output is the source's own object graph, never a copy assembled
/// from imported pages, so links, the outline, named destinations, document
/// info and XMP metadata all survive.
///
/// `path` must not be the file `document` was loaded from: PDFium may still be
/// reading from it while the output is written. Write to a sibling and rename,
/// as `verified_atomic_replace` does.
pub fn save_incremental(document: &PdfDocument<'_>, path: &Path) -> AppResult<()> {
    save_in_place(document, path, false)
}

/// `save_incremental`, refusing to fall back to a rewrite when
/// `keep_signatures` is set: a rewrite breaks every signature in the file.
fn save_in_place(document: &PdfDocument<'_>, path: &Path, keep_signatures: bool) -> AppResult<()> {
    let bindings = document.bindings();
    let mode = save_mode(bindings, bindings.get_handle_from_document(document));
    if keep_signatures && mode != SaveMode::Incremental {
        return Err(signed_rewrite_error());
    }
    write_document(document, path, mode)?;
    if mode == SaveMode::Incremental && !mend_xref_stream_type(path)? {
        if keep_signatures {
            return Err(signed_rewrite_error());
        }
        log::warn!("incremental save produced an unexpected tail; rewriting in full");
        write_document(document, path, SaveMode::Rewrite)?;
    }
    Ok(())
}

/// What a save may do beyond the default.
#[derive(Clone, Copy, Debug, Default)]
pub struct SaveOptions<'a> {
    /// Rewrite a signed document in full, breaking its signatures. Only a
    /// "Save a copy" the user confirmed asks for this.
    pub allow_signed_rewrite: bool,
    /// Recognized text to write over scanned pages as invisible text, by
    /// output page ("Save with Recognized Text"; `ocr_layer`).
    pub recognized_text: &'a [(usize, Vec<InvisibleWord>)],
}

fn signed_rewrite_error() -> AppError {
    AppError::Signed(
        "this document is digitally signed, and saving these changes would rewrite it and \
         break its signatures"
            .into(),
    )
}

/// Make the cross-reference section PDFium just appended to `path` well
/// formed, returning `false` if the file's tail is not in a shape this
/// understands (the caller then rewrites the file in full instead).
///
/// Appending to a file whose cross-reference data is a stream - every modern
/// pdfTeX paper - PDFium writes its own section as a cross-reference stream
/// too, but without the `/Type /XRef` entry the specification requires.
/// PDFium and Poppler read past that; stricter readers (pypdf among them)
/// refuse the whole file. That stream is the last object written and
/// `startxref` points at its first byte, so inserting the missing key inside
/// its dictionary moves nothing any offset in the file refers to.
pub(crate) fn mend_xref_stream_type(path: &Path) -> AppResult<bool> {
    use std::io::{Read, Seek, SeekFrom};
    // A cross-reference stream for an incremental update lists only the
    // objects it rewrote; anything larger than this is not what PDFium writes.
    const MAX_SECTION: u64 = 16 << 20;

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let len = file.metadata()?.len();
    let tail_len = len.min(1024);
    let mut tail = vec![0u8; tail_len as usize];
    file.seek(SeekFrom::Start(len - tail_len))?;
    file.read_exact(&mut tail)?;
    let Some(at) = tail.windows(9).rposition(|w| w == b"startxref") else {
        return Ok(false);
    };
    let Some(section_at) = std::str::from_utf8(&tail[at + 9..])
        .ok()
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
    else {
        return Ok(false);
    };
    if section_at >= len || len - section_at > MAX_SECTION {
        return Ok(false);
    }
    let mut section = Vec::with_capacity((len - section_at) as usize);
    file.seek(SeekFrom::Start(section_at))?;
    file.read_to_end(&mut section)?;

    if section.starts_with(b"xref") {
        // A classic table: nothing to mend.
        return Ok(true);
    }
    // Otherwise it must be `N G obj << ... >> stream`.
    let header_ok = std::str::from_utf8(&section[..section.len().min(32)])
        .ok()
        .and_then(|head| head.split("obj").next())
        .map(|head| head.split_whitespace().collect::<Vec<_>>())
        .is_some_and(|parts| parts.len() == 2 && parts.iter().all(|p| p.parse::<u32>().is_ok()));
    let open = section.windows(2).position(|w| w == b"<<");
    let stream = section.windows(6).position(|w| w == b"stream");
    let (Some(open), Some(stream), true) = (open, stream, header_ok) else {
        return Ok(false);
    };
    if open > stream {
        return Ok(false);
    }
    let dict = &section[open..stream];
    if dict.windows(5).any(|w| w == b"/Type") {
        return Ok(true);
    }
    let insert_at = open + 2;
    let mut mended = Vec::with_capacity(section.len() - insert_at + 10);
    mended.extend_from_slice(b"/Type/XRef");
    mended.extend_from_slice(&section[insert_at..]);
    file.seek(SeekFrom::Start(section_at + insert_at as u64))?;
    file.write_all(&mended)?;
    file.flush()?;
    file.sync_all()?;
    Ok(true)
}

/// The document info entries worth carrying into a rebuilt document, as
/// (key, value) pairs.
fn info_entries(document: &PdfDocument<'_>) -> Vec<(&'static str, String)> {
    document
        .metadata()
        .iter()
        .filter(|tag| !tag.value().is_empty())
        .map(|tag| {
            let key = match tag.tag_type() {
                PdfDocumentMetadataTagType::Title => "Title",
                PdfDocumentMetadataTagType::Author => "Author",
                PdfDocumentMetadataTagType::Subject => "Subject",
                PdfDocumentMetadataTagType::Keywords => "Keywords",
                PdfDocumentMetadataTagType::Creator => "Creator",
                PdfDocumentMetadataTagType::Producer => "Producer",
                PdfDocumentMetadataTagType::CreationDate => "CreationDate",
                PdfDocumentMetadataTagType::ModificationDate => "ModDate",
            };
            (key, tag.value().to_string())
        })
        .collect()
}

/// A PDF string token for `value`: a literal when it is plain printable
/// ASCII, otherwise UTF-16BE hex with a byte order mark.
fn pdf_text_string(value: &str) -> String {
    if value.chars().all(|c| (' '..='~').contains(&c)) {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('(');
        for c in value.chars() {
            if matches!(c, '(' | ')' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push(')');
        out
    } else {
        let mut out = String::from("<FEFF");
        for unit in value.encode_utf16() {
            out.push_str(&format!("{unit:04X}"));
        }
        out.push('>');
        out
    }
}

/// The raw value following `key` in a trailer dictionary: an array up to its
/// closing bracket, anything else up to the next key or the dictionary end.
fn trailer_value<'t>(trailer: &'t str, key: &str) -> Option<&'t str> {
    let mut search = 0;
    while let Some(found) = trailer[search..].find(key) {
        let start = search + found + key.len();
        // `/Root` must not match `/RootX`: a delimiter has to follow.
        let next = trailer[start..].chars().next()?;
        if next.is_ascii_whitespace() || matches!(next, '[' | '<' | '(' | '/') {
            let rest = trailer[start..].trim_start();
            let end = if rest.starts_with('[') {
                rest.find(']')? + 1
            } else {
                rest.find(['/', '>']).unwrap_or(rest.len())
            };
            return Some(rest[..end].trim());
        }
        search = start;
    }
    None
}

/// Give a rebuilt document the source's document info by appending a small
/// incremental update holding a fresh /Info dictionary.
///
/// PDFium can read /Info but offers no way to write it, and a document
/// assembled from imported pages starts with PDFium's own. The update is
/// written by hand against the trailer PDFium itself just produced - a classic
/// cross-reference table - and if that trailer is not in the expected shape
/// the file is left as it was: this is best effort, never a reason to fail a
/// save.
fn append_info_update(path: &Path, entries: &[(&'static str, String)]) -> AppResult<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let bytes = std::fs::read(path)?;
    let Some(update) = info_update(&bytes, entries) else {
        log::warn!("cannot carry document info into the rebuilt file: unexpected trailer");
        return Ok(());
    };
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(&update)?;
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

/// The bytes of an incremental update making `entries` the /Info of the PDF
/// in `bytes`, or `None` if its last trailer cannot be read.
fn info_update(bytes: &[u8], entries: &[(&'static str, String)]) -> Option<Vec<u8>> {
    fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).rposition(|w| w == needle)
    }
    let startxref = rfind(bytes, b"startxref")?;
    let trailer_at = rfind(&bytes[..startxref], b"trailer")?;
    let trailer = std::str::from_utf8(&bytes[trailer_at..startxref]).ok()?;
    let prev: u64 = std::str::from_utf8(&bytes[startxref + b"startxref".len()..])
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let size: u32 = trailer_value(trailer, "/Size")?.parse().ok()?;
    let root = trailer_value(trailer, "/Root")?;
    let root_parts: Vec<&str> = root.split_whitespace().collect();
    let root_is_reference = root_parts.len() == 3
        && root_parts[2] == "R"
        && root_parts[..2].iter().all(|p| p.parse::<u32>().is_ok());
    if !root_is_reference {
        return None;
    }
    let id = trailer_value(trailer, "/ID");

    let mut out: Vec<u8> = Vec::new();
    if !bytes.ends_with(b"\n") && !bytes.ends_with(b"\r") {
        out.push(b'\n');
    }
    let object_at = bytes.len() + out.len();
    out.extend_from_slice(format!("{size} 0 obj\n<<").as_bytes());
    for (key, value) in entries {
        out.extend_from_slice(format!(" /{key} {}", pdf_text_string(value)).as_bytes());
    }
    out.extend_from_slice(b" >>\nendobj\n");
    let xref_at = bytes.len() + out.len();
    // Each cross-reference entry is exactly 20 bytes, newline included. The
    // section opens with object 0, the head of the free list, as a full table
    // does: strict readers (pypdf) otherwise take it for one numbered from
    // the wrong place.
    out.extend_from_slice(
        format!("xref\n0 1\n0000000000 65535 f \n{size} 1\n{object_at:010} 00000 n \n").as_bytes(),
    );
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {root} /Info {size} 0 R /Prev {prev}",
            size + 1
        )
        .as_bytes(),
    );
    if let Some(id) = id {
        out.extend_from_slice(format!(" /ID {id}").as_bytes());
    }
    out.extend_from_slice(format!(" >>\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());
    Some(out)
}

pub(crate) fn parse_color(hex: &str, opacity: f32) -> PdfColor {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0);
    let (r, g, b) = if h.len() >= 6 {
        (
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
        )
    } else {
        (0, 0, 0)
    };
    PdfColor::new(r, g, b, (opacity.clamp(0.0, 1.0) * 255.0) as u8)
}

/// The mapping between the display-normalized space annotations arrive in
/// (y-up, origin at the displayed crop-box bottom-left) and raw PDF user space.
///
/// Both directions live here deliberately. Reading annotations back out of a
/// file needs the exact inverse of what writing them applies, and a second
/// implementation elsewhere would drift from this one the first time a crop box
/// or `/Rotate` case was fixed in only one of them.
pub(crate) struct PageSpace {
    crop_l: f32,
    crop_b: f32,
    crop_r: f32,
    crop_t: f32,
    rot: u16,
}

impl PageSpace {
    pub(crate) fn of(page: &PdfPage<'_>) -> PageSpace {
        let crop = page
            .boundaries()
            .crop()
            .map(|b| b.bounds)
            .or_else(|_| page.boundaries().media().map(|b| b.bounds))
            .unwrap_or(PdfRect::new(
                PdfPoints::new(0.0),
                PdfPoints::new(0.0),
                PdfPoints::new(page.height().value),
                PdfPoints::new(page.width().value),
            ));
        let rot = match page.rotation() {
            Ok(PdfPageRenderRotation::Degrees90) => 90,
            Ok(PdfPageRenderRotation::Degrees180) => 180,
            Ok(PdfPageRenderRotation::Degrees270) => 270,
            _ => 0,
        };
        PageSpace {
            crop_l: crop.left().value,
            crop_b: crop.bottom().value,
            crop_r: crop.right().value,
            crop_t: crop.top().value,
            rot,
        }
    }

    /// The same mapping from a crop box `[left, bottom, right, top]` and a
    /// `/Rotate` already read through the raw API (markup export).
    pub(crate) fn from_box(crop: [f32; 4], rot: u16) -> PageSpace {
        PageSpace {
            crop_l: crop[0],
            crop_b: crop[1],
            crop_r: crop[2],
            crop_t: crop[3],
            rot,
        }
    }

    /// display-normalized (y-up) point -> raw PDF user-space point
    pub(crate) fn disp_to_user(&self, dx: f32, dy: f32) -> (f32, f32) {
        let (l, b, r, t) = (self.crop_l, self.crop_b, self.crop_r, self.crop_t);
        match self.rot {
            90 => (l + (r - l) - dy, b + dx),
            180 => (l + (r - l) - dx, b + (t - b) - dy),
            270 => (l + dy, b + (t - b) - dx),
            _ => (l + dx, b + dy),
        }
    }

    /// raw PDF user-space point -> display-normalized (y-up) point.
    ///
    /// The exact algebraic inverse of `disp_to_user`; the round-trip test below
    /// is what keeps it that way.
    pub(crate) fn user_to_disp(&self, ux: f32, uy: f32) -> (f32, f32) {
        let (l, b, r, t) = (self.crop_l, self.crop_b, self.crop_r, self.crop_t);
        match self.rot {
            90 => (uy - b, r - ux),
            180 => (r - ux, t - uy),
            270 => (t - uy, ux - l),
            _ => (ux - l, uy - b),
        }
    }

    pub(crate) fn rect_to_user(&self, rc: &RectDto) -> PdfRect {
        let (x1, y1) = self.disp_to_user(rc.x, rc.y);
        let (x2, y2) = self.disp_to_user(rc.x + rc.w, rc.y + rc.h);
        PdfRect::new(
            PdfPoints::new(y1.min(y2)),
            PdfPoints::new(x1.min(x2)),
            PdfPoints::new(y1.max(y2)),
            PdfPoints::new(x1.max(x2)),
        )
    }

    /// A user-space rectangle as a display-space one. Both corners are mapped
    /// and then re-normalized, because a rotated page swaps which corner is
    /// which - taking the mapped corners as-is would give negative extents.
    pub(crate) fn rect_from_user(&self, rect: &PdfRect) -> RectDto {
        let (x1, y1) = self.user_to_disp(rect.left().value, rect.bottom().value);
        let (x2, y2) = self.user_to_disp(rect.right().value, rect.top().value);
        RectDto {
            x: x1.min(x2),
            y: y1.min(y2),
            w: (x2 - x1).abs(),
            h: (y2 - y1).abs(),
        }
    }
}

fn add_annotations<'a>(
    doc: &PdfDocument<'a>,
    page: &mut PdfPage<'a>,
    plan_page: &crate::engine::types::PlanPage,
    fonts: &TextFonts,
) -> AppResult<()> {
    let space = PageSpace::of(page);

    for annot in &plan_page.annots {
        match annot.kind.as_str() {
            "highlight" => {
                let mut a = page.annotations_mut().create_highlight_annotation()?;
                a.set_fill_color(parse_color(&annot.color, annot.opacity))
                    .ok();
                let mut union: Option<PdfRect> = None;
                if let Some(quads) = &annot.quads {
                    for q in quads {
                        let pts = [
                            space.disp_to_user(q.p1.x, q.p1.y),
                            space.disp_to_user(q.p2.x, q.p2.y),
                            space.disp_to_user(q.p3.x, q.p3.y),
                            space.disp_to_user(q.p4.x, q.p4.y),
                        ];
                        let xs: Vec<f32> = pts.iter().map(|p| p.0).collect();
                        let ys: Vec<f32> = pts.iter().map(|p| p.1).collect();
                        let rect = PdfRect::new(
                            PdfPoints::new(ys.iter().cloned().fold(f32::MAX, f32::min)),
                            PdfPoints::new(xs.iter().cloned().fold(f32::MAX, f32::min)),
                            PdfPoints::new(ys.iter().cloned().fold(f32::MIN, f32::max)),
                            PdfPoints::new(xs.iter().cloned().fold(f32::MIN, f32::max)),
                        );
                        a.attachment_points_mut()
                            .create_attachment_point_at_end(PdfQuadPoints::from_rect(&rect))?;
                        union = Some(match union {
                            None => rect,
                            Some(u) => PdfRect::new(
                                PdfPoints::new(u.bottom().value.min(rect.bottom().value)),
                                PdfPoints::new(u.left().value.min(rect.left().value)),
                                PdfPoints::new(u.top().value.max(rect.top().value)),
                                PdfPoints::new(u.right().value.max(rect.right().value)),
                            ),
                        });
                    }
                }
                a.set_bounds(union.unwrap_or_else(|| space.rect_to_user(&annot.rect)))?;
            }
            "rect" => {
                let mut a = page.annotations_mut().create_square_annotation()?;
                a.set_bounds(space.rect_to_user(&annot.rect))?;
                a.set_stroke_color(parse_color(&annot.color, annot.opacity))
                    .ok();
                a.set_width(PdfPoints::new(annot.stroke_width.unwrap_or(2.0)))
                    .ok();
            }
            "note" => {
                let text = annot.text.clone().unwrap_or_default();
                let mut a = page.annotations_mut().create_text_annotation(&text)?;
                a.set_bounds(space.rect_to_user(&annot.rect))?;
                a.set_fill_color(parse_color(&annot.color, annot.opacity))
                    .ok();
            }
            "ink" => {
                // A real Ink annotation, holding its strokes as path objects
                // *inside itself*. This used to flatten them onto the page,
                // which rendered everywhere but made every stroke permanent:
                // once saved it was page content, indistinguishable from the
                // paper's own figures and impossible to move or delete again.
                //
                // The objects live in the annotation, so it carries its own
                // appearance rather than relying on a viewer to synthesize one.
                //
                // Do NOT set a stroke colour on the annotation itself. PDFium
                // refuses `FPDFAnnot_SetColor` for any annotation carrying an
                // `/AP` entry, and `pdfium-render` answers that refusal by
                // retrying through `FPDFPageObj_SetStrokeColor` with the
                // `FPDF_ANNOTATION` handle cast to `FPDF_PAGEOBJECT` - so
                // PDFium writes through an annotation as though it were a page
                // object. macOS survives the type-confused access; Linux and
                // Windows fault. `annots.rs` avoids the reading half of the
                // same trap. The colour and width belong to the path objects
                // anyway, which is where the reader takes them from.
                let Some(strokes) = &annot.strokes else {
                    continue;
                };
                let color = parse_color(&annot.color, annot.opacity);
                let width = PdfPoints::new(annot.stroke_width.unwrap_or(2.0));
                let usable: Vec<_> = strokes.iter().filter(|s| s.len() >= 2).collect();
                if usable.is_empty() {
                    continue;
                }
                let mut a = page.annotations_mut().create_ink_annotation()?;
                for stroke in usable {
                    let (x0, y0) = space.disp_to_user(stroke[0].x, stroke[0].y);
                    let mut path = PdfPagePathObject::new(
                        doc,
                        PdfPoints::new(x0),
                        PdfPoints::new(y0),
                        Some(color),
                        Some(width),
                        None,
                    )?;
                    for p in &stroke[1..] {
                        let (x, y) = space.disp_to_user(p.x, p.y);
                        path.line_to(PdfPoints::new(x), PdfPoints::new(y))?;
                    }
                    a.objects_mut().add_path_object(path)?;
                }
                a.set_bounds(space.rect_to_user(&annot.rect))?;
            }
            // A shaded bubble: a Stamp carrying one filled circle object.
            //
            // Stamp rather than Square, because the control being filled is
            // round and a square annotation can only ever draw a box. Stamp
            // rather than the PDF's own /Circle subtype, because PDFium
            // exposes no constructor for one - and because a Stamp carries
            // its appearance in its own objects, which is what keeps the mark
            // looking identical in every viewer instead of depending on one
            // to synthesize it.
            //
            // The colour lives on the path object, never on the annotation.
            // `FPDFAnnot_SetColor` faults on an annotation that has an /AP,
            // exactly as the ink branch above documents at length.
            "bubble" => {
                let user_rect = space.rect_to_user(&annot.rect);
                let cx = (user_rect.left().value + user_rect.right().value) / 2.0;
                let cy = (user_rect.bottom().value + user_rect.top().value) / 2.0;
                let w = user_rect.right().value - user_rect.left().value;
                let h = user_rect.top().value - user_rect.bottom().value;
                let radius = w.min(h) / 2.0;
                if radius <= 0.0 {
                    continue;
                }
                let color = parse_color(&annot.color, annot.opacity);
                let path = PdfPagePathObject::new_circle_at(
                    doc,
                    PdfPoints::new(cx),
                    PdfPoints::new(cy),
                    PdfPoints::new(radius),
                    None,
                    None,
                    Some(color),
                )?;
                let mut a = page.annotations_mut().create_stamp_annotation()?;
                // Bounds BEFORE the object, not after. PDFium builds the
                // appearance stream when an object is appended, and sizes its
                // /BBox from the annotation's rect *at that moment* - so
                // appending first bakes in a zero-sized box that clips the
                // whole mark away. The annotation still holds a correct path
                // and a correct /Rect, which is why this reads as working
                // right up until someone looks at the page.
                a.set_bounds(user_rect)?;
                a.objects_mut().add_path_object(path)?;
            }
            "signature" => {
                crate::engine::signature::write(doc, page, &space, annot)?;
            }
            // Redaction marks: PDFium cannot create /Redact annotations, so
            // `redact::finish_output` writes (or applies) them after the save.
            "redact" => {}
            "mark" => {
                crate::engine::marks::write(doc, page, &space, annot)?;
            }
            other => {
                log::warn!("unknown annotation kind ignored at save: {other}");
            }
        }
    }

    // PDFium only supports appending appearance objects to Ink and Stamp,
    // not FreeText. A bare FreeText with /Contents has no portable appearance
    // (and /IC is not its text color). Text stamps carry their own font and
    // drawing commands while remaining editable through our annotation reader.
    for text in &plan_page.texts {
        let font = fonts[&(text.style.font_family, text.style.bold, text.style.italic)];
        let user_rect = space.rect_to_user(&text.rect);
        let size = text.font_size_pt.max(4.0);
        let color = parse_color(&text.color, text.opacity);
        let comb = text.comb_cells.filter(|n| (1..=200).contains(n));
        let mut a = page.annotations_mut().create_stamp_annotation()?;
        a.set_bounds(user_rect)?;
        a.set_contents(&text.text)?;
        a.set_creator(crate::engine::annots::TEXT_STAMP_CREATOR)?;
        a.set_is_printed(true)?;
        if let Some(cells) = comb {
            // A comb row: one character centred in each cell, on one line.
            let pitch = text.rect.w / cells as f32;
            let y = text.rect.y + text.rect.h - size;
            let chars = text.text.chars().filter(|c| *c != '\n' && *c != '\r');
            for (i, c) in chars.take(cells as usize).enumerate() {
                if c.is_whitespace() {
                    continue;
                }
                let mut object =
                    PdfPageTextObject::new(doc, c.to_string(), font, PdfPoints::new(size))?;
                object.set_fill_color(color)?;
                let x = text.rect.x + pitch * i as f32 + (pitch - object.width()?.value) / 2.0;
                let (x0, y0) = space.disp_to_user(x, y);
                let (xx, xy) = space.disp_to_user(x + 1.0, y);
                let (yx, yy) = space.disp_to_user(x, y + 1.0);
                object.transform(xx - x0, xy - y0, yx - x0, yy - y0, x0, y0)?;
                a.objects_mut().add_text_object(object)?;
            }
            // The cell count goes under a private key, so the box reopens
            // as a comb (see annots.rs). The stamp is the page's last.
            let bindings = page.bindings();
            let handle = bindings.get_handle_from_page(page);
            let raw =
                bindings.FPDFPage_GetAnnot(handle, bindings.FPDFPage_GetAnnotCount(handle) - 1);
            if !raw.is_null() {
                bindings.FPDFAnnot_SetStringValue_str(
                    raw,
                    crate::engine::annots::COMB_KEY,
                    &cells.to_string(),
                );
                bindings.FPDFPage_CloseAnnot(raw);
            }
            continue;
        }
        let mut y = text.rect.y + text.rect.h - size;
        for line in wrapped_text_lines(doc, font, size, &text.text, text.rect.w)? {
            if y + size < text.rect.y {
                break;
            }
            if !line.trim().is_empty() {
                let mut object =
                    PdfPageTextObject::new(doc, line.trim_end(), font, PdfPoints::new(size))?;
                object.set_fill_color(color)?;
                let line_width = object.width()?.value;
                // Map the baseline and both axes, not just the rectangle:
                // text added to an already-rotated page must stay upright.
                let (x0, y0) = space.disp_to_user(text.rect.x, y);
                let (xx, xy) = space.disp_to_user(text.rect.x + 1.0, y);
                let (yx, yy) = space.disp_to_user(text.rect.x, y + 1.0);
                object.transform(xx - x0, xy - y0, yx - x0, yy - y0, x0, y0)?;
                a.objects_mut().add_text_object(object)?;
                if text.style.underline {
                    let (x1, y1) = space.disp_to_user(text.rect.x, y - size * 0.13);
                    let (x2, y2) = space.disp_to_user(text.rect.x + line_width, y - size * 0.13);
                    let line = PdfPagePathObject::new_line(
                        doc,
                        PdfPoints::new(x1),
                        PdfPoints::new(y1),
                        PdfPoints::new(x2),
                        PdfPoints::new(y2),
                        color,
                        PdfPoints::new((size / 14.0).max(0.5)),
                    )?;
                    a.objects_mut().add_path_object(line)?;
                }
            }
            y -= size * 1.3;
        }
    }

    // Images become Stamp annotations carrying the image object.
    for img in &plan_page.images {
        let dyn_img = image::open(&img.source_path)
            .map_err(|e| AppError::Io(format!("cannot load image {}: {e}", img.source_path)))?;
        let user_rect = space.rect_to_user(&img.rect);
        let mut obj = PdfPageImageObject::new(doc, &dyn_img)?;
        let w = user_rect.right().value - user_rect.left().value;
        let h = user_rect.top().value - user_rect.bottom().value;
        obj.scale(w, h)?;
        obj.translate(
            PdfPoints::new(user_rect.left().value),
            PdfPoints::new(user_rect.bottom().value),
        )?;
        let mut a = page.annotations_mut().create_stamp_annotation()?;
        // Bounds first - see the note on the "bubble" branch. Appending to a
        // still-empty annotation gives its appearance stream a zero /BBox,
        // which clips the image away completely while leaving a correct-looking
        // /Rect behind.
        a.set_bounds(user_rect)?;
        a.objects_mut().add_image_object(obj)?;
    }

    Ok(())
}

/// Write recognized words into the page's own content as invisible text
/// (render mode 3), each set in Helvetica over its word's box: its size
/// from the box's height, stretched to the box's width, its baseline a
/// descender above the box's bottom. Nothing shows; another reader's search
/// and selection find the words where the scan shows them. Boxes are in
/// the page's display space, mapped through `PageSpace` like every other
/// edit, so a page under `/Rotate` gets them upright.
fn add_invisible_text<'a>(
    doc: &PdfDocument<'a>,
    page: &mut PdfPage<'a>,
    words: &[InvisibleWord],
    font: PdfFontToken,
) -> AppResult<()> {
    let space = PageSpace::of(page);
    // One content rewrite for the page, not one per word.
    page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
    for word in words {
        let [x, y, w, h] = word.rect;
        if !(w > 0.0 && h > 0.0) || word.text.trim().is_empty() {
            continue;
        }
        let size = h * SIZE_OF_BOX;
        let mut object = PdfPageTextObject::new(doc, &word.text, font, PdfPoints::new(size))?;
        object.set_render_mode(PdfPageTextRenderMode::Invisible)?;
        let natural = object.width()?.value;
        let stretch = if natural > 0.0 { w / natural } else { 1.0 };
        let base = y + h * BASELINE_OF_BOX;
        let (x0, y0) = space.disp_to_user(x, base);
        let (xx, xy) = space.disp_to_user(x + 1.0, base);
        let (yx, yy) = space.disp_to_user(x, base + 1.0);
        object.transform(
            (xx - x0) * stretch,
            (xy - y0) * stretch,
            yx - x0,
            yy - y0,
            x0,
            y0,
        )?;
        page.objects_mut().add_text_object(object)?;
    }
    page.regenerate_content()?;
    page.set_content_regeneration_strategy(
        PdfPageContentRegenerationStrategy::AutomaticOnEveryChange,
    );
    Ok(())
}

/// Preserve explicit line breaks and wrap at whitespace, like the text overlay.
/// Measure using the same PDF font used to draw the saved text.
fn wrapped_text_lines(
    doc: &PdfDocument<'_>,
    font: PdfFontToken,
    size: f32,
    text: &str,
    width: f32,
) -> AppResult<Vec<String>> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    let mut measure = PdfPageTextObject::new(doc, "", font, PdfPoints::new(size))?;
    for paragraph in normalized.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(char::is_whitespace) {
            let candidate = format!("{line}{word}");
            measure.set_text(candidate.trim_end())?;
            if !line.is_empty() && measure.width()?.value > width {
                lines.push(std::mem::take(&mut line));
            }
            // A compact box must also wrap an unbroken word, as the overlay
            // does, rather than silently clipping its ending in the PDF.
            for c in word.chars() {
                measure.set_text(format!("{line}{c}"))?;
                if !line.is_empty() && !c.is_whitespace() && measure.width()?.value > width {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        }
        lines.push(line);
    }
    Ok(lines)
}

fn apply_rotation(page: &mut PdfPage<'_>, extra_deg: u16) {
    if extra_deg % 360 == 0 {
        return;
    }
    let cur = match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 90u16,
        Ok(PdfPageRenderRotation::Degrees180) => 180,
        Ok(PdfPageRenderRotation::Degrees270) => 270,
        _ => 0,
    };
    let total = (cur + extra_deg) % 360;
    page.set_rotation(match total {
        90 => PdfPageRenderRotation::Degrees90,
        180 => PdfPageRenderRotation::Degrees180,
        270 => PdfPageRenderRotation::Degrees270,
        _ => PdfPageRenderRotation::None,
    });
}

fn page_requires_mutation(page: &crate::engine::types::PlanPage) -> bool {
    page.rotation % 360 != 0
        || !page.annots.is_empty()
        || !page.texts.is_empty()
        || !page.images.is_empty()
        || !page.drop_src_annots.is_empty()
}

/// Remove the annotations the plan says were edited or deleted, before the
/// plan's own versions are written in their place.
///
/// Importing a page brings its annotations with it, so an annotation the user
/// loaded, edited and re-saved would otherwise appear twice: once as imported,
/// once as written. Only the indices named here are dropped - an annotation
/// nobody touched stays exactly as it came in, keeping the author, dates, popup
/// and appearance stream that this model has no place to put.
///
/// Indices refer to the source page's own enumeration, which import preserves.
/// They are removed high-to-low so that removing one cannot shift the position
/// of another still to be removed.
fn drop_replaced_annotations(page: &mut PdfPage<'_>, drop: &[u32]) {
    if drop.is_empty() {
        return;
    }
    let mut indices: Vec<u32> = drop.to_vec();
    indices.sort_unstable();
    indices.dedup();

    for index in indices.into_iter().rev() {
        let Ok(annot) = page.annotations().get(index as usize) else {
            continue;
        };
        // Refuse to delete anything the reader would not have surfaced: the
        // frontend can only have meant an annotation it was actually given.
        if !crate::engine::annots::is_owned(&annot) {
            log::warn!("refusing to drop annotation {index}: not a kind SpeedyF owns");
            continue;
        }
        if let Err(error) = page.annotations_mut().delete_annotation(annot) {
            log::warn!("cannot drop annotation {index}: {error:?}");
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Lets the restructure evaluation save the way it did before the carry
    /// pass existed, for a before/after comparison.
    pub(crate) static SKIP_CARRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Give a rebuilt document the source's outline, named destinations, page
/// labels, XMP metadata and form, remapped to the new page order (see
/// `carry`).
///
/// Best effort, like `append_info_update`: the update is only written once
/// PDFium has read it back with every page, and anything that stops it - an
/// encrypted source lopdf cannot open, a structure it cannot parse - leaves
/// the output exactly as PDFium wrote it.
fn carry_structure(
    pdfium: &Pdfium,
    src_path: &Path,
    password: Option<&str>,
    plan: &EditPlan,
    out_path: &Path,
) -> AppResult<()> {
    // A page inserted from another PDF is a page the source never had: the
    // outline and destinations carried across do not point at it.
    let layout: Vec<Option<u32>> = plan
        .pages
        .iter()
        .map(|page| page.src_index.filter(|_| page.source.is_none()))
        .collect();
    let bytes = std::fs::read(out_path)?;
    let (updated, carried) = match carry::carry_catalog(src_path, password, &layout, &bytes) {
        Ok(Some(result)) => result,
        Ok(None) => return Ok(()),
        Err(error) => {
            log::warn!("cannot carry the outline, destinations and form across: {error}");
            return Ok(());
        }
    };
    let readable = pdfium
        .load_pdf_from_byte_slice(&updated, None)
        .is_ok_and(|document| document.pages().len() as usize == layout.len());
    if !readable {
        log::warn!("the carried outline, destinations and form did not read back; left out");
        return Ok(());
    }
    let mut file = std::fs::File::create(out_path)?;
    file.write_all(&updated)?;
    file.flush()?;
    file.sync_all()?;
    log::info!("carried across a page restructure: {carried:?}");
    Ok(())
}

/// Whether `plan` hands back the source's pages exactly as it found them:
/// same count, same order, nothing inserted, nothing dropped.
///
/// Per-page edits - rotation, annotations, form values - do not count as
/// restructuring; only the shape of the page list does.
fn preserves_source_pages(plan: &EditPlan, src_page_count: u16) -> bool {
    plan.pages.len() == src_page_count as usize
        && plan
            .pages
            .iter()
            .enumerate()
            .all(|(index, page)| page.source.is_none() && page.src_index == Some(index as u32))
}

/// Another open PDF that plan pages were inserted from, as the save reads it:
/// the bytes held of it, or else its own file, opened afresh with its own
/// password.
#[derive(Clone, Debug)]
pub struct AuxSource {
    pub path: String,
    pub password: Option<String>,
    pub held: Option<std::sync::Arc<Vec<u8>>>,
}

/// The documents a plan's inserted pages come from, by `PlanPage::source`.
pub type AuxSources = HashMap<crate::engine::types::DocId, AuxSource>;

/// Build the output document from `plan` and write it to `out_path`.
///
/// Two ways to produce the output, and which one is used comes down to
/// whether the plan changes the page list.
///
/// When it does not - annotations, text, images, rotation and form values are
/// all per-page edits - the source document itself is edited and saved, as an
/// incremental update appended to its original bytes wherever that is safe
/// (see `save_incremental`). Everything that lives on the *document* rather
/// than in what this editor models survives untouched: link annotations and
/// the destinations they point at, the outline, named destinations, document
/// info and XMP metadata, page labels, the AcroForm, the structure tree.
///
/// When pages are deleted, reordered, duplicated or inserted, a fresh document
/// is assembled from imported pages, which is what makes those possible at
/// all. `FPDF_ImportPages` copies each page with its annotations, re-pointing
/// a link's explicit page destination only when that page was imported before
/// it, and copies nothing from the catalog. The document info dictionary is carried
/// over by hand (see `append_info_update`), and the outline, named
/// destinations, page labels, XMP metadata and the AcroForm are rebuilt for
/// the new page order in an incremental update of their own (see `carry`).
pub fn build_output(
    pdfium: &Pdfium,
    src_path: &str,
    password: Option<&str>,
    plan: &EditPlan,
    out_path: &Path,
) -> AppResult<()> {
    build_output_with(
        pdfium,
        src_path,
        password,
        plan,
        out_path,
        SaveOptions::default(),
    )
}

/// `build_output`, with `options`. A signed source is only ever appended to:
/// a plan that would rewrite it fails with `AppError::Signed` unless
/// `options.allow_signed_rewrite` says the user chose to break the
/// signatures (a separate copy).
pub fn build_output_with(
    pdfium: &Pdfium,
    src_path: &str,
    password: Option<&str>,
    plan: &EditPlan,
    out_path: &Path,
    options: SaveOptions<'_>,
) -> AppResult<()> {
    build_output_from(
        pdfium,
        src_path,
        password,
        plan,
        out_path,
        options,
        &AuxSources::new(),
    )
}

/// `build_output_with`, for a plan that also takes pages from other PDFs:
/// each `PlanPage::source` names one of `aux`. Those pages are imported
/// with `FPDF_ImportPages` from their own document, like the source's own,
/// and then edited like any other page.
pub fn build_output_from(
    pdfium: &Pdfium,
    src_path: &str,
    password: Option<&str>,
    plan: &EditPlan,
    out_path: &Path,
    options: SaveOptions,
    aux: &AuxSources,
) -> AppResult<()> {
    // A signed source is read once more here, to trim what PDFium appends
    // to it down to what actually changed (see `minimal_update`).
    let signed_source = std::fs::read(src_path)
        .ok()
        .filter(|bytes| crate::engine::signing::has_signatures(bytes));
    let keep_signatures = !options.allow_signed_rewrite && signed_source.is_some();
    let src = pdfium
        .load_pdf_from_file(src_path, password)
        .map_err(|e| AppError::Malformed(format!("cannot reopen source: {e:?}")))?;
    let edit_in_place = preserves_source_pages(plan, src.pages().len());
    // Recognized text changes the pages' own content, which a signature
    // covers: it only ever goes into a copy.
    if keep_signatures && (!edit_in_place || !options.recognized_text.is_empty()) {
        return Err(signed_rewrite_error());
    }
    let source_info = if edit_in_place {
        Vec::new()
    } else {
        info_entries(&src)
    };

    // Every other document a page is inserted from, opened once each.
    let mut others: HashMap<crate::engine::types::DocId, PdfDocument<'_>> = HashMap::new();
    for id in plan.pages.iter().filter_map(|page| page.source) {
        if others.contains_key(&id) {
            continue;
        }
        let other = aux.get(&id).ok_or_else(|| {
            AppError::Unsupported("a document pages were inserted from is no longer open".into())
        })?;
        let password = other.password.as_deref();
        let document = match &other.held {
            Some(bytes) => pdfium.load_pdf_from_byte_slice(bytes, password),
            None => pdfium.load_pdf_from_file(&other.path, password),
        };
        let document = document
            .map_err(|e| AppError::Malformed(format!("cannot reopen {}: {e:?}", other.path)))?;
        others.insert(id, document);
    }

    let mut out = if edit_in_place {
        src
    } else {
        let mut fresh = pdfium.create_new_pdf()?;

        // 1) assemble pages: coalesce consecutive pages of one document into
        //    single FPDF_ImportPages calls (1-based index list), create
        //    blanks inline.
        let mut dest: u16 = 0;
        let mut i = 0;
        while i < plan.pages.len() {
            if plan.pages[i].src_index.is_some() {
                let from = plan.pages[i].source;
                let mut list = String::new();
                let mut j = i;
                while j < plan.pages.len() && plan.pages[j].source == from {
                    if let Some(s) = plan.pages[j].src_index {
                        if !list.is_empty() {
                            list.push(',');
                        }
                        list.push_str(&(s + 1).to_string());
                        j += 1;
                    } else {
                        break;
                    }
                }
                let document = match from {
                    Some(id) => &others[&id],
                    None => &src,
                };
                fresh
                    .pages_mut()
                    .copy_pages_from_document(document, &list, dest)
                    .map_err(|e| AppError::Internal(format!("page import failed: {e:?}")))?;
                dest += (j - i) as u16;
                i = j;
            } else {
                let pp = &plan.pages[i];
                fresh
                    .pages_mut()
                    .create_page_at_index(
                        PdfPagePaperSize::Custom(
                            PdfPoints::new(pp.width_pt),
                            PdfPoints::new(pp.height_pt),
                        ),
                        dest,
                    )
                    .map_err(|e| AppError::Internal(format!("blank page failed: {e:?}")))?;
                dest += 1;
                i += 1;
            }
        }
        fresh
    };
    // Load only font variants used by this edit plan, before borrowing pages.
    let mut fonts = TextFonts::new();
    for text in plan.pages.iter().flat_map(|p| &p.texts) {
        fonts
            .entry((text.style.font_family, text.style.bold, text.style.italic))
            .or_insert_with(|| {
                let f = out.fonts_mut();
                match (text.style.font_family, text.style.bold, text.style.italic) {
                    (TextFontFamily::Helvetica, false, false) => f.helvetica(),
                    (TextFontFamily::Helvetica, true, false) => f.helvetica_bold(),
                    (TextFontFamily::Helvetica, false, true) => f.helvetica_oblique(),
                    (TextFontFamily::Helvetica, true, true) => f.helvetica_bold_oblique(),
                    (TextFontFamily::TimesRoman, false, false) => f.times_roman(),
                    (TextFontFamily::TimesRoman, true, false) => f.times_bold(),
                    (TextFontFamily::TimesRoman, false, true) => f.times_italic(),
                    (TextFontFamily::TimesRoman, true, true) => f.times_bold_italic(),
                    (TextFontFamily::Courier, false, false) => f.courier(),
                    (TextFontFamily::Courier, true, false) => f.courier_bold(),
                    (TextFontFamily::Courier, false, true) => f.courier_oblique(),
                    (TextFontFamily::Courier, true, true) => f.courier_bold_oblique(),
                }
            });
    }

    let recognized_font =
        (!options.recognized_text.is_empty()).then(|| out.fonts_mut().helvetica());

    // 2) per-page: annotations/texts/images in ORIGINAL display space, then rotation delta.
    for (idx, pp) in plan.pages.iter().enumerate() {
        let recognized = options
            .recognized_text
            .iter()
            .find(|(page, _)| *page == idx)
            .map(|(_, words)| words.as_slice());
        if !page_requires_mutation(pp) && recognized.is_none() {
            continue;
        }
        let mut page = out.pages().get(idx as u16)?;
        if let (Some(words), Some(font)) = (recognized, recognized_font) {
            add_invisible_text(&out, &mut page, words, font)?;
        }
        drop_replaced_annotations(&mut page, &pp.drop_src_annots);
        add_annotations(&out, &mut page, pp, &fonts)?;
        apply_rotation(&mut page, pp.rotation % 360);
    }

    // 3) write
    if edit_in_place {
        save_in_place(&out, out_path, keep_signatures)?;
    } else {
        write_document(&out, out_path, SaveMode::Rewrite)?;
        append_info_update(out_path, &source_info)?;
        #[cfg(test)]
        let carry = !SKIP_CARRY.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let carry = true;
        if carry {
            carry_structure(pdfium, Path::new(src_path), password, plan, out_path)?;
        }
    }

    // 4) Commit form values AND their appearances through PDFium's form-fill
    //    environment; setting /V alone leaves stale or missing text on disk.
    forms::apply_edits(
        pdfium.bindings(),
        out_path,
        forms::FormEdits {
            texts: &plan.form,
            buttons: &plan.form_buttons,
            choices: &plan.form_choices,
            display: &plan.form_display,
        },
    )?;

    // 5) Prepare form mode: fields created, changed, reordered or deleted,
    //    then flattened if asked - after the values above, whose widgets
    //    are found by annotation index, which this can change.
    if let Some(design) = plan.form_design.as_ref().filter(|d| !d.is_empty()) {
        forms::apply_design(out_path, design)
            .map_err(|e| AppError::Internal(format!("prepare form: {e}")))?;
        if design.flatten {
            forms::flatten_form(out_path)
                .map_err(|e| AppError::Internal(format!("flatten form: {e}")))?;
        }
    }
    // 5) Redaction marks, applying them, removing hidden information: see
    //    `engine::redact`. A full clean rewrite whenever anything is removed.
    crate::engine::redact::finish_output(pdfium, plan, out_path)?;

    // 6) On a signed source, every pass above appended to the signed bytes,
    //    each writing back far more than it changed. Collapse them into one
    //    update holding only the changed objects, so a checker sees a form
    //    fill or a comment, not a rewritten page and signature appearance.
    if let Some(source) = signed_source.filter(|_| edit_in_place) {
        crate::engine::minimal_update::minimize_file(&source, out_path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::pdfium_init;
    use crate::engine::types::{PlanAnnot, PlanPage, PlanText, PointDto, QuadDto};

    fn test_pdfium() -> Pdfium {
        Pdfium::new(pdfium_init::init_bindings(&[]).expect("load bundled PDFium"))
    }

    fn create_source_fixture(pdfium: &Pdfium, path: &Path) {
        let mut document = pdfium.create_new_pdf().expect("create fixture");
        let font = document.fonts_mut().helvetica();
        let specs = [
            ("SOURCE-A", PdfPageRenderRotation::None),
            ("SOURCE-B", PdfPageRenderRotation::Degrees90),
            ("SOURCE-C", PdfPageRenderRotation::Degrees270),
        ];
        for (index, (label, rotation)) in specs.into_iter().enumerate() {
            let mut page = document
                .pages_mut()
                .create_page_at_end(PdfPagePaperSize::Custom(
                    PdfPoints::new(300.0 + index as f32 * 20.0),
                    PdfPoints::new(420.0 + index as f32 * 20.0),
                ))
                .expect("create fixture page");
            let mut text = PdfPageTextObject::new(&document, label, font, PdfPoints::new(22.0))
                .expect("create fixture text");
            text.translate(PdfPoints::new(36.0), PdfPoints::new(300.0))
                .expect("position fixture text");
            page.objects_mut()
                .add_text_object(text)
                .expect("add fixture text");
            page.set_rotation(rotation);
        }
        document.save_to_file(path).expect("save fixture");
    }

    fn plan_page(src_index: Option<u32>, rotation: u16) -> PlanPage {
        PlanPage {
            src_index,
            source: None,
            width_pt: 360.0,
            height_pt: 480.0,
            rotation,
            annots: Vec::new(),
            texts: Vec::new(),
            images: Vec::new(),
            drop_src_annots: Vec::new(),
        }
    }

    fn rotation_degrees(page: &PdfPage<'_>) -> u16 {
        match page.rotation().expect("read page rotation") {
            PdfPageRenderRotation::Degrees90 => 90,
            PdfPageRenderRotation::Degrees180 => 180,
            PdfPageRenderRotation::Degrees270 => 270,
            PdfPageRenderRotation::None => 0,
        }
    }

    #[test]
    fn unchanged_imported_pages_do_not_require_a_mutation_pass() {
        let mut page = plan_page(Some(0), 0);
        assert!(!page_requires_mutation(&page));

        page.rotation = 90;
        assert!(page_requires_mutation(&page));
        page.rotation = 0;
        page.texts.push(PlanText {
            rect: RectDto {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
            text: "changed".into(),
            font_size_pt: 10.0,
            style: Default::default(),
            color: "#000000".into(),
            opacity: 1.0,
            comb_cells: None,
        });
        assert!(page_requires_mutation(&page));
    }

    #[test]
    fn materializes_page_order_duplicates_blanks_and_rotation_deltas() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);

        let plan = EditPlan {
            pages: vec![
                plan_page(Some(2), 90),
                plan_page(Some(0), 180),
                plan_page(Some(1), 90),
                plan_page(Some(2), 0),
                plan_page(None, 270),
            ],
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
        )
        .expect("build edited output");

        let saved = pdfium
            .load_pdf_from_file(&output, None)
            .expect("reopen edited output");
        assert_eq!(saved.pages().len(), 5);

        let mut text_order = Vec::new();
        let mut rotations = Vec::new();
        for index in 0..saved.pages().len() {
            let page = saved.pages().get(index).expect("saved page");
            text_order.push(page.text().expect("page text").all());
            rotations.push(rotation_degrees(&page));
        }
        assert!(text_order[0].contains("SOURCE-C"));
        assert!(text_order[1].contains("SOURCE-A"));
        assert!(text_order[2].contains("SOURCE-B"));
        assert!(text_order[3].contains("SOURCE-C"));
        assert!(text_order[4].trim().is_empty());
        assert_eq!(rotations, vec![0, 180, 180, 270, 270]);
    }

    /// A second PDF, its pages labelled OTHER-X and OTHER-Y, the second
    /// turned a quarter.
    fn create_other_fixture(pdfium: &Pdfium, path: &Path) {
        let mut document = pdfium.create_new_pdf().expect("create fixture");
        let font = document.fonts_mut().helvetica();
        for (label, rotation) in [
            ("OTHER-X", PdfPageRenderRotation::None),
            ("OTHER-Y", PdfPageRenderRotation::Degrees90),
        ] {
            let mut page = document
                .pages_mut()
                .create_page_at_end(PdfPagePaperSize::Custom(
                    PdfPoints::new(500.0),
                    PdfPoints::new(250.0),
                ))
                .expect("create fixture page");
            let mut text = PdfPageTextObject::new(&document, label, font, PdfPoints::new(22.0))
                .expect("create fixture text");
            text.translate(PdfPoints::new(36.0), PdfPoints::new(120.0))
                .expect("position fixture text");
            page.objects_mut()
                .add_text_object(text)
                .expect("add fixture text");
            page.set_rotation(rotation);
        }
        document.save_to_file(path).expect("save fixture");
    }

    fn empty_plan(pages: Vec<PlanPage>) -> EditPlan {
        EditPlan {
            pages,
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        }
    }

    fn from_other(src_index: u32, rotation: u16) -> PlanPage {
        PlanPage {
            source: Some(7),
            ..plan_page(Some(src_index), rotation)
        }
    }

    fn other_sources(other: &Path) -> AuxSources {
        AuxSources::from([(
            7,
            AuxSource {
                path: other.to_string_lossy().into_owned(),
                password: None,
                held: None,
            },
        )])
    }

    fn page_texts(pdfium: &Pdfium, path: &Path) -> (Vec<String>, Vec<u16>) {
        let saved = pdfium
            .load_pdf_from_file(path, None)
            .expect("reopen output");
        let mut texts = Vec::new();
        let mut rotations = Vec::new();
        for index in 0..saved.pages().len() {
            let page = saved.pages().get(index).expect("saved page");
            texts.push(page.text().expect("page text").all());
            rotations.push(rotation_degrees(&page));
        }
        (texts, rotations)
    }

    #[test]
    fn inserted_pages_are_imported_from_their_own_document() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let other = dir.path().join("other.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);
        create_other_fixture(&pdfium, &other);

        // Source, two inserted pages (one turned, one duplicated), a blank,
        // the source again: runs of one document coalesce, runs of two do not.
        let plan = empty_plan(vec![
            plan_page(Some(0), 0),
            from_other(1, 90),
            from_other(0, 0),
            from_other(0, 0),
            plan_page(Some(2), 0),
            plan_page(None, 0),
            plan_page(Some(1), 0),
        ]);
        build_output_from(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
            SaveOptions::default(),
            &other_sources(&other),
        )
        .expect("build output with inserted pages");

        let (texts, rotations) = page_texts(&pdfium, &output);
        assert_eq!(texts.len(), 7);
        assert!(texts[0].contains("SOURCE-A"));
        assert!(texts[1].contains("OTHER-Y"));
        assert!(texts[2].contains("OTHER-X"));
        assert!(texts[3].contains("OTHER-X"));
        assert!(texts[4].contains("SOURCE-C"));
        assert!(texts[5].trim().is_empty());
        assert!(texts[6].contains("SOURCE-B"));
        // OTHER-Y's own quarter turn, plus the one asked for.
        assert_eq!(rotations, vec![0, 180, 0, 0, 270, 0, 90]);
    }

    #[test]
    fn a_plan_naming_a_closed_source_fails_without_writing() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);

        let plan = empty_plan(vec![plan_page(Some(0), 0), from_other(0, 0)]);
        let result = build_output_from(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
            SaveOptions::default(),
            &AuxSources::new(),
        );
        assert!(matches!(result, Err(AppError::Unsupported(_))));
        assert!(!output.exists());
    }

    #[test]
    fn a_plan_of_only_inserted_pages_is_never_an_edit_in_place() {
        // Same count, same indices as the source: still not the source's own.
        let plan = empty_plan(vec![from_other(0, 0), from_other(1, 0), from_other(2, 0)]);
        assert!(!preserves_source_pages(&plan, 3));
        let own = empty_plan(vec![plan_page(Some(0), 0), plan_page(Some(1), 0)]);
        assert!(preserves_source_pages(&own, 2));
    }

    #[test]
    fn extracting_pages_keeps_their_edits_and_annotations() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let other = dir.path().join("other.pdf");
        let output = dir.path().join("extract.pdf");
        create_source_fixture(&pdfium, &source);
        create_other_fixture(&pdfium, &other);

        // An extraction is a save of a subset: here the third source page,
        // turned, and an inserted page carrying a note.
        let mut noted = from_other(0, 0);
        noted.annots.push(PlanAnnot {
            kind: "note".into(),
            rect: RectDto {
                x: 20.0,
                y: 20.0,
                w: 24.0,
                h: 24.0,
            },
            color: "#ffd54a".into(),
            opacity: 1.0,
            stroke_width: None,
            quads: None,
            strokes: None,
            text: Some("extracted".into()),
            signature: None,
            flatten: false,
            mark: None,
        });
        let plan = empty_plan(vec![plan_page(Some(2), 90), noted]);
        build_output_from(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
            SaveOptions::default(),
            &other_sources(&other),
        )
        .expect("extract pages");

        let (texts, rotations) = page_texts(&pdfium, &output);
        assert_eq!(texts.len(), 2);
        assert!(texts[0].contains("SOURCE-C"));
        assert!(texts[1].contains("OTHER-X"));
        assert_eq!(rotations, vec![0, 0]);
        let saved = pdfium
            .load_pdf_from_file(&output, None)
            .expect("reopen extract");
        let page = saved.pages().get(1).expect("noted page");
        assert_eq!(page.annotations().len(), 1);
        // The source itself is untouched.
        let (source_texts, _) = page_texts(&pdfium, &source);
        assert_eq!(source_texts.len(), 3);
    }

    #[test]
    fn every_annotation_kind_survives_a_save_and_reads_back() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);

        let rect = RectDto {
            x: 40.0,
            y: 50.0,
            w: 100.0,
            h: 40.0,
        };
        let point = |x, y| PointDto { x, y };
        let mut page = plan_page(Some(0), 0);
        page.annots = vec![
            PlanAnnot {
                kind: "highlight".into(),
                rect,
                color: "#ffd54a".into(),
                opacity: 0.5,
                stroke_width: None,
                quads: Some(vec![QuadDto {
                    p1: point(40.0, 50.0),
                    p2: point(140.0, 50.0),
                    p3: point(140.0, 70.0),
                    p4: point(40.0, 70.0),
                }]),
                strokes: None,
                text: None,
                signature: None,
                flatten: false,
                mark: None,
            },
            PlanAnnot {
                kind: "rect".into(),
                rect: RectDto {
                    x: 30.0,
                    y: 100.0,
                    w: 120.0,
                    h: 60.0,
                },
                color: "#1e88e5".into(),
                opacity: 1.0,
                stroke_width: Some(3.0),
                quads: None,
                strokes: None,
                text: None,
                signature: None,
                flatten: false,
                mark: None,
            },
            PlanAnnot {
                kind: "note".into(),
                rect: RectDto {
                    x: 180.0,
                    y: 120.0,
                    w: 18.0,
                    h: 18.0,
                },
                color: "#ffeb3b".into(),
                opacity: 1.0,
                stroke_width: None,
                quads: None,
                strokes: None,
                text: Some("fixture note".into()),
                signature: None,
                flatten: false,
                mark: None,
            },
            PlanAnnot {
                kind: "ink".into(),
                rect: RectDto {
                    x: 25.0,
                    y: 190.0,
                    w: 100.0,
                    h: 40.0,
                },
                color: "#d81b60".into(),
                opacity: 0.8,
                stroke_width: Some(2.5),
                quads: None,
                strokes: Some(vec![vec![
                    point(25.0, 190.0),
                    point(70.0, 225.0),
                    point(125.0, 200.0),
                ]]),
                text: None,
                signature: None,
                flatten: false,
                mark: None,
            },
        ];
        page.texts.push(PlanText {
            rect: RectDto {
                x: 36.0,
                y: 250.0,
                w: 180.0,
                h: 40.0,
            },
            text: "ADDED-TEXT".into(),
            font_size_pt: 16.0,
            style: Default::default(),
            color: "#111111".into(),
            opacity: 1.0,
            comb_cells: None,
        });
        let plan = EditPlan {
            pages: vec![page],
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
        )
        .expect("build annotated output");

        // Everything written is a real annotation now - ink and typed text
        // included. They used to be flattened into page content, which meant
        // that saving made them permanent.
        let saved = pdfium
            .load_pdf_from_file(&output, None)
            .expect("reopen annotated output");
        let page = saved.pages().get(0).expect("saved page");
        assert_eq!(page.annotations().len(), 5);
        assert!(
            !page
                .objects()
                .iter()
                .any(|object| object.as_path_object().is_some()),
            "ink must no longer be flattened onto the page"
        );

        // ...and every one of them reads back through the annotation reader.
        let read = crate::engine::annots::read_annotations(
            &pdfium,
            output.to_str().expect("output path"),
            None,
        )
        .expect("read annotations back");
        let annots = &read.iter().find(|p| p.src == 0).expect("page 0").annots;
        let kinds: Vec<&str> = annots.iter().map(|a| a.kind.as_str()).collect();
        assert_eq!(
            kinds,
            vec!["highlight", "rect", "note", "ink", "textbox"],
            "every kind must survive the round-trip"
        );

        let note = annots.iter().find(|a| a.kind == "note").expect("note");
        assert_eq!(note.text.as_deref(), Some("fixture note"));
        let textbox = annots
            .iter()
            .find(|a| a.kind == "textbox")
            .expect("textbox");
        assert_eq!(textbox.text.as_deref(), Some("ADDED-TEXT"));

        // Geometry survives: the highlight comes back where it was put, in the
        // same display space it was written from.
        let highlight = annots
            .iter()
            .find(|a| a.kind == "highlight")
            .expect("highlight");
        assert!(
            (highlight.rect.x - 40.0).abs() < 1.0 && (highlight.rect.y - 50.0).abs() < 1.0,
            "highlight came back at {:?}",
            highlight.rect
        );
        assert_eq!(highlight.quads.as_ref().map(Vec::len), Some(1));

        // Ink keeps its colour and its shape, both of which live on the path
        // objects rather than on the annotation.
        let ink = annots.iter().find(|a| a.kind == "ink").expect("ink");
        assert_eq!(ink.color, "#d81b60");
        let strokes = ink.strokes.as_ref().expect("ink strokes");
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].len(), 3, "all three points of the stroke");
        assert!(
            (strokes[0][1].x - 70.0).abs() < 1.0 && (strokes[0][1].y - 225.0).abs() < 1.0,
            "middle point came back at {:?}",
            strokes[0][1]
        );
    }

    /// Count pixels dark enough to be ink inside a display-space rect.
    ///
    /// The page is rendered at one pixel per point, so a display rect (y-up,
    /// origin bottom-left) maps to pixels by flipping y against page height.
    fn ink_pixels_in(page: &PdfPage<'_>, rect: RectDto, page_h: f32) -> usize {
        let w = page.width().value.round() as u16;
        let h = page.height().value.round() as u16;
        let bitmap = page.render(w as i32, h as i32, None).expect("render page");
        let rgba = bitmap.as_rgba_bytes();
        let x0 = rect.x.floor().max(0.0) as usize;
        let x1 = ((rect.x + rect.w).ceil() as usize).min(w as usize);
        let y0 = ((page_h - rect.y - rect.h).floor().max(0.0)) as usize;
        let y1 = (((page_h - rect.y).ceil()) as usize).min(h as usize);
        let mut dark = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w as usize + x) * 4;
                if let Some(px) = rgba.get(i..i + 3) {
                    if px[0] < 128 && px[1] < 128 && px[2] < 128 {
                        dark += 1;
                    }
                }
            }
        }
        dark
    }

    #[test]
    fn text_formatting_uses_the_selected_pdf_font_and_underlines() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("formatted.pdf");
        create_source_fixture(&pdfium, &source);
        let mut cases = Vec::new();
        let mut pages = Vec::new();
        for (family, names) in [
            (
                "Helvetica",
                [
                    "Helvetica",
                    "Helvetica-Bold",
                    "Helvetica-Oblique",
                    "Helvetica-BoldOblique",
                ],
            ),
            (
                "Times-Roman",
                [
                    "Times-Roman",
                    "Times-Bold",
                    "Times-Italic",
                    "Times-BoldItalic",
                ],
            ),
            (
                "Courier",
                [
                    "Courier",
                    "Courier-Bold",
                    "Courier-Oblique",
                    "Courier-BoldOblique",
                ],
            ),
        ] {
            for (variant, name) in names.iter().enumerate() {
                let bold = variant % 2 == 1;
                let italic = variant >= 2;
                let underline = variant != 0;
                cases.push((family, *name, bold, italic, underline));
                let mut page = plan_page(None, 0);
                page.texts.push(
                    serde_json::from_value(serde_json::json!({
                        "rect": {"x": 30, "y": 200, "w": 220, "h": 50},
                        "text": "Styled text", "fontSizePt": 20, "color": "#2255aa", "opacity": 1,
                        "fontFamily": family, "bold": bold, "italic": italic, "underline": underline
                    }))
                    .unwrap(),
                );
                pages.push(page);
            }
        }
        let plan = EditPlan {
            pages,
            form: vec![],
            form_buttons: vec![],
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(&pdfium, source.to_str().unwrap(), None, &plan, &output).unwrap();
        let doc = pdfium.load_pdf_from_file(&output, None).unwrap();
        let read = crate::engine::annots::read_annotations(&pdfium, output.to_str().unwrap(), None)
            .unwrap();
        for (index, (family, name, bold, italic, underline)) in cases.iter().enumerate() {
            let page = doc.pages().get(index as u16).unwrap();
            let annot = page.annotations().get(0).unwrap();
            let object = annot.objects().get(0).unwrap();
            assert_eq!(object.as_text_object().unwrap().font().name(), *name);
            assert_eq!(
                annot.objects().iter().any(|o| o.as_path_object().is_some()),
                *underline
            );
            let saved = serde_json::to_value(&read[index].annots[0]).unwrap();
            assert_eq!(saved["fontFamily"], *family);
            assert_eq!(saved["bold"], *bold);
            assert_eq!(saved["italic"], *italic);
            assert_eq!(saved["underline"], *underline);
            assert_eq!(saved["color"], "#2255aa");
        }
    }

    #[test]
    fn added_text_has_a_visible_saved_appearance() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);
        let rect = RectDto {
            x: 36.0,
            y: 200.0,
            w: 200.0,
            h: 80.0,
        };
        let mut page = plan_page(None, 0);
        page.width_pt = 300.0;
        page.height_pt = 420.0;
        page.texts.push(PlanText {
            rect,
            text: "Added text\nSecond line".into(),
            font_size_pt: 20.0,
            style: Default::default(),
            color: "#111111".into(),
            opacity: 1.0,
            comb_cells: None,
        });
        build_output(
            &pdfium,
            source.to_str().unwrap(),
            None,
            &EditPlan {
                pages: vec![page],
                form: Vec::new(),
                form_buttons: Vec::new(),
                form_choices: Vec::new(),
                scrub: Default::default(),
                form_display: Vec::new(),
                form_design: None,
            },
            &output,
        )
        .expect("save added text");

        let doc = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        let page = doc.pages().get(0).expect("page");
        let annot = page.annotations().get(0).expect("text annotation");
        assert!(annot.is_printed(), "added text must also print");
        assert_eq!(
            annot.objects().iter().filter(|o| o.as_text_object().is_some()).count(),
            2,
            "both lines must already have text objects before rendering can synthesize an appearance"
        );
        assert!(
            ink_pixels_in(&page, rect, 420.0) > 100,
            "saved text must draw on the page"
        );
        let read = crate::engine::annots::read_annotations(&pdfium, output.to_str().unwrap(), None)
            .expect("read added text");
        let text = &read[0].annots[0];
        assert_eq!(text.kind, "textbox");
        assert_eq!(text.text.as_deref(), Some("Added text\nSecond line"));
        assert_eq!(text.font_size_pt, Some(20.0));
        assert_eq!(text.color, "#111111");
    }

    #[test]
    fn added_text_stays_upright_on_cropped_rotated_pages() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        let mut document = pdfium.create_new_pdf().expect("new document");
        for rotation in [0, 90, 180, 270] {
            let mut page = document
                .pages_mut()
                .create_page_at_end(PdfPagePaperSize::Custom(
                    PdfPoints::new(340.0),
                    PdfPoints::new(480.0),
                ))
                .unwrap();
            page.boundaries_mut()
                .set_crop(PdfRect::new(
                    PdfPoints::new(30.0),
                    PdfPoints::new(20.0),
                    PdfPoints::new(450.0),
                    PdfPoints::new(320.0),
                ))
                .unwrap();
            apply_rotation(&mut page, rotation);
        }
        document.save_to_file(&source).unwrap();
        drop(document);
        let rect = RectDto {
            x: 36.0,
            y: 80.0,
            w: 160.0,
            h: 80.0,
        };
        let plan = EditPlan {
            pages: (0..4)
                .map(|index| {
                    let mut page = plan_page(Some(index), 0);
                    page.texts.push(PlanText {
                        rect,
                        text: "First line\nSecond line".into(),
                        font_size_pt: 20.0,
                        style: crate::engine::types::TextStyle {
                            font_family: TextFontFamily::TimesRoman,
                            bold: true,
                            italic: true,
                            underline: true,
                        },
                        color: "#111111".into(),
                        opacity: 0.8,
                        comb_cells: None,
                    });
                    page
                })
                .collect(),
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(&pdfium, source.to_str().unwrap(), None, &plan, &output).unwrap();
        let doc = pdfium.load_pdf_from_file(&output, None).unwrap();
        for index in 0..4 {
            let page = doc.pages().get(index).unwrap();
            let height = page.height().value;
            // Each line must draw in its own horizontal band in display space.
            for y in [rect.y + rect.h - 20.0, rect.y + rect.h - 46.0] {
                assert!(
                    ink_pixels_in(
                        &page,
                        RectDto {
                            x: rect.x,
                            y,
                            w: rect.w,
                            h: 20.0
                        },
                        height
                    ) > 80,
                    "text missing or sideways on page {index}"
                );
            }
        }
        let read = crate::engine::annots::read_annotations(&pdfium, output.to_str().unwrap(), None)
            .unwrap();
        for page in read {
            let text = &page.annots[0];
            assert!((text.rect.x - rect.x).abs() < 0.01);
            assert!((text.rect.y - rect.y).abs() < 0.01);
            assert_eq!(text.font_size_pt, Some(20.0));
            assert!((text.opacity - 0.8).abs() < 0.01);
            assert_eq!(text.text_style.font_family, TextFontFamily::TimesRoman);
            assert!(text.text_style.bold && text.text_style.italic && text.text_style.underline);
        }
    }

    /// Everything a Stamp annotation draws lives in an appearance stream with
    /// its own /BBox, and a zero one clips the whole mark away while leaving
    /// the annotation, its path objects and its /Rect all reading as correct.
    /// So counting annotations proves nothing here, and neither does checking
    /// bounds - both were right the entire time a shaded bubble and an
    /// inserted image were writing stamps that no viewer would draw. The only
    /// assertion that catches it is whether pixels actually land on the page.
    #[test]
    fn stamp_appearance_streams_actually_put_ink_on_the_page() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);

        // The fixture's first page, so imported geometry matches the plan.
        let (page_w, page_h) = (300.0f32, 420.0f32);
        let shaded = RectDto {
            x: 40.0,
            y: 60.0,
            w: 14.0,
            h: 14.0,
        };
        let mut page = plan_page(Some(0), 0);
        page.width_pt = page_w;
        page.height_pt = page_h;
        page.annots.push(PlanAnnot {
            kind: "bubble".into(),
            rect: shaded,
            color: "#000000".into(),
            opacity: 1.0,
            stroke_width: None,
            quads: None,
            strokes: None,
            text: None,
            signature: None,
            flatten: false,
            mark: None,
        });
        build_output(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &EditPlan {
                pages: vec![page],
                form: Vec::new(),
                form_buttons: Vec::new(),
                form_choices: Vec::new(),
                scrub: Default::default(),
                form_display: Vec::new(),
                form_design: None,
            },
            &output,
        )
        .expect("build output");

        let doc = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        let page = doc.pages().get(0).expect("page");
        let inked = ink_pixels_in(&page, shaded, page_h);
        // A filled circle inscribed in a 14pt box covers ~pi/4 of it; well
        // over half of that is a floor no anti-aliasing can drop below.
        assert!(
            inked > 60,
            "the shaded bubble drew {inked} dark pixels — the appearance \
             stream is being clipped away"
        );

        // A patch of the same page the plan never touched must stay blank,
        // so the count above cannot be the fixture's own content.
        let untouched = RectDto {
            x: 200.0,
            y: 60.0,
            w: 14.0,
            h: 14.0,
        };
        assert_eq!(
            ink_pixels_in(&page, untouched, page_h),
            0,
            "control patch should be blank"
        );
    }

    /// A shaded bubble is written as a Stamp, and so is a placed image - so
    /// reading one back has to tell them apart. It did not: every Stamp came
    /// back as an `image`, and an image read from a file carries no source
    /// path, so the save path drops it and writes nothing in its place.
    /// Shading a quiz, saving, reopening and nudging one mark would have
    /// erased it.
    #[test]
    fn a_shaded_bubble_reopens_as_a_bubble_not_an_image() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_source_fixture(&pdfium, &source);

        let mut page = plan_page(Some(0), 0);
        page.width_pt = 300.0;
        page.height_pt = 420.0;
        page.annots.push(PlanAnnot {
            kind: "bubble".into(),
            rect: RectDto {
                x: 40.0,
                y: 60.0,
                w: 14.0,
                h: 14.0,
            },
            color: "#1a1a1a".into(),
            opacity: 1.0,
            stroke_width: None,
            quads: None,
            strokes: None,
            text: None,
            signature: None,
            flatten: false,
            mark: None,
        });
        build_output(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &EditPlan {
                pages: vec![page],
                form: Vec::new(),
                form_buttons: Vec::new(),
                form_choices: Vec::new(),
                scrub: Default::default(),
                form_display: Vec::new(),
                form_design: None,
            },
            &output,
        )
        .expect("build output");

        let pages = crate::engine::annots::read_annotations(
            &pdfium,
            output.to_str().expect("output path"),
            None,
        )
        .expect("read annotations");
        let kinds: Vec<&str> = pages
            .iter()
            .flat_map(|p| p.annots.iter())
            .map(|a| a.kind.as_str())
            .collect();
        assert_eq!(kinds, vec!["bubble"], "the shading came back as {kinds:?}");
    }

    /// A source carrying annotations SpeedyF did not write: one it models
    /// (a highlight, as another tool would leave it) and one it does not (a
    /// link).
    fn create_annotated_fixture(pdfium: &Pdfium, path: &Path) {
        let mut document = pdfium.create_new_pdf().expect("create fixture");
        let mut page = document
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::Custom(
                PdfPoints::new(300.0),
                PdfPoints::new(400.0),
            ))
            .expect("fixture page");
        for top in [80.0f32, 160.0] {
            let mut a = page
                .annotations_mut()
                .create_highlight_annotation()
                .expect("fixture highlight");
            a.set_bounds(PdfRect::new(
                PdfPoints::new(top - 20.0),
                PdfPoints::new(20.0),
                PdfPoints::new(top),
                PdfPoints::new(120.0),
            ))
            .expect("fixture bounds");
        }
        page.annotations_mut()
            .create_link_annotation("https://example.com")
            .expect("fixture link");
        drop(page);
        let mut file = std::fs::File::create(path).expect("create fixture file");
        document.save_to_writer(&mut file).expect("write fixture");
    }

    fn kinds_at(pdfium: &Pdfium, path: &Path) -> Vec<PdfPageAnnotationType> {
        let doc = pdfium.load_pdf_from_file(path, None).expect("reopen");
        let page = doc.pages().get(0).expect("page");
        let kinds = page
            .annotations()
            .iter()
            .map(|a| a.annotation_type())
            .collect();
        kinds
    }

    #[test]
    fn annotations_speedyf_does_not_model_survive_a_save_untouched() {
        // A link is not something this editor can represent, so it must come
        // through a save exactly as it went in - never adopted, never dropped.
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_annotated_fixture(&pdfium, &source);

        let plan = EditPlan {
            pages: vec![plan_page(Some(0), 90)],
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(
            &pdfium,
            source.to_str().expect("path"),
            None,
            &plan,
            &output,
        )
        .expect("save");

        let kinds = kinds_at(&pdfium, &output);
        assert_eq!(
            kinds
                .iter()
                .filter(|k| **k == PdfPageAnnotationType::Link)
                .count(),
            1,
            "the link must still be there"
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|k| **k == PdfPageAnnotationType::Highlight)
                .count(),
            2,
            "untouched highlights must not be disturbed"
        );
    }

    #[test]
    fn only_the_annotations_named_for_replacement_are_dropped() {
        // Editing one highlight must not rewrite the one beside it: a
        // third-party annotation carries an author, dates and an appearance
        // stream this model has nowhere to put, so an untouched one is left
        // exactly as imported.
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let output = dir.path().join("output.pdf");
        create_annotated_fixture(&pdfium, &source);

        let mut page = plan_page(Some(0), 0);
        // The user moved highlight 0 and left highlight 1 alone.
        page.drop_src_annots = vec![0];
        page.annots.push(PlanAnnot {
            kind: "highlight".into(),
            rect: RectDto {
                x: 200.0,
                y: 200.0,
                w: 60.0,
                h: 20.0,
            },
            color: "#00e676".into(),
            opacity: 0.5,
            stroke_width: None,
            quads: None,
            strokes: None,
            text: None,
            signature: None,
            flatten: false,
            mark: None,
        });
        let plan = EditPlan {
            pages: vec![page],
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(
            &pdfium,
            source.to_str().expect("path"),
            None,
            &plan,
            &output,
        )
        .expect("save");

        let kinds = kinds_at(&pdfium, &output);
        assert_eq!(
            kinds
                .iter()
                .filter(|k| **k == PdfPageAnnotationType::Highlight)
                .count(),
            2,
            "one dropped, one kept, one added"
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|k| **k == PdfPageAnnotationType::Link)
                .count(),
            1,
            "the link is still not ours to touch"
        );

        // The moved copy is the one that came back, at its new home.
        let read =
            crate::engine::annots::read_annotations(&pdfium, output.to_str().expect("path"), None)
                .expect("read back");
        let annots = &read[0].annots;
        assert!(
            annots.iter().any(|a| (a.rect.x - 200.0).abs() < 1.0),
            "the edited highlight must be at its new position"
        );
    }

    #[test]
    fn injected_verify_failure_preserves_destination_and_cleans_temp_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let dest = dir.path().join("document.pdf");
        std::fs::write(&dest, b"original bytes").expect("seed destination");

        let result = verified_atomic_replace(
            &dest,
            |temp| {
                std::fs::write(temp, b"replacement bytes")?;
                Ok(())
            },
            |_temp| Err(AppError::Internal("injected verify failure".into())),
            || Ok(()),
        );

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(&dest).expect("read destination"),
            b"original bytes"
        );
        let siblings: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read temp dir")
            .map(|entry| entry.expect("directory entry").file_name())
            .collect();
        assert_eq!(siblings, vec![dest.file_name().unwrap()]);
    }

    // ---------- what a save must not destroy ----------

    const FIXTURE_TITLE: &str = "Linked Fixture \u{e9}t\u{e9}";

    /// A two-page paper in miniature: an internal link from page one to page
    /// two, a URI link, a one-entry outline pointing at page two, and a
    /// document info dictionary. Written by hand because PDFium can read all
    /// of these but create none of them.
    ///
    /// `xref_stream` writes the cross-reference data as a stream rather than a
    /// classic table, as pdfTeX does.
    fn linked_fixture(xref_stream: bool) -> Vec<u8> {
        let mut objects: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut add = |n: u32, body: &[u8]| objects.push((n, body.to_vec()));
        add(
            1,
            b"<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /PageMode /UseOutlines >>",
        );
        add(2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>");
        add(
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R \
              /Resources << /Font << /F1 30 0 R >> >> /Annots [20 0 R 21 0 R] >>",
        );
        add(
            4,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 6 0 R \
              /Resources << /Font << /F1 30 0 R >> >> >>",
        );
        for (n, text) in [(5u32, "PAGE-ONE"), (6, "PAGE-TWO")] {
            let content = format!("BT /F1 18 Tf 40 340 Td ({text}) Tj ET");
            add(
                n,
                format!(
                    "<< /Length {} >>\nstream\n{content}\nendstream",
                    content.len()
                )
                .as_bytes(),
            );
        }
        add(
            10,
            b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>",
        );
        add(
            11,
            b"<< /Title (Chapter Two) /Parent 10 0 R /Dest [4 0 R /XYZ 0 400 0] >>",
        );
        let mut info = b"<< /Title <FEFF".to_vec();
        for unit in FIXTURE_TITLE.encode_utf16() {
            info.extend_from_slice(format!("{unit:04X}").as_bytes());
        }
        info.extend_from_slice(b"> /Author (A. Author) >>");
        add(12, &info);
        add(
            20,
            b"<< /Type /Annot /Subtype /Link /Rect [40 300 200 330] /Border [0 0 0] \
              /Dest [4 0 R /XYZ 0 400 0] >>",
        );
        add(
            21,
            b"<< /Type /Annot /Subtype /Link /Rect [40 200 200 230] /Border [0 0 0] \
              /A << /S /URI /URI (https://example.com/) >> >>",
        );
        add(
            30,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        );

        objects.sort_by_key(|(n, _)| *n);
        let mut out: Vec<u8> = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets: Vec<(u32, usize)> = Vec::new();
        for (n, body) in &objects {
            offsets.push((*n, out.len()));
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let size = objects.iter().map(|(n, _)| *n).max().unwrap() + 1;
        let start_xref = out.len();
        if xref_stream {
            // Cross-reference data as a stream, the way pdfTeX writes it:
            // /W [1 4 1], uncompressed, the stream object itself last.
            let mut rows: Vec<u8> = vec![0, 0, 0, 0, 0, 0xff];
            for n in 1..=size {
                let at = if n == size {
                    Some(start_xref)
                } else {
                    offsets.iter().find(|(o, _)| *o == n).map(|(_, at)| *at)
                };
                match at {
                    Some(at) => {
                        rows.push(1);
                        rows.extend_from_slice(&(at as u32).to_be_bytes());
                        rows.push(0);
                    }
                    None => rows.extend_from_slice(&[0, 0, 0, 0, 0, 0]),
                }
            }
            out.extend_from_slice(
                format!(
                    "{size} 0 obj\n<< /Type /XRef /Size {} /W [1 4 1] /Root 1 0 R \
                     /Info 12 0 R /Length {} >>\nstream\n",
                    size + 1,
                    rows.len()
                )
                .as_bytes(),
            );
            out.extend_from_slice(&rows);
            out.extend_from_slice(b"\nendstream\nendobj\n");
            out.extend_from_slice(format!("startxref\n{start_xref}\n%%EOF\n").as_bytes());
            return out;
        }
        out.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for n in 1..size {
            match offsets.iter().find(|(o, _)| *o == n) {
                Some((_, at)) => out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes()),
                None => out.extend_from_slice(b"0000000000 65535 f \n"),
            }
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {size} /Root 1 0 R /Info 12 0 R >>\nstartxref\n{start_xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        out
    }

    fn linked_fixture_bytes() -> Vec<u8> {
        linked_fixture(false)
    }

    #[test]
    fn appending_to_an_xref_stream_file_writes_a_well_formed_section() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("paper.pdf");
        let output = dir.path().join("saved.pdf");
        let original = linked_fixture(true);
        std::fs::write(&source, &original).expect("write fixture");
        {
            let document = pdfium.load_pdf_from_file(&source, None).expect("open");
            let bindings = document.bindings();
            let handle = bindings.get_handle_from_document(&document);
            assert_eq!(
                save_mode(bindings, handle),
                SaveMode::Incremental,
                "the fixture must parse cleanly"
            );
        }

        let mut first = plan_page(Some(0), 0);
        first.annots.push(highlight_at(40.0, 100.0));
        save_plan(
            &pdfium,
            &source,
            &output,
            vec![first, plan_page(Some(1), 0)],
        );

        let saved = std::fs::read(&output).expect("read output");
        assert!(saved.starts_with(&original), "still an appended update");
        let appended = &saved[original.len()..];
        let text = String::from_utf8_lossy(appended);
        let section_at: usize = text
            .rsplit("startxref")
            .next()
            .and_then(|tail| tail.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .expect("startxref");
        let section = String::from_utf8_lossy(&saved[section_at..]);
        let dict_end = section.find("stream").expect("an xref stream");
        assert!(
            section[..dict_end].contains("/Type/XRef")
                || section[..dict_end].contains("/Type /XRef"),
            "the appended cross-reference stream must say what it is: {}",
            &section[..dict_end]
        );

        let document = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        assert_paper_intact(&document, 1);
        let page = document.pages().get(0).expect("page one");
        assert_eq!(count_kind(&page, PdfPageAnnotationType::Highlight), 1);
    }

    fn highlight_at(x: f32, y: f32) -> PlanAnnot {
        PlanAnnot {
            kind: "highlight".into(),
            rect: RectDto {
                x,
                y,
                w: 80.0,
                h: 16.0,
            },
            color: "#ffd400".into(),
            opacity: 0.4,
            stroke_width: None,
            quads: None,
            strokes: None,
            text: None,
            signature: None,
            flatten: false,
            mark: None,
        }
    }

    fn save_plan(pdfium: &Pdfium, source: &Path, output: &Path, pages: Vec<PlanPage>) {
        let plan = EditPlan {
            pages,
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output(
            pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            output,
        )
        .expect("save");
    }

    fn count_kind(page: &PdfPage<'_>, kind: PdfPageAnnotationType) -> usize {
        page.annotations()
            .iter()
            .filter(|a| a.annotation_type() == kind)
            .count()
    }

    /// Assert that both links, the outline and the document info came
    /// through, with the internal link and the outline still landing on the
    /// page that says PAGE-TWO.
    fn assert_paper_intact(document: &PdfDocument<'_>, page_two: u16) {
        let first = document.pages().get(0).expect("page one");
        assert_eq!(
            count_kind(&first, PdfPageAnnotationType::Link),
            2,
            "both links must survive"
        );
        let targets: Vec<Option<u16>> = first
            .links()
            .iter()
            .map(|link| link.destination().and_then(|dest| dest.page_index().ok()))
            .collect();
        assert!(
            targets.contains(&Some(page_two)),
            "the internal link must still resolve to page two, got {targets:?}"
        );
        let has_uri = first.links().iter().any(|link| {
            link.action()
                .and_then(|action| action.as_uri_action().and_then(|uri| uri.uri().ok()))
                .is_some_and(|uri| uri == "https://example.com/")
        });
        assert!(has_uri, "the URI link must keep its target");

        let chapter = document
            .bookmarks()
            .find_first_by_title("Chapter Two")
            .expect("outline entry");
        let outline_page = chapter
            .destination()
            .and_then(|dest| dest.page_index().ok());
        assert_eq!(outline_page, Some(page_two));
        let target_text = document
            .pages()
            .get(page_two)
            .expect("page two")
            .text()
            .expect("text")
            .all();
        assert!(target_text.contains("PAGE-TWO"));

        let title = document
            .metadata()
            .get(PdfDocumentMetadataTagType::Title)
            .map(|tag| tag.value().to_string());
        assert_eq!(title.as_deref(), Some(FIXTURE_TITLE));
    }

    #[test]
    fn adding_a_highlight_keeps_links_outline_and_info() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("paper.pdf");
        let output = dir.path().join("saved.pdf");
        let original = linked_fixture_bytes();
        std::fs::write(&source, &original).expect("write fixture");

        let mut first = plan_page(Some(0), 0);
        first.annots.push(highlight_at(40.0, 100.0));
        save_plan(
            &pdfium,
            &source,
            &output,
            vec![first, plan_page(Some(1), 0)],
        );

        let saved = std::fs::read(&output).expect("read output");
        assert!(
            saved.len() > original.len() && saved.starts_with(&original),
            "an in-place save must append to the original bytes, not rewrite them"
        );
        let document = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        assert_paper_intact(&document, 1);
        let page = document.pages().get(0).expect("page one");
        assert_eq!(count_kind(&page, PdfPageAnnotationType::Highlight), 1);
    }

    #[test]
    fn deleting_a_saved_highlight_removes_only_it() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("paper.pdf");
        let once = dir.path().join("once.pdf");
        let twice = dir.path().join("twice.pdf");
        std::fs::write(&source, linked_fixture_bytes()).expect("write fixture");

        let mut first = plan_page(Some(0), 0);
        first.annots.push(highlight_at(40.0, 100.0));
        first.annots.push(highlight_at(40.0, 150.0));
        save_plan(&pdfium, &source, &once, vec![first, plan_page(Some(1), 0)]);

        // Read the highlights back the way the frontend does, then delete one
        // and move the other - its index names the copy to replace.
        let read = crate::engine::annots::read_annotations(&pdfium, once.to_str().unwrap(), None)
            .expect("read back");
        let owned = &read[0].annots;
        assert_eq!(owned.len(), 2, "links are not the editor's to surface");
        let mut first = plan_page(Some(0), 0);
        first.drop_src_annots = owned.iter().map(|a| a.index).collect();
        first.annots.push(highlight_at(150.0, 50.0));
        save_plan(&pdfium, &once, &twice, vec![first, plan_page(Some(1), 0)]);

        let document = pdfium.load_pdf_from_file(&twice, None).expect("reopen");
        assert_paper_intact(&document, 1);
        let page = document.pages().get(0).expect("page one");
        assert_eq!(
            count_kind(&page, PdfPageAnnotationType::Highlight),
            1,
            "both originals dropped, the moved copy written once"
        );
        let read = crate::engine::annots::read_annotations(&pdfium, twice.to_str().unwrap(), None)
            .expect("read back");
        assert!((read[0].annots[0].rect.x - 150.0).abs() < 1.0);
    }

    #[test]
    fn a_repaired_source_is_rewritten_rather_than_appended_to() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("broken.pdf");
        let output = dir.path().join("saved.pdf");
        // Point startxref at nothing, so PDFium has to rebuild the table by
        // scanning the file.
        let mut broken = linked_fixture_bytes();
        let at = broken
            .windows(9)
            .rposition(|w| w == b"startxref")
            .expect("startxref");
        broken.truncate(at);
        broken.extend_from_slice(b"startxref\n7\n%%EOF\n");
        std::fs::write(&source, &broken).expect("write fixture");
        {
            let document = pdfium.load_pdf_from_file(&source, None).expect("repair");
            let bindings = document.bindings();
            let handle = bindings.get_handle_from_document(&document);
            assert_eq!(save_mode(bindings, handle), SaveMode::Rewrite);
        }

        let mut first = plan_page(Some(0), 0);
        first.annots.push(highlight_at(40.0, 100.0));
        save_plan(
            &pdfium,
            &source,
            &output,
            vec![first, plan_page(Some(1), 0)],
        );

        let saved = std::fs::read(&output).expect("read output");
        assert!(
            !saved.starts_with(&broken),
            "a damaged file is not appended to"
        );
        let document = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        assert_paper_intact(&document, 1);
        let bindings = document.bindings();
        assert!(
            bindings.is_true(bindings.FPDF_DocumentHasValidCrossReferenceTable(
                bindings.get_handle_from_document(&document)
            ))
        );
    }

    #[test]
    fn restructuring_still_works_and_keeps_document_info() {
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("paper.pdf");
        let output = dir.path().join("saved.pdf");
        std::fs::write(&source, linked_fixture_bytes()).expect("write fixture");

        let mut moved = plan_page(Some(0), 0);
        moved.annots.push(highlight_at(40.0, 100.0));
        save_plan(
            &pdfium,
            &source,
            &output,
            vec![plan_page(Some(1), 0), moved, plan_page(None, 0)],
        );

        let document = pdfium.load_pdf_from_file(&output, None).expect("reopen");
        assert_eq!(document.pages().len(), 3);
        let texts: Vec<String> = document
            .pages()
            .iter()
            .map(|page| page.text().expect("text").all())
            .collect();
        assert!(texts[0].contains("PAGE-TWO"));
        assert!(texts[1].contains("PAGE-ONE"));
        let page = document.pages().get(1).expect("moved page");
        assert_eq!(count_kind(&page, PdfPageAnnotationType::Highlight), 1);
        // An explicit page destination is re-pointed by the import itself:
        // the link still lands on PAGE-TWO, now the first page.
        let targets: Vec<Option<u16>> = page
            .links()
            .iter()
            .map(|link| link.destination().and_then(|dest| dest.page_index().ok()))
            .collect();
        assert!(targets.contains(&Some(0)), "got {targets:?}");

        let metadata = document.metadata();
        let value = |tag| metadata.get(tag).map(|t| t.value().to_string());
        assert_eq!(
            value(PdfDocumentMetadataTagType::Title).as_deref(),
            Some(FIXTURE_TITLE)
        );
        assert_eq!(
            value(PdfDocumentMetadataTagType::Author).as_deref(),
            Some("A. Author")
        );
        let bindings = document.bindings();
        assert!(
            bindings.is_true(bindings.FPDF_DocumentHasValidCrossReferenceTable(
                bindings.get_handle_from_document(&document)
            ))
        );
    }

    #[test]
    fn info_update_escapes_literals_and_chains_to_the_previous_xref() {
        let base = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\nxref\n0 2\n\
                     0000000000 65535 f \n0000000009 00000 n \ntrailer\n\
                     << /Size 2 /Root 1 0 R /ID [<AB><CD>] >>\nstartxref\n44\n%%EOF\n";
        let update = info_update(base, &[("Title", "a (b) \\ c".into())]).expect("update");
        let text = String::from_utf8(update).expect("ascii");
        assert!(text.starts_with("2 0 obj\n<< /Title (a \\(b\\) \\\\ c) >>"));
        assert!(text.contains("/Size 3 /Root 1 0 R /Info 2 0 R /Prev 44 /ID [<AB><CD>]"));
        let xref_at: usize = text
            .rsplit("startxref\n")
            .next()
            .and_then(|tail| tail.lines().next())
            .and_then(|n| n.parse().ok())
            .expect("startxref value");
        assert!(base.len() < xref_at);
        assert_eq!(&text[xref_at - base.len()..][..4], "xref");

        assert_eq!(pdf_text_string("\u{e9}"), "<FEFF00E9>");
        assert!(info_update(b"%PDF-1.7\nno trailer here", &[("Title", "x".into())]).is_none());
    }

    /// Two image-only pages, the second turned a quarter by `/Rotate`.
    fn scanned_fixture(pdfium: &Pdfium, path: &Path) {
        let mut document = pdfium.create_new_pdf().expect("new document");
        let picture = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            30,
            40,
            image::Rgb([220, 220, 220]),
        ));
        for rotation in [
            PdfPageRenderRotation::None,
            PdfPageRenderRotation::Degrees90,
        ] {
            let object = PdfPageImageObject::new_with_size(
                &document,
                &picture,
                PdfPoints::new(300.0),
                PdfPoints::new(400.0),
            )
            .expect("image");
            let mut page = document
                .pages_mut()
                .create_page_at_end(PdfPagePaperSize::Custom(
                    PdfPoints::new(300.0),
                    PdfPoints::new(400.0),
                ))
                .expect("page");
            page.objects_mut()
                .add_image_object(object)
                .expect("add image");
            page.set_rotation(rotation);
        }
        document.save_to_file(path).expect("save fixture");
    }

    #[test]
    fn recognized_text_is_written_invisible_where_the_scan_shows_it() {
        use crate::engine::ocr_layer::InvisibleWord;
        let _guard = pdfium_init::test_guard();
        let pdfium = test_pdfium();
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("scan.pdf");
        let output = dir.path().join("searchable.pdf");
        scanned_fixture(&pdfium, &source);

        let word = |text: &str, rect: [f32; 4]| InvisibleWord {
            text: text.into(),
            rect,
        };
        // Display space: page 1 is shown 300 x 400, page 2 (turned) 400 x 300.
        let recognized = vec![
            (
                0,
                vec![
                    word("Arthur-Merlin", [30.0, 300.0, 99.0, 20.0]),
                    word("Games", [138.0, 300.0, 42.0, 20.0]),
                ],
            ),
            (1, vec![word("Hierarchy", [200.0, 40.0, 120.0, 24.0])]),
        ];
        let plan = EditPlan {
            pages: vec![plan_page(Some(0), 0), plan_page(Some(1), 0)],
            form: Vec::new(),
            form_buttons: Vec::new(),
            form_choices: Vec::new(),
            scrub: Default::default(),
            form_display: Vec::new(),
            form_design: None,
        };
        build_output_with(
            &pdfium,
            source.to_str().expect("source path"),
            None,
            &plan,
            &output,
            SaveOptions {
                recognized_text: &recognized,
                ..Default::default()
            },
        )
        .expect("save with recognized text");

        let b = pdfium.bindings();
        let document = pdfium
            .load_pdf_from_file(output.to_str().unwrap(), None)
            .expect("reopen");
        let expected: [&[(&str, [f32; 4])]; 2] = [
            &[
                ("Arthur-Merlin", [30.0, 300.0, 99.0, 20.0]),
                ("Games", [138.0, 300.0, 42.0, 20.0]),
            ],
            &[("Hierarchy", [200.0, 40.0, 120.0, 24.0])],
        ];
        for (index, words) in expected.iter().enumerate() {
            let page = document.pages().get(index as u16).expect("page");
            // Invisible, and the scan's image still there.
            let mut invisible = 0;
            let mut images = 0;
            for object in page.objects().iter() {
                if let Some(text) = object.as_text_object() {
                    assert_eq!(text.render_mode(), PdfPageTextRenderMode::Invisible);
                    invisible += 1;
                } else if object.as_image_object().is_some() {
                    images += 1;
                }
            }
            assert_eq!((invisible, images), (words.len(), 1), "page {index}");

            // PDFium reads the words back, each over its box in display space.
            let handle = b.get_handle_from_page(&page);
            let [w, h] = crate::engine::render::page_display_size(
                b,
                b.get_handle_from_document(&document),
                index as i32,
            )
            .expect("display size");
            assert_eq!(
                [w, h],
                if index == 0 {
                    [300.0, 400.0]
                } else {
                    [400.0, 300.0]
                }
            );
            let extracted = crate::engine::text::extract_page(b, handle, w, h);
            let text: String = extracted
                .raw
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let joined = words.iter().map(|(t, _)| *t).collect::<Vec<_>>().join(" ");
            assert_eq!(text, joined, "page {index}");
            let mut at = 0;
            for (text, [x, y, ww, hh]) in words.iter() {
                let start = extracted.raw[at..].find(text).expect("word") + at;
                let first = extracted.raw[..start].chars().count();
                let n = text.chars().count();
                at = start + text.len();
                let boxes = &extracted.boxes[first..first + n];
                let left = boxes.iter().map(|b| b[0]).fold(f32::INFINITY, f32::min);
                let right = boxes.iter().map(|b| b[0] + b[2]).fold(0.0, f32::max);
                let mid = boxes.iter().map(|b| b[1] + b[3] / 2.0).sum::<f32>() / n as f32;
                assert!((left - x).abs() < 3.0, "{text}: left {left} vs {x}");
                assert!(
                    (right - (x + ww)).abs() < 3.0,
                    "{text}: right {right} vs {}",
                    x + ww
                );
                assert!(
                    mid > *y && mid < y + hh,
                    "{text}: middle {mid} outside {y}..{}",
                    y + hh
                );
            }
        }
    }
}
