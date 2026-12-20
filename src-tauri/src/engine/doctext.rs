//! A whole document as words in reading order, each with its place on its
//! page: what two versions are compared by (`compare`) and what a comment is
//! found again by (`anchors`). Running heads, page numbers and line numbers
//! are left out, since they move with the pages and not with the text.

use super::preview::Interval;
use super::reading_order::{parts_in_order, Part};
use super::types::TextRun;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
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

impl DocText {
    /// The document from its pages, in order.
    pub fn build(pages: &[PageText]) -> Self {
        // What stands at the edge of more than one page is running matter.
        let mut seen: HashMap<String, HashSet<u32>> = HashMap::new();
        for page in pages {
            for (run, part) in &page.runs {
                if *part == Part::Edge {
                    seen.entry(key_without_digits(&run.text))
                        .or_default()
                        .insert(page.page);
                }
            }
        }
        let running = |run: &TextRun| {
            let key = key_without_digits(&run.text);
            is_page_number(&key) || seen.get(&key).is_some_and(|pages| pages.len() > 1)
        };

        let mut out = DocText::default();
        for page in pages {
            let at = page.page as usize;
            if out.sizes.len() <= at {
                out.sizes.resize(at + 1, page.size);
            }
            out.sizes[at] = page.size;
            let mut line: Option<usize> = None;
            for (run, part) in &page.runs {
                let dropped = match part {
                    Part::Body => false,
                    Part::Edge => running(run),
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
                // Beside what came before it, not over or under it.
                let same = line.filter(|&l| {
                    let before = out.lines[l].at;
                    let overlap = before[3].min(at[3]) - before[1].max(at[1]);
                    let low = (before[3] - before[1]).min(at[3] - at[1]);
                    overlap > 0.4 * low && at[0] > before[2] - 1.0
                });
                let index = same.unwrap_or_else(|| {
                    out.lines.push(Line {
                        page: page.page,
                        at,
                        words: out.words.len()..out.words.len(),
                        column: [0.0, page.size[0]],
                        display: false,
                    });
                    out.lines.len() - 1
                });
                line = Some(index);
                out.lines[index].at = union(out.lines[index].at, at);
                out.words
                    .extend(words.into_iter().map(|w| Word { line: index, ..w }));
                out.lines[index].words.end = out.words.len();
            }
            out.settle_lines(page);
        }
        out
    }

    /// Give the lines of `page` their columns, and say which are displays.
    fn settle_lines(&mut self, page: &PageText) {
        let words = &self.words;
        let mine = self
            .lines
            .iter_mut()
            .rev()
            .take_while(|line| line.page == page.page);
        for line in mine {
            let column = page.columns.iter().find(|c| {
                page.columns.len() > 1 && line.at[0] >= c.start - 6.0 && line.at[2] <= c.end + 12.0
            });
            let left = match column {
                Some(c) => {
                    line.column = [c.start, c.end];
                    c.start
                }
                None => page.columns.first().map_or(0.0, |c| c.start),
            };
            let inside = &words[line.words.clone()];
            line.display = line.at[0] > left + 15.0
                && inside.iter().any(|w| w.math)
                && !inside
                    .iter()
                    .any(|w| !w.math && w.alphabetic() && w.text.chars().count() >= 4);
        }
    }

    pub fn page_of(&self, word: usize) -> u32 {
        self.lines[self.words[word].line].page
    }

    /// The text of `words`, in their own spelling, spaced.
    pub fn text(&self, words: Range<usize>) -> String {
        let mut out = String::new();
        let mut before: Option<&Word> = None;
        for word in &self.words[words] {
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
    }
}
