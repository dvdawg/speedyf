//! An OCR'd page as the reader uses it: one text, one box per character,
//! one selectable run per line - the same shapes PDFium's text layer gives
//! (`text::extract_page`), so selection, copy, word select, quotes, hovers
//! and search highlights work on a scan without knowing it is one.
//!
//! Vision's boxes are normalized to the image it read, top-left origin. That
//! image is the page rendered at its display size with its `/Rotate` applied
//! and no view rotation (`worker::render_for_ocr`), so a box maps onto
//! display space - points, origin bottom-left of the displayed page, y-up,
//! where every text run lives - by scaling and flipping y; the reader's own
//! view rotation is the frontend's, as for any text run.
//!
//! Characters are placed from Vision's word boxes when the reading has them
//! (`OcrLine::words`): each word's characters share its box evenly, and the
//! whitespace between two words spans the gap between their boxes. A
//! reading without word boxes (cached before they were kept) spreads its
//! line's box evenly over every character instead.

use super::ocr::{self, OcrLine};
use super::types::TextRun;

/// What `page` makes of a page's OCR lines.
#[derive(Debug, Default, Clone)]
pub struct OcrPageText {
    /// The page's text exactly as `ocr::page_text` joins it, so offsets into
    /// it are the search index's offsets too.
    pub text: String,
    /// One display-space box `[x, y, w, h]` (y-up) per character of `text`.
    /// A zero box - the `\n` between lines, leading whitespace - has no
    /// place, as in `text::ExtractedPage::boxes`.
    pub boxes: Vec<[f32; 4]>,
    /// One run per kept line, in the order of `text`.
    pub runs: Vec<TextRun>,
}

impl OcrPageText {
    pub fn char_count(&self) -> u32 {
        self.boxes.len() as u32
    }
}

/// A normalized top-left box `[x, y, w, h]` as a display-space rectangle
/// (y-up, `y` its bottom edge) on a page of display size `page_w x page_h`.
pub fn display_rect(bbox: [f32; 4], page_w: f32, page_h: f32) -> [f32; 4] {
    let [x, y, w, h] = bbox;
    [x * page_w, (1.0 - y - h) * page_h, w * page_w, h * page_h]
}

/// Whether a line is kept: what `ocr::page_text` keeps.
fn kept(line: &OcrLine) -> bool {
    line.confidence >= ocr::MIN_LINE_CONFIDENCE && !line.text.trim().is_empty()
}

/// The page's OCR lines as text, character boxes and line runs.
pub fn page(lines: &[OcrLine], page_w: f32, page_h: f32) -> OcrPageText {
    let mut out = OcrPageText::default();
    for line in lines.iter().filter(|line| kept(line)) {
        if !out.text.is_empty() {
            out.text.push('\n');
            out.boxes.push([0.0; 4]);
        }
        let text = line.text.trim_end();
        let start = out.boxes.len() as u32;
        let boxes = line_char_boxes(line, text, page_w, page_h);
        out.runs
            .push(line_run(line, text, start, &boxes, page_w, page_h));
        out.text.push_str(text);
        out.boxes.extend(boxes);
    }
    debug_assert_eq!(out.text.chars().count(), out.boxes.len());
    out
}

/// `[from, to)` character ranges of the whitespace-separated words of `text`.
fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    let mut count = 0;
    for (i, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            if let Some(from) = start.take() {
                spans.push((from, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
        count = i + 1;
    }
    if let Some(from) = start {
        spans.push((from, count));
    }
    spans
}

/// One box per character of `text` (the line's text, trimmed at its end).
fn line_char_boxes(line: &OcrLine, text: &str, page_w: f32, page_h: f32) -> Vec<[f32; 4]> {
    let n = text.chars().count();
    let line_rect = display_rect(line.bbox, page_w, page_h);
    let spans = word_spans(text);
    let words_match = !line.words.is_empty()
        && line.words.len() == spans.len()
        && line.words.iter().zip(&spans).all(|(word, &(from, to))| {
            word.text.chars().count() == to - from
                && text
                    .chars()
                    .skip(from)
                    .take(to - from)
                    .eq(word.text.chars())
        });
    if !words_match {
        // Even split over the line's box, whitespace and all.
        let [x, y, w, h] = line_rect;
        let step = w / n.max(1) as f32;
        return (0..n).map(|i| [x + step * i as f32, y, step, h]).collect();
    }

    let mut boxes = vec![[0.0f32; 4]; n];
    let rects: Vec<[f32; 4]> = line
        .words
        .iter()
        .map(|word| display_rect(word.bbox, page_w, page_h))
        .collect();
    for (k, (&(from, to), rect)) in spans.iter().zip(&rects).enumerate() {
        let [x, y, w, h] = *rect;
        let step = w / (to - from) as f32;
        for (j, slot) in boxes[from..to].iter_mut().enumerate() {
            *slot = [x + step * j as f32, y, step, h];
        }
        // The whitespace up to the next word spans the gap between them, at
        // the line's height; none when the boxes touch or overlap.
        if let (Some(&(next_from, _)), Some(next)) = (spans.get(k + 1), rects.get(k + 1)) {
            let (left, right) = (x + w, next[0]);
            let gap = next_from - to;
            if right > left && gap > 0 {
                let step = (right - left) / gap as f32;
                for (j, slot) in boxes[to..next_from].iter_mut().enumerate() {
                    *slot = [left + step * j as f32, line_rect[1], step, line_rect[3]];
                }
            }
        }
    }
    boxes
}

/// The selectable run for one line: its text, its box grown to every
/// character's, and where each UTF-16 unit begins (`TextRun::edges`).
fn line_run(
    line: &OcrLine,
    text: &str,
    start: u32,
    boxes: &[[f32; 4]],
    page_w: f32,
    page_h: f32,
) -> TextRun {
    let [mut left, mut bottom, w, h] = display_rect(line.bbox, page_w, page_h);
    let (mut right, mut top) = (left + w, bottom + h);
    for &[x, y, w, h] in boxes.iter().filter(|b| b[2] > 0.0 && b[3] > 0.0) {
        left = left.min(x);
        bottom = bottom.min(y);
        right = right.max(x + w);
        top = top.max(y + h);
    }
    let width = (right - left).max(0.0);
    let mut edges = Vec::with_capacity(text.len() + 1);
    let mut at = 0.0f32;
    for (c, b) in text.chars().zip(boxes) {
        // A placeless character begins where the last one ended; edges never
        // run backwards, which a selection's hit test relies on.
        if b[2] > 0.0 {
            at = at.max(b[0] - left);
        }
        let begin = at.clamp(0.0, width);
        for _ in 0..c.len_utf16() {
            edges.push(begin);
        }
        if b[2] > 0.0 {
            at = at.max(b[0] + b[2] - left);
        }
    }
    edges.push(width);
    TextRun {
        text: text.to_owned(),
        start,
        x: left,
        y: bottom,
        w: width,
        h: top - bottom,
        edges,
        math: Vec::new(),
    }
}

/// One word of invisible text to write over a scan (`save`): its text and
/// display-space box (y-up).
#[derive(Debug, Clone, PartialEq)]
pub struct InvisibleWord {
    pub text: String,
    pub rect: [f32; 4],
}

/// Font size as a share of a word's box height: Vision's box runs from
/// ascender to descender, about 1.2 of the size for a Latin face.
pub const SIZE_OF_BOX: f32 = 0.82;
/// The baseline above the box's bottom, as a share of its height: the
/// descender's room.
pub const BASELINE_OF_BOX: f32 = 0.2;

/// The words to write as invisible text for a page's OCR lines: each word
/// of every kept line with the box its characters take, in reading order.
pub fn invisible_words(lines: &[OcrLine], page_w: f32, page_h: f32) -> Vec<InvisibleWord> {
    let mut words = Vec::new();
    for line in lines.iter().filter(|line| kept(line)) {
        let text = line.text.trim_end();
        let boxes = line_char_boxes(line, text, page_w, page_h);
        let chars: Vec<char> = text.chars().collect();
        for (from, to) in word_spans(text) {
            let placed: Vec<&[f32; 4]> = boxes[from..to]
                .iter()
                .filter(|b| b[2] > 0.0 && b[3] > 0.0)
                .collect();
            let (Some(first), Some(last)) = (placed.first(), placed.last()) else {
                continue;
            };
            let bottom = placed.iter().map(|b| b[1]).fold(f32::INFINITY, f32::min);
            let top = placed
                .iter()
                .map(|b| b[1] + b[3])
                .fold(f32::NEG_INFINITY, f32::max);
            words.push(InvisibleWord {
                text: chars[from..to].iter().collect(),
                rect: [first[0], bottom, last[0] + last[2] - first[0], top - bottom],
            });
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ocr::OcrWord;

    fn line(text: &str, bbox: [f32; 4], words: &[(&str, [f32; 4])]) -> OcrLine {
        OcrLine {
            text: text.into(),
            confidence: 0.9,
            bbox,
            words: words
                .iter()
                .map(|(text, bbox)| OcrWord {
                    text: (*text).into(),
                    bbox: *bbox,
                })
                .collect(),
        }
    }

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn normalized_top_left_boxes_map_to_display_space_y_up() {
        // A 600 x 800 page: 0.1 from the top, 0.05 tall.
        let r = display_rect([0.25, 0.1, 0.5, 0.05], 600.0, 800.0);
        assert!(close(r, [150.0, 680.0, 300.0, 40.0]), "{r:?}");
        // A landscape display (a portrait page under /Rotate 90 is shown
        // 800 x 600): the box is the rendered image's, so it scales by the
        // display's own width and height.
        let r = display_rect([0.25, 0.1, 0.5, 0.05], 800.0, 600.0);
        assert!(close(r, [200.0, 510.0, 400.0, 30.0]), "{r:?}");
        // The full image is the full page.
        assert!(close(
            display_rect([0.0, 0.0, 1.0, 1.0], 612.0, 792.0),
            [0.0, 0.0, 612.0, 792.0]
        ));
    }

    #[test]
    fn text_matches_page_text_and_has_one_box_per_character() {
        let lines = [
            line("Arthur-Merlin Games  ", [0.1, 0.1, 0.5, 0.02], &[]),
            OcrLine {
                confidence: 0.1,
                ..line("~", [0.9, 0.9, 0.01, 0.01], &[])
            },
            line("a Randomized \u{1d49c}", [0.2, 0.2, 0.6, 0.025], &[]),
        ];
        let page = page(&lines, 600.0, 800.0);
        assert_eq!(page.text, ocr::page_text(&lines));
        assert_eq!(page.boxes.len(), page.text.chars().count());
        assert_eq!(page.runs.len(), 2, "the speck is dropped");
        // The line break has no place.
        assert_eq!(page.boxes[19], [0.0; 4]);
        assert_eq!(page.runs[1].start, 20);
        assert_eq!(page.runs[1].text, "a Randomized \u{1d49c}");
        // Edges count UTF-16 units: 14 chars, the last two units long.
        assert_eq!(page.runs[1].edges.len(), 14 + 1 + 1);
    }

    #[test]
    fn without_word_boxes_the_line_box_is_spread_evenly() {
        let lines = [line("ab cd", [0.1, 0.5, 0.5, 0.05], &[])];
        let page = page(&lines, 100.0, 100.0);
        // 50 pt over five characters, the space included.
        for (i, b) in page.boxes.iter().enumerate() {
            assert!(
                close(*b, [10.0 + 10.0 * i as f32, 45.0, 10.0, 5.0]),
                "{i} {b:?}"
            );
        }
        let run = &page.runs[0];
        assert!(close([run.x, run.y, run.w, run.h], [10.0, 45.0, 50.0, 5.0]));
        assert_eq!(run.edges, [0.0, 10.0, 20.0, 30.0, 40.0, 50.0]);
    }

    #[test]
    fn word_boxes_place_characters_and_the_gap_between_words() {
        // "Merlin" at x 0.1..0.4, "Games" at 0.5..0.75 on a 100 pt page.
        let lines = [line(
            "Merlin  Games",
            [0.1, 0.5, 0.65, 0.05],
            &[
                ("Merlin", [0.1, 0.5, 0.3, 0.05]),
                ("Games", [0.5, 0.49, 0.25, 0.06]),
            ],
        )];
        let page = page(&lines, 100.0, 100.0);
        assert_eq!(page.boxes.len(), 13);
        // "Merlin": 30 pt over six characters.
        assert!(close(page.boxes[0], [10.0, 45.0, 5.0, 5.0]));
        assert!(close(page.boxes[5], [35.0, 45.0, 5.0, 5.0]));
        // The two spaces share the 10 pt gap at the line's height.
        assert!(close(page.boxes[6], [40.0, 45.0, 5.0, 5.0]));
        assert!(close(page.boxes[7], [45.0, 45.0, 5.0, 5.0]));
        // "Games": its own box, a little taller.
        assert!(close(page.boxes[8], [50.0, 45.0, 5.0, 6.0]));
        assert!(close(page.boxes[12], [70.0, 45.0, 5.0, 6.0]));
        // The run takes the taller word's top; edges follow the boxes.
        let run = &page.runs[0];
        assert!(close([run.x, run.y, run.w, run.h], [10.0, 45.0, 65.0, 6.0]));
        assert_eq!(run.edges.len(), 14);
        assert!((run.edges[8] - 40.0).abs() < 1e-3);
        assert!((run.edges[13] - 65.0).abs() < 1e-3);
        assert!(run.edges.windows(2).all(|e| e[0] <= e[1]));
        // Search highlights merge the characters of a hit into one rect.
        let rects = crate::engine::text::merge_match_rects(&page.boxes, 3, 8);
        assert_eq!(rects.len(), 1);
        assert!(close(rects[0], [25.0, 45.0, 40.0, 6.0]), "{:?}", rects[0]);
    }

    #[test]
    fn word_boxes_that_disagree_with_the_text_fall_back_to_the_line() {
        let lines = [line(
            "one two",
            [0.0, 0.0, 0.7, 0.1],
            &[("one", [0.0, 0.0, 0.3, 0.1])],
        )];
        let page = page(&lines, 100.0, 100.0);
        assert!(close(page.boxes[6], [60.0, 90.0, 10.0, 10.0]));
    }

    #[test]
    fn invisible_words_take_their_characters_boxes() {
        let lines = [
            line(
                "Merlin Games",
                [0.1, 0.5, 0.65, 0.05],
                &[
                    ("Merlin", [0.1, 0.5, 0.3, 0.05]),
                    ("Games", [0.5, 0.49, 0.25, 0.06]),
                ],
            ),
            line("ab cd", [0.1, 0.7, 0.5, 0.05], &[]),
        ];
        let words = invisible_words(&lines, 100.0, 100.0);
        let texts: Vec<_> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["Merlin", "Games", "ab", "cd"]);
        assert!(close(words[0].rect, [10.0, 45.0, 30.0, 5.0]));
        assert!(close(words[1].rect, [50.0, 45.0, 25.0, 6.0]));
        // Even split: "cd" is characters 3 and 4 of five over 50 pt.
        assert!(close(words[3].rect, [40.0, 25.0, 20.0, 5.0]));
    }
}
