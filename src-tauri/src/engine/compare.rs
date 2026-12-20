//! What changed between two versions of a document (versions.md sec. 4.2).
//!
//! The two are compared as one run of words each, in reading order, so where
//! lines, columns and pages break does not matter. Long passages the two
//! share come first and hold everything else in place; what is left between
//! them is compared word by word; and what is gone from one place and found
//! whole in another has moved. Then whatever is only layout or numbering is
//! put aside, and the rest is grouped into changes a reader would count.

use super::doctext::{union, Box4, DocText, Word};
use serde::Serialize;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLine {
    pub page: u32,
    /// The whole column across, the line's own height down.
    pub at: Box4,
    /// The words on it that differ.
    pub words: Vec<Box4>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Changed,
    Added,
    Removed,
    Moved,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DocChange {
    pub kind: ChangeKind,
    pub page: u32,
    pub at: Box4,
    pub new_lines: Vec<ChangeLine>,
    pub old_lines: Vec<ChangeLine>,
    pub new_text: String,
    pub old_text: String,
    pub broken: bool,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Old,
    New,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub changes: Vec<DocChange>,
    pub renumbered: u32,
    pub no_text: Vec<Side>,
}

/// Words that have to agree in a row to hold a passage in place.
const ANCHOR: usize = 4;
/// The largest gap, in words times words, compared word by word.
const GAP: usize = 4_000_000;
/// A passage of fewer words than this has not moved: it was cut in one place
/// and written in another.
const MOVED: usize = 8;

/// How many unchanged words it has to have passed, at the least.
const PASSED: usize = 8;
/// The most agreeing words between two edits that are still one edit.
const BETWEEN: usize = 6;
const TEXT_CAP: usize = 600;
/// The most rows of a figure read between a word's two halves.
const INTERRUPTS: usize = 300;
/// Dots in a row that are not an ellipsis.
const LEADERS: usize = 5;

/// A word as it is compared: the parts of a hyphenated one are together.
struct Token {
    key: u32,
    words: Range<usize>,
    /// Letters or digits.
    says: bool,
    /// A hyphen that stands for a minus sign.
    minus: bool,
    /// The things it names by their numbers ("Table 3", "[4, 7]"), where
    /// those are known: its key says which they are, not their numbers.
    names: Vec<u32>,
    /// Those are works in the list of references.
    cites: bool,
}

/// A line as it looks on the page: one with its superscripts, or a whole
/// display.
struct Row {
    page: u32,
    at: Box4,
    column: [f32; 2],
    /// Where the text of its column starts and ends.
    edges: [f32; 2],
    display: bool,
    /// In a float or a footnote.
    floating: bool,
    /// Begins a footnote.
    note: bool,
    turned: bool,
    tokens: Range<usize>,
}

/// The text as it is compared: the body, then what floats beside it, so a
/// sentence with a table or a footnote between its halves is one sentence
/// still.
struct Text<'a> {
    doc: Cow<'a, DocText>,
    /// Where each line was read, before the floats were put last.
    read_at: Vec<usize>,
    tokens: Vec<Token>,
    rows: Vec<Row>,
    /// The row of each token.
    row: Vec<usize>,
    /// The body's type size, as a line's height.
    body: f32,
    /// How wide its columns are.
    column: f32,
    /// The rows of each page.
    on_page: HashMap<u32, Vec<usize>>,
    /// The list of references, when it is numbered.
    works: Range<usize>,
}

fn key_text(words: &[Word]) -> String {
    words
        .iter()
        .flat_map(|w| w.text.nfkc())
        .filter(|c| !hyphen(*c))
        .map(as_printed)
        .collect()
}

/// One of the characters that files have for the same printed sign.
fn as_printed(c: char) -> char {
    match c {
        // TeX's epsilon is in some files the letter that looks like it.
        '\u{1eb}' => '\u{3b5}',
        '\u{3008}' | '\u{2329}' => '\u{27e8}',
        '\u{3009}' | '\u{232a}' => '\u{27e9}',
        '\u{2217}' => '*',
        '\u{2223}' => '|',
        '\u{3d5}' => '\u{3c6}',
        _ => c,
    }
}

fn hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{ad}' | '\u{2010}' | '\u{2011}')
}

fn is_hyphen(word: &Word) -> bool {
    word.text.chars().all(hyphen)
}

/// A hyphen that says something: a minus sign, or one between two numbers.
/// Any other may be there only because a line broke.
fn is_minus(words: &[Word], i: usize) -> bool {
    let word = &words[i];
    if !is_hyphen(word) {
        return false;
    }
    let touches = |a: &Word, b: &Word| b.at[0] - a.at[2] < 0.12 * (a.at[3] - a.at[1]);
    let digit = |w: &Word| w.text.starts_with(|c: char| c.is_ascii_digit());
    let before = i
        .checked_sub(1)
        .map(|k| &words[k])
        .filter(|w| w.line == word.line);
    let next = words.get(i + 1);
    let free = before.is_none_or(|w| !touches(w, word));
    let joins = next.is_some_and(|w| w.line == word.line && touches(word, w));
    // Alone: "x - 1", or the empty cell of a table.
    if free && !joins {
        return true;
    }
    let unary = before
        .is_none_or(|w| !w.text.ends_with(char::is_alphanumeric) || w.text.chars().count() == 1);
    next.is_some_and(digit) && (before.is_some_and(digit) || joins && (free || unary))
}

impl<'a> Text<'a> {
    fn new(doc: &'a DocText, keys: &mut HashMap<String, u32>) -> Self {
        let mut as_read = Self::build(Cow::Borrowed(doc), keys, false);
        as_read.mark_floats();
        let mut floating = vec![false; doc.lines.len()];
        let mut notes = vec![false; doc.lines.len()];
        for row in as_read.rows.iter().filter(|row| row.floating) {
            for token in &as_read.tokens[row.tokens.clone()] {
                floating[doc.words[token.words.start].line] = true;
            }
            notes[doc.words[as_read.tokens[row.tokens.start].words.start].line] |= row.note;
        }
        let (body, beside): (Vec<usize>, Vec<usize>) =
            (0..doc.lines.len()).partition(|&line| !floating[line]);
        let read_at = [body, beside].concat();
        let mut sorted = DocText {
            sizes: doc.sizes.clone(),
            ..DocText::default()
        };
        for (line, &from) in read_at.iter().enumerate() {
            let mut moved = doc.lines[from].clone();
            let start = sorted.words.len();
            let words = doc.words[moved.words.clone()].iter().cloned();
            sorted.words.extend(words.map(|word| Word { line, ..word }));
            moved.words = start..sorted.words.len();
            sorted.lines.push(moved);
        }
        let mut text = Self::build(Cow::Owned(sorted), keys, true);
        for row in &mut text.rows {
            let line = text.doc.words[text.tokens[row.tokens.start].words.start].line;
            row.floating = floating[read_at[line]];
            row.note = notes[read_at[line]];
        }
        text.read_at = read_at;
        text
    }

    /// Where the row was read.
    fn place(&self, row: usize) -> usize {
        self.read_at[self.doc.words[self.tokens[self.rows[row].tokens.start].words.start].line]
    }

    /// Whether the token is before the other: higher on the page where one is
    /// over the other, whatever the order they were read in.
    fn above(&self, token: usize, other: usize) -> bool {
        let (k, l) = (self.row[token], self.row[other]);
        let (a, b) = (&self.rows[k], &self.rows[l]);
        if a.page != b.page {
            return a.page < b.page;
        }
        let across = a.at[2].min(b.at[2]) - a.at[0].max(b.at[0]);
        let apart = a.at[3] <= b.at[1] + 2.0 || b.at[3] <= a.at[1] + 2.0;
        if apart && across > 0.3 * (a.at[2] - a.at[0]).min(b.at[2] - b.at[0]) {
            return a.at[1] < b.at[1];
        }
        (self.place(k), token) < (self.place(l), other)
    }

    /// `settled` once the floats are out of the way: only then is a line's
    /// next one known, and with it the rest of a word broken at its end.
    fn build(doc: Cow<'a, DocText>, keys: &mut HashMap<String, u32>, settled: bool) -> Self {
        let words = &doc.words;
        let touching = |a: &Word, b: &Word| b.at[0] - a.at[2] < 0.12 * (a.at[3] - a.at[1]);
        let mut tokens = Vec::with_capacity(words.len());
        let mut i = 0;
        while i < words.len() {
            // The dots that lead to a page number are as many as fit.
            let dots = words[i..].iter().take_while(|w| w.text == ".").count();
            if dots >= LEADERS {
                i += dots;
                continue;
            }
            let mut end = i + 1;
            let says = words[i].text.chars().any(char::is_alphanumeric);
            // "well-known", or a word broken at the end of its line.
            while says
                && end + 1 < words.len()
                && is_hyphen(&words[end])
                && words[end].line == words[end - 1].line
                && words[end + 1].text.chars().any(char::is_alphabetic)
                && touching(&words[end - 1], &words[end])
                && if words[end + 1].line == words[end].line {
                    touching(&words[end], &words[end + 1])
                } else {
                    settled && words[end + 1].text.starts_with(char::is_alphabetic)
                }
            {
                end += 2;
            }
            let minus = end == i + 1 && is_minus(words, i);
            let text = if minus {
                "\u{2212}".to_string()
            } else {
                key_text(&words[i..end])
            };
            let next = keys.len() as u32;
            tokens.push(Token {
                key: *keys.entry(text).or_insert(next),
                words: i..end,
                says,
                minus,
                names: Vec::new(),
                cites: false,
            });
            i = end;
        }
        let (rows, row) = rows(&doc, &tokens);
        let mut heights: Vec<f32> = rows
            .iter()
            .filter(|r| r.tokens.len() >= 6)
            .map(|r| r.at[3] - r.at[1])
            .collect();
        heights.sort_by(f32::total_cmp);
        let body = heights.get(heights.len() / 2).copied().unwrap_or(10.0);
        let mut columns: Vec<f32> = (rows.iter())
            .filter(|r| r.tokens.len() >= 6)
            .map(|r| r.edges[1] - r.edges[0])
            .collect();
        columns.sort_by(f32::total_cmp);
        let column = columns.get(columns.len() / 2).copied().unwrap_or(0.0);
        let mut on_page: HashMap<u32, Vec<usize>> = HashMap::new();
        for (k, row) in rows.iter().enumerate() {
            on_page.entry(row.page).or_default().push(k);
        }
        Self {
            on_page,
            works: 0..0,
            read_at: (0..doc.lines.len()).collect(),
            doc,
            tokens,
            rows,
            row,
            body,
            column,
        }
    }

    fn mark_floats(&mut self) {
        let beside = |a: &Row, b: &Row| a.page == b.page && a.column == b.column;
        let mut floating: Vec<bool> = self.rows.iter().map(|r| r.turned).collect();
        let mut notes = vec![false; self.rows.len()];
        let mut in_note = notes.clone();
        for k in 0..self.rows.len() {
            if self.captions(k) {
                // The caption to its end, and what stands above and below it
                // set in from both edges of the column: a table's rows, the
                // labels in a figure. Not a paragraph's first line.
                let caption = &self.rows[k];
                let gap = |a: usize, b: usize| self.rows[b].at[1] - self.rows[a].at[3];
                let set_in = |row: &Row| {
                    !row.display && row.at[0] > row.edges[0] + 4.0 && row.at[2] < row.edges[1] - 4.0
                };
                let labels = |row: &Row| {
                    let column = row.edges[1] - row.edges[0];
                    set_in(row) && row.at[2] - row.at[0] < 0.75 * column
                };
                let mut end = k + 1;
                while end < self.rows.len()
                    && beside(caption, &self.rows[end])
                    && gap(end - 1, end) < 0.5 * self.body
                    && (self.rows[end].at[0] - caption.at[0]).abs() < 4.0
                {
                    end += 1;
                }
                while end < self.rows.len()
                    && beside(caption, &self.rows[end])
                    && gap(end - 1, end) < 3.0 * self.body
                    && set_in(&self.rows[end])
                {
                    end += 1;
                }
                let mut start = k;
                while start > 0 && beside(caption, &self.rows[start - 1]) {
                    let (row, gap) = (&self.rows[start - 1], gap(start - 1, start));
                    let near = set_in(row) && gap < 3.0 * self.body;
                    if !(near || labels(row) && gap < 12.0 * self.body) {
                        break;
                    }
                    start -= 1;
                }
                floating[start..end].fill(true);
            }
            if self.notes(k) {
                // Down its column: a figure's labels may be read after it.
                let n = 1 + self.rows[k..]
                    .windows(2)
                    .take_while(|p| beside(&p[0], &p[1]) && p[1].at[1] > p[0].at[1] - 1.0)
                    .count();
                // To the end of its column, and that near the page's.
                let bottom = self.rows[k + n - 1].at[3];
                let page = self.doc.sizes[self.rows[k].page as usize][1];
                if n <= 20 && bottom > 0.75 * page {
                    floating[k..k + n].fill(true);
                    notes[k] = true;
                    in_note[k..k + n].fill(true);
                    // The next ones count on from it.
                    let number = |row: usize| -> Option<u32> {
                        let word = self.word(self.rows[row].tokens.start);
                        word.trim_end_matches(|c: char| !c.is_ascii_digit())
                            .parse()
                            .ok()
                    };
                    let mut last = number(k);
                    for (row, note) in notes.iter_mut().enumerate().take(k + n).skip(k + 1) {
                        let next = number(row).filter(|&n| last.is_some_and(|last| n == last + 1));
                        if next.is_some() {
                            *note = true;
                            last = next;
                        }
                    }
                }
            }
        }
        // The small print inside a picture, and a figure's labels where its
        // caption is not next to them.
        let mut labels = 0;
        for k in 0..=self.rows.len() {
            // A paragraph's last line is as short.
            let last_line = labels == 0 && k > 0 && k < self.rows.len() && {
                let (before, r) = (&self.rows[k - 1], &self.rows[k]);
                !self.small_print(k)
                    && (self.prose(k - 1) || self.ends_broken(k - 1))
                    && !self.ends_sentence(before)
                    && (before.column != r.column
                        || (before.at[0] - r.at[0]).abs() < 0.8 * self.body)
            };
            let goes_on =
                k < self.rows.len() && !last_line && self.label(k) && !self.captions(k) && {
                    labels == 0 || self.rows[k - 1].page == self.rows[k].page
                };
            if goes_on {
                labels += 1;
                let r = &self.rows[k];
                // Small print, or on its own away from the column's edge.
                let goes_on = k > 0 && {
                    let before = &self.rows[k - 1];
                    before.page == r.page
                        && before.column == r.column
                        && !self.label(k - 1)
                        && r.at[1] - before.at[3] < 0.6 * self.body
                };
                let alone = !goes_on
                    && !self.heads(k)
                    && r.at[0] > r.edges[0] + 0.8 * self.body
                    && r.tokens.len() <= 12
                    && !r.tokens.clone().any(|i| {
                        let word = self.word(i);
                        word == "=" || word.len() > 3 && word.chars().all(char::is_lowercase)
                    });
                floating[k] |= self.small_print(k) || alone;
                continue;
            }
            if labels >= 4 {
                floating[k - labels..k].fill(true);
            }
            labels = 0;
        }
        for k in 0..self.rows.len() {
            if let Some(rest) = self.note_goes_on(k, &floating).filter(|_| in_note[k]) {
                floating[rest].fill(true);
            }
            if let Some(rest) = self.broken_by(k, &floating) {
                floating[k + 1..rest].fill(true);
            }
        }
        for ((row, floating), note) in self.rows.iter_mut().zip(floating).zip(notes) {
            row.floating = floating;
            row.note = note;
        }
    }

    fn ends_broken(&self, row: usize) -> bool {
        let r = &self.rows[row].tokens;
        let words = &self.doc.words;
        r.len() >= 4
            && is_hyphen(&words[self.tokens[r.end - 1].words.start])
            && self.word(r.end - 2).chars().all(char::is_alphabetic)
            && words[self.tokens[r.end - 1].words.start].at[0]
                - words[self.tokens[r.end - 2].words.end - 1].at[2]
                < 0.12 * self.body
    }

    /// The foot of the next column, when a footnote goes on there.
    fn note_goes_on(&self, row: usize, floating: &[bool]) -> Option<Range<usize>> {
        let r = &self.rows[row];
        let next = self.rows.get(row + 1)?;
        let last = next.page != r.page || next.column != r.column;
        if !floating[row] || !last || !self.ends_broken(row) {
            return None;
        }
        let from = (row + 1..self.rows.len()).find(|&k| {
            !floating[k] && self.rows[k].page == r.page && self.rows[k].column != r.column
        })?;
        let column = self.rows[from].column;
        let n = self.rows[from..]
            .iter()
            .take_while(|o| o.page == r.page && o.column == column)
            .count();
        let end = from + n;
        let start = (from + 1..end).rev().take(20).find(|&k| {
            let gap = self.rows[k].at[1] - self.rows[k - 1].at[3];
            gap > 0.6 * self.body
        })?;
        let goes_on = self
            .word(self.rows[start].tokens.start)
            .starts_with(char::is_lowercase);
        let page = self.doc.sizes[r.page as usize][1];
        (goes_on && self.rows[end - 1].at[3] > 0.75 * page).then_some(start..end)
    }

    /// The row ends in the middle of a word and what is read next is not the
    /// rest of it: the row that is.
    fn broken_by(&self, row: usize, floating: &[bool]) -> Option<usize> {
        let r = &self.rows[row];
        if floating[row] || !self.ends_broken(row) {
            return None;
        }
        let flush = |k: usize| self.rows[k].at[0] < self.rows[k].edges[0] + 0.8 * self.body;
        let starts = |k: usize, with: fn(char) -> bool| {
            self.word(self.rows[k].tokens.start).starts_with(with)
        };
        let mut body = (row + 1..self.rows.len())
            .take_while(|&k| self.rows[k].page <= r.page + 1)
            .filter(|&k| !floating[k])
            .take(INTERRUPTS);
        let next = body.next()?;
        let n = &self.rows[next];
        let gap = n.at[1] - r.at[3];
        let under = n.page == r.page
            && n.column == r.column
            && (-0.5 * self.body..self.body).contains(&gap);
        if under {
            return None;
        }
        if starts(next, char::is_lowercase) {
            if !self.label(next) {
                return None;
            }
            // A label, or the last word of a paragraph: that has no more
            // labels after it and then a line that goes on.
            let rest = body.find(|&k| self.prose(k) || flush(k) && !self.label(k))?;
            return (flush(rest) && starts(rest, char::is_lowercase)).then_some(rest);
        }
        if flush(next) && starts(next, char::is_alphabetic) && !self.label(next) {
            return None;
        }
        body.find(|&k| flush(k) && starts(k, char::is_lowercase) && !self.label(k))
    }

    /// The row begins a caption: "Table 2: ..."
    fn captions(&self, row: usize) -> bool {
        self.caption_number(row).is_some()
    }

    /// The number of the caption the row begins.
    fn caption_number(&self, row: usize) -> Option<usize> {
        let r = &self.rows[row].tokens;
        let named = r.len() > 2 && {
            let word = self.word(r.start).to_lowercase();
            // "SuppFigure 1"
            ["figure", "table"].iter().any(|kind| word.ends_with(kind))
                || ["fig", "algorithm", "listing"].contains(&word.as_str())
        };
        if !named {
            return None;
        }
        // "FIG. 2."
        let number = r.start + 1 + usize::from(self.is(r.start + 1, "."));
        (number < r.end
            && self
                .word(number)
                .starts_with(|c: char| c.is_ascii_digit() || "IVXABCS".contains(c))
            && (number + 1..r.end.min(number + 4)).any(|i| self.is(i, ":.(")))
        .then_some(number)
    }

    /// The row begins a footnote: its mark is against its first word.
    fn notes(&self, row: usize) -> bool {
        let r = &self.rows[row].tokens;
        if r.len() < 2 {
            return false;
        }
        let words = &self.doc.words;
        let (mark, first) = (
            &words[self.tokens[r.start].words.start],
            &words[self.tokens[r.start + 1].words.start],
        );
        let glued = mark
            .text
            .strip_prefix(|c: char| c.is_ascii_digit())
            .is_some_and(|rest| {
                rest.trim_start_matches(char::is_numeric)
                    .starts_with(char::is_uppercase)
            });
        let marked = mark.text.len() <= 3
            && (mark.text.chars().all(|c| c.is_ascii_digit())
                || "*\u{2217}\u{2020}\u{2021}\u{a7}\u{b6}".contains(mark.text.as_str()))
            && first.alphabetic()
            && first.at[0] - mark.at[2] < 0.12 * (first.at[3] - first.at[1]);
        // Or its number is set off from it a little: then its line is as long
        // as the column, where a heading's is not, or it is the last.
        let r = &self.rows[row];
        let numbered = mark.text.len() <= 2
            && mark.text.chars().all(|c| c.is_ascii_digit())
            && first.text.starts_with(char::is_uppercase)
            && first.at[0] - mark.at[2] < 0.8 * self.body
            && (r.at[2] > r.edges[1] - 4.0 * self.body
                || self
                    .rows
                    .get(row + 1)
                    .is_none_or(|n| n.column != r.column || n.page != r.page))
            && row.checked_sub(1).is_some_and(|b| {
                let b = &self.rows[b];
                b.page != r.page || b.column != r.column || r.at[1] - b.at[3] > 0.25 * self.body
            });
        glued || marked || numbered
    }

    /// Too few words to be said: a label, a cell of a table.
    fn prose(&self, row: usize) -> bool {
        let words = self.rows[row].tokens.clone().filter(|&i| {
            let word = self.word(i);
            word.len() >= 3 && word.chars().all(char::is_lowercase)
        });
        words.take(4).count() == 4
    }

    /// A numbered heading: "IV. METHODS".
    fn heads(&self, row: usize) -> bool {
        let r = &self.rows[row].tokens;
        r.len() >= 3
            && self.is(r.start + 1, ".")
            && (self.word(r.start).chars()).all(|c| c.is_ascii_digit() || ".ABCDEIVX".contains(c))
            && self.word(r.start + 2).starts_with(char::is_uppercase)
            && self.word(r.start + 2).len() >= 3
    }

    /// Too small to be anything but a picture's.
    fn small_print(&self, row: usize) -> bool {
        self.rows[row].at[3] - self.rows[row].at[1] < 0.5 * self.body
    }

    /// Looks like one of a figure's labels.
    fn label(&self, row: usize) -> bool {
        let r = &self.rows[row];
        !r.display && self.small_print(row)
            || !r.display
                && self.says(r.tokens.clone()) <= 8
                && r.at[2] - r.at[0] < 0.6 * (r.edges[1] - r.edges[0]).max(self.column)
                && !self.prose(row)
    }

    /// The token over the first of the row, at the end of the line above on
    /// the page, or under its last, at the start of the line below.
    fn next_to(&self, row: usize, above: bool) -> Option<usize> {
        let r = &self.rows[row];
        let near = self.on_page[&r.page].iter().copied().filter(|&k| {
            let o = &self.rows[k];
            let across = o.at[2].min(r.at[2]) - o.at[0].max(r.at[0]);
            k != row && across > 0.3 * (r.at[2] - r.at[0]).min(o.at[2] - o.at[0])
        });
        let middle = |k: usize| (self.rows[k].at[1] + self.rows[k].at[3]) / 2.0;
        let here = middle(row);
        // The rest of its own line, read elsewhere.
        let mut level = self.on_page[&r.page].iter().copied().filter(|&k| {
            let o = &self.rows[k];
            let gap = if above {
                r.at[0] - o.at[2]
            } else {
                o.at[0] - r.at[2]
            };
            k != row
                && (middle(k) - here).abs() < 0.3 * self.body
                && (-1.0..self.body).contains(&gap)
        });
        if let Some(k) = level.next_back() {
            let tokens = &self.rows[k].tokens;
            return Some(if above { tokens.end - 1 } else { tokens.start });
        }
        if above {
            let k = near
                .filter(|&k| middle(k) < here)
                .max_by(|&a, &b| middle(a).total_cmp(&middle(b)))?;
            Some(self.rows[k].tokens.end - 1)
        } else {
            let k = near
                .filter(|&k| middle(k) > here)
                .min_by(|&a, &b| middle(a).total_cmp(&middle(b)))?;
            Some(self.rows[k].tokens.start)
        }
    }

    fn word(&self, token: usize) -> &str {
        &self.doc.words[self.tokens[token].words.start].text
    }

    fn is(&self, token: usize, one_of: &str) -> bool {
        let mut chars = self.word(token).chars();
        chars.next().is_some_and(|c| one_of.contains(c)) && chars.next().is_none()
    }

    fn numeric(&self, token: usize) -> bool {
        self.word(token).starts_with(|c: char| c.is_ascii_digit())
    }

    fn says(&self, tokens: Range<usize>) -> usize {
        self.tokens[tokens].iter().filter(|t| t.says).count()
    }

    fn starts_row(&self, token: usize) -> bool {
        self.rows[self.row[token]].tokens.start == token
    }

    fn ends_row(&self, token: usize) -> bool {
        self.rows[self.row[token]].tokens.end == token + 1
    }

    /// The row begins a paragraph, a heading, a caption: it is not where the
    /// text above ran on to.
    fn opens(&self, row: usize) -> bool {
        let Some(before) = row.checked_sub(1).map(|r| &self.rows[r]) else {
            return true;
        };
        let this = &self.rows[row];
        let h = self.body;
        let entry = this.tokens.start;
        if this.tokens.len() > 3
            && self.is(entry, "[")
            && self.is(entry + 2, "]")
            && self.ends_sentence_or_number(before)
        {
            return true;
        }
        this.at[0] > this.edges[0] + 0.8 * h
            || (before.page == this.page
                && before.column == this.column
                && this.at[1] - before.at[3] > 0.8 * h)
            || before.at[2] < before.edges[1] - 4.0 * h && self.ends_sentence(before)
    }

    /// As an entry of a list of references ends, the pages it is cited on
    /// after it or not.
    fn ends_sentence_or_number(&self, row: &Row) -> bool {
        self.ends_sentence(row) || self.numeric(row.tokens.end - 1)
    }

    fn ends_sentence(&self, row: &Row) -> bool {
        row.tokens.end > row.tokens.start && self.is(row.tokens.end - 1, ".?!:;")
    }

    fn text(&self, tokens: Range<usize>) -> String {
        if tokens.is_empty() {
            return String::new();
        }
        let words = self.tokens[tokens.start].words.start..self.tokens[tokens.end - 1].words.end;
        let text = self.doc.text(words);
        match text.char_indices().nth(TEXT_CAP) {
            Some((at, _)) => format!("{}...", &text[..at]),
            None => text,
        }
    }
}

fn rows(doc: &DocText, tokens: &[Token]) -> (Vec<Row>, Vec<usize>) {
    let mut out: Vec<Row> = Vec::new();
    let mut row = Vec::with_capacity(tokens.len());
    let mut line = usize::MAX;
    for (i, token) in tokens.iter().enumerate() {
        let at = doc.words[token.words.start].line;
        if at != line {
            line = at;
            let l = &doc.lines[line];
            let joins = out.last().is_some_and(|r| {
                let overlap = r.at[3].min(l.at[3]) - r.at[1].max(l.at[1]);
                let low = (r.at[3] - r.at[1]).min(l.at[3] - l.at[1]);
                let beside = l.at[0] >= r.at[2] - 1.0 || l.at[2] <= r.at[0] + 1.0;
                let same_column = r.column == l.column || (r.column[0] - l.column[0]).abs() < 1.0;
                let apart = l.at[1] - r.at[3] > 1.5 * (l.at[3] - l.at[1]).max(8.0);
                r.page == l.page
                    && !r.turned
                    && !l.turned
                    && same_column
                    && (r.display && l.display && !apart
                        || overlap > 0.3 * low && (beside || overlap > 0.6 * low || l.display))
            });
            match out.last_mut() {
                Some(r) if joins => r.at = union(r.at, l.at),
                _ => out.push(Row {
                    page: l.page,
                    at: l.at,
                    column: l.column,
                    edges: l.column,
                    display: l.display,
                    floating: l.turned,
                    note: false,
                    turned: l.turned,
                    tokens: i..i,
                }),
            }
        }
        let last = out.len() - 1;
        out[last].tokens.end = i + 1;
        row.push(last);
    }
    set_edges(&mut out);
    (out, row)
}

/// Of the rows of a page that are in one column, a few stand out on either
/// side (a display, a heading's number); the rest say where the text is.
fn set_edges(rows: &mut [Row]) {
    for page in rows.chunk_by_mut(|p, q| p.page == q.page) {
        let columns: Vec<[f32; 2]> = page.iter().map(|r| r.column).collect();
        let edges: Vec<[f32; 2]> = columns
            .iter()
            .map(|column| {
                let within = || page.iter().filter(|r| r.column == *column && !r.display);
                let mut left: Vec<f32> = within().map(|r| r.at[0]).collect();
                let mut right: Vec<f32> = within().map(|r| r.at[2]).collect();
                left.sort_by(f32::total_cmp);
                right.sort_by(f32::total_cmp);
                match (left.get(left.len() / 20), right.len()) {
                    (Some(&left), n) => [left, right[n - 1 - n / 20]],
                    _ => *column,
                }
            })
            .collect();
        for (row, edges) in page.iter_mut().zip(edges) {
            row.edges = edges;
        }
    }
}

/// Which token of the other side each token is, both ways.
struct Match {
    a: Vec<Option<usize>>,
    b: Vec<Option<usize>>,
    /// Unmatched, and nothing to tell of.
    quiet_a: Vec<bool>,
    quiet_b: Vec<bool>,
}

impl Match {
    fn pair(&mut self, i: usize, j: usize) {
        self.a[i] = Some(j);
        self.b[j] = Some(i);
    }

    /// Each stretch without a partner, with where it is in the new text: just
    /// after the token of the new text that what came before it became.
    fn edits(&self) -> Vec<Edit> {
        let before = |matched: &[Option<usize>], at: usize| {
            step();
            (0..at).rev().find(|&k| matched[k].is_some())
        };
        let mut out: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();
        for b in stretches(&self.b, &self.quiet_b) {
            let at = before(&self.b, b.start).map_or(0, |j| j + 1);
            out.entry(at).or_default().push(Edit { at, a: 0..0, b });
        }
        for a in stretches(&self.a, &self.quiet_a) {
            let at = before(&self.a, a.start)
                .and_then(|i| self.a[i])
                .map_or(0, |j| j + 1);
            let here = out.entry(at).or_default();
            match here.iter_mut().find(|edit| edit.a.is_empty()) {
                Some(edit) => edit.a = a,
                None => here.push(Edit { at, a, b: at..at }),
            }
        }
        let mut out: Vec<Edit> = out.into_values().flatten().collect();
        // Where a float is met between them on one side only, the two halves
        // of an edit have the text after them in common and not that before.
        let next = |matched: &[Option<usize>], end: usize| {
            step();
            (end..matched.len()).find(|&k| matched[k].is_some())
        };
        let mut put_in: HashMap<usize, Vec<usize>> = HashMap::new();
        for (k, e) in out.iter().enumerate().rev() {
            if e.a.is_empty() && !e.b.is_empty() {
                if let Some(after) = next(&self.b, e.b.end) {
                    put_in.entry(after).or_default().push(k);
                }
            }
        }
        for k in 0..out.len() {
            if out[k].a.is_empty() || !out[k].b.is_empty() {
                continue;
            }
            let other = next(&self.a, out[k].a.end)
                .and_then(|i| self.a[i])
                .and_then(|after| put_in.get_mut(&after)?.pop());
            if let Some(other) = other {
                out[other].a = std::mem::replace(&mut out[k].a, 0..0);
            }
        }
        out.retain(|e| !e.a.is_empty() || !e.b.is_empty());
        out
    }
}

#[cfg(test)]
thread_local! {
    /// What the comparison did, for a test of how that grows.
    static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One more edit was looked at.
fn step() {
    #[cfg(test)]
    STEPS.with(|n| n.set(n.get() + 1));
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Edit {
    at: usize,
    a: Range<usize>,
    b: Range<usize>,
}

fn stretches(matched: &[Option<usize>], quiet: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for i in 0..matched.len() {
        if matched[i].is_some() || quiet[i] {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.end == i => last.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// Where each item that stands exactly once is.
fn once<K: Hash + Eq>(items: impl Iterator<Item = (K, usize)>) -> HashMap<K, Option<usize>> {
    let mut out = HashMap::new();
    for (key, at) in items {
        out.entry(key)
            .and_modify(|seen| *seen = None)
            .or_insert(Some(at));
    }
    out
}

/// Pairs of places, in order on both sides, where `n` tokens in a row agree
/// and stand nowhere else.
fn anchors(
    a: &[u32],
    b: &[u32],
    ra: &Range<usize>,
    rb: &Range<usize>,
    n: usize,
) -> Vec<(usize, usize)> {
    let grams = |keys: &[u32], r: &Range<usize>| -> Vec<(Vec<u32>, usize)> {
        (r.start..(r.end + 1).saturating_sub(n))
            .map(|i| (keys[i..i + n].to_vec(), i))
            .collect()
    };
    let in_a = once(grams(a, ra).into_iter());
    let in_b = once(grams(b, rb).into_iter());
    let mut pairs: Vec<(usize, usize)> = in_a
        .into_iter()
        .filter_map(|(gram, i)| Some((i?, (*in_b.get(&gram)?)?)))
        .collect();
    pairs.sort_unstable();
    // The longest run of them in order on the new side too.
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; pairs.len()];
    for k in 0..pairs.len() {
        let at = tails.partition_point(|&t| pairs[t].1 < pairs[k].1);
        before[k] = at.checked_sub(1).map(|p| tails[p]);
        if at == tails.len() {
            tails.push(k);
        } else {
            tails[at] = k;
        }
    }
    let mut out = Vec::new();
    let mut next = tails.last().copied();
    while let Some(k) = next {
        out.push(pairs[k]);
        next = before[k];
    }
    out.reverse();
    out
}

fn align(
    x: &Text,
    y: &Text,
    a: &[u32],
    b: &[u32],
    whole: (Range<usize>, Range<usize>),
    m: &mut Match,
) {
    let mut work = vec![whole];
    while let Some((mut ra, mut rb)) = work.pop() {
        while !ra.is_empty() && !rb.is_empty() && a[ra.start] == b[rb.start] {
            m.pair(ra.start, rb.start);
            ra.start += 1;
            rb.start += 1;
        }
        while !ra.is_empty() && !rb.is_empty() && a[ra.end - 1] == b[rb.end - 1] {
            ra.end -= 1;
            rb.end -= 1;
            m.pair(ra.end, rb.end);
        }
        if ra.is_empty() || rb.is_empty() {
            continue;
        }
        let small = ra.len() * rb.len() <= GAP;
        let mut held = anchors(a, b, &ra, &rb, ANCHOR);
        if held.is_empty() && !small {
            held = anchors(a, b, &ra, &rb, 1);
        }
        if held.is_empty() {
            if small {
                word_by_word(x, y, a, b, ra, rb, m);
            }
            continue;
        }
        let (mut i, mut j) = (ra.start, rb.start);
        for (p, q) in held {
            // Inside the passage the last one began.
            if p < i || q < j {
                continue;
            }
            let mut n = 0;
            while p + n < ra.end && q + n < rb.end && a[p + n] == b[q + n] {
                m.pair(p + n, q + n);
                n += 1;
            }
            work.push((i..p, j..q));
            (i, j) = (p + n, q + n);
        }
        work.push((i..ra.end, j..rb.end));
    }
}

/// The most words in common in the same order, sooner whole phrases than
/// scattered ones.
fn word_by_word(
    x: &Text,
    y: &Text,
    a: &[u32],
    b: &[u32],
    ra: Range<usize>,
    rb: Range<usize>,
    m: &mut Match,
) {
    let (n, w) = (ra.len(), rb.len() + 1);
    let mut best = vec![0_u32; (n + 1) * w];
    let mut ends = vec![0_u32; (n + 1) * w];
    for i in 1..=n {
        let token = &x.tokens[ra.start + i - 1];
        // Numbers often agree by chance.
        let worth = match (token.says, x.numeric(ra.start + i - 1)) {
            (false, _) => 1,
            (_, true) => 3,
            _ => 4,
        };
        for j in 1..w {
            let at = i * w + j;
            if token.key == b[rb.start + j - 1] {
                let corner = at - w - 1;
                let run = if ends[corner] > 0 {
                    ends[corner] + 1
                } else {
                    0
                };
                ends[at] = worth + best[corner].max(run);
            }
            best[at] = best[at - w].max(best[at - 1]).max(ends[at]);
        }
    }
    let (mut i, mut j) = (n, w - 1);
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        let at = i * w + j;
        if best[at] == best[at - w] {
            i -= 1;
        } else if best[at] == best[at - 1] {
            j -= 1;
        } else {
            // Back along the phrase.
            loop {
                let at = i * w + j;
                pairs.push((ra.start + i - 1, rb.start + j - 1));
                let corner = at - w - 1;
                (i, j) = (i - 1, j - 1);
                if ends[corner] == 0 || best[corner] > ends[corner] + 1 {
                    break;
                }
            }
        }
    }
    // Two different passages share their small words and no more.
    let shared = pairs.iter().filter(|(i, _)| x.tokens[*i].says).count();
    let least = x.says(ra.clone()).min(y.says(rb.clone()));
    if least >= 6 && shared * 100 < least * 35 {
        return;
    }
    debug_assert!(pairs.iter().all(|(i, j)| a[*i] == b[*j]));
    for (i, j) in pairs {
        m.pair(i, j);
    }
}

/// Take back the few words that agree by chance inside a rewritten phrase,
/// the fewest first.
fn join_rewritten(x: &Text, m: &mut Match, y: &Text) {
    let sums = |t: &Text| -> Vec<usize> {
        let mut sum = 0;
        let each = t.tokens.iter().map(|token| {
            sum += usize::from(token.says);
            sum
        });
        std::iter::once(0).chain(each).collect()
    };
    let (in_x, in_y) = (sums(x), sums(y));
    let says = |sums: &[usize], r: &Range<usize>| sums[r.end] - sums[r.start];
    // What is between two edits, when they are to be one.
    let joins = |l: &Edit, r: &Edit, m: &Match| -> Option<usize> {
        step();
        let (a, b) = (l.a.end..r.a.start, l.b.end..r.b.start);
        let sides = [&l.a, &l.b, &r.a, &r.b];
        // Both sides have to go on to the next edit together.
        if a.start >= a.end || a.len() != b.len() || sides.iter().any(|r| r.is_empty()) {
            return None;
        }
        let size = |e: &Edit| says(&in_x, &e.a).max(says(&in_y, &e.b));
        let n = says(&in_x, &a);
        let few = n == 0 || n <= BETWEEN && n <= size(l).min(size(r));
        (few && a.zip(b).all(|(i, j)| m.a[i] == Some(j))).then_some(n)
    };
    loop {
        let mut edits = m.edits();
        let n = edits.len();
        // Each edit's neighbours, and how often it has grown.
        let mut before: Vec<Option<usize>> = (0..n).map(|k| k.checked_sub(1)).collect();
        let mut after: Vec<Option<usize>> =
            (0..n).map(|k| Some(k + 1).filter(|&k| k < n)).collect();
        let mut grown = vec![0_u32; n];
        let mut ready = BinaryHeap::new();
        for k in 1..n {
            if let Some(says) = joins(&edits[k - 1], &edits[k], m) {
                ready.push(Reverse((says, k - 1, k, 0, 0)));
            }
        }
        if ready.is_empty() {
            return;
        }
        while let Some(Reverse((_, l, r, l_grown, r_grown))) = ready.pop() {
            if after[l] != Some(r) || (grown[l], grown[r]) != (l_grown, r_grown) {
                continue;
            }
            for i in edits[l].a.end..edits[r].a.start {
                m.a[i] = None;
            }
            for j in edits[l].b.end..edits[r].b.start {
                m.b[j] = None;
            }
            edits[l].a.end = edits[r].a.end;
            edits[l].b.end = edits[r].b.end;
            grown[l] += 1;
            grown[r] += 1;
            after[l] = after[r].take();
            if let Some(next) = after[l] {
                before[next] = Some(l);
            }
            for (l, r) in [(before[l], Some(l)), (Some(l), after[l])] {
                let (Some(l), Some(r)) = (l, r) else {
                    continue;
                };
                if let Some(says) = joins(&edits[l], &edits[r], m) {
                    ready.push(Reverse((says, l, r, grown[l], grown[r])));
                }
            }
        }
    }
}

/// Edits that only spell the same thing otherwise: a hyphen at a line's end,
/// a word the file draws in two pieces.
fn hush_spelling(x: &Text, m: &mut Match, y: &Text) {
    let spelled = |t: &Text, r: &Range<usize>| -> String {
        t.tokens[r.clone()]
            .iter()
            .map(|token| {
                if token.cites {
                    format!("\u{1}{}", token.key)
                } else if token.minus {
                    "\u{2212}".to_string()
                } else {
                    key_text(&t.doc.words[token.words.clone()])
                }
            })
            .collect()
    };
    for edit in m.edits() {
        if spelled(x, &edit.a) == spelled(y, &edit.b) {
            edit.a.for_each(|i| m.quiet_a[i] = true);
            edit.b.for_each(|j| m.quiet_b[j] = true);
        }
    }
}

/// An insertion can often be read two ways: "We go. [We stop.]" or "We [go.
/// We] stop". Begin it after a sentence's end where that is possible.
///
/// A number at the head of what was put in counts on from the one before it:
/// "Lemma 1. [A fair coin... Lemma 2.] If a" is "[Lemma 1. A fair coin...]
/// Lemma 2. If a".
fn slide(t: &Text, keys: &[u32], this: &mut [Option<usize>], other: &mut [Option<usize>]) {
    let same = |p: usize, q: usize| {
        keys[p] == keys[q]
            || t.numeric(p)
                && t.numeric(q)
                && matches!((counts(t, p), counts(t, q)), (Some(a), Some(b)) if a == b && a.1)
    };
    let quiet = vec![false; this.len()];
    for r in stretches(this, &quiet) {
        let alone = |other: &[Option<usize>], this: &[Option<usize>]| {
            let before = r.start.checked_sub(1).map(|i| this[i]);
            let after = this.get(r.end).copied();
            match (before, after) {
                (Some(Some(p)), Some(Some(q))) => q == p + 1 && other[p].is_some(),
                _ => false,
            }
        };
        if !alone(other, this) {
            continue;
        }
        let opens = |start: usize| start == 0 || t.starts_row(start) && t.opens(t.row[start]);
        let sentence = |start: usize| start == 0 || t.is(start - 1, ".?!");
        let back: Vec<usize> = (0..=r.len().min(40))
            .take_while(|&k| {
                k == 0
                    || (r.start >= k && same(r.start - k, r.end - k) && this[r.start - k].is_some())
            })
            .collect();
        let on: Vec<usize> = (1..=r.len().min(40))
            .take_while(|&k| {
                r.end + k <= this.len()
                    && same(r.start + k - 1, r.end + k - 1)
                    && this[r.end + k - 1].is_some()
            })
            .collect();
        // A paragraph's start before a sentence's.
        let best = |good: &dyn Fn(usize) -> bool| {
            let back = back.iter().find(|&&k| good(r.start - k));
            let on = on.iter().find(|&&k| good(r.start + k));
            (back.copied(), on.copied())
        };
        let (back, on) = match best(&opens) {
            (None, None) => best(&sentence),
            found => found,
        };
        if let Some(back) = back {
            for k in 1..=back {
                let partner = this[r.start - k].take();
                this[r.end - k] = partner;
                if let Some(p) = partner {
                    other[p] = Some(r.end - k);
                }
            }
            continue;
        }
        for k in 0..on.unwrap_or(0) {
            let partner = this[r.end + k].take();
            this[r.start + k] = partner;
            if let Some(p) = partner {
                other[p] = Some(r.start + k);
            }
        }
    }
}

/// Both number the same kind of thing, where that thing is.
fn same_number(x: &Text, i: usize, y: &Text, j: usize) -> bool {
    x.numeric(i)
        && y.numeric(j)
        && matches!((counts(x, i), counts(y, j)), (Some(a), Some(b)) if a == b && a.1)
}

/// Passages gone from one place and whole in another: pairs of ranges.
fn find_moved(
    x: &Text,
    y: &Text,
    a: &[u32],
    b: &[u32],
    m: &mut Match,
) -> Vec<(Range<usize>, Range<usize>)> {
    let grams = |keys: &[u32], matched: &[Option<usize>], quiet: &[bool]| {
        let runs = stretches(matched, quiet);
        once(
            runs.into_iter()
                .flat_map(|r| r.start..(r.end + 1).saturating_sub(ANCHOR))
                .map(|i| (keys[i..i + ANCHOR].to_vec(), i)),
        )
    };
    let in_a = grams(a, &m.a, &m.quiet_a);
    let in_b = grams(b, &m.b, &m.quiet_b);
    let mut seeds: Vec<(usize, usize)> = in_b
        .into_iter()
        .filter_map(|(gram, j)| Some((j?, (*in_a.get(&gram)?)?)))
        .collect();
    seeds.sort_unstable();
    let mut out: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for (mut j, mut i) in seeds {
        if m.b[j].is_some() || m.a[i].is_some() {
            continue;
        }
        let seed = (i, j);
        while i > 0
            && j > 0
            && (a[i - 1] == b[j - 1] || same_number(x, i - 1, y, j - 1))
            && m.a[i - 1].is_none()
            && m.b[j - 1].is_none()
        {
            i -= 1;
            j -= 1;
            m.pair(i, j);
        }
        let (i0, j0) = (i, j);
        (i, j) = seed;
        while i < a.len() && j < b.len() && a[i] == b[j] && m.a[i].is_none() && m.b[j].is_none() {
            m.pair(i, j);
            i += 1;
            j += 1;
        }
        // Goes on from the last passage, past a few edited words.
        let free = |r: Range<usize>, matched: &[Option<usize>]| {
            r.len() <= 30 && r.into_iter().all(|k| matched[k].is_none())
        };
        match out.last_mut() {
            Some((ra, rb))
                if ra.end <= i0
                    && rb.end <= j0
                    && free(ra.end..i0, &m.a)
                    && free(rb.end..j0, &m.b) =>
            {
                let gap = (ra.end..i0, rb.end..j0);
                ra.end = i;
                rb.end = j;
                if !gap.0.is_empty() && !gap.1.is_empty() {
                    word_by_word(x, y, a, b, gap.0, gap.1, m);
                }
            }
            _ => out.push((i0..i, j0..j)),
        }
    }
    let whole_rows = |t: &Text, r: &Range<usize>| t.starts_row(r.start) && t.ends_row(r.end - 1);
    out.retain(|(ra, rb)| {
        let moved = x.says(ra.clone()) >= MOVED
            || (whole_rows(x, ra) && whole_rows(y, rb) && x.rows[x.row[ra.start]].display);
        if !moved && !kept_its_place(x, ra, y, rb, m) {
            for i in ra.clone() {
                if let Some(j) = m.a[i].filter(|j| rb.contains(j)) {
                    m.a[i] = None;
                    m.b[j] = None;
                }
            }
        }
        moved
    });
    out
}

/// Mostly in floats or footnotes: the page's layout decides where in the
/// text these are met, not the author.
fn floats(t: &Text, r: &Range<usize>) -> bool {
    let inside = r.clone().filter(|&i| t.rows[t.row[i]].floating).count();
    5 * inside >= 3 * r.len()
}

/// On the page, whatever the order it is read in, the same word is before or
/// after both.
fn same_neighbour(x: &Text, ra: &Range<usize>, y: &Text, rb: &Range<usize>, m: &Match) -> bool {
    let before = |t: &Text, r: &Range<usize>| {
        if t.starts_row(r.start) {
            t.next_to(t.row[r.start], true)
        } else {
            Some(r.start - 1)
        }
    };
    let after = |t: &Text, r: &Range<usize>| {
        if t.ends_row(r.end - 1) {
            t.next_to(t.row[r.end - 1], false)
        } else {
            Some(r.end)
        }
    };
    let paired = |i: Option<usize>, j: Option<usize>| matches!((i, j), (Some(i), Some(j)) if m.a[i] == Some(j));
    paired(before(x, ra), before(y, rb)) || paired(after(x, ra), after(y, rb))
}

/// The same whole lines, in the middle of a sentence on both sides: where
/// the author had cut them out and put them in, they would break elsewhere.
fn same_lines(x: &Text, ra: &Range<usize>, y: &Text, rb: &Range<usize>) -> bool {
    let cut = |t: &Text, r: &Range<usize>| {
        let rows = t.row[r.start]..t.row[r.end - 1] + 1;
        let ends = |row: usize| t.rows[row].tokens.end;
        (t.starts_row(r.start) && t.ends_row(r.end - 1) && !t.ends_sentence(&t.rows[rows.end - 1]))
            .then(|| rows.map(|row| ends(row) - r.start).collect::<Vec<_>>())
    };
    let says = |t: &Text, r: &Range<usize>| (t.row[r.start]..=t.row[r.end - 1]).any(|k| t.prose(k));
    says(x, ra) && matches!((cut(x, ra), cut(y, rb)), (Some(a), Some(b)) if a == b)
}

/// Put where there is room for it: the rows of a table, the steps of an
/// algorithm, a footnote that was not told from the text.
fn laid_out(t: &Text, r: &Range<usize>) -> bool {
    let rows = t.row[r.start]..t.row[r.end - 1] + 1;
    if t.rows[rows.clone()].iter().all(|row| row.display) {
        return false;
    }
    let number = |k: usize| {
        let word = t.word(t.rows[k].tokens.start);
        word.len() <= 2 && word.chars().all(|c| c.is_ascii_digit())
    };
    let steps = rows
        .clone()
        .filter(|&k| number(k) && t.is(t.rows[k].tokens.start + 1, ":"))
        .count();
    let foot = |k: usize| {
        let row = &t.rows[k];
        row.at[1] > 0.7 * t.doc.sizes[row.page as usize][1]
    };
    !rows.clone().any(|k| t.prose(k))
        || 2 * steps >= rows.len()
        || number(rows.start) && rows.clone().all(foot)
}

/// Whether `rb`, met elsewhere than `ra` was, has kept its place in the
/// body's text: only floats passed it, or it them.
fn kept_its_place(x: &Text, ra: &Range<usize>, y: &Text, rb: &Range<usize>, m: &Match) -> bool {
    let listed = |t: &Text, r: &Range<usize>| r.start >= t.works.start && r.end <= t.works.end;
    // The list of references is in the order they are cited in.
    if listed(x, ra) && listed(y, rb)
        || floats(x, ra)
        || floats(y, rb)
        || same_neighbour(x, ra, y, rb, m)
        || same_lines(x, ra, y, rb)
        || laid_out(x, ra) && laid_out(y, rb)
    {
        return true;
    }
    let passed = (0..m.b.len())
        .filter(|j| !rb.contains(j) && y.tokens[*j].says)
        .filter_map(|j| Some((m.b[j]?, j)))
        .filter(|&(i, j)| {
            !ra.contains(&i) && !x.rows[x.row[i]].floating && !y.rows[y.row[j]].floating
        })
        .filter(|&(i, j)| x.above(i, ra.start) != y.above(j, rb.start));
    // A few words that were matched across it are no evidence.
    let few = PASSED.max(y.says(rb.clone()) / 3);
    passed.take(few + 1).count() <= few
}

/// Short pieces of what floats are too short to be matched as passages: a
/// one-line footnote, the head of a table.
fn hush_small_notes(x: &Text, a: &[u32], y: &Text, b: &[u32], m: &mut Match) {
    let notes = |t: &Text, r: &Range<usize>| {
        t.starts_row(r.start) && t.ends_row(r.end - 1) && (floats(t, r) || by_a_float(t, r))
    };
    let gone: Vec<_> = stretches(&m.a, &m.quiet_a)
        .into_iter()
        .filter(|r| notes(x, r))
        .collect();
    let gone_anywhere = stretches(&m.a, &m.quiet_a);
    for rb in stretches(&m.b, &m.quiet_b) {
        let whole = gone_anywhere.iter().find(|ra| {
            a[(*ra).clone()] == b[rb.clone()]
                && m.a[ra.start].is_none()
                && kept_its_place(x, ra, y, &rb, m)
        });
        if let Some(ra) = whole {
            for (i, j) in ra.clone().zip(rb) {
                m.pair(i, j);
            }
            continue;
        }
        if !notes(y, &rb) {
            continue;
        }
        if let Some(ra) = gone
            .iter()
            .find(|ra| a[(*ra).clone()] == b[rb.clone()] && m.a[ra.start].is_none())
        {
            for (i, j) in ra.clone().zip(rb) {
                m.pair(i, j);
            }
        }
    }
}

/// Against a float on the page, wherever it is read.
fn by_a_float(t: &Text, r: &Range<usize>) -> bool {
    let row = &t.rows[t.row[r.start]];
    t.rows.iter().any(|other| {
        other.floating
            && other.page == row.page
            && other.at[0] < row.at[2]
            && other.at[2] > row.at[0]
            && (other.at[1] - row.at[3]).max(row.at[1] - other.at[3]) < t.body
    })
}

/// Something that has a number, and what is said where it stands.
struct Thing {
    kind: String,
    number: String,
    says: HashSet<u32>,
    page: u32,
}

/// Fewest entries that are a list of references.
const ENTRIES: usize = 5;
/// How alike two things must read to be one and the same.
const SAME_THING: f32 = 0.45;

/// The rows that begin the entries of the list of references: "[1] ...",
/// "[2] ..." in a row, the last such list.
fn entries(t: &Text) -> Vec<usize> {
    let number = |k: usize| -> Option<u32> {
        let r = &t.rows[k].tokens;
        let numbered = r.len() > 3 && t.is(r.start, "[") && t.is(r.start + 2, "]");
        numbered.then(|| t.word(r.start + 1).parse().ok())?
    };
    let mut best = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for k in 0..t.rows.len() {
        match number(k) {
            Some(1) => run = vec![k],
            Some(n) if n as usize == run.len() + 1 && !run.is_empty() => run.push(k),
            _ => continue,
        }
        if run.len() >= ENTRIES && run.len() >= best.len() {
            best.clone_from(&run);
        }
    }
    best
}

/// Where the list of references is.
fn listed(t: &Text) -> Range<usize> {
    let works = entries(t);
    match (works.first(), works.last()) {
        (Some(&first), Some(&last)) => {
            // The last entry's end is not marked: it may be a few lines.
            let end = t.rows.len().min(last + 6);
            t.rows[first].tokens.start..t.rows[end - 1].tokens.end
        }
        _ => 0..0,
    }
}

/// What in `t` is named by a number.
fn things(t: &Text) -> Vec<Thing> {
    let says = |r: Range<usize>| -> HashSet<u32> {
        r.filter(|&i| t.tokens[i].says && !t.numeric(i))
            .map(|i| t.tokens[i].key)
            .collect()
    };
    let mut out = Vec::new();
    let works = entries(t);
    for (n, &k) in works.iter().enumerate() {
        let from = t.rows[k].tokens.start + 3;
        let end = works
            .get(n + 1)
            .map_or(t.tokens.len(), |&k| t.rows[k].tokens.start);
        out.push(Thing {
            kind: "cite".into(),
            number: t.word(from - 2).into(),
            says: says(from..end.clamp(from, from + 60)),
            page: t.rows[k].page,
        });
    }
    for (k, row) in t.rows.iter().enumerate() {
        let r = row.tokens.clone();
        let (kind, number, from) = if let Some(i) = t.caption_number(k) {
            let Some((kind, _)) = counts(t, i) else {
                continue;
            };
            (kind, t.word(i).to_string(), i + 1)
        } else if row.note {
            let word = t.word(r.start);
            let digits = word.trim_end_matches(|c: char| !c.is_ascii_digit());
            if digits.is_empty() {
                continue;
            }
            ("note".into(), digits.to_string(), r.start)
        } else {
            let Some((i, kind)) = r
                .clone()
                .take(4)
                .find_map(|i| counts(t, i).filter(|c| c.1).map(|c| (i, c.0)))
            else {
                continue;
            };
            if ["cite", "equation", "page", "list"].contains(&kind.as_str()) {
                continue;
            }
            (kind, t.word(i).to_string(), i + 1)
        };
        // A heading is its line, the rest go on for some.
        let end = if kind.starts_with("section") {
            r.end
        } else {
            from + 30
        };
        out.push(Thing {
            kind,
            number,
            says: says(from..end.clamp(from, t.tokens.len())),
            page: row.page,
        });
    }
    out
}

/// Give each number that names something the key of what it names, so that it
/// is the same word while it names the same thing, and another when not.
fn name_things(x: &mut Text, y: &mut Text, keys: &mut HashMap<String, u32>) -> [Marks; 2] {
    let (old, new) = (things(x), things(y));
    let alike = |a: &Thing, b: &Thing| {
        let both = a.says.intersection(&b.says).count();
        2.0 * both as f32 / (a.says.len() + b.says.len()).max(1) as f32
    };
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, a) in old.iter().enumerate() {
        for (j, b) in new.iter().enumerate() {
            if a.kind == b.kind {
                let alike = alike(a, b);
                if alike >= SAME_THING {
                    pairs.push((alike, i, j));
                }
            }
        }
    }
    // Of things that read alike, sooner those with the same number.
    pairs.sort_by(|p, q| {
        let renamed = |p: &(f32, usize, usize)| old[p.1].number != new[p.2].number;
        let near = |p: &(f32, usize, usize)| p.1.abs_diff(p.2);
        (q.0.total_cmp(&p.0))
            .then(renamed(p).cmp(&renamed(q)))
            .then(near(p).cmp(&near(q)))
    });
    let mut was: Vec<Option<usize>> = vec![None; new.len()];
    let mut taken = vec![false; old.len()];
    for (_, i, j) in pairs {
        if !taken[i] && was[j].is_none() {
            taken[i] = true;
            was[j] = Some(i);
        }
    }
    // Rewritten altogether, with its number kept. Not so a work: that is
    // another one.
    for (j, b) in new.iter().enumerate() {
        if was[j].is_none() && b.kind != "cite" {
            let same = |a: &Thing| a.kind == b.kind && a.number == b.number;
            was[j] = (0..old.len()).find(|&i| !taken[i] && same(&old[i]));
            if let Some(i) = was[j] {
                taken[i] = true;
            }
        }
    }
    x.works = listed(x);
    y.works = listed(y);
    let in_old: Vec<u32> = (0..old.len() as u32).collect();
    let in_new: Vec<u32> = (0..new.len())
        .map(|j| was[j].unwrap_or(old.len() + j) as u32)
        .collect();
    [
        put_names(x, &old, &in_old, keys),
        put_names(y, &new, &in_new, keys),
    ]
}

fn put_names(
    t: &mut Text,
    things: &[Thing],
    ids: &[u32],
    keys: &mut HashMap<String, u32>,
) -> Marks {
    let mut by_number: HashMap<(&str, &str), u32> = HashMap::new();
    let mut notes = Marks::new();
    for (thing, &id) in things.iter().zip(ids) {
        by_number.entry((&thing.kind, &thing.number)).or_insert(id);
        if thing.kind == "note" {
            notes
                .entry((thing.page, thing.number.clone()))
                .or_insert(id);
        }
    }
    let mut named: Vec<(usize, String, Vec<u32>, bool)> = Vec::new();
    for i in 0..t.tokens.len() {
        let word = t.word(i);
        if !word.contains(|c: char| c.is_ascii_digit()) {
            continue;
        }
        if let Some((kind, _)) = counts(t, i) {
            let of: Option<Vec<u32>> = word
                .split(',')
                .map(|n| by_number.get(&(kind.as_str(), n)).copied())
                .collect();
            if let Some(of) = of {
                named.push((i, format!("{of:?}"), of, kind == "cite"));
            }
            continue;
        }
        // A footnote's mark, in the text ("so1") or before the note ("1So").
        let letters = word.trim_matches(|c: char| c.is_ascii_digit());
        let number = word.replace(letters, "");
        let row = &t.rows[t.row[i]];
        let Some(&id) = notes.get(&(row.page, number)) else {
            continue;
        };
        let glued = letters.len() >= 2 && letters.chars().all(char::is_alphabetic);
        let at = t.doc.words[t.tokens[i].words.start].at;
        let raised = letters.is_empty()
            && i > 0
            && t.row[i - 1] == t.row[i]
            && at[3] < row.at[3] - 0.2 * (row.at[3] - row.at[1]);
        // "in the end.4": against the word before it, and not the next.
        let touches = |i: usize| {
            let (a, b) = (
                &t.doc.words[t.tokens[i].words.end - 1],
                &t.doc.words[t.tokens[i + 1].words.start],
            );
            a.line == b.line && b.at[0] - a.at[2] < 0.12 * (a.at[3] - a.at[1])
        };
        let raised = raised
            || letters.is_empty()
                && i > 1
                && t.is(i - 1, ".,;:)!?")
                && touches(i - 1)
                && !t.word(i - 2).chars().all(|c| c.is_ascii_digit())
                && (t.ends_row(i) || !touches(i));
        let before_note = row.floating && t.starts_row(i);
        if glued || raised || before_note {
            named.push((i, format!("{letters}{id}"), vec![id], false));
        }
    }
    for (i, name, of, cites) in named {
        let next = keys.len() as u32;
        // No word of a document has a control character in it.
        t.tokens[i].key = *keys.entry(format!("\u{1}{name}")).or_insert(next);
        t.tokens[i].names = of;
        t.tokens[i].cites = cites;
    }
    notes
}

/// "[3, 5]" may be "[6, 4]" and name the same works, or those and one more:
/// of a list, only the works it lost or gained.
fn settle_lists(x: &Text, y: &Text, m: &mut Match) {
    let list = |t: &Text, i: usize| -> Option<Range<usize>> {
        let inside =
            |j: &usize| !t.tokens[*j].names.is_empty() || t.is(*j, ",;-\u{2013}") || t.numeric(*j);
        let open = (0..i).rev().take(40).find(|j| !inside(j))?;
        let close = (i + 1..t.tokens.len()).take(40).find(|j| !inside(j))?;
        (t.is(open, "[") && t.is(close, "]")).then_some(open..close + 1)
    };
    let mut lists: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let mut last = 0;
    for i in 0..x.tokens.len() {
        if i < last || x.tokens[i].names.is_empty() {
            continue;
        }
        let Some(a) = list(x, i) else {
            continue;
        };
        last = a.end;
        let beside = a.start.checked_sub(1).and_then(|i| m.a[i]).map(|j| j + 2);
        let inside = m.a[a.start]
            .map(|j| j + 1)
            .or_else(|| m.a[a.end - 1].and_then(|j| j.checked_sub(1)))
            .or(beside);
        if let Some(b) = inside
            .filter(|&j| j < y.tokens.len())
            .and_then(|j| list(y, j))
        {
            lists.push((a, b));
        }
    }
    for (a, b) in lists {
        let of = |t: &Text, r: &Range<usize>| -> HashSet<u32> {
            t.tokens[r.clone()]
                .iter()
                .flat_map(|t| t.names.clone())
                .collect()
        };
        let (in_a, in_b) = (of(x, &a), of(y, &b));
        if in_a.is_disjoint(&in_b) {
            continue;
        }
        let kept = |t: &Text, i: usize, other: &HashSet<u32>| {
            let names = &t.tokens[i].names;
            !t.tokens[i].says || !names.is_empty() && names.iter().all(|n| other.contains(n))
        };
        for i in a.filter(|&i| m.a[i].is_none() && kept(x, i, &in_b)) {
            m.quiet_a[i] = true;
        }
        for j in b.filter(|&j| m.b[j].is_none() && kept(y, j, &in_a)) {
            m.quiet_b[j] = true;
        }
    }
}

/// How far on either side of a word its place among others is looked at.
const BESIDE: usize = 40;

/// Take apart what was paired for being the same words when it is not in the
/// same place among the words around it: two that traded places ("red beat
/// blue"), or a result now in another row. `sure` is what was matched in the
/// order it is read.
fn tell_traded(
    x: &Text,
    y: &Text,
    sure: &[Option<usize>],
    moved: &[(Range<usize>, Range<usize>)],
    m: &mut Match,
) {
    let trusted = |m: &Match, i: usize| m.a[i].filter(|_| m.a[i] == sure[i] && x.tokens[i].says);
    let at = |t: &Text, i: usize| t.doc.words[t.tokens[i].words.start].at;
    let level = |t: &Text, i: usize, k: usize| {
        let (a, b) = (at(t, i), at(t, k));
        t.rows[t.row[i]].page == t.rows[t.row[k]].page
            && a[3].min(b[3]) - a[1].max(b[1]) > 0.5 * (a[3] - a[1]).min(b[3] - b[1])
    };
    // Which is first on the page, when that is also how they are read.
    let first = |t: &Text, i: usize, k: usize| -> Option<bool> {
        let (a, b) = (&t.rows[t.row[i]], &t.rows[t.row[k]]);
        let stray = |k: usize| t.rows[k].floating && !t.prose(k);
        if stray(t.row[i]) || stray(t.row[k]) || a.floating != b.floating {
            return None;
        }
        if a.page != b.page || a.column != b.column {
            return None;
        }
        let drawn = if t.row[i] == t.row[k] {
            at(t, i)[0] < at(t, k)[0]
        } else {
            a.at[1] < b.at[1]
        };
        (drawn == (i < k)).then_some(drawn)
    };
    let beside = |t: &Text, i: usize| -> Vec<usize> {
        let page = t.rows[t.row[i]].page;
        let rows = t.on_page.get(&page).into_iter().flatten();
        rows.filter(|&&k| {
            let (a, b) = (at(t, i), t.rows[k].at);
            a[3].min(b[3]) > a[1].max(b[1])
        })
        .flat_map(|&k| t.rows[k].tokens.clone())
        .filter(|&k| k != i && level(t, i, k))
        .collect()
    };
    let starts = |t: &Text| -> Vec<usize> {
        let rows = entries(t);
        rows.iter().map(|&k| t.rows[k].tokens.start).collect()
    };
    let (in_x, in_y) = (starts(x), starts(y));
    let entry = |starts: &[usize], i: usize| starts.partition_point(|&start| start <= i);
    let mut apart = Vec::new();
    for (i, &was) in sure.iter().enumerate() {
        let Some(j) = m.a[i].filter(|_| m.a[i] != was && x.tokens[i].says) else {
            continue;
        };
        if moved
            .iter()
            .any(|(ra, rb)| ra.contains(&i) || rb.contains(&j))
        {
            continue;
        }
        // The list of references is in the order they are cited in: only the
        // words of one entry have an order of their own.
        let cited = x.works.contains(&i) && y.works.contains(&j);
        let (of_i, of_j) = (entry(&in_x, i), entry(&in_y, j));
        let near = i.saturating_sub(BESIDE)..(i + BESIDE).min(sure.len());
        let passed = near
            .filter_map(|k| Some((k, trusted(m, k)?)))
            .filter(|(_, l)| l.abs_diff(j) <= BESIDE)
            .filter(|&(k, l)| !cited || entry(&in_x, k) == of_i && entry(&in_y, l) == of_j)
            .any(|(k, l)| matches!((first(x, i, k), first(y, j, l)), (Some(a), Some(b)) if a != b));
        let cells = !cited && !x.prose(x.row[i]) && !y.prose(y.row[j]);
        let elsewhere = || {
            let old: Vec<(usize, usize)> = (beside(x, i).into_iter())
                .filter_map(|k| Some((k, trusted(m, k)?)))
                .collect();
            let new: Vec<usize> = (beside(y, j).into_iter())
                .filter_map(|l| m.b[l].filter(|&k| trusted(m, k).is_some()))
                .collect();
            let another_row = !old.is_empty()
                && !new.is_empty()
                && !old.iter().any(|&(_, l)| level(y, j, l))
                && !new.iter().any(|&k| level(x, i, k));
            let other_side = old
                .iter()
                .filter(|&&(_, l)| level(y, j, l))
                .any(|&(k, l)| (at(x, i)[0] < at(x, k)[0]) != (at(y, j)[0] < at(y, l)[0]));
            // The letters in a drawing stand anywhere. One figure is a result
            // when its row has a name.
            let named = |k: usize| x.word(k).chars().filter(|c| c.is_alphabetic()).count() >= 3;
            let a_result =
                x.word(i).chars().count() > 1 || x.numeric(i) && old.iter().any(|&(k, _)| named(k));
            a_result && (another_row || other_side)
        };
        if passed || cells && elsewhere() {
            apart.push((i, j));
        }
    }
    for (i, j) in apart {
        m.a[i] = None;
        m.b[j] = None;
        m.quiet_a[i] = false;
        m.quiet_b[j] = false;
    }
}

/// A figure's labels and a table's cells have no order to be read in: of one
/// figure, what is on both sides is the same.
fn match_labels(x: &Text, y: &Text, m: &mut Match) {
    let figures = |t: &Text| -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut last: Option<usize> = None;
        for (k, row) in t.rows.iter().enumerate().filter(|(_, r)| r.floating) {
            // Over, under or beside each other on one page, a caption between.
            let on = last.is_some_and(|l| t.rows[l].page == row.page && !row.note);
            if !on {
                out.push(Vec::new());
            }
            last = Some(k);
            if let Some(figure) = out.last_mut() {
                figure.extend(row.tokens.clone());
            }
        }
        out
    };
    // Whole lines of them first, the nearest of those that read the same.
    let lines = |t: &Text, matched: &[Option<usize>]| -> Vec<usize> {
        (0..t.rows.len())
            .filter(|&k| t.rows[k].floating && !t.prose(k) || t.label(k))
            .filter(|&k| t.rows[k].tokens.clone().all(|i| matched[i].is_none()))
            .collect()
    };
    let keys = |t: &Text, k: usize| -> Vec<u32> {
        t.tokens[t.rows[k].tokens.clone()]
            .iter()
            .map(|t| t.key)
            .collect()
    };
    let mut gone: HashMap<Vec<u32>, Vec<usize>> = HashMap::new();
    for k in lines(x, &m.a) {
        gone.entry(keys(x, k)).or_default().push(k);
    }
    for k in lines(y, &m.b) {
        let Some(same) = gone.get_mut(&keys(y, k)) else {
            continue;
        };
        let near = |l: &usize| x.rows[*l].page.abs_diff(y.rows[k].page);
        let Some(at) = (0..same.len()).min_by_key(|&at| near(&same[at])) else {
            continue;
        };
        if near(&same[at]) <= 3 {
            let l = same.remove(at);
            for (i, j) in x.rows[l].tokens.clone().zip(y.rows[k].tokens.clone()) {
                m.pair(i, j);
            }
        }
    }
    let (old, new) = (figures(x), figures(y));
    let bags: Vec<HashMap<u32, usize>> = old
        .iter()
        .map(|figure| {
            let mut bag = HashMap::new();
            for &i in figure {
                *bag.entry(x.tokens[i].key).or_default() += 1;
            }
            bag
        })
        .collect();
    for figure in new {
        let mut bag: HashMap<u32, usize> = HashMap::new();
        for &j in &figure {
            *bag.entry(y.tokens[j].key).or_default() += 1;
        }
        let shared = |of: &HashMap<u32, usize>| -> usize {
            bag.iter()
                .map(|(key, n)| of.get(key).map_or(0, |k| *n.min(k)))
                .sum()
        };
        // The one most like it first: what is on one page here may be on two
        // there.
        let mut like: Vec<(usize, usize)> = (bags.iter().map(shared).enumerate())
            .filter(|&(k, n)| 3 * n >= figure.len().min(old[k].len()) && n > 0)
            .map(|(k, n)| (n, k))
            .collect();
        like.sort_by_key(|&(n, k)| (Reverse(n), k));
        for (_, best) in like.into_iter().take(3) {
            let mut free: HashMap<u32, Vec<usize>> = HashMap::new();
            for &i in old[best].iter().rev() {
                if m.a[i].is_none() && !x.prose(x.row[i]) {
                    free.entry(x.tokens[i].key).or_default().push(i);
                }
            }
            for &j in &figure {
                if m.b[j].is_none() && !y.prose(y.row[j]) {
                    if let Some(i) = free.get_mut(&y.tokens[j].key).and_then(Vec::pop) {
                        m.pair(i, j);
                    }
                }
            }
        }
    }
}

/// Large brackets that one file has no text for: those of the other are no
/// news. Only when none of them, or next to none, is in both.
fn hush_tall_brackets(x: &Text, y: &Text, m: &mut Match) {
    let tall = |t: &Text| -> Vec<usize> {
        let width = |i: usize| {
            let at = t.doc.words[t.tokens[i].words.start].at;
            at[2] - at[0]
        };
        let all: Vec<usize> = (0..t.tokens.len())
            .filter(|&i| t.is(i, "()[]{}\u{27e8}\u{27e9}\u{3008}\u{3009}"))
            .collect();
        let mut widths: HashMap<&str, Vec<f32>> = HashMap::new();
        for &i in &all {
            widths.entry(t.word(i)).or_default().push(width(i));
        }
        for widths in widths.values_mut() {
            widths.sort_by(f32::total_cmp);
        }
        all.into_iter()
            .filter(|&i| {
                let widths = &widths[t.word(i)];
                width(i) > 1.12 * widths[widths.len() / 2]
            })
            .collect()
    };
    let missing = |t: &Text, this: &[Option<usize>]| -> Vec<usize> {
        let tall = tall(t);
        let alone: Vec<usize> = tall
            .iter()
            .copied()
            .filter(|&i| this[i].is_none())
            .collect();
        if alone.len() >= 6 && 10 * alone.len() >= 7 * tall.len() {
            alone
        } else {
            Vec::new()
        }
    };
    for i in missing(x, &m.a) {
        m.quiet_a[i] = true;
    }
    for j in missing(y, &m.b) {
        m.quiet_b[j] = true;
    }
}

/// The mark of a footnote set against the word or the number before it is
/// read as the end of that: "504" is 50 with the fourth footnote.
fn hush_glued_marks(x: &Text, y: &Text, marks: [&Marks; 2], m: &mut Match) {
    let split = |t: &Text, marks: &Marks, i: usize| -> Vec<(String, u32)> {
        let (word, page) = (t.word(i), t.rows[t.row[i]].page);
        (1..=2)
            .filter(|n| word.len() > *n && word.is_char_boundary(word.len() - n))
            .filter_map(|n| {
                let (rest, mark) = word.split_at(word.len() - n);
                Some((rest.to_string(), *marks.get(&(page, mark.to_string()))?))
            })
            .collect()
    };
    for edit in m.edits() {
        if edit.a.len() != edit.b.len() || edit.a.len() > 9 {
            continue;
        }
        for (i, j) in edit.a.zip(edit.b) {
            let of = split(y, marks[1], j);
            if split(x, marks[0], i).iter().any(|s| of.contains(s)) {
                m.pair(i, j);
            }
        }
    }
}

/// Which footnote a mark is of, by its page.
type Marks = HashMap<(u32, String), u32>;

const NUMBERED: &[&str] = &[
    "theorem",
    "lemma",
    "proposition",
    "corollary",
    "definition",
    "remark",
    "example",
    "assumption",
    "claim",
    "conjecture",
    "algorithm",
    "figure",
    "table",
    "section",
    "chapter",
    "appendix",
    "equation",
    "step",
    "exercise",
    "problem",
    "condition",
    "case",
    "listing",
    "line",
    "fact",
    "observation",
    "page",
    "part",
    "item",
    "note",
    "footnote",
    "property",
    "hypothesis",
];

/// What the number at `i` counts, and whether it is where the thing itself
/// is rather than a mention of it.
fn counts(t: &Text, i: usize) -> Option<(String, bool)> {
    // "Figure B.2", "B.2 Proofs": what is counted is in the appendix B.
    let lettered = (i >= 2 && t.is(i - 1, "."))
        .then(|| t.word(i - 2))
        .filter(|w| w.len() == 1 && w.starts_with(|c: char| c.is_ascii_uppercase()));
    let Some(letter) = lettered else {
        return counts_from(t, i, i);
    };
    let (mut kind, defines) = counts_from(t, i, i - 2)?;
    if kind == "appendix" {
        kind = "section".into();
    }
    Some((format!("{kind} {letter}"), defines))
}

/// The same of a number that begins at `head`.
fn counts_from(t: &Text, i: usize, head: usize) -> Option<(String, bool)> {
    let word = t.word(i);
    if t.tokens[i].words.len() != 1 || !word.chars().all(|c| c.is_ascii_digit() || ".,".contains(c))
    {
        return None;
    }
    let row = &t.rows[t.row[i]];
    let after = |k: usize| (i + k < t.tokens.len()).then(|| i + k);
    let capital = |k: usize| after(k).is_some_and(|j| t.word(j).starts_with(char::is_uppercase));
    // "Theorems 3 and 4", "Eqs. (3)-(5)"
    let mut back = head;
    while back > 0 && i - back < 10 {
        back -= 1;
        let w = t.word(back);
        if w.chars().all(char::is_alphabetic) && w != "and" && w != "to" && w != "or" {
            let name = w.to_lowercase();
            // Of a work that is cited: they do not shift with this text.
            if ["p", "pp", "pages"].contains(&name.as_str()) {
                return None;
            }
            let name = match name.trim_end_matches('s') {
                "fig" => "figure",
                "sec" => "section",
                "eq" | "eqn" => "equation",
                "thm" => "theorem",
                "lem" => "lemma",
                "prop" => "proposition",
                "cor" => "corollary",
                "def" => "definition",
                "tab" => "table",
                "app" => "appendix",
                "alg" => "algorithm",
                "lemma" => "lemma",
                "corollarie" => "corollary",
                "propertie" => "property",
                "appendice" => "appendix",
                "hypothesi" => "hypothesis",
                other => other,
            };
            if NUMBERED.contains(&name) {
                let defines = t.starts_row(back)
                    && (back + 1 == head || back + 2 == head && t.is(back + 1, "."))
                    && after(1).is_some_and(|j| t.is(j, ".:(") || capital(1));
                return Some((name.into(), defines));
            }
            break;
        }
        if !w
            .chars()
            .all(|c| c.is_ascii_digit() || "-.,()\u{2013}".contains(c))
            && w != "and"
            && w != "to"
            && w != "or"
        {
            break;
        }
    }
    // "[3, 12]"
    let listed = |j: &usize| {
        t.word(*j)
            .chars()
            .all(|c| c.is_ascii_digit() || "-,.;\u{2013}".contains(c))
    };
    let open = (0..i).rev().take(16).find(|j| !listed(j));
    let close = (i + 1..t.tokens.len()).take(16).find(|j| !listed(j));
    if let (Some(open), Some(close)) = (open, close) {
        if t.is(open, "[") && t.is(close, "]") {
            return Some(("cite".into(), t.starts_row(open)));
        }
        if t.is(open, "(") && t.is(close, ")") && close - open == 2 {
            return Some(("equation".into(), row.display || t.ends_row(close)));
        }
    }
    // A line of the table of contents: "3 Method . . . . 7"
    if t.ends_row(i) && !t.starts_row(i) {
        let before = t.doc.words[t.tokens[i - 1].words.start].at;
        let far = t.doc.words[t.tokens[i].words.start].at[0] - before[2] > 1.5 * t.body;
        let start = t.tokens[i].words.start;
        let leaders = start - t.tokens[i - 1].words.end >= LEADERS;
        if leaders || (far && in_contents(t, i)) {
            return Some(("page".into(), true));
        }
    }
    let few = word.split('.').next().is_some_and(|n| n.len() <= 2);
    if t.starts_row(head) && few {
        let first = row.tokens.start;
        let settled = first == 0 || t.is(first - 1, ".?!:;") || t.opens(t.row[i]);
        if settled && head < i && capital(1 + usize::from(after(1).is_some_and(|j| t.is(j, ".")))) {
            return Some(("section".into(), true));
        }
        if settled && after(1).is_some_and(|j| t.is(j, ".)")) {
            return Some(("list".into(), true));
        }
        if settled && capital(1) && (row.at[2] < row.edges[1] - t.body || in_contents(t, i)) {
            return Some(("section".into(), true));
        }
    }
    None
}

fn in_contents(t: &Text, i: usize) -> bool {
    let page = t.rows[t.row[i]].page;
    t.rows[..t.row[i]]
        .iter()
        .rev()
        .take_while(|r| r.page + 1 >= page)
        .any(|r| {
            (1..=3).contains(&r.tokens.len())
                && t.text(r.tokens.clone())
                    .to_lowercase()
                    .ends_with("contents")
        })
}

/// Pair up numbers that only count differently now.
///
/// "Theorem 3" may become "Theorem 4" because a theorem was put before it,
/// or because the author meant another one. The first is true of everything
/// that names it, the theorem itself included.
fn renumber(x: &Text, y: &Text, m: &mut Match) {
    let mut seen: HashMap<(String, String), HashMap<String, (usize, bool)>> = HashMap::new();
    let mut candidates = Vec::new();
    let mut note = |i: usize, j: usize, kind: String, defines: bool| -> bool {
        let (old, new): (Vec<_>, Vec<_>) = (
            x.word(i).split(',').map(String::from).collect(),
            y.word(j).split(',').map(String::from).collect(),
        );
        if old.len() != new.len() || (kind != "cite" && old.len() != 1) {
            return false;
        }
        for (old, new) in old.into_iter().zip(new) {
            let entry = seen
                .entry((kind.clone(), old))
                .or_default()
                .entry(new)
                .or_default();
            entry.0 += 1;
            entry.1 |= defines;
        }
        true
    };
    for (i, j) in m.a.iter().enumerate().filter_map(|(i, j)| Some((i, (*j)?))) {
        if let Some((kind, defines)) = counts(x, i) {
            note(i, j, kind, defines);
        }
    }
    for edit in m.edits() {
        let (n, k) = (edit.a.len(), edit.b.len());
        // Of one as long as the other, every word; else the ends, where a
        // number is next to something put in or taken out.
        let pairs: Vec<(usize, usize)> = match n.min(k) {
            0 => continue,
            least if n == k && least <= 9 => edit.a.zip(edit.b).collect(),
            1 if edit.a.len() == 1 && !x.starts_row(edit.a.start) => {
                vec![(edit.a.start, edit.b.start)]
            }
            1 => vec![(edit.a.end - 1, edit.b.end - 1)],
            _ => vec![
                (edit.a.start, edit.b.start),
                (edit.a.end - 1, edit.b.end - 1),
            ],
        };
        // "[3, 4]" may change whole, with the comma the same.
        for (i, j) in pairs {
            let known = !x.tokens[i].names.is_empty() && !y.tokens[j].names.is_empty();
            if known || x.tokens[i].key == y.tokens[j].key {
                continue;
            }
            let (Some((kind, d1)), Some((other, d2))) = (counts(x, i), counts(y, j)) else {
                continue;
            };
            if kind == other && note(i, j, kind.clone(), d1 && d2) {
                candidates.push((i, j, kind));
            }
        }
    }
    for (i, j, kind) in candidates {
        let only = x
            .word(i)
            .split(',')
            .zip(y.word(j).split(','))
            .all(|(old, new)| {
                let all = &seen[&(kind.clone(), old.to_string())];
                let (n, defined) = all[new];
                let most = all.iter().all(|(other, seen)| other == new || seen.0 < n);
                old == new || kind == "page" || most && (n > 1 || defined)
            });
        if only {
            m.pair(i, j);
        }
    }
}

/// A display is one thing: changed in part, it is changed.
fn whole_displays(x: &Text, y: &Text, m: &mut Match) {
    loop {
        let mut more = false;
        let mut spread = |t: &Text,
                          this: &mut Vec<Option<usize>>,
                          other: &mut Vec<Option<usize>>,
                          quiet: &[bool]| {
            for row in t.rows.iter().filter(|r| r.display) {
                let r = row.tokens.clone();
                let dirty = r.clone().any(|i| this[i].is_none() && !quiet[i]);
                if !dirty {
                    continue;
                }
                for i in r {
                    if let Some(j) = this[i].take() {
                        other[j] = None;
                        more = true;
                    }
                }
            }
        };
        spread(y, &mut m.b, &mut m.a, &m.quiet_b);
        spread(x, &mut m.a, &mut m.b, &m.quiet_a);
        if !more {
            break;
        }
    }
}

/// The lines `tokens` are on, with the box of each stretch of them.
fn change_lines(t: &Text, tokens: &[usize], mark: bool) -> Vec<ChangeLine> {
    let mut out: Vec<(usize, ChangeLine)> = Vec::new();
    let line = |row: usize| ChangeLine {
        page: t.rows[row].page,
        at: full_width(&t.rows[row]),
        words: Vec::new(),
    };
    let mut before: Option<usize> = None;
    for &i in tokens {
        let row = t.row[i];
        match out.last().map(|(r, _)| *r) {
            Some(last) if last == row => {}
            // The line between two changed ones belongs with them.
            Some(last) if last + 2 == row && t.rows[last + 1].page == t.rows[row].page => {
                out.push((last + 1, line(last + 1)));
                out.push((row, line(row)));
            }
            _ => out.push((row, line(row))),
        }
        if !mark {
            continue;
        }
        let Some((_, at)) = out.last_mut() else {
            continue;
        };
        let words = &t.doc.words[t.tokens[i].words.clone()];
        let mut on = words[0].line;
        for (k, word) in words.iter().enumerate() {
            let joined = word.line == on && (k > 0 || before.is_some_and(|b| b + 1 == i));
            on = word.line;
            match at.words.last_mut() {
                Some(last) if joined && word.at[0] >= last[0] => *last = union(*last, word.at),
                _ => at.words.push(word.at),
            }
        }
        before = Some(i).filter(|&i| i + 1 < t.row.len() && t.row[i + 1] == row);
    }
    out.into_iter().map(|(_, line)| line).collect()
}

fn full_width(row: &Row) -> Box4 {
    [
        row.column[0].min(row.at[0]),
        row.at[1],
        row.column[1].max(row.at[2]),
        row.at[3],
    ]
}

/// Edits that make one change: they share a line, on either side.
struct Group {
    at: usize,
    a: Vec<usize>,
    b: Vec<usize>,
    /// The line of the new text it is at, and the last one it is on.
    first_row: usize,
    last_row: usize,
}

fn group(x: &Text, y: &Text, edits: Vec<Edit>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for edit in edits {
        let first_row = if edit.b.is_empty() {
            removal_row(x, y, &edit)
        } else {
            y.row[edit.b.start]
        };
        let last_row = edit
            .b
            .clone()
            .last()
            .map_or(first_row, |j| y.row[j].max(first_row));
        let shares = out.last().is_some_and(|g| {
            let old = match (g.a.last(), edit.a.clone().next()) {
                (Some(&p), Some(q)) => x.row[p] == x.row[q],
                _ => false,
            };
            old || g.last_row == first_row
        });
        match out.last_mut() {
            Some(g) if shares => {
                g.a.extend(edit.a);
                g.b.extend(edit.b);
                g.last_row = g.last_row.max(last_row);
            }
            _ => out.push(Group {
                at: edit.at,
                a: edit.a.collect(),
                b: edit.b.collect(),
                first_row,
                last_row,
            }),
        }
    }
    out
}

/// Longer than this many lines, a rewritten stretch is told by paragraph.
const LONG: usize = 12;

/// A long stretch that was rewritten is told paragraph by paragraph, as far
/// as they can be told to be the same ones; what is between those is one
/// change.
fn by_paragraph(x: &Text, y: &Text, g: Group) -> Vec<Group> {
    let lines = |t: &Text, of: &[usize]| match (of.first(), of.last()) {
        (Some(&i), Some(&j)) => t.row[j].abs_diff(t.row[i]) + 1,
        _ => 0,
    };
    let (n, k) = (lines(x, &g.a), lines(y, &g.b));
    if n == 0 || k == 0 || n.max(k) <= LONG {
        return vec![g];
    }
    let paragraphs = |t: &Text, of: &[usize]| -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        for &i in of {
            let begins = t.starts_row(i) && t.prose(t.row[i]) && t.opens(t.row[i]);
            match out.last_mut() {
                Some(last) if !begins => last.push(i),
                _ => out.push(vec![i]),
            }
        }
        out
    };
    let (old, new) = (paragraphs(x, &g.a), paragraphs(y, &g.b));
    let words = |t: &Text, of: &[usize]| -> HashSet<u32> {
        let long = of.iter().filter(|&&i| t.word(i).chars().count() > 3);
        long.map(|&i| t.tokens[i].key).collect()
    };
    let in_new: Vec<HashSet<u32>> = new.iter().map(|p| words(y, p)).collect();
    // The most alike, in order.
    let w = new.len() + 1;
    let mut best = vec![0.0_f32; (old.len() + 1) * w];
    let mut like = vec![0.0_f32; (old.len() + 1) * w];
    for (i, p) in old.iter().enumerate() {
        let p = words(x, p);
        for (j, q) in in_new.iter().enumerate() {
            let at = (i + 1) * w + j + 1;
            let both = p.intersection(q).count();
            let alike = 2.0 * both as f32 / (p.len() + q.len()).max(1) as f32;
            if both >= 4 && alike >= 0.3 {
                like[at] = best[at - w - 1] + alike;
            }
            best[at] = best[at - w].max(best[at - 1]).max(like[at]);
        }
    }
    let (mut i, mut j) = (old.len(), new.len());
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        let at = i * w + j;
        if best[at] == best[at - w] {
            i -= 1;
        } else if best[at] == best[at - 1] {
            j -= 1;
        } else {
            (i, j) = (i - 1, j - 1);
            pairs.push((i, j));
        }
    }
    pairs.reverse();
    let mut out: Vec<Group> = Vec::new();
    let mut put = |a: Vec<usize>, b: Vec<usize>| {
        if a.is_empty() && b.is_empty() {
            return;
        }
        let (at, first_row) = match (b.first(), out.last()) {
            (Some(&j), _) => (j, y.row[j]),
            (_, Some(before)) => (
                before.b.last().map_or(before.at, |j| j + 1),
                before.last_row,
            ),
            _ => (g.at, g.first_row),
        };
        let last_row = b.last().map_or(first_row, |&j| y.row[j].max(first_row));
        out.push(Group {
            at,
            a,
            b,
            first_row,
            last_row,
        });
    };
    let (mut i, mut j) = (0, 0);
    for (p, q) in pairs {
        put(old[i..p].concat(), new[j..q].concat());
        put(old[p].clone(), new[q].clone());
        (i, j) = (p + 1, q + 1);
    }
    put(old[i..].concat(), new[j..].concat());
    out
}

/// The line something was removed at.
fn removal_row(x: &Text, y: &Text, edit: &Edit) -> usize {
    let last = y.rows.len().saturating_sub(1);
    let next = y.row.get(edit.at).copied().unwrap_or(last);
    let Some(before) = edit.at.checked_sub(1).map(|j| y.row[j]) else {
        return next;
    };
    let began = x.row[edit.a.start];
    let opened = x.starts_row(edit.a.start) && x.opens(began);
    if opened {
        next
    } else {
        before
    }
}

fn span(tokens: &[usize]) -> Range<usize> {
    match (tokens.first(), tokens.last()) {
        (Some(&a), Some(&b)) => a..b + 1,
        _ => 0..0,
    }
}

fn too_little_text(doc: &DocText) -> bool {
    // A stamp on every scanned page is not the document's text.
    let words = doc.words.iter().filter(|w| w.alphabetic()).count();
    words == 0 || (doc.sizes.len() > 1 && words < 8 * doc.sizes.len())
}

/// Each line as it is compared, for tracing one.
#[cfg(test)]
pub(crate) fn rows_of(doc: &DocText) -> Vec<String> {
    let t = Text::new(doc, &mut HashMap::new());
    t.rows
        .iter()
        .map(|r| {
            format!(
                "p{} {:.0},{:.0}-{:.0},{:.0}{} {}",
                r.page + 1,
                r.at[0],
                r.at[1],
                r.at[2],
                r.at[3],
                match (r.display, r.floating) {
                    (true, _) => " display",
                    (_, true) if r.note => " floating note",
                    (_, true) => " floating",
                    _ => "",
                },
                t.text(r.tokens.clone())
            )
        })
        .collect()
}

pub fn compare(old: &DocText, new: &DocText) -> Comparison {
    let mut out = Comparison::default();
    for (doc, side) in [(old, Side::Old), (new, Side::New)] {
        if too_little_text(doc) {
            out.no_text.push(side);
        }
    }
    if !out.no_text.is_empty() {
        return out;
    }
    let mut keys = HashMap::new();
    let (mut x, mut y) = (Text::new(old, &mut keys), Text::new(new, &mut keys));
    let [old_marks, new_marks] = name_things(&mut x, &mut y, &mut keys);
    let (x, y) = (&x, &y);
    let a: Vec<u32> = x.tokens.iter().map(|t| t.key).collect();
    let b: Vec<u32> = y.tokens.iter().map(|t| t.key).collect();
    let m = &mut Match {
        a: vec![None; a.len()],
        b: vec![None; b.len()],
        quiet_a: vec![false; a.len()],
        quiet_b: vec![false; b.len()],
    };
    align(x, y, &a, &b, (0..a.len(), 0..b.len()), m);
    hush_spelling(x, m, y);
    slide(x, &a, &mut m.a, &mut m.b);
    slide(y, &b, &mut m.b, &mut m.a);
    renumber(x, y, m);
    join_rewritten(x, m, y);
    slide(x, &a, &mut m.a, &mut m.b);
    slide(y, &b, &mut m.b, &mut m.a);
    let seen: HashSet<Edit> = m.edits().into_iter().collect();
    let sure = m.a.clone();
    let mut moved = find_moved(x, y, &a, &b, m);
    hush_small_notes(x, &a, y, &b, m);
    // With what moved out of the way, some halves have met.
    for edit in m.edits().into_iter().filter(|e| !seen.contains(e)) {
        if !edit.a.is_empty() && !edit.b.is_empty() && edit.a.len() * edit.b.len() <= GAP {
            word_by_word(x, y, &a, &b, edit.a, edit.b, m);
        }
    }
    renumber(x, y, m);
    hush_spelling(x, m, y);
    slide(x, &a, &mut m.a, &mut m.b);
    slide(y, &b, &mut m.b, &mut m.a);
    settle_lists(x, y, m);
    match_labels(x, y, m);
    hush_tall_brackets(x, y, m);
    hush_glued_marks(x, y, [&old_marks, &new_marks], m);
    hush_spelling(x, m, y);
    whole_displays(x, y, m);
    hush_spelling(x, m, y);
    moved.retain(|(ra, rb)| !kept_its_place(x, ra, y, rb, m));
    tell_traded(x, y, &sure, &moved, m);
    // The same words in the same place after all.
    hush_spelling(x, m, y);
    #[cfg(test)]
    if std::env::var("AUDIT_QUIET").is_ok() {
        let ctx = |t: &Text, i: usize, n: usize| {
            t.text(i.saturating_sub(4)..(i + n + 4).min(t.tokens.len()))
                .replace('\n', " ")
        };
        let page = |t: &Text, i: usize| t.rows[t.row[i]].page + 1;
        for (i, j) in m.a.iter().enumerate().filter_map(|(i, j)| Some((i, (*j)?))) {
            let (u, v) = (x.word(i), y.word(j));
            if key_text(&x.doc.words[x.tokens[i].words.clone()])
                != key_text(&y.doc.words[y.tokens[j].words.clone()])
            {
                println!(
                    "AQ pair p{} {u} => {v} | {} | {}",
                    page(x, i),
                    ctx(x, i, 1),
                    ctx(y, j, 1)
                );
            }
        }
        let quiet = |t: &Text, q: &[bool], this: &[Option<usize>], side: &str| {
            let mut i = 0;
            while i < q.len() {
                let from = i;
                while i < q.len() && q[i] && this[i].is_none() {
                    i += 1;
                }
                if i > from {
                    println!(
                        "AQ quiet {side} p{} {} | {}",
                        page(t, from),
                        t.text(from..i),
                        ctx(t, from, i - from)
                    );
                } else {
                    i += 1;
                }
            }
        };
        quiet(x, &m.quiet_a, &m.a, "old");
        quiet(y, &m.quiet_b, &m.b, "new");
        let mut i = 0;
        while i < sure.len() {
            let from = i;
            while i < sure.len()
                && m.a[i].is_some()
                && m.a[i] != sure[i]
                && (i == from || m.a[i] == m.a[i - 1].map(|j| j + 1))
            {
                i += 1;
            }
            if i > from {
                let j = m.a[from].unwrap_or(0);
                let inside = moved.iter().any(|(ra, _)| ra.contains(&from));
                if !inside && a[from..i] == b[j..j + i - from] {
                    println!(
                        "AQ place p{}->p{} {} | {} | {}",
                        page(x, from),
                        page(y, j),
                        x.text(from..i),
                        ctx(x, from, i - from),
                        ctx(y, j, i - from)
                    );
                }
            } else {
                i += 1;
            }
        }
    }

    let mut found: Vec<((usize, usize), DocChange)> = Vec::new();
    let groups = group(x, y, m.edits());
    for g in groups.into_iter().flat_map(|g| by_paragraph(x, y, g)) {
        let says = |t: &Text, tokens: &[usize]| tokens.iter().any(|&i| t.tokens[i].says);
        let within = |j: usize| moved.iter().any(|(_, rb)| j >= rb.start && j <= rb.end);
        // Punctuation left over where a passage was taken out or put in.
        if !says(x, &g.a) && !says(y, &g.b) && g.a.len() + g.b.len() <= 2 && within(g.at) {
            continue;
        }
        let kind = match (g.a.is_empty(), g.b.is_empty()) {
            (true, _) => ChangeKind::Added,
            (_, true) => ChangeKind::Removed,
            _ => ChangeKind::Changed,
        };
        let broken = g.b.windows(2).any(|p| {
            p[0] + 1 == p[1] && y.is(p[0], "?") && y.is(p[1], "?") && y.row[p[0]] == y.row[p[1]]
        });
        let row = &y.rows[g.first_row];
        found.push((
            (y.place(g.first_row), g.at),
            DocChange {
                kind,
                page: row.page,
                at: full_width(row),
                new_lines: change_lines(y, &g.b, true),
                old_lines: change_lines(x, &g.a, true),
                new_text: y.text(span(&g.b)),
                old_text: x.text(span(&g.a)),
                broken,
            },
        ));
    }
    for (ra, rb) in &moved {
        let row = &y.rows[y.row[rb.start]];
        found.push((
            (y.place(y.row[rb.start]), rb.start),
            DocChange {
                kind: ChangeKind::Moved,
                page: row.page,
                at: full_width(row),
                new_lines: change_lines(y, &rb.clone().collect::<Vec<_>>(), false),
                old_lines: change_lines(x, &ra.clone().collect::<Vec<_>>(), false),
                new_text: y.text(rb.clone()),
                old_text: x.text(ra.clone()),
                broken: false,
            },
        ));
    }
    found.sort_by_key(|(at, _)| *at);
    out.changes = found.into_iter().map(|(_, change)| change).collect();
    out.renumbered = (m.a.iter().enumerate())
        .filter(|(i, j)| {
            j.is_some_and(|j| {
                let named = !x.tokens[*i].names.is_empty();
                a[*i] != b[j] || named && x.word(*i) != y.word(j)
            })
        })
        .count() as u32;
    out
}

#[cfg(test)]
mod tests {
    use super::super::doctext::tests::page;
    use super::super::types::TextRun;
    use super::*;

    fn doc(pages: &[&[&str]]) -> DocText {
        let pages: Vec<_> = pages
            .iter()
            .enumerate()
            .map(|(i, lines)| page(i as u32, lines))
            .collect();
        DocText::build(&pages)
    }

    /// Kind, old text and new text of each change.
    fn told(old: &DocText, new: &DocText) -> Vec<(ChangeKind, String, String)> {
        compare(old, new)
            .changes
            .into_iter()
            .map(|c| (c.kind, c.old_text, c.new_text))
            .collect()
    }

    const ONE: &[&str] = &[
        "We repeat each comparison a fixed number of times.",
        "The majority of the answers is then followed down.",
        "Nothing later in the search can bring it back here.",
        "",
        "The cost of this grows quickly as the noise goes up.",
        "For moderate noise it stays within a small factor.",
    ];

    #[test]
    fn where_lines_and_pages_break_is_not_a_change() {
        let old = doc(&[ONE]);
        assert!(told(&old, &old).is_empty());
        let new = doc(&[
            &[
                "We repeat each compar-",
                "ison a fixed number of times. The majority of the",
                "answers is then followed down. Nothing later in",
            ],
            &[
                "the search can bring it back here.",
                "",
                "The cost of this grows quickly as the noise goes up.",
                "For moderate noise it stays within a small factor.",
            ],
        ]);
        assert!(told(&old, &new).is_empty());
        assert!(told(&new, &old).is_empty());
    }

    #[test]
    fn edits_are_told_whole_and_apart() {
        let old = doc(&[ONE]);
        let mut lines = ONE.to_vec();
        lines[0] = "We repeat each comparison until one answer leads.";
        lines[5] = "For moderate noise it stays within a large factor.";
        let new = doc(&[&lines]);
        assert_eq!(
            told(&old, &new),
            [
                (
                    ChangeKind::Changed,
                    "a fixed number of times".into(),
                    "until one answer leads".into()
                ),
                (ChangeKind::Changed, "small".into(), "large".into()),
            ]
        );
        let change = &compare(&old, &new).changes[1];
        assert_eq!(change.new_lines.len(), 1);
        assert_eq!(change.new_lines[0].at[0], 0.0, "the whole column");
        assert_eq!(change.new_lines[0].words.len(), 1);
    }

    #[test]
    fn a_sentence_comes_and_goes_as_one() {
        let old = doc(&[ONE]);
        let mut lines = ONE.to_vec();
        lines.insert(2, "The search keeps going. The search is not slow.");
        let new = doc(&[&lines]);
        let added = told(&old, &new);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].0, ChangeKind::Added);
        assert_eq!(
            added[0].2,
            "The search keeps going. The search is not slow."
        );
        let removed = compare(&new, &old).changes;
        assert_eq!(removed[0].kind, ChangeKind::Removed);
        assert!(removed[0].new_lines.is_empty());
        assert_eq!(removed[0].old_lines.len(), 1);
    }

    #[test]
    fn a_passage_put_elsewhere_has_moved() {
        let old = doc(&[ONE]);
        let new = doc(&[&[ONE[4], ONE[5], "", ONE[0], ONE[1], ONE[2]]]);
        let told = told(&old, &new);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].0, ChangeKind::Moved);
        assert_eq!(told[0].1, told[0].2);
    }

    #[test]
    fn renumbering_is_counted_and_a_new_target_is_told() {
        let old = doc(&[&[
            "Theorem 3. The search finds the target in time.",
            "By Theorem 3 and by Lemma 2 the claim follows here.",
            "Lemma 2. A lucky run of answers stops early on.",
        ]]);
        let shifted = doc(&[&[
            "Theorem 4. The search finds the target in time.",
            "By Theorem 4 and by Lemma 2 the claim follows here.",
            "Lemma 2. A lucky run of answers stops early on.",
        ]]);
        let out = compare(&old, &shifted);
        assert!(out.changes.is_empty());
        assert_eq!(out.renumbered, 2);
        let retargeted = doc(&[&[
            "Theorem 3. The search finds the target in time.",
            "By Theorem 3 and by Lemma 1 the claim follows here.",
            "Lemma 2. A lucky run of answers stops early on.",
        ]]);
        assert_eq!(told(&old, &retargeted).len(), 1);
        let broken = doc(&[&[
            "Theorem 3. The search finds the target in time.",
            "By Theorem 3 and by Lemma ?? the claim follows here.",
            "Lemma 2. A lucky run of answers stops early on.",
        ]]);
        assert!(compare(&old, &broken).changes[0].broken);
    }

    /// Runs at places of their own: text, x, and how far down the page.
    fn placed(page: u32, runs: &[(&str, f32, f32)]) -> crate::engine::doctext::PageText {
        let runs = runs
            .iter()
            .enumerate()
            .map(|(i, (text, x, y))| TextRun {
                text: (*text).to_string(),
                start: i as u32 * 1000,
                x: *x,
                y: 782.0 - y,
                w: text.chars().count() as f32 * 5.0,
                h: 10.0,
                edges: Vec::new(),
                math: Vec::new(),
            })
            .collect();
        crate::engine::doctext::PageText::new(page, [612.0, 792.0], runs)
    }

    /// Lines of made-up prose, each as long as the column.
    fn prose(from: usize, n: usize) -> Vec<String> {
        const WORDS: [&str; 16] = [
            "amber", "birch", "cedar", "delta", "ember", "flint", "grove", "heron", "inlet",
            "jetty", "knoll", "larch", "maple", "north", "otter", "pearl",
        ];
        (from..from + n)
            .map(|k| {
                let words: Vec<&str> = (0..15)
                    .map(|i| WORDS[(k * 7 + i * (k % 5 + 1) + k / 5) % 16])
                    .collect();
                words.join(" ")
            })
            .collect()
    }

    #[test]
    fn a_word_is_not_joined_to_a_footnote_or_a_label() {
        let paper = |early: bool| {
            let body = prose(0, 20);
            let mut lines: Vec<(&str, f32, f32)> = Vec::new();
            let mut y = 80.0;
            for (k, line) in body.iter().enumerate() {
                lines.push((line, 72.0, y));
                y += 14.0;
                if k == 9 {
                    let (one, two) = (
                        "every one of these words says that it is quite seem\u{2}",
                        "ingly simple to read them all in the order they are in here",
                    );
                    lines.push((one, 72.0, y));
                    y += 14.0;
                    if early {
                        for (n, label) in ["50", "Food", "R18", "0.5 x", "60"].iter().enumerate() {
                            lines.push((label, 250.0 + 12.0 * n as f32, y));
                            y += 14.0;
                        }
                    }
                    lines.push((two, 72.0, y));
                    y += 14.0;
                }
            }
            if !early {
                for (n, label) in ["50", "Food", "R18", "0.5 x", "60"].iter().enumerate() {
                    lines.push((label, 250.0 + 12.0 * n as f32, y));
                    y += 14.0;
                }
            }
            DocText::build(&[placed(0, &lines)])
        };
        assert_eq!(told(&paper(true), &paper(false)), vec![]);
    }

    /// A paper with a list of `works`, each cited as `text` says: `{n}` is
    /// the number of the work that begins with the letter n.
    fn citing(text: &[&str], works: &[&str]) -> DocText {
        let number = |c: char| 1 + works.iter().position(|w| w.starts_with(c)).expect("a work");
        let mut lines: Vec<String> = prose(0, 6);
        for line in text {
            let mut line = (*line).to_string();
            while let Some(at) = line.find('{') {
                let c = line[at + 1..].chars().next().expect("a letter");
                line.replace_range(at..at + 3, &number(c).to_string());
            }
            lines.push(line);
        }
        lines.push("References".into());
        lines.extend(
            works
                .iter()
                .enumerate()
                .map(|(i, w)| format!("[{}] {w}", i + 1)),
        );
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        doc(&[&lines])
    }

    const WORKS: [&str; 6] = [
        "Adler and Brook. Walking on sand in winter. Journal of Dunes, 2001.",
        "Cole. Counting birds from a moving train. Field Notes, 1998.",
        "Dunn and Price. Why bread rises twice. Kitchen Letters, 2010.",
        "Eames. Lighthouses of the northern coast. Harbour Press, 1987.",
        "Frost and Gale. Mending nets by hand. Annals of Rope, 2005.",
        "Hale. On the sound of old bells. Tower Review, 1975.",
    ];

    #[test]
    fn a_citation_is_the_work_it_names() {
        let text = [
            "as shown before [{A}] and again [{C}, {E}]",
            "since [{H}] holds",
        ];
        let old = citing(&text, &WORKS);
        // One more work, the rest in another order, and one edited.
        let mut works = WORKS.to_vec();
        works.insert(1, "Birch. Notes on a quiet river. Water Papers, 1990.");
        works.swap(3, 5);
        works[2] = "Cole. Counting birds from a moving train. Bird Quarterly, 1999.";
        let out = told(&old, &citing(&text, &works));
        assert!(
            out.iter()
                .all(|c| c.2.contains("Birch") || c.2.contains("Quarterly")),
            "{out:?}"
        );
        // The same numbers in another order.
        let turned = [
            "as shown before [{A}] and again [{E}, {C}]",
            "since [{H}] holds",
        ];
        assert_eq!(told(&old, &citing(&turned, &WORKS)), vec![]);
        // Another work, though the rest are renumbered.
        let other = [
            "as shown before [{A}] and again [{C}, {E}]",
            "since [{D}] holds",
        ];
        let out = told(&old, &citing(&other, &works));
        assert!(out.iter().any(|c| c.1 == "6"), "{out:?}");
        // A list that gained one.
        let more = [
            "as shown before [{A}] and again [{C}, {D}, {E}]",
            "since [{H}] holds",
        ];
        let out = told(&old, &citing(&more, &WORKS));
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].2.contains('3') && !out[0].2.contains('4'), "{out:?}");
    }

    #[test]
    fn figures_are_named_by_their_captions() {
        let paper = |more: bool| {
            let mut lines = prose(0, 5);
            if more {
                lines.push("Figure 1: A kettle on a stove, drawn by hand.".into());
            }
            let n = usize::from(more);
            lines.push(format!("as Figure {} shows for the harbour", 1 + n));
            lines.push(format!("Figure {}: The harbour seen from the hill.", 1 + n));
            lines.push(format!("Figure {}: Boats and nets on the beach.", 2 + n));
            lines.extend(prose(9, 3));
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            doc(&[&lines])
        };
        let out = told(&paper(false), &paper(true));
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].2.contains("kettle"), "{out:?}");
    }

    #[test]
    fn lines_read_in_another_order_have_not_moved() {
        // Two columns whose last lines are read after a figure's labels.
        let text = prose(0, 24);
        let paper = |labels: bool| {
            let mut runs: Vec<(&str, f32, f32)> = Vec::new();
            for (k, line) in text.iter().enumerate() {
                runs.push((&line[..line.len() / 2], 72.0, 80.0 + 14.0 * k as f32));
            }
            let at = runs.len() - usize::from(labels) * 4;
            for (n, label) in ["(a)", "X1", "X2", "(b)"].iter().enumerate() {
                runs.insert(
                    at + n,
                    (label, 350.0 + 30.0 * n as f32, 90.0 + 20.0 * n as f32),
                );
            }
            DocText::build(&[placed(0, &runs)])
        };
        assert_eq!(told(&paper(false), &paper(true)), vec![]);
    }

    #[test]
    fn a_long_rewrite_is_told_by_paragraph() {
        let paper = |new: bool| {
            let mut lines: Vec<String> = prose(0, 3);
            for p in 0..3 {
                // A paragraph keeps its own words, in other sentences.
                let own = |i: usize| {
                    format!(
                        "{}{}",
                        ["stone", "cloud", "river"][p],
                        ["fall", "side", "bank", "mill", "ford", "gate", "weir", "path"][i % 8]
                    )
                };
                for k in 0..5 {
                    let words: Vec<String> = (0..8)
                        .map(|i| {
                            if (i + k) % 2 == 0 {
                                own(i + k)
                            } else {
                                format!("{}{k}{i}", if new { "fresh" } else { "stale" })
                                    .replace(char::is_numeric, if new { "er" } else { "ly" })
                            }
                        })
                        .map(|w| if new { w } else { w.to_string() })
                        .collect();
                    let words = if new {
                        words.into_iter().rev().collect::<Vec<_>>()
                    } else {
                        words
                    };
                    lines.push(format!(
                        "{}{}",
                        if k == 0 { "So " } else { "" },
                        words.join(" ")
                    ));
                }
                lines.push("so it ends.".into());
            }
            lines.extend(prose(9, 3));
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            doc(&[&lines])
        };
        let out = compare(&paper(false), &paper(true));
        assert!(out.changes.len() >= 3, "{:?}", out.changes.len());
        assert!(out.changes.iter().all(|c| c.new_lines.len() <= 8));
    }

    #[test]
    fn many_small_edits_take_steps_in_proportion() {
        let steps = |n: usize| {
            let mut seed = 5_u32;
            let mut some = |other: bool| -> Vec<String> {
                (0..n)
                    .map(|_| {
                        let words: Vec<String> = (0..10)
                            .map(|_| {
                                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                let letter = |k: u32| (b'a' + ((seed >> k) % 12) as u8) as char;
                                format!(
                                    "w{}{}",
                                    letter(16),
                                    if other && seed % 7 == 0 { "z" } else { "" }
                                )
                            })
                            .collect();
                        words.join(" ")
                    })
                    .collect()
            };
            let pages = |lines: Vec<String>| {
                let pages: Vec<_> = lines
                    .chunks(45)
                    .enumerate()
                    .map(|(i, c)| page(i as u32, &c.iter().map(String::as_str).collect::<Vec<_>>()))
                    .collect();
                DocText::build(&pages)
            };
            let (old, new) = (pages(some(false)), pages(some(true)));
            STEPS.with(|n| n.set(0));
            compare(&old, &new);
            STEPS.with(std::cell::Cell::get)
        };
        let (small, large) = (steps(200), steps(800));
        assert!(large < 8 * small, "{small} {large}");
    }

    #[test]
    fn labels_drawn_apart_from_their_entries_are_read_with_them() {
        // Every label after every entry, in a column of their own.
        let paper = |works: &[&str], cited: &str| {
            let mut body = prose(0, 6);
            body.push(cited.to_string());
            let labels: Vec<String> = (1..=works.len()).map(|n| format!("[{n}]")).collect();
            let mut runs: Vec<(&str, f32, f32)> = Vec::new();
            for (k, line) in body.iter().enumerate() {
                runs.push((line, 72.0, 80.0 + 14.0 * k as f32));
            }
            let down = |k: usize| 220.0 + 14.0 * k as f32;
            runs.extend(works.iter().enumerate().map(|(k, w)| (*w, 100.0, down(k))));
            runs.extend(
                labels
                    .iter()
                    .enumerate()
                    .map(|(k, l)| (l.as_str(), 72.0, down(k))),
            );
            DocText::build(&[placed(0, &runs)])
        };
        let old = paper(
            &WORKS,
            "this was shown for the bells in [6] and for nets in [5]",
        );
        // One more work before them: the rest are only renumbered.
        let mut works = WORKS.to_vec();
        works.insert(1, "Birch. Notes on a quiet river. Water Papers, 1990.");
        let new = paper(
            &works,
            "this was shown for the bells in [7] and for nets in [6]",
        );
        let out = told(&old, &new);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].2.contains("Birch"), "{out:?}");
        // An entry that holds several works, and gained one.
        let mut works = WORKS.to_vec();
        works[2] =
            "Dunn and Price. Why bread rises twice. Kitchen Letters, 2010; Moss. Salt. 2011.";
        let out = told(
            &old,
            &paper(
                &works,
                "this was shown for the bells in [6] and for nets in [5]",
            ),
        );
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].2.contains("Moss"), "{out:?}");
    }

    #[test]
    fn only_what_passed_other_text_has_moved() {
        let moves = |old: &[String], new: &[String]| {
            let page = |lines: &[String]| {
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                doc(&[&lines])
            };
            told(&page(old), &page(new))
                .into_iter()
                .partition::<Vec<_>, _>(|c| c.0 == ChangeKind::Moved)
        };
        let lines = |names: &str| -> Vec<String> {
            (0..6)
                .map(|k| {
                    (0..9)
                        .map(|i| {
                            format!(
                                "{names}{}",
                                ["ab", "cd", "ef", "gh", "ij", "kl", "mn"]
                                    [(k * 3 + i * (k + 1)) % 7]
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                        + "."
                })
                .collect()
        };
        let (a, b, c) = (lines("stone"), lines("cloud"), lines("river"));
        // A paragraph put after the next two.
        let old = [a.clone(), b.clone(), c.clone()].concat();
        let (moved, _) = moves(&old, &[b.clone(), c.clone(), a.clone()].concat());
        assert!(!moved.is_empty());
        // One in its place whose neighbours were rewritten has not moved,
        // and a word edited in it is told.
        let mut kept = b.clone();
        kept[2] = kept[2].replacen("cloudef", "thunder", 1);
        assert_ne!(kept, b);
        let (moved, rest) = moves(&old, &[lines("field"), kept, lines("meadow")].concat());
        assert_eq!(moved, vec![]);
        assert!(rest.iter().any(|c| c.2.contains("thunder")), "{rest:?}");
    }

    #[test]
    fn words_and_results_that_trade_places_are_told() {
        let swaps = [
            (
                "In every trial the red team beat the blue team by a point.",
                "In every trial the blue team beat the red team by a point.",
            ),
            (
                "Precision was 0.91 and recall was 0.85 on the held out set.",
                "Precision was 0.85 and recall was 0.91 on the held out set.",
            ),
            (
                "The error went from 12 to 47 when the noise was turned up.",
                "The error went from 47 to 12 when the noise was turned up.",
            ),
        ];
        for (was, is) in swaps {
            let mut lines = ONE.to_vec();
            lines.insert(2, was);
            let old = doc(&[&lines]);
            lines[2] = is;
            assert!(!told(&old, &doc(&[&lines])).is_empty(), "{was}");
        }
        let table = |one: &'static str, two: &'static str| {
            let mut lines = ONE.to_vec();
            lines.extend(["", "Table 1: The error of each method on the test set."]);
            lines.extend(["Method Error Time", one, two, "Third 9.1 33"]);
            doc(&[&lines])
        };
        let old = table("First 4.2 18", "Second 7.5 26");
        for (one, two) in [
            ("First 7.5 18", "Second 4.2 26"),
            ("First 18 4.2", "Second 7.5 26"),
            ("Second 4.2 18", "First 7.5 26"),
        ] {
            assert!(!told(&old, &table(one, two)).is_empty(), "{one} / {two}");
        }
        let old = table("First 4 18", "Second 7 26");
        assert!(!told(&old, &table("First 7 18", "Second 4 26")).is_empty());
    }

    #[test]
    fn small_edits_that_change_the_meaning_are_told() {
        let edits = [
            (
                "The slope was -0.5 in the last run of the day.",
                "The slope was 0.5 in the last run of the day.",
            ),
            (
                "The slope was \u{2212}0.5 in the last run of the day.",
                "The slope was 0.5 in the last run of the day.",
            ),
            (
                "We take x - 1 steps before the end of the run.",
                "We take x 1 steps before the end of the run.",
            ),
            (
                "We found this to be true for all of them.",
                "We found this not to be true for all of them.",
            ),
            (
                "The rate is 3.14 for the first of the runs.",
                "The rate is 31.4 for the first of the runs.",
            ),
            (
                "The rate is 1,000 for the first of the runs.",
                "The rate is 1.000 for the first of the runs.",
            ),
            (
                "We show that a < b holds for every one of them.",
                "We show that a > b holds for every one of them.",
            ),
            (
                "We show that a < b holds for every one of them.",
                "We show that a \u{2264} b holds for every one of them.",
            ),
            (
                "The bound is O(n) for the first of the runs.",
                "The bound is o(n) for the first of the runs.",
            ),
            (
                "The gain of 5% was seen in each of the runs.",
                "The gain of 5 was seen in each of the runs.",
            ),
            (
                "We set alpha to 10 and then run it to the end.",
                "We set alpha to 100 and then run it to the end.",
            ),
            (
                "We used 3 seeds for each of the runs we made.",
                "We used 5 seeds for each of the runs we made.",
            ),
            (
                "The set A is open and the rest of it is closed.",
                "The set B is open and the rest of it is closed.",
            ),
            (
                "It took 5-10 steps for the first of the runs.",
                "It took 510 steps for the first of the runs.",
            ),
            (
                "The step was 1e-3 for the first of the runs.",
                "The step was 1e3 for the first of the runs.",
            ),
            (
                "Is it so? We think it is true of all of them.",
                "Is it so. We think it is true of all of them.",
            ),
        ];
        let mut hidden = Vec::new();
        for (was, is) in edits {
            let mut lines = ONE.to_vec();
            lines.insert(2, was);
            let old = doc(&[&lines]);
            lines[2] = is;
            if told(&old, &doc(&[&lines])).is_empty() {
                hidden.push((was, is));
            }
        }
        assert!(hidden.is_empty(), "{hidden:#?}");
    }

    #[test]
    fn a_cited_work_keeps_its_own_figures() {
        let text = [
            "We follow the first of them [1] in all that we do here.",
            "The others [2, 3, 4, 5] differ from it in a few small ways.",
        ];
        let works = [
            "[1] Adler. A tale of rivers. Field Notes, pp. 3733-3742, 2018.",
            "[2] Birch. Notes on a quiet river. Water Papers, 1990.",
            "[3] Cole. The harvest and the moon. Farm Letters, 2001.",
            "[4] Dunn. Why bread rises twice. Kitchen Letters, 2010.",
            "[5] Eames. Lighthouses of the coast. Harbour Press, 1987.",
        ];
        let old = citing(&text, &works);
        for (was, is) in [
            ("2018", "2011"),
            ("3742", "3745"),
            ("tale of rivers", "rivers of tale"),
        ] {
            let first = works[0].replace(was, is);
            let mut works = works.to_vec();
            works[0] = &first;
            assert!(
                !told(&old, &citing(&text, &works)).is_empty(),
                "{was} => {is}"
            );
        }
    }

    #[test]
    fn a_side_without_text_is_said() {
        let out = compare(&doc(&[&[]]), &doc(&[ONE]));
        assert_eq!(out.no_text, [Side::Old]);
        assert!(out.changes.is_empty());
    }
}
