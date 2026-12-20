//! A whole document as words in reading order, each with its place on its
//! page: what two versions are compared by (`compare`) and what a comment is
//! found again by (`anchors`). Running heads, page numbers and line numbers
//! are left out, since they move with the pages and not with the text.

use super::preview::Interval;
use super::reading_order::{parts_in_order, Part};
use super::types::{DocId, TextRun};
use super::Respond;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use unicode_normalization::UnicodeNormalization;

/// `[x0, y0, x1, y1]` in points from the page's top-left corner.
pub type Box4 = [f32; 4];

pub fn union(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

#[derive(Clone, Debug)]
pub struct Word {
    /// A run of letters or digits, a number, or one symbol. Ligatures and
    /// styled letters are written plainly.
    pub text: String,
    pub at: Box4,
    pub line: usize,
    /// Any of it is set in a math font.
    pub math: bool,
}

impl Word {
    pub fn alphabetic(&self) -> bool {
        self.text.chars().any(char::is_alphabetic)
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub page: u32,
    pub at: Box4,
    pub words: Range<usize>,
    /// The column it is in: the whole page when it is not in one.
    pub column: [f32; 2],
    /// Part of a display: set in from the column, math, and no prose.
    pub display: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DocText {
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
    /// `[w, h]`, by page in the file.
    pub sizes: Vec<[f32; 2]>,
}

/// Documents' texts, kept for the next question about them.
#[derive(Default)]
pub struct DocTexts {
    /// Least recently wanted first.
    ready: Vec<(DocId, Arc<DocText>)>,
    /// Who waits for those being read.
    waiting: HashMap<DocId, Vec<Respond<Arc<DocText>>>>,
}

/// Documents kept, and the words of all of them together. One document is
/// kept whatever its length: it was just asked for.
const KEEP_DOCS: usize = 6;
const KEEP_WORDS: usize = 600_000;

impl DocTexts {
    pub fn get(&mut self, doc: DocId) -> Option<Arc<DocText>> {
        let at = self.ready.iter().position(|(id, _)| *id == doc)?;
        let entry = self.ready.remove(at);
        let text = Arc::clone(&entry.1);
        self.ready.push(entry);
        Some(text)
    }

    /// True for the first to wait, who starts the reading.
    pub fn wait(&mut self, doc: DocId, respond: Respond<Arc<DocText>>) -> bool {
        let waiting = self.waiting.entry(doc).or_default();
        waiting.push(respond);
        waiting.len() == 1
    }

    /// Forget a closed document; those waiting for it come back.
    #[must_use]
    pub fn remove(&mut self, doc: DocId) -> Vec<Respond<Arc<DocText>>> {
        self.ready.retain(|(id, _)| *id != doc);
        self.waiting.remove(&doc).unwrap_or_default()
    }

    fn keep(&mut self, doc: DocId, text: Arc<DocText>) {
        self.ready.push((doc, text));
        while self.ready.len() > 1
            && (self.ready.len() > KEEP_DOCS
                || self.ready.iter().map(|(_, t)| t.words.len()).sum::<usize>() > KEEP_WORDS)
        {
            self.ready.remove(0);
        }
    }
}

/// Put `doc` together from its pages and answer those waiting for it. With
/// none, it was closed meanwhile, and is not kept.
pub fn finish(texts: &Mutex<DocTexts>, doc: DocId, pages: &[PageText]) {
    let text = Arc::new(DocText::build(pages));
    let waiting = {
        let mut texts = texts.lock();
        let waiting = texts.waiting.remove(&doc).unwrap_or_default();
        if !waiting.is_empty() {
            texts.keep(doc, Arc::clone(&text));
        }
        waiting
    };
    for respond in waiting {
        respond(Ok(Arc::clone(&text)));
    }
}

/// One page as extracted, before its place in the document is known.
#[derive(Clone, Debug)]
pub struct PageText {
    pub page: u32,
    pub size: [f32; 2],
    pub runs: Vec<(TextRun, Part)>,
    pub columns: Vec<Interval>,
}

impl PageText {
    pub fn new(page: u32, size: [f32; 2], runs: Vec<TextRun>) -> Self {
        let (runs, columns) = parts_in_order(runs, size[0], size[1]);
        Self {
            page,
            size,
            runs,
            columns,
        }
    }
}

impl PageText {
    /// The lines at the page's edges: their runs, and their text without
    /// its numbers.
    fn edge_lines(&self) -> Vec<(Vec<usize>, String)> {
        let mut out: Vec<(Vec<usize>, String)> = Vec::new();
        for (i, (run, part)) in self.runs.iter().enumerate() {
            if *part != Part::Edge {
                continue;
            }
            let key = key_without_digits(&run.text);
            let level = out.iter_mut().find(|(runs, _)| {
                let other = &self.runs[runs[0]].0;
                let overlap = (run.y + run.h).min(other.y + other.h) - run.y.max(other.y);
                overlap > 0.4 * run.h.min(other.h)
            });
            match level {
                Some((runs, text)) => {
                    runs.push(i);
                    text.push_str(&key);
                }
                None => out.push((vec![i], key)),
            }
        }
        out
    }

    /// The runs as they are read. Those at the top of the page were put last,
    /// as a running head is; one that turns out to be a heading goes first.
    fn read_order(&self) -> Vec<usize> {
        let at_top = |i: &usize| {
            let (run, part) = &self.runs[*i];
            *part == Part::Edge && run.y > 0.5 * self.size[1]
        };
        let (mut order, rest): (Vec<usize>, Vec<usize>) = (0..self.runs.len()).partition(at_top);
        order.extend(rest);
        order
    }

    /// The column `at` lies in, when the page has several.
    fn column_of(&self, at: Box4) -> Option<usize> {
        if self.columns.len() < 2 {
            return None;
        }
        self.columns
            .iter()
            .position(|c| at[0] >= c.start - 6.0 && at[2] <= c.end + 12.0)
    }

    /// `lines` with each column's together. A line level with one of the next
    /// column (a table's head beside a heading, at the top of the page) can
    /// be read as one across both, and so before either.
    fn in_columns(&self, mut lines: Vec<(Line, Vec<Word>)>) -> Vec<(Line, Vec<Word>)> {
        let mut columns: Vec<Option<usize>> =
            lines.iter().map(|(l, _)| self.column_of(l.at)).collect();
        for i in (0..lines.len()).rev() {
            let Some(column) = columns[i] else {
                continue;
            };
            // What is read between it and the rest of its column.
            let between = columns[i + 1..]
                .iter()
                .take_while(|c| c.is_some_and(|c| c != column))
                .count();
            let rest = i + 1 + between;
            if between > 0
                && columns.get(rest) == Some(&Some(column))
                && lines[rest].0.at[1] > lines[i].0.at[1]
            {
                lines[i..rest].rotate_left(1);
                columns[i..rest].rotate_left(1);
            }
        }
        lines
    }

    /// Give `line` its column, and say whether it is a display.
    fn settle(&self, line: &mut Line, words: &[Word]) {
        let left = match self.column_of(line.at) {
            Some(c) => {
                line.column = [self.columns[c].start, self.columns[c].end];
                line.column[0]
            }
            None => self.columns.first().map_or(0.0, |c| c.start),
        };
        line.display = line.at[0] > left + 15.0
            && words.iter().any(|w| w.math)
            && !words
                .iter()
                .any(|w| !w.math && w.alphabetic() && w.text.chars().count() >= 4);
    }
}

/// `text` as it is looked for: no case, spacing or hyphens, so a word broken
/// at a line's end and a ligature are the same as without.
pub fn compact(text: &str) -> String {
    text.nfkc()
        .filter(|c| !c.is_whitespace() && !c.is_control() && !is_hyphen(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{ad}' | '\u{2010}' | '\u{2011}')
}

struct Glyph {
    /// What it is written as plainly ("fi" for the ligature).
    plain: Vec<char>,
    x0: f32,
    x1: f32,
    math: bool,
}

fn glyphs(run: &TextRun) -> Vec<Glyph> {
    let units = run.text.encode_utf16().count();
    let placed = run.edges.len() == units + 1;
    let x_at = |u: usize| {
        run.x
            + if placed {
                run.edges[u]
            } else {
                run.w * u as f32 / units.max(1) as f32
            }
    };
    let mut u = 0;
    run.text
        .chars()
        .map(|c| {
            let (from, to) = (u, u + c.len_utf16());
            u = to;
            Glyph {
                plain: std::iter::once(c).nfkc().collect(),
                x0: x_at(from),
                x1: x_at(to).max(x_at(from)),
                math: run
                    .math
                    .iter()
                    .any(|m| (m[0] as usize) <= from && from < m[1] as usize),
            }
        })
        .collect()
}

/// The words of one run, without their line.
fn run_words(run: &TextRun, page_h: f32) -> Vec<Word> {
    let glyphs = glyphs(run);
    let (top, bottom) = (page_h - run.y - run.h, page_h - run.y);
    let digit = |g: Option<&Glyph>| g.is_some_and(|g| g.plain[0].is_ascii_digit());
    let mut out: Vec<Word> = Vec::new();
    let mut open = false;
    for (i, g) in glyphs.iter().enumerate() {
        let Some(&first) = g.plain.first() else {
            continue;
        };
        // What PDFium puts for the hyphen of a word broken at a line's end.
        if first == '\u{2}' {
            let at = [g.x0, top, g.x1, bottom];
            out.push(Word {
                text: "-".into(),
                at,
                line: 0,
                math: false,
            });
            open = false;
            continue;
        }
        if first.is_whitespace() || first.is_control() {
            open = false;
            continue;
        }
        let inside = first.is_alphanumeric()
            || (matches!(first, '.' | ',')
                && i > 0
                && digit(glyphs.get(i - 1))
                && digit(glyphs.get(i + 1)));
        match out.last_mut() {
            Some(word) if open && inside => {
                word.text.extend(&g.plain);
                word.at[2] = word.at[2].max(g.x1);
                word.math |= g.math;
            }
            _ => out.push(Word {
                text: g.plain.iter().collect(),
                at: [g.x0, top, g.x1, bottom],
                line: 0,
                math: g.math,
            }),
        }
        open = inside;
    }
    out
}

fn key_without_digits(text: &str) -> String {
    compact(text).chars().filter(|c| !c.is_numeric()).collect()
}

fn is_page_number(key: &str) -> bool {
    key.chars().all(|c| !c.is_alphanumeric())
        || (key.len() <= 6 && key.chars().all(|c| "ivxlcdm".contains(c)))
}

/// A page number too close to the text to be told from it by its distance:
/// the lowest thing on the page, alone on its line.
fn lone_page_number(page: &PageText) -> Option<usize> {
    let (index, (run, _)) = page
        .runs
        .iter()
        .enumerate()
        .min_by(|a, b| a.1 .0.y.total_cmp(&b.1 .0.y))?;
    let alone = page
        .runs
        .iter()
        .enumerate()
        .all(|(i, (other, _))| i == index || other.y > run.y + run.h);
    let number = run.text.trim().chars().all(|c| c.is_ascii_digit());
    (alone && number && page.runs.len() > 1 && run.y < 0.15 * page.size[1]).then_some(index)
}

impl DocText {
    /// The document from its pages, in order.
    pub fn build(pages: &[PageText]) -> Self {
        // What stands at the edge of more than one page is running matter.
        let edges: Vec<_> = pages.iter().map(PageText::edge_lines).collect();
        let mut seen: HashMap<&str, HashSet<u32>> = HashMap::new();
        for (page, lines) in pages.iter().zip(&edges) {
            for (_, key) in lines {
                seen.entry(key).or_default().insert(page.page);
            }
        }
        let running =
            |key: &str| is_page_number(key) || seen.get(key).is_some_and(|pages| pages.len() > 1);

        let mut out = DocText::default();
        for (page, edges) in pages.iter().zip(&edges) {
            let number = lone_page_number(page);
            let left_out: HashSet<usize> = edges
                .iter()
                .filter(|(_, key)| running(key))
                .flat_map(|(runs, _)| runs.iter().copied())
                .collect();
            let at = page.page as usize;
            if out.sizes.len() <= at {
                out.sizes.resize(at + 1, page.size);
            }
            out.sizes[at] = page.size;
            let mut lines: Vec<(Line, Vec<Word>)> = Vec::new();
            for index in page.read_order() {
                let (run, part) = &page.runs[index];
                let dropped = match part {
                    Part::Body => number == Some(index),
                    Part::Edge => left_out.contains(&index),
                    Part::Side => {
                        let key = compact(&run.text);
                        key.starts_with("arxiv:") || key.chars().all(|c| c.is_numeric())
                    }
                };
                if dropped {
                    continue;
                }
                let words = run_words(run, page.size[1]);
                let Some(at) = words.iter().map(|w| w.at).reduce(union) else {
                    continue;
                };
                // Beside what came before it, not over or under it, nor in
                // the next column.
                let column = page.column_of(at);
                let same = lines.last_mut().filter(|(before, _)| {
                    let overlap = before.at[3].min(at[3]) - before.at[1].max(at[1]);
                    let low = (before.at[3] - before.at[1]).min(at[3] - at[1]);
                    let across = column.zip(page.column_of(before.at));
                    overlap > 0.4 * low
                        && at[0] > before.at[2] - 1.0
                        && across.is_none_or(|(a, b)| a == b)
                });
                match same {
                    Some((line, inside)) => {
                        line.at = union(line.at, at);
                        inside.extend(words);
                    }
                    None => lines.push((
                        Line {
                            page: page.page,
                            at,
                            words: 0..0,
                            column: [0.0, page.size[0]],
                            display: false,
                        },
                        words,
                    )),
                }
            }
            for (mut line, words) in page.in_columns(lines) {
                page.settle(&mut line, &words);
                let index = out.lines.len();
                let from = out.words.len();
                out.words
                    .extend(words.into_iter().map(|w| Word { line: index, ..w }));
                line.words = from..out.words.len();
                out.lines.push(line);
            }
        }
        out
    }

    pub fn page_of(&self, word: usize) -> u32 {
        self.lines[self.words[word].line].page
    }

    /// The text of `words`, in their own spelling, spaced.
    pub fn text(&self, words: Range<usize>) -> String {
        let mut out = String::new();
        let mut before: Option<&Word> = None;
        for (k, word) in self.words[words.clone()].iter().enumerate() {
            // A word broken at the end of its line is written whole.
            let next = words.start + k + 1;
            let breaks = next < words.end
                && word.text.chars().all(is_hyphen)
                && self.words[next].line != word.line
                && self.words[next].text.starts_with(char::is_lowercase)
                && before.is_some_and(|b| b.line == word.line && b.alphabetic());
            if breaks {
                before = None;
                continue;
            }
            if let Some(b) = before {
                if b.line != word.line || word.at[0] - b.at[2] > 0.12 * (word.at[3] - word.at[1]) {
                    out.push(' ');
                }
            }
            out.push_str(&word.text);
            before = Some(word);
        }
        out
    }

    pub fn compact(&self, words: Range<usize>) -> String {
        self.words[words]
            .iter()
            .map(|w| compact(&w.text))
            .collect::<String>()
    }

    /// One box per line the words are on.
    pub fn boxes(&self, words: Range<usize>) -> Vec<(u32, Box4)> {
        let mut out: Vec<(usize, Box4)> = Vec::new();
        for word in &self.words[words] {
            match out.last_mut() {
                Some((line, at)) if *line == word.line => *at = union(*at, word.at),
                _ => out.push((word.line, word.at)),
            }
        }
        out.into_iter()
            .map(|(line, at)| (self.lines[line].page, at))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lines of text down a page 612 by 792, the first at `top` points.
    pub(crate) fn page(page: u32, lines: &[&str]) -> PageText {
        let runs = lines
            .iter()
            .enumerate()
            .filter(|(_, text)| !text.is_empty())
            .map(|(i, text)| {
                let run = TextRun {
                    text: (*text).to_string(),
                    start: i as u32 * 1000,
                    x: 72.0,
                    y: 700.0 - 14.0 * i as f32,
                    w: text.chars().count() as f32 * 5.0,
                    h: 10.0,
                    edges: Vec::new(),
                    math: Vec::new(),
                };
                (run, Part::Body)
            })
            .collect();
        PageText {
            page,
            size: [612.0, 792.0],
            runs,
            columns: vec![Interval {
                start: 72.0,
                end: 540.0,
            }],
        }
    }

    fn words(doc: &DocText) -> Vec<&str> {
        doc.words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn words_are_split_as_they_are_compared() {
        let doc = DocText::build(&[page(0, &["An of\u{fb01}ce (k=1,940.5), p<0.1."])]);
        assert_eq!(
            words(&doc),
            ["An", "office", "(", "k", "=", "1,940.5", ")", ",", "p", "<", "0.1", "."]
        );
        assert_eq!(doc.text(0..2), "An office");
        let doc = DocText::build(&[page(0, &["the ma\u{2}", "jority of"])]);
        assert_eq!(doc.text(0..doc.words.len()), "the majority of");
        assert_eq!(compact("Ma-\njority of\u{fb01}ce"), "majorityoffice");
    }

    #[test]
    fn running_matter_is_left_out_and_a_short_page_is_not() {
        let mut pages = vec![
            page(0, &["A HEAD 1", "", "text of one"]),
            page(1, &["A HEAD 2", "", "text of two"]),
            page(2, &["the last lines stand alone"]),
        ];
        for p in &mut pages {
            p.runs[0].1 = Part::Edge;
        }
        let doc = DocText::build(&pages);
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.text(0..3), "text of one");
        assert_eq!(doc.page_of(doc.words.len() - 1), 2);
        // A heading that comes to stand at the top of a page is read there,
        // its number with it.
        let mut last = page(3, &["4", "the text under it"]);
        let mut title = page(3, &["      Conclusion"]).runs.remove(0);
        title.0.x = 90.0;
        last.runs.push(title);
        last.runs[0].1 = Part::Edge;
        last.runs[2].1 = Part::Edge;
        pages.push(last);
        let doc = DocText::build(&pages);
        let from = doc.lines[3].words.start;
        assert_eq!(doc.text(from..from + 4), "4 Conclusion the text");
    }
}
