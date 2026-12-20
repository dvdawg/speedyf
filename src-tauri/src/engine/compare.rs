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
use std::collections::{BTreeMap, HashMap};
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
/// The most agreeing words between two edits that are still one edit.
const BETWEEN: usize = 6;
const TEXT_CAP: usize = 600;
/// Dots in a row that are not an ellipsis.
const LEADERS: usize = 5;

/// A word as it is compared: the parts of a hyphenated one are together.
struct Token {
    key: u32,
    words: Range<usize>,
    /// Letters or digits.
    says: bool,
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
}

fn key_text(words: &[Word]) -> String {
    words
        .iter()
        .flat_map(|w| w.text.nfkc())
        .filter(|c| !hyphen(*c))
        .collect()
}

fn hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{ad}' | '\u{2010}' | '\u{2011}')
}

fn is_hyphen(word: &Word) -> bool {
    word.text.chars().all(hyphen)
}

impl<'a> Text<'a> {
    fn new(doc: &'a DocText, keys: &mut HashMap<String, u32>) -> Self {
        let mut as_read = Self::build(Cow::Borrowed(doc), keys);
        as_read.mark_floats();
        let mut floating = vec![false; doc.lines.len()];
        for row in as_read.rows.iter().filter(|row| row.floating) {
            for token in &as_read.tokens[row.tokens.clone()] {
                floating[doc.words[token.words.start].line] = true;
            }
        }
        if !floating.contains(&true) {
            return as_read;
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
        let mut text = Self::build(Cow::Owned(sorted), keys);
        for row in &mut text.rows {
            let line = text.doc.words[text.tokens[row.tokens.start].words.start].line;
            row.floating = floating[read_at[line]];
        }
        text.read_at = read_at;
        text
    }

    /// Where the row was read.
    fn place(&self, row: usize) -> usize {
        self.read_at[self.doc.words[self.tokens[self.rows[row].tokens.start].words.start].line]
    }

    fn build(doc: Cow<'a, DocText>, keys: &mut HashMap<String, u32>) -> Self {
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
                && (words[end + 1].line != words[end].line
                    || touching(&words[end], &words[end + 1]))
            {
                end += 2;
            }
            let text = key_text(&words[i..end]);
            let next = keys.len() as u32;
            tokens.push(Token {
                key: *keys.entry(text).or_insert(next),
                words: i..end,
                says,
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
        Self {
            read_at: (0..doc.lines.len()).collect(),
            doc,
            tokens,
            rows,
            row,
            body,
        }
    }

    fn mark_floats(&mut self) {
        let beside = |a: &Row, b: &Row| a.page == b.page && a.column == b.column;
        let mut floating = vec![false; self.rows.len()];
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
                    if !near && !(labels(row) && gap < 12.0 * self.body) {
                        break;
                    }
                    start -= 1;
                }
                floating[start..end].fill(true);
            }
            if self.notes(k) {
                let same = |r: &&Row| beside(&self.rows[k], r);
                let n = self.rows[k..].iter().take_while(same).count();
                // To the end of its column, and that near the page's.
                let bottom = self.rows[k + n - 1].at[3];
                let page = self.doc.sizes[self.rows[k].page as usize][1];
                if n <= 20 && bottom > 0.75 * page {
                    floating[k..k + n].fill(true);
                }
            }
        }
        for (row, floating) in self.rows.iter_mut().zip(floating) {
            row.floating = floating;
        }
    }

    /// The row begins a caption: "Table 2: ..."
    fn captions(&self, row: usize) -> bool {
        let r = &self.rows[row].tokens;
        r.len() > 2
            && ["figure", "fig", "table", "algorithm", "listing"]
                .contains(&self.word(r.start).to_lowercase().as_str())
            && (r.start + 1..r.end.min(r.start + 4)).any(|i| self.is(i, ":."))
            && self
                .word(r.start + 1)
                .starts_with(|c: char| c.is_ascii_digit() || "IVXABCS".contains(c))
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
        glued || marked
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
        this.at[0] > this.edges[0] + 0.8 * h
            || (before.page == this.page
                && before.column == this.column
                && this.at[1] - before.at[3] > 0.8 * h)
            || before.at[2] < before.edges[1] - 4.0 * h && self.ends_sentence(before)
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
                    floating: false,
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
        let mut out: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();
        for b in stretches(&self.b, &self.quiet_b) {
            let at = (0..b.start)
                .rev()
                .find(|&j| self.b[j].is_some())
                .map_or(0, |j| j + 1);
            out.entry(at).or_default().push(Edit { at, a: 0..0, b });
        }
        for a in stretches(&self.a, &self.quiet_a) {
            let at = (0..a.start)
                .rev()
                .find_map(|i| self.a[i])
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
            (end..matched.len()).find(|&k| matched[k].is_some())
        };
        for k in 0..out.len() {
            if out[k].a.is_empty() || !out[k].b.is_empty() {
                continue;
            }
            let Some(after) = next(&self.a, out[k].a.end).and_then(|i| self.a[i]) else {
                continue;
            };
            let other = out.iter().position(|e| {
                e.a.is_empty() && !e.b.is_empty() && next(&self.b, e.b.end) == Some(after)
            });
            if let Some(other) = other {
                out[other].a = std::mem::replace(&mut out[k].a, 0..0);
            }
        }
        out.retain(|e| !e.a.is_empty() || !e.b.is_empty());
        out
    }
}

#[derive(Clone, Debug)]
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

/// Take back the few words that agree by chance inside a rewritten phrase.
fn join_rewritten(x: &Text, m: &mut Match, y: &Text) {
    loop {
        let edits = m.edits();
        let mut least: Option<(usize, Range<usize>, Range<usize>)> = None;
        for pair in edits.windows(2) {
            let (l, r) = (&pair[0], &pair[1]);
            let (a, b) = (l.a.end..r.a.start, l.b.end..r.b.start);
            // Both sides have to go on to the next edit together.
            if a.start >= a.end
                || a.len() != b.len()
                || l.a.is_empty() && l.b.is_empty()
                || l.a.is_empty()
                || r.a.is_empty()
                || l.b.is_empty()
                || r.b.is_empty()
                || !a.clone().zip(b.clone()).all(|(i, j)| m.a[i] == Some(j))
            {
                continue;
            }
            let size = |e: &Edit| x.says(e.a.clone()).max(y.says(e.b.clone()));
            let says = x.says(a.clone());
            let joined = says == 0 || says <= BETWEEN && says <= size(l).min(size(r));
            if joined && least.as_ref().is_none_or(|(n, ..)| says < *n) {
                least = Some((says, a, b));
            }
        }
        let Some((_, a, b)) = least else {
            return;
        };
        for i in a {
            m.a[i] = None;
        }
        for j in b {
            m.b[j] = None;
        }
    }
}

/// Edits that only spell the same thing otherwise: a hyphen at a line's end,
/// a word the file draws in two pieces.
fn hush_spelling(x: &Text, m: &mut Match, y: &Text) {
    let spelled = |t: &Text, r: &Range<usize>| -> String {
        t.tokens[r.clone()]
            .iter()
            .map(|token| key_text(&t.doc.words[token.words.clone()]))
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
        if !moved {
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

/// Whether `rb`, met elsewhere than `ra` was, has kept its place in the
/// body's text: only floats passed it, or it them.
fn kept_its_place(x: &Text, ra: &Range<usize>, y: &Text, rb: &Range<usize>, m: &Match) -> bool {
    if floats(x, ra) && floats(y, rb) {
        return true;
    }
    let (was, is) = (x.place(x.row[ra.start]), y.place(y.row[rb.start]));
    let passed = (0..m.b.len())
        .filter(|j| !rb.contains(j) && y.tokens[*j].says)
        .filter_map(|j| Some((m.b[j]?, j)))
        .filter(|&(i, j)| {
            !ra.contains(&i) && !x.rows[x.row[i]].floating && !y.rows[y.row[j]].floating
        })
        .filter(|&(i, j)| {
            let before = (x.place(x.row[i]), i) < (was, ra.start);
            let after = (y.place(y.row[j]), j) < (is, rb.start);
            before != after
        })
        .count();
    10 * passed <= y.says(rb.clone())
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
    let word = t.word(i);
    if t.tokens[i].words.len() != 1 || !word.chars().all(|c| c.is_ascii_digit() || ".,".contains(c))
    {
        return None;
    }
    let row = &t.rows[t.row[i]];
    let after = |k: usize| (i + k < t.tokens.len()).then(|| i + k);
    let capital = |k: usize| after(k).is_some_and(|j| t.word(j).starts_with(char::is_uppercase));
    // "Theorems 3 and 4", "Eqs. (3)-(5)"
    let mut back = i;
    while back > 0 && i - back < 10 {
        back -= 1;
        let w = t.word(back);
        if w.chars().all(char::is_alphabetic) && w != "and" && w != "to" && w != "or" {
            let name = w.to_lowercase();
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
                "p" | "pp" => "page",
                "lemma" => "lemma",
                "corollarie" => "corollary",
                "propertie" => "property",
                "appendice" => "appendix",
                "hypothesi" => "hypothesis",
                other => other,
            };
            if NUMBERED.contains(&name) {
                let defines = t.starts_row(back)
                    && back + 1 == i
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
    if t.starts_row(i) {
        let first = row.tokens.start;
        let settled = first == 0 || t.is(first - 1, ".?!:;") || t.opens(t.row[i]);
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
            if x.tokens[i].key == y.tokens[j].key {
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
    let x = &Text::new(old, &mut keys);
    let y = &Text::new(new, &mut keys);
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
    let mut moved = find_moved(x, y, &a, &b, m);
    hush_small_notes(x, &a, y, &b, m);
    // With what moved out of the way, some halves have met.
    for edit in m.edits() {
        if !edit.a.is_empty() && !edit.b.is_empty() && edit.a.len() * edit.b.len() <= GAP {
            word_by_word(x, y, &a, &b, edit.a, edit.b, m);
        }
    }
    renumber(x, y, m);
    hush_spelling(x, m, y);
    slide(x, &a, &mut m.a, &mut m.b);
    slide(y, &b, &mut m.b, &mut m.a);
    whole_displays(x, y, m);
    moved.retain(|(ra, rb)| !kept_its_place(x, ra, y, rb, m));

    let mut found: Vec<((usize, usize), DocChange)> = Vec::new();
    for g in group(x, y, m.edits()) {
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
        .filter(|(i, j)| j.is_some_and(|j| a[*i] != b[j]))
        .count() as u32;
    out
}

#[cfg(test)]
mod tests {
    use super::super::doctext::tests::page;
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

    #[test]
    fn a_side_without_text_is_said() {
        let out = compare(&doc(&[&[]]), &doc(&[ONE]));
        assert_eq!(out.no_text, [Side::Old]);
        assert!(out.changes.is_empty());
    }
}
