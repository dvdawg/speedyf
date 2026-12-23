//! Text extraction on the engine thread. Character boxes come back in raw
//! PDF user space; we convert them through FPDF_PageToDevice (at 100x
//! precision) into display-normalized page space (origin bottom-left of the
//! displayed page, y-up, points) so the frontend never sees crop-box or
//! /Rotate weirdness. The raw character stream is kept 1:1 with PDFium char
//! indices so search matches can be mapped back to page rects.

use crate::engine::types::TextRun;
use pdfium_render::prelude::{PdfiumLibraryBindings, FPDF_PAGE, FPDF_TEXTPAGE, FS_RECTF};
use std::os::raw::{c_int, c_ulong};

const PREC: f64 = 100.0;

pub struct ExtractedPage {
    /// one Rust char per PDFium char index (controls/unmappables become ' ')
    pub raw: String,
    pub runs: Vec<TextRun>,
    /// display-space character boxes keyed by PDFium character index; a zero
    /// box means PDFium reported no usable geometry for that character.
    pub boxes: Vec<[f32; 4]>,
    /// nominal point size of each character's font.
    ///
    /// This is what a superscript actually is - a glyph set at a smaller size -
    /// and it is not recoverable from the character box, whose height is a
    /// property of the glyph's shape. A period and a hyphen are short at any
    /// size, which is exactly how they came to be read as raised scripts.
    pub sizes: Vec<f32>,
    /// whether each character is set in a math font (Computer Modern Math,
    /// Symbol, Extension, or the AMS symbol fonts). Font identity is a fact
    /// where glyph geometry is only ever an inference.
    pub math: Vec<bool>,
    pub char_count: u32,
}

/// Font families TeX reserves for mathematics. `CMMI` carries variables,
/// `CMSY` operators and relations, `CMEX` the large braces and integrals,
/// `MSAM`/`MSBM` the AMS symbols. A subsetted font keeps the family name after
/// its six-letter tag - "EWJNXA+CMMI10".
const MATH_FONT_FAMILIES: &[&str] = &[
    "CMMI",
    "CMSY",
    "CMEX",
    "MSAM",
    "MSBM",
    "MathItalic",
    "MathSymbol",
    "Math-Italic",
];

/// Whether `font_name` belongs to a family used for mathematics.
pub fn is_math_font(font_name: &str) -> bool {
    let family = font_name
        .split_once('+')
        .map_or(font_name, |(_, rest)| rest);
    MATH_FONT_FAMILIES.iter().any(|candidate| {
        family
            .to_ascii_uppercase()
            .contains(&candidate.to_ascii_uppercase())
    })
}

/// Name of the font a character is set in, or an empty string.
fn font_name_at(b: &dyn PdfiumLibraryBindings, tp: FPDF_TEXTPAGE, index: i32) -> String {
    let mut flags: c_int = 0;
    let mut buffer = [0u8; 128];
    let written = b.FPDFText_GetFontInfo(
        tp,
        index,
        buffer.as_mut_ptr().cast(),
        buffer.len() as c_ulong,
        &mut flags,
    ) as usize;
    if written == 0 || written > buffer.len() {
        return String::new();
    }
    // The name comes back NUL-terminated and the count includes it.
    String::from_utf8_lossy(&buffer[..written.saturating_sub(1)]).into_owned()
}

pub struct ExtractedSearchText {
    pub raw: String,
    pub char_count: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct DispMapper {
    origin: (f64, f64),
    x_axis: (f64, f64),
    y_axis: (f64, f64),
    disp_h: f32,
}

impl DispMapper {
    pub(crate) fn new(
        b: &dyn PdfiumLibraryBindings,
        page: FPDF_PAGE,
        disp_w: f32,
        disp_h: f32,
    ) -> Self {
        let dw = (disp_w as f64 * PREC) as i32;
        let dh = (disp_h as f64 * PREC) as i32;
        let device = |ux: f64, uy: f64| {
            let (mut dx, mut dy) = (0i32, 0i32);
            b.FPDF_PageToDevice(page, 0, 0, dw, dh, 0, ux, uy, &mut dx, &mut dy);
            (dx as f64 / PREC, dy as f64 / PREC)
        };
        let origin = device(0.0, 0.0);
        let x_unit = device(1.0, 0.0);
        let y_unit = device(0.0, 1.0);
        DispMapper {
            origin,
            x_axis: (x_unit.0 - origin.0, x_unit.1 - origin.1),
            y_axis: (y_unit.0 - origin.0, y_unit.1 - origin.1),
            disp_h,
        }
    }

    /// user-space point -> display-normalized (y-up) point
    pub(crate) fn map(&self, ux: f64, uy: f64) -> (f32, f32) {
        let dx = self.origin.0 + ux * self.x_axis.0 + uy * self.y_axis.0;
        let dy = self.origin.1 + ux * self.x_axis.1 + uy * self.y_axis.1;
        (dx as f32, self.disp_h - dy as f32)
    }

    /// A destination naming only one coordinate (`/FitH top`, `/FitV left`)
    /// -> the display coordinates it fixes. The other is unknown, so a
    /// display coordinate is mapped only where it does not depend on it -
    /// the y of a `/FitH` on an upright page, its x on a page turned a
    /// quarter. Mapping a lone coordinate as if the other were 0 would be
    /// wrong whenever the crop box is offset or the page rotated.
    pub(crate) fn map_partial(
        &self,
        ux: Option<f64>,
        uy: Option<f64>,
    ) -> (Option<f32>, Option<f32>) {
        const EPS: f64 = 1e-6;
        let determined = |x_coeff: f64, y_coeff: f64| {
            (ux.is_some() || x_coeff.abs() < EPS) && (uy.is_some() || y_coeff.abs() < EPS)
        };
        let (x, y) = (ux.unwrap_or(0.0), uy.unwrap_or(0.0));
        let dx = self.origin.0 + x * self.x_axis.0 + y * self.y_axis.0;
        let dy = self.origin.1 + x * self.x_axis.1 + y * self.y_axis.1;
        // Nothing known is nothing mapped, even where the axes would allow it.
        let any = ux.is_some() || uy.is_some();
        (
            (any && determined(self.x_axis.0, self.y_axis.0)).then_some(dx as f32),
            (any && determined(self.x_axis.1, self.y_axis.1)).then_some(self.disp_h - dy as f32),
        )
    }

    /// user-space direction -> display-normalized (y-up) direction: where a
    /// step of (`ux`, `uy`) in user space goes on the displayed page.
    pub(crate) fn map_vector(&self, ux: f64, uy: f64) -> (f32, f32) {
        let dx = ux * self.x_axis.0 + uy * self.y_axis.0;
        let dy = ux * self.x_axis.1 + uy * self.y_axis.1;
        (dx as f32, -dy as f32)
    }

    /// A mapper for a page whose user space already is display space
    /// (no crop offset, no /Rotate), so tests can build one without PDFium.
    #[cfg(test)]
    pub(crate) fn identity(disp_h: f32) -> Self {
        DispMapper {
            origin: (0.0, disp_h as f64),
            x_axis: (1.0, 0.0),
            y_axis: (0.0, -1.0),
            disp_h,
        }
    }

    /// user-space char box -> display rect (x, y_bottom, w, h), y-up
    pub(crate) fn map_box(&self, l: f64, r: f64, b_: f64, t: f64) -> (f32, f32, f32, f32) {
        let (x1, y1) = self.map(l, b_);
        let (x2, y2) = self.map(r, t);
        let x = x1.min(x2);
        let y = y1.min(y2);
        (x, y, (x1 - x2).abs(), (y1 - y2).abs())
    }
}

/// Extract only the character stream needed by the background search index.
/// Foreground layout extraction additionally asks PDFium for character boxes;
/// the indexer deliberately avoids those thousands of FFI calls per page.
pub fn extract_search_text(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> ExtractedSearchText {
    let text_page = b.FPDFText_LoadPage(page);
    if text_page.is_null() {
        return ExtractedSearchText {
            raw: String::new(),
            char_count: 0,
        };
    }
    let count = b.FPDFText_CountChars(text_page).max(0);
    let mut raw = String::with_capacity(count as usize);
    for index in 0..count {
        raw.push(char::from_u32(b.FPDFText_GetUnicode(text_page, index)).unwrap_or(' '));
    }
    b.FPDFText_ClosePage(text_page);
    ExtractedSearchText {
        raw,
        char_count: count as u32,
    }
}

pub fn extract_page(
    b: &dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    disp_w: f32,
    disp_h: f32,
) -> ExtractedPage {
    let tp = b.FPDFText_LoadPage(page);
    if tp.is_null() {
        return ExtractedPage {
            raw: String::new(),
            runs: Vec::new(),
            boxes: Vec::new(),
            sizes: Vec::new(),
            math: Vec::new(),
            char_count: 0,
        };
    }
    let n = b.FPDFText_CountChars(tp).max(0);
    let mapper = DispMapper::new(b, page, disp_w, disp_h);

    let mut raw = String::with_capacity(n as usize);
    let mut boxes = vec![[0.0; 4]; n as usize];
    let mut sizes = vec![0.0f32; n as usize];
    let mut math = vec![false; n as usize];
    // Font names repeat for every glyph of a run; classify each name once.
    let mut math_by_font: std::collections::HashMap<String, bool> =
        std::collections::HashMap::new();

    let mut glyphs: Vec<Glyph> = Vec::with_capacity(n as usize);

    for i in 0..n {
        let u = b.FPDFText_GetUnicode(tp, i);
        let ch = char::from_u32(u).unwrap_or(' ');
        sizes[i as usize] = crate::engine::layout_text::char_font_size(b, tp, i);
        let font = font_name_at(b, tp, i);
        math[i as usize] = *math_by_font
            .entry(font)
            .or_insert_with_key(|name| is_math_font(name));
        raw.push(ch);
        if ch == '\n' || ch == '\r' {
            glyphs.push(Glyph {
                ch,
                index: i as u32,
                bbox: None,
                advance: None,
                math: false,
            });
            continue;
        }

        let (mut l, mut r, mut bo, mut t) = (0f64, 0f64, 0f64, 0f64);
        let ok = b.FPDFText_GetCharBox(tp, i, &mut l, &mut r, &mut bo, &mut t) != 0;
        // A glyph with no ink has no box - a space usually, sometimes a
        // combining mark. Reported as such rather than dropped, because
        // whether it is worth keeping is a question about text and belongs
        // with the rest of that question, in `build_runs`.
        let bbox = if !ok || (r - l).abs() < f64::EPSILON && (t - bo).abs() < f64::EPSILON {
            None
        } else {
            let (x, y, w, h) = mapper.map_box(l, r, bo, t);
            boxes[i as usize] = [x, y, w, h];
            Some([x, y, w, h])
        };
        // Where the glyph sits along the line: its advance (the loose box),
        // which tiles a word without the gaps and overhangs of its ink.
        let advance = bbox.map(|[x, _, w, _]| {
            let mut loose = FS_RECTF {
                left: 0.0,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            };
            let ok = b.FPDFText_GetLooseCharBox(tp, i, &mut loose) != 0
                && loose.right > loose.left
                && loose.top > loose.bottom;
            if ok {
                let (lx, _, lw, _) = mapper.map_box(
                    loose.left as f64,
                    loose.right as f64,
                    loose.bottom as f64,
                    loose.top as f64,
                );
                [lx, lx + lw]
            } else {
                [x, x + w]
            }
        });
        glyphs.push(Glyph {
            ch,
            index: i as u32,
            bbox,
            advance,
            math: math[i as usize],
        });
    }
    let runs = build_runs(&glyphs);
    b.FPDFText_ClosePage(tp);

    ExtractedPage {
        raw,
        runs,
        boxes,
        sizes,
        math,
        char_count: n as u32,
    }
}

/// One character as PDFium reported it.
///
/// `bbox` is `None` when the glyph has no geometry at all, which is what a
/// space is in most fonts, and what a line break always is.
pub(crate) struct Glyph {
    pub ch: char,
    pub index: u32,
    /// Display-space box: `[x, y_bottom, w, h]`, y-up.
    pub bbox: Option<[f32; 4]>,
    /// Left and right of the glyph's advance along the line, display x;
    /// `None` exactly when `bbox` is.
    pub advance: Option<[f32; 2]>,
    /// Set in a math font (`is_math_font`).
    pub math: bool,
}

/// The stretches of a run's characters set in a math font, as `[from, to)`
/// in UTF-16 units of its text: where the reader can tell a formula from
/// the prose around it.
pub(crate) fn math_ranges(chars: &[(char, Option<[f32; 2]>)], math: &[bool]) -> Vec<[u32; 2]> {
    let mut out: Vec<[u32; 2]> = Vec::new();
    let mut at = 0u32;
    for (k, (ch, _)) in chars.iter().enumerate() {
        let units = ch.len_utf16() as u32;
        if math.get(k).copied().unwrap_or(false) {
            match out.last_mut() {
                Some(last) if last[1] == at => last[1] = at + units,
                _ => out.push([at, at + units]),
            }
        }
        at += units;
    }
    out
}

/// Where each character of a run begins, from `x0`, and where the last one
/// ends: one entry per UTF-16 unit of the characters, plus the end. A
/// character with no box (a space) begins where the one before it ends;
/// characters sharing one box (a ligature PDFium split into its letters)
/// share it out evenly; and the edges never step backwards, however a
/// kern overlaps two glyphs.
pub(crate) fn char_edges(chars: &[(char, Option<[f32; 2]>)], x0: f32) -> Vec<f32> {
    let n = chars.len();
    let mut spans: Vec<Option<[f32; 2]>> = vec![None; n];
    let mut i = 0;
    while i < n {
        let Some(shared) = chars[i].1 else {
            i += 1;
            continue;
        };
        let mut j = i;
        while j + 1 < n && chars[j + 1].1 == Some(shared) {
            j += 1;
        }
        let k = (j - i + 1) as f32;
        let [l, r] = shared;
        for (at, span) in spans[i..=j].iter_mut().enumerate() {
            let at = at as f32;
            *span = Some([l + (r - l) * at / k, l + (r - l) * (at + 1.0) / k]);
        }
        i = j + 1;
    }
    if spans.iter().all(Option::is_none) {
        return Vec::new();
    }
    let mut starts = Vec::with_capacity(n);
    let mut previous_end: Option<f32> = None;
    for (k, span) in spans.iter().enumerate() {
        let start = match span {
            Some([l, _]) => *l,
            None => previous_end
                .or_else(|| spans[k + 1..].iter().flatten().next().map(|s| s[0]))
                .unwrap_or(x0),
        };
        starts.push(start);
        if let Some([_, r]) = span {
            previous_end = Some(*r);
        }
    }
    let end = spans.iter().flatten().map(|s| s[1]).fold(x0, f32::max);
    let round = |v: f32| ((v - x0) * 100.0).round() / 100.0;
    let mut out = Vec::with_capacity(n + 1);
    let mut last = f32::MIN;
    for ((ch, _), start) in chars.iter().zip(starts) {
        let at = round(start).max(last);
        for _ in 0..ch.len_utf16() {
            out.push(at);
        }
        last = at;
    }
    out.push(round(end).max(last));
    out
}

/// Assemble a page's characters into positioned runs.
///
/// Separated from extraction so that it can be tested without a PDF. The rules
/// here - where a run breaks, and whether a character with no box still
/// contributes text - are easy to get wrong and impossible to see from
/// outside, and the fixture needed to exercise them through PDFium turned out
/// not to be constructible: PDFium gives a Type3 space a box synthesised from
/// its width, so the very case this has to handle cannot be written into a
/// hand-built PDF.
///
/// A character with no box cannot extend a run's geometry, and used to be
/// skipped entirely. That silently deleted spaces: whether two words stayed
/// apart then depended on whether the *next* glyph happened to sit far enough
/// away to split the run, and often it did not - "Samuel B Hopkins" reached
/// the reference panel as "SamuelBHopkins", and the same text reached search
/// and the clipboard. A space belongs in the text whether or not it has a
/// place on the page.
pub(crate) fn build_runs(glyphs: &[Glyph]) -> Vec<TextRun> {
    struct Run {
        text: String,
        /// each character of `text`, with its advance when it has one
        chars: Vec<(char, Option<[f32; 2]>)>,
        /// whether each of `chars` is set in a math font
        math: Vec<bool>,
        start: u32,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        last_right: f32,
        char_h: f32,
    }
    let mut runs: Vec<TextRun> = Vec::new();
    let mut cur: Option<Run> = None;

    let flush = |cur: &mut Option<Run>, runs: &mut Vec<TextRun>| {
        if let Some(r) = cur.take() {
            if !r.text.trim().is_empty() && r.x1 > r.x0 && r.y1 > r.y0 {
                // A run's box covers its glyphs, and a trailing space has
                // none; keeping it would put whitespace at the end of every
                // line for consumers that join runs themselves.
                let text = r.text.trim_end().to_string();
                let kept = text.chars().count();
                let kept = kept.min(r.chars.len());
                let edges = char_edges(&r.chars[..kept], r.x0);
                let math = math_ranges(&r.chars[..kept], &r.math[..kept.min(r.math.len())]);
                runs.push(TextRun {
                    text,
                    start: r.start,
                    x: r.x0,
                    y: r.y0,
                    w: r.x1 - r.x0,
                    h: r.y1 - r.y0,
                    edges,
                    math,
                });
            }
        }
    };

    for glyph in glyphs {
        if glyph.ch == '\n' || glyph.ch == '\r' {
            flush(&mut cur, &mut runs);
            continue;
        }
        // part of the character before it, not one of its own
        if crate::engine::glyphs::is_variation_selector(glyph.ch as u32) {
            continue;
        }
        let Some([x, y, w, h]) = glyph.bbox else {
            // Into a run already open only, so a run never begins with a
            // space, and never carries two in a row - a PDF often encodes one
            // gap as several zero-width characters.
            if glyph.ch.is_whitespace() {
                if let Some(run) = cur.as_mut() {
                    if !run.text.ends_with(char::is_whitespace) {
                        run.text.push(' ');
                        run.chars.push((' ', None));
                        run.math.push(false);
                    }
                }
            }
            continue;
        };

        let split = match &cur {
            None => true,
            Some(run) => {
                let vertical_drift =
                    ((y + h / 2.0) - (run.y0 + (run.y1 - run.y0) / 2.0)).abs() > run.char_h * 0.6;
                let gap = x - run.last_right;
                vertical_drift || gap > run.char_h * 0.6 || gap < -run.char_h * 2.0
            }
        };
        if split {
            flush(&mut cur, &mut runs);
            cur = Some(Run {
                text: String::new(),
                chars: Vec::new(),
                math: Vec::new(),
                start: glyph.index,
                x0: x,
                y0: y,
                x1: x + w,
                y1: y + h,
                last_right: x + w,
                char_h: h.max(1.0),
            });
        }
        let run = cur.as_mut().unwrap();
        run.text.push(glyph.ch);
        run.chars
            .push((glyph.ch, glyph.advance.or(Some([x, x + w]))));
        run.math.push(glyph.math);
        run.x0 = run.x0.min(x);
        run.y0 = run.y0.min(y);
        run.x1 = run.x1.max(x + w);
        run.y1 = run.y1.max(y + h);
        run.last_right = x + w;
        run.char_h = run.char_h.max(h);
    }
    flush(&mut cur, &mut runs);
    runs
}

/// Merge cached character boxes into visual-line rectangles for a match.
/// This avoids reopening a PDFium text page for every visible search hit.
pub fn merge_match_rects(boxes: &[[f32; 4]], start: u32, len: u32) -> Vec<[f32; 4]> {
    let mut rects: Vec<[f32; 4]> = Vec::new();
    let end = start.saturating_add(len).min(boxes.len() as u32);
    for i in start..end {
        let [x, y, w, h] = boxes[i as usize];
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        // merge into the previous rect when on the same visual line
        if let Some(prev) = rects.last_mut() {
            let same_line =
                (prev[1] + prev[3] / 2.0 - (y + h / 2.0)).abs() < h * 0.6 && x >= prev[0] - h * 0.5;
            if same_line {
                let right = (prev[0] + prev[2]).max(x + w);
                let top = (prev[1] + prev[3]).max(y + h);
                prev[0] = prev[0].min(x);
                prev[1] = prev[1].min(y);
                prev[2] = right - prev[0];
                prev[3] = top - prev[1];
                continue;
            }
        }
        rects.push([x, y, w, h]);
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_destination_coordinate_maps_only_where_it_is_determined() {
        // An upright page whose crop box starts 30pt up and 20pt in: user
        // (x, y) shows at (x - 20, y - 30), y-up, on a 792pt-tall display.
        let offset = DispMapper {
            origin: (-20.0, 822.0),
            x_axis: (1.0, 0.0),
            y_axis: (0.0, -1.0),
            disp_h: 792.0,
        };
        assert_eq!(offset.map_partial(None, Some(700.0)), (None, Some(670.0)));
        assert_eq!(offset.map_partial(Some(320.0), None), (Some(300.0), None));
        assert_eq!(offset.map_partial(None, None), (None, None));
        // A page turned a quarter: user y runs along the display's x.
        let turned = DispMapper {
            origin: (0.0, 0.0),
            x_axis: (0.0, 1.0),
            y_axis: (1.0, 0.0),
            disp_h: 612.0,
        };
        assert_eq!(turned.map_partial(None, Some(100.0)), (Some(100.0), None));
        assert_eq!(
            DispMapper::identity(792.0).map_partial(None, Some(500.0)),
            (None, Some(500.0))
        );
    }

    #[test]
    fn recognizes_the_families_tex_sets_mathematics_in() {
        // Names arrive subsetted, with a six-letter tag: "EWJNXA+CMMI10".
        for name in [
            "EWJNXA+CMMI10",
            "AUHLHB+CMSY10",
            "ZUKTGO+CMEX10",
            "TONINC+MSAM10",
            "XSBJNE+MSBM10",
            "CMMI7",
        ] {
            assert!(is_math_font(name), "{name}");
        }
    }

    #[test]
    fn does_not_mistake_text_families_for_mathematics() {
        for name in [
            "FVZQGE+NimbusRomNo9L-Regu",
            "XKNVGO+CMR10",
            "Times-Roman",
            "Helvetica",
            "XTETFA+NimbusMonL-Regu",
            "",
        ] {
            assert!(!is_math_font(name), "{name}");
        }
    }

    /// A glyph 9pt tall at `x`, which is the size the fixtures below work in.
    fn glyph(ch: char, index: u32, x: f32) -> Glyph {
        Glyph {
            ch,
            index,
            bbox: Some([x, 700.0, 9.0, 9.0]),
            advance: Some([x, x + 9.0]),
            math: false,
        }
    }

    /// A character PDFium gave no geometry for: a space in most fonts.
    fn inkless(ch: char, index: u32) -> Glyph {
        Glyph {
            ch,
            index,
            bbox: None,
            advance: None,
            math: false,
        }
    }

    /// The bug this was written for: two words three points apart, which is
    /// closer than the 5.4pt that would split the run, so nothing but the
    /// space itself can keep them apart. Without it they came out welded -
    /// "Samuel B Hopkins" as "SamuelBHopkins" - in the panel, in search, and
    /// on the clipboard.
    #[test]
    fn a_space_with_no_glyph_still_separates_the_words() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless(' ', 1), glyph('b', 2, 62.0)]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a b");
    }

    /// The box covers the glyphs, and a trailing space has none - so a run
    /// that ends on one must not carry it, or every line ends in whitespace
    /// for whoever joins the runs back up.
    #[test]
    fn a_run_never_ends_in_the_space_that_closed_it() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless(' ', 1)]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a");
    }

    /// One printed gap is often several zero-width characters, and a run that
    /// repeated each of them would space its words out arbitrarily.
    #[test]
    fn several_spaces_in_a_row_are_one_space() {
        let runs = build_runs(&[
            glyph('a', 0, 50.0),
            inkless(' ', 1),
            inkless('\u{a0}', 2),
            inkless(' ', 3),
            glyph('b', 4, 62.0),
        ]);
        assert_eq!(runs[0].text, "a b");
    }

    #[test]
    fn a_run_never_begins_with_a_space() {
        let runs = build_runs(&[inkless(' ', 0), glyph('a', 1, 50.0)]);
        assert_eq!(runs[0].text, "a");
        assert_eq!(runs[0].start, 1);
    }

    /// A space cannot join what geometry has already put apart: the gap here
    /// is wider than the split threshold, so these are two runs whether or not
    /// a space sits between them.
    #[test]
    fn a_wide_gap_still_splits_the_run() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless(' ', 1), glyph('b', 2, 90.0)]);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "a");
        assert_eq!(runs[1].text, "b");
    }

    #[test]
    fn a_line_break_closes_the_run_rather_than_spacing_it() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless('\n', 1), glyph('b', 2, 62.0)]);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "a");
    }

    /// A run's box covers its glyphs and nothing else, so a space adds no
    /// width to it however much it advances the text position.
    #[test]
    fn a_space_adds_no_width_to_the_box() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless(' ', 1), glyph('b', 2, 62.0)]);
        assert_eq!(runs[0].x, 50.0);
        assert_eq!(runs[0].w, 21.0);
    }

    /// The edges are the glyphs' own: a space with no box starts where the
    /// letter before it ends, and the run ends where its last glyph does.
    #[test]
    fn a_run_carries_where_each_character_begins() {
        let runs = build_runs(&[glyph('a', 0, 50.0), inkless(' ', 1), glyph('b', 2, 62.0)]);
        assert_eq!(runs[0].edges, vec![0.0, 9.0, 12.0, 21.0]);
    }

    /// The characters set in a math font, by UTF-16 unit: "where x_i is"
    /// with its x and i from CMMI.
    #[test]
    fn a_run_marks_its_math() {
        let mut glyphs = Vec::new();
        for (k, ch) in "where".chars().enumerate() {
            glyphs.push(glyph(ch, k as u32, 50.0 + 9.0 * k as f32));
        }
        glyphs.push(inkless(' ', 5));
        let mut x = glyph('x', 6, 98.0);
        x.math = true;
        let mut i = glyph('\u{1D456}', 7, 107.0);
        i.math = true;
        glyphs.push(x);
        glyphs.push(i);
        let runs = build_runs(&glyphs);
        assert_eq!(runs[0].math, vec![[6, 9]]);
    }

    /// A variation selector after a sum sign is no character of the run.
    #[test]
    fn a_variation_selector_is_dropped() {
        let runs = build_runs(&[glyph('\u{2211}', 0, 50.0), glyph('\u{FE01}', 1, 50.0)]);
        assert_eq!(runs[0].text, "\u{2211}");
        assert_eq!(runs[0].edges, vec![0.0, 9.0]);
    }

    /// A ligature PDFium split into two letters on one box: each letter
    /// gets half of it, so a selection can end between them.
    #[test]
    fn letters_sharing_a_box_share_it_out() {
        let edges = char_edges(
            &[('f', Some([10.0, 20.0])), ('i', Some([10.0, 20.0]))],
            10.0,
        );
        assert_eq!(edges, vec![0.0, 5.0, 10.0]);
    }

    /// The webview counts in UTF-16 units: a mathematical italic letter is
    /// two of them, both at its start.
    #[test]
    fn an_astral_character_takes_two_units() {
        let edges = char_edges(
            &[('\u{1D465}', Some([0.0, 6.0])), ('y', Some([6.0, 11.0]))],
            0.0,
        );
        assert_eq!(edges, vec![0.0, 0.0, 6.0, 11.0]);
    }

    /// A kern that pulls a glyph's advance back over the one before never
    /// makes an edge go backwards.
    #[test]
    fn edges_never_step_back() {
        let edges = char_edges(&[('A', Some([0.0, 7.0])), ('V', Some([6.0, 13.0]))], 0.0);
        assert_eq!(edges, vec![0.0, 6.0, 13.0]);
        let kerned = char_edges(&[('T', Some([0.0, 7.0])), ('o', Some([-1.0, 5.0]))], 0.0);
        assert_eq!(kerned, vec![0.0, 0.0, 7.0]);
    }

    #[test]
    fn cached_match_boxes_merge_visual_lines_without_pdfium_reload() {
        let boxes = vec![
            [10.0, 20.0, 5.0, 8.0],
            [15.0, 20.0, 6.0, 8.0],
            [2.0, 5.0, 4.0, 8.0],
        ];
        assert_eq!(
            merge_match_rects(&boxes, 0, 3),
            vec![[10.0, 20.0, 11.0, 8.0], [2.0, 5.0, 4.0, 8.0]]
        );
    }
}
