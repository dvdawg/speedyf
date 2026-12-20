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
    /// Runs up or down the page: the label of an axis, a turned table.
    pub turned: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DocText {
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
    /// `[w, h]`, by page in the file.
    pub sizes: Vec<[f32; 2]>,
    /// Its figures that are drawn (`figure_changes`).
    pub figures: Vec<super::figure_changes::Figure>,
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
    /// Lines that run up or down the page.
    turned: Vec<Vec<Word>>,
    figures: Vec<super::figure_changes::Figure>,
}

impl PageText {
    pub fn new(page: u32, size: [f32; 2], mut runs: Vec<TextRun>) -> Self {
        let turned = take_turned(&mut runs, size[1]);
        read_brackets(&mut runs);
        let (runs, columns) = parts_in_order(runs, size[0], size[1]);
        Self {
            page,
            size,
            runs,
            columns,
            turned,
            figures: Vec::new(),
        }
    }

    pub fn with_figures(mut self, figures: Vec<super::figure_changes::Figure>) -> Self {
        self.figures = figures;
        self
    }
}

/// Fewer glyphs than this one over the other may be a sum with its limits.
const TURNED: usize = 4;

/// Take out the text that runs up or down the page. Each of its glyphs comes
/// as a run of its own, right after the one it stands on. What is further out
/// than all the rest (a stamp in the margin) is not the document's.
fn take_turned(runs: &mut Vec<TextRun>, page_h: f32) -> Vec<Vec<Word>> {
    let one = |r: &TextRun| (1..=2).contains(&r.text.trim().chars().count());
    let units = |r: &TextRun| r.text.encode_utf16().count();
    // How far from `a` on to `b`, when `b` stands over or under it.
    let step = |a: &TextRun, b: &TextRun| -> Option<f32> {
        let across = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let gap = a.y.max(b.y) - (a.y + a.h).min(b.y + b.h);
        let size = a.w.max(a.h).max(b.w).max(b.h);
        // A space between them is counted and not drawn.
        let spaced = b.start as usize != a.start as usize + units(a);
        let most = if spaced { 0.9 } else { 0.6 };
        let near = gap > -0.5 * a.h.min(b.h) && gap < most * size;
        (one(a) && one(b) && across > 0.5 * a.w.min(b.w) && near).then_some(gap / size)
    };
    let mut chains: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for i in 1..=runs.len() {
        let goes_on = i < runs.len()
            && step(&runs[i - 1], &runs[i]).is_some()
            && (i < start + 2 || (runs[i].y > runs[i - 1].y) == (runs[i - 1].y > runs[i - 2].y));
        if goes_on {
            continue;
        }
        // Single figures down a table's column are each a line of their own.
        let close = (start + 1..i)
            .filter(|&k| runs[k].start as usize == runs[k - 1].start as usize + units(&runs[k - 1]))
            .count();
        if i - start >= TURNED && 2 * close >= i - start - 1 {
            chains.push(start..i);
        }
        start = i;
    }
    if chains.is_empty() {
        return Vec::new();
    }
    let level = || {
        (0..runs.len())
            .filter(|i| !chains.iter().any(|c| c.contains(i)))
            .map(|i| &runs[i])
    };
    let left = level().map(|r| r.x).fold(f32::MAX, f32::min);
    let right = level().map(|r| r.x + r.w).fold(f32::MIN, f32::max);
    let mut out = Vec::new();
    for chain in &chains {
        let of = &runs[chain.clone()];
        let x0 = of.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        let x1 = of.iter().map(|r| r.x + r.w).fold(f32::MIN, f32::max);
        if left < right && (x1 <= left + 1.0 || x0 >= right - 1.0) {
            continue;
        }
        let mut words: Vec<Word> = Vec::new();
        let mut open = false;
        for (k, run) in of.iter().enumerate() {
            let text: String = run.text.trim().nfkc().collect();
            let inside = text.chars().all(char::is_alphanumeric);
            let apart = k > 0
                && (run.start as usize != of[k - 1].start as usize + units(&of[k - 1])
                    || step(&of[k - 1], run).is_some_and(|gap| gap > 0.3));
            let at = [run.x, page_h - run.y - run.h, run.x + run.w, page_h - run.y];
            match words.last_mut() {
                Some(word) if open && inside && !apart => {
                    word.text.push_str(&text);
                    word.at = union(word.at, at);
                }
                _ => words.push(Word {
                    text,
                    at,
                    line: 0,
                    math: false,
                }),
            }
            open = inside;
        }
        out.push(words);
    }
    let mut i = 0;
    runs.retain(|_| {
        i += 1;
        !chains.iter().any(|c| c.contains(&(i - 1)))
    });
    out
}

/// How many glyphs apart a bracket and its other half may be.
const BRACKETED: usize = 24;

/// Put back the brackets a file calls letters. TeX's symbol fonts keep the
/// angle brackets, and its larger square ones, where others have "h" and "i",
/// and the stroke through a sign where others have "6". A file that does not
/// name them gives the letter; what tells them apart is their width. The
/// stroke has none. A bracket is as wide as its other half, where an "h" is
/// twice an "i", and wider than the bar of a bra or a ket, where an "i" is as
/// wide as that.
fn read_brackets(runs: &mut [TextRun]) {
    // A closing bracket that some fonts call by another name.
    for run in runs.iter_mut().filter(|r| r.text.contains('\u{2104}')) {
        run.text = run.text.replace('\u{2104}', "]");
    }
    struct At {
        run: usize,
        char: usize,
        c: char,
        w: f32,
    }
    let mut all: Vec<At> = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        let units = run.text.encode_utf16().count();
        if run.edges.len() != units + 1 {
            continue;
        }
        let mut u = 0;
        for (k, c) in run.text.chars().enumerate() {
            let from = u;
            u += c.len_utf16();
            if !c.is_whitespace() {
                all.push(At {
                    run: index,
                    char: k,
                    c,
                    w: run.edges[u] - run.edges[from],
                });
            }
        }
    }
    let mut letters: Vec<f32> = all.iter().filter(|g| g.c == 'i').map(|g| g.w).collect();
    letters.sort_by(f32::total_cmp);
    let letter = letters.get(letters.len() / 2).copied().unwrap_or(0.0);
    let ratio = |g: &At, bar: &At| if bar.w > 0.0 { g.w / bar.w } else { 0.0 };
    let wide = |g: &At, bar: &At| (1.3..1.5).contains(&ratio(g, bar));
    let mut found: HashMap<(usize, usize), char> = HashMap::new();
    for (i, g) in all.iter().enumerate() {
        let after = &all[i + 1..(i + 1 + BRACKETED).min(all.len())];
        match g.c {
            '6' if g.w.abs() < 0.05 && after.first().is_some_and(|n| n.w > 0.5) => {
                found.insert((g.run, g.char), '\u{338}');
            }
            // "|x>"
            '|' => {
                let close = after
                    .iter()
                    .position(|n| "|\u{27e9}".contains(n.c))
                    .unwrap_or(after.len());
                let ket = (0..close).find(|&k| {
                    let (n, next) = (&after[k], after.get(k + 1));
                    // Before a sign its width has the space to that in it.
                    let signed = next.is_some_and(|n| !n.c.is_alphanumeric() && n.c != '|');
                    n.c == 'i' && (wide(n, g) || signed && (1.5..2.2).contains(&ratio(n, g)))
                });
                if let Some(k) = ket {
                    found.insert((after[k].run, after[k].char), '\u{27e9}');
                }
            }
            'h' => {
                // "<x|"
                if after
                    .iter()
                    .find(|n| n.c == '|')
                    .is_some_and(|bar| wide(g, bar))
                {
                    found.insert((g.run, g.char), '\u{27e8}');
                    continue;
                }
                let Some(k) = after
                    .iter()
                    .position(|n| n.c == 'i' && (n.w - g.w).abs() < 0.03 * g.w)
                else {
                    continue;
                };
                // In a typewriter's font all are as wide as each other.
                let differ = |n: &At| (n.w - g.w).abs() > 0.05 * g.w;
                if k == 0 || !after[..k].iter().any(differ) || g.w < 1.2 * letter {
                    continue;
                }
                let angle = g.w < 1.45 * letter;
                let pair = if angle {
                    ['\u{27e8}', '\u{27e9}']
                } else {
                    ['[', ']']
                };
                found.insert((g.run, g.char), pair[0]);
                found.insert((after[k].run, after[k].char), pair[1]);
            }
            _ => {}
        }
    }
    let mut of: HashMap<usize, Vec<(usize, char)>> = HashMap::new();
    for ((run, at), c) in found {
        of.entry(run).or_default().push((at, c));
    }
    for (run, put) in of {
        let mut text: Vec<char> = runs[run].text.chars().collect();
        for (at, c) in put {
            text[at] = c;
        }
        runs[run].text = text.into_iter().collect();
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

    /// `lines` with those put together that were cut at the gutter: a caption
    /// or an abstract over both columns. Its parts are a space apart and not
    /// a gutter. Then they follow each other down the page.
    fn across_columns(&self, mut lines: Vec<(Line, Vec<Word>)>) -> Vec<(Line, Vec<Word>)> {
        if self.columns.len() < 2 {
            return lines;
        }
        let gutter = (self.columns.windows(2))
            .map(|c| c[1].start - c[0].end)
            .fold(f32::MAX, f32::min);
        let high = |l: &Line| l.at[3] - l.at[1];
        let level = |a: &Line, b: &Line| {
            a.at[3].min(b.at[3]) - a.at[1].max(b.at[1]) > 0.4 * high(a).min(high(b))
        };
        let space = |h: f32| (0.7 * h).min(0.6 * gutter.max(8.0));
        let crosses = |at: Box4| {
            (self.columns.iter().skip(1)).any(|c| at[0] < c.start - 6.0 && at[2] > c.start + 6.0)
        };
        let mut i = 0;
        while i < lines.len() {
            // All that is level with it, each a space from the next.
            let mut parts = vec![i];
            let mut at = lines[i].0.at;
            while let Some(j) = (0..lines.len()).find(|j| {
                let l = &lines[*j].0;
                let gap = (l.at[0] - at[2]).max(at[0] - l.at[2]);
                let inside = l.at[0] > at[0] && l.at[2] < at[2];
                !parts.contains(j)
                    && level(l, &lines[i].0)
                    && (inside
                        || (-0.8 * high(l)..space(high(l).max(high(&lines[i].0)))).contains(&gap))
            }) {
                parts.push(j);
                at = union(at, lines[j].0.at);
            }
            // One line of a wide paragraph has another over or under it.
            let h = at[3] - at[1];
            let beside = || {
                lines.iter().enumerate().any(|(j, (l, _))| {
                    let gap = (l.at[1] - at[3]).max(at[1] - l.at[3]);
                    !parts.contains(&j) && (-0.4 * h..0.5 * h).contains(&gap) && crosses(l.at)
                })
            };
            if parts.len() == 1 || !crosses(at) || !beside() {
                i += 1;
                continue;
            }
            parts.sort_by(|&a, &b| lines[a].0.at[0].total_cmp(&lines[b].0.at[0]));
            let words: Vec<Word> = parts.iter().flat_map(|&k| lines[k].1.clone()).collect();
            let first = parts.iter().copied().min().unwrap_or(i);
            lines[first].0.at = at;
            lines[first].1 = words;
            let mut k = 0;
            lines.retain(|_| {
                k += 1;
                k - 1 == first || !parts.contains(&(k - 1))
            });
            i = first + 1;
        }
        // Each under the one it goes on from, from the top down.
        let wide =
            |l: &Line| self.column_of(l.at).is_none() && l.at[2] - l.at[0] > 0.4 * self.size[0];
        let mut ids: Vec<usize> = (0..lines.len()).filter(|&k| wide(&lines[k].0)).collect();
        ids.sort_by(|&a, &b| lines[a].0.at[1].total_cmp(&lines[b].0.at[1]));
        let mut order: Vec<usize> = (0..lines.len()).collect();
        for &k in &ids {
            let above = &lines[k].0;
            let under = (0..lines.len())
                .filter(|&j| {
                    let l = &lines[j].0;
                    let gap = l.at[1] - above.at[3];
                    j != k
                        && l.at[1] > above.at[1] + 0.5 * high(above)
                        && (-0.3 * high(above)..0.5 * high(above)).contains(&gap)
                        && (wide(l) || (l.at[0] - above.at[0]).abs() < 2.0)
                })
                .min_by(|&a, &b| lines[a].0.at[1].total_cmp(&lines[b].0.at[1]));
            if let Some(j) = under {
                order.retain(|&o| o != j);
                let at = order.iter().position(|&o| o == k).map_or(0, |at| at + 1);
                order.insert(at, j);
            }
        }
        let mut slots: Vec<Option<(Line, Vec<Word>)>> = lines.into_iter().map(Some).collect();
        let lines: Vec<_> = order.into_iter().filter_map(|k| slots[k].take()).collect();
        lines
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

/// The labels of a list of references may be drawn apart from its entries, a
/// column of their own: each goes in front of the entry on its line.
fn hang_labels(lines: &mut Vec<(Line, Vec<Word>)>) {
    let is_label = |words: &[Word]| {
        let text: String = words.iter().map(|w| w.text.as_str()).collect();
        text.strip_prefix('[')
            .and_then(|t| t.strip_suffix(']'))
            .is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut k = 0;
    while k < lines.len() {
        let label = lines[k].0.at;
        let high = label[3] - label[1];
        let gap = |l: &Line| l.at[0] - label[2];
        let entry = is_label(&lines[k].1)
            .then(|| {
                (0..lines.len())
                    .filter(|&i| {
                        let (line, words) = &lines[i];
                        let level = line.at[3].min(label[3]) - line.at[1].max(label[1]);
                        i != k
                            && !is_label(words)
                            && level > 0.5 * high.min(line.at[3] - line.at[1])
                            && (-1.0..3.0 * high).contains(&gap(line))
                    })
                    .min_by(|&a, &b| gap(&lines[a].0).total_cmp(&gap(&lines[b].0)))
            })
            .flatten();
        let Some(entry) = entry else {
            k += 1;
            continue;
        };
        let words = std::mem::take(&mut lines[k].1);
        let (line, inside) = &mut lines[entry];
        line.at = union(line.at, label);
        line.column[0] = line.column[0].min(label[0]);
        inside.splice(0..0, words);
        lines.remove(k);
    }
}

/// Put each accent on the word it is drawn over. A file draws it before its
/// letter, after it, or after the whole line.
fn put_on(lines: &mut [(Line, Vec<Word>)], hats: Vec<Word>) {
    for hat in hats {
        let middle = (hat.at[0] + hat.at[2]) / 2.0;
        let under = lines
            .iter_mut()
            .flat_map(|(_, words)| words.iter_mut())
            .filter(|w| {
                let h = w.at[3] - w.at[1];
                w.alphabetic()
                    && w.at[0] - 1.0 < middle
                    && middle < w.at[2] + 1.0
                    && hat.at[1] < w.at[3]
                    && w.at[1] - hat.at[3] < 0.7 * h
                    && hat.at[1] > w.at[1] - 1.5 * h
            })
            .min_by(|a, b| {
                let far = |w: &Word| (w.at[1] - hat.at[1]).abs();
                far(a).total_cmp(&far(b))
            });
        let Some(word) = under else {
            continue;
        };
        for c in hat.text.chars() {
            let mark = match c {
                '\u{2c7}' => '\u{30c}',
                '\u{2d8}' => '\u{306}',
                '\u{2d9}' => '\u{307}',
                '\u{2da}' => '\u{30a}',
                '\u{2dc}' | '~' => '\u{303}',
                '\u{2dd}' => '\u{30b}',
                '\u{af}' => '\u{304}',
                '\u{b4}' => '\u{301}',
                '\u{a8}' => '\u{308}',
                '\u{20d7}' => '\u{20d7}',
                _ => '\u{302}',
            };
            word.text.push(mark);
        }
    }
}

/// An accent drawn as a sign of its own.
fn is_accent(c: char) -> bool {
    matches!(
        c,
        '\u{2c6}' | '\u{2c7}' | '\u{2d8}'
            ..='\u{2dd}' | '\u{af}' | '\u{b4}' | '\u{a8}' | '^' | '~' | '\u{20d7}'
    )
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

        // Where a figure is close under it, a running head is not set apart
        // from the text: it is known by the other pages.
        let heads: HashSet<String> = pages
            .iter()
            .zip(&edges)
            .flat_map(|(page, lines)| {
                lines
                    .iter()
                    .filter(|(_, key)| !is_page_number(key) && running(key))
                    .map(|(runs, _)| {
                        runs.iter()
                            .map(|&i| compact(&page.runs[i].0.text))
                            .collect()
                    })
            })
            .collect();
        // The same of its number, when the other pages say what that is.
        let mut offsets: HashMap<i64, usize> = HashMap::new();
        for (page, lines) in pages.iter().zip(&edges) {
            for (runs, _) in lines {
                for number in runs
                    .iter()
                    .filter_map(|&i| page.runs[i].0.text.trim().parse::<i64>().ok())
                {
                    *offsets.entry(number - i64::from(page.page)).or_default() += 1;
                }
            }
        }
        let first = offsets
            .into_iter()
            .filter(|&(_, n)| n > 1)
            .max_by_key(|&(offset, n)| (n, offset))
            .map(|(offset, _)| offset);
        let by_the_edge = |run: &TextRun, size: [f32; 2]| {
            let middle = run.y + run.h / 2.0;
            middle < 0.1 * size[1] || middle > 0.9 * size[1]
        };

        // A number with text right beside it is in that text.
        let alone = |page: &PageText, index: usize| {
            let run = &page.runs[index].0;
            page.runs.iter().enumerate().all(|(i, (other, _))| {
                let level = other.y < run.y + run.h && run.y < other.y + other.h;
                let gap = (other.x - run.x - run.w).max(run.x - other.x - other.w);
                i == index || !level || gap > 3.0 * run.h
            })
        };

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
            out.figures.extend(page.figures.iter().cloned());
            let mut lines: Vec<(Line, Vec<Word>)> = Vec::new();
            let mut hats: Vec<Word> = Vec::new();
            for index in page.read_order() {
                let (run, part) = &page.runs[index];
                let dropped = match part {
                    Part::Body => {
                        number == Some(index)
                            || by_the_edge(run, page.size)
                                && (run.text.chars().count() > 8
                                    && heads.contains(&compact(&run.text))
                                    || first.is_some_and(|first| {
                                        run.text.trim().parse() == Ok(first + i64::from(page.page))
                                            && alone(page, index)
                                    }))
                    }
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
                // A hat is put on its letter, when that is known.
                if words.iter().all(|w| w.text.chars().all(is_accent)) {
                    hats.extend(words);
                    continue;
                }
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
                            turned: false,
                        },
                        words,
                    )),
                }
            }
            put_on(&mut lines, hats);
            let mut lines = page.in_columns(page.across_columns(lines));
            for (line, words) in &mut lines {
                page.settle(line, words);
            }
            hang_labels(&mut lines);
            lines.extend(page.turned.iter().filter_map(|words| {
                let line = Line {
                    page: page.page,
                    at: words.iter().map(|w| w.at).reduce(union)?,
                    words: 0..0,
                    column: [0.0, page.size[0]],
                    display: false,
                    turned: true,
                };
                Some((line, words.clone()))
            }));
            for (mut line, words) in lines {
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
                let gap = if self.lines[word.line].turned {
                    (word.at[1] - b.at[3]).max(b.at[1] - word.at[3])
                } else {
                    word.at[0] - b.at[2]
                };
                if b.line != word.line || gap > 0.12 * (word.at[3] - word.at[1]) {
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
            turned: Vec::new(),
            figures: Vec::new(),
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

    /// A run whose glyphs have these widths, `h` points high.
    fn run(text: &str, start: u32, x: f32, down: f32, h: f32, widths: &[f32]) -> TextRun {
        let mut edges = vec![0.0];
        for w in widths {
            edges.push(edges[edges.len() - 1] + w);
        }
        TextRun {
            text: text.into(),
            start,
            x,
            y: 792.0 - down - h,
            w: edges[edges.len() - 1],
            h,
            edges,
            math: Vec::new(),
        }
    }

    fn lines_of(n: usize) -> Vec<TextRun> {
        let text = "a line of plain words that is as long as all of the others are";
        let widths: Vec<f32> = text
            .chars()
            .map(|c| if c == 'i' { 2.8 } else { 5.0 })
            .collect();
        (0..n as u32)
            .map(|k| {
                run(
                    text,
                    5000 + 100 * k,
                    72.0,
                    80.0 + 14.0 * k as f32,
                    10.0,
                    &widths,
                )
            })
            .collect()
    }

    /// Glyphs one over the other, as turned text comes; a space is skipped.
    fn upwards(text: &str, start: u32, x: f32, from: f32) -> Vec<TextRun> {
        let mut down = from;
        let mut out = Vec::new();
        for (i, c) in text.chars().enumerate() {
            if c == ' ' {
                down -= 4.0;
                continue;
            }
            out.push(run(
                &c.to_string(),
                start + i as u32,
                x,
                down - 8.0,
                8.0,
                &[10.0],
            ));
            down -= 9.0;
        }
        out
    }

    #[test]
    fn turned_text_is_read_whole_and_a_stamp_is_not_read() {
        // Few lines: the stamp is known by where it is, not by them.
        let mut runs = upwards("made 4 Mar 2020", 0, 20.0, 400.0);
        runs.extend(lines_of(3));
        runs.extend(upwards("Top 1", 9000, 100.0, 500.0));
        let doc = DocText::build(&[PageText::new(0, [612.0, 792.0], runs)]);
        let text = doc.text(0..doc.words.len());
        assert!(!text.contains("Mar") && !text.contains(" M "), "{text}");
        assert!(text.ends_with("Top 1"), "{text}");
        assert!(doc.lines.last().is_some_and(|l| l.turned));
    }

    #[test]
    fn a_bracket_called_a_letter_is_known_by_its_width() {
        let words = |text: &str, widths: &[f32]| {
            let mut runs = lines_of(3);
            runs.push(run(text, 9000, 72.0, 200.0, 10.0, widths));
            let doc = DocText::build(&[PageText::new(0, [612.0, 792.0], runs)]);
            let line = doc.lines[3].words.clone();
            doc.text(line)
        };
        // An angle bracket is 0.389 of the type's size, an "i" 0.278 and an
        // "h" 0.556, the bar as wide as the "i".
        assert_eq!(words("|xi", &[2.8, 5.3, 3.9]), "|x\u{27e9}");
        assert_eq!(words("hx|", &[3.9, 5.3, 2.8]), "\u{27e8}x|");
        assert_eq!(
            words("hx, yi", &[3.9, 5.3, 2.8, 2.8, 5.3, 3.9]),
            "\u{27e8}x, y\u{27e9}"
        );
        assert_eq!(words("|xi", &[2.8, 5.3, 2.8]), "|xi");
        assert_eq!(words("hid", &[5.6, 2.8, 5.6]), "hid");
        // All as wide as each other: a typewriter's.
        assert_eq!(words("hxi", &[5.2, 5.2, 5.2]), "hxi");
    }

    #[test]
    fn a_letter_edited_beside_a_misread_bracket_is_told() {
        let doc = |state: &str, bracket: f32, word: &str, name: &str| {
            let text = format!("where {state} is hot and the {word} of {name} is small");
            let at = text.find(state).expect("there") + state.len();
            let last = text[..at].chars().count() - 1;
            let widths: Vec<f32> = (text.chars().enumerate())
                .map(|(k, c)| match c {
                    _ if k == last => bracket,
                    'i' | '|' => 2.8,
                    _ => 5.0,
                })
                .collect();
            let mut runs = lines_of(3);
            runs.push(run(&text, 9000, 72.0, 200.0, 10.0, &widths));
            DocText::build(&[PageText::new(0, [612.0, 792.0], runs)])
        };
        let told = |old: &DocText, new: &DocText| -> Vec<(String, String)> {
            (crate::engine::compare::compare(old, new)
                .changes
                .into_iter())
            .map(|c| (c.old_text, c.new_text))
            .collect()
        };
        let said = |old: &str, new: &str| vec![(old.to_string(), new.to_string())];
        let old = doc("|x\u{27e9}", 3.9, "hat", "i");
        // The bracket alone, called a letter, is no change.
        assert_eq!(told(&old, &doc("|xi", 3.9, "hat", "i")), vec![]);
        assert_eq!(told(&old, &doc("|xi", 3.9, "hit", "i")), said("hat", "hit"));
        assert_eq!(told(&old, &doc("|xi", 3.9, "hat", "h")), said("i", "h"));
        // As narrow as a letter, it is one.
        assert_eq!(told(&old, &doc("|xi", 2.8, "hat", "i")).len(), 1);
    }

    #[test]
    fn a_hat_is_on_its_letter_whenever_it_is_drawn() {
        let text = |last: bool| {
            let mut runs = vec![
                run("so X is", 9000, 72.0, 200.0, 9.0, &[5.0; 7]),
                run("\u{2c6}", 9100, 87.0, 197.0, 2.0, &[5.0]),
                run("under it here", 9200, 110.0, 200.0, 9.0, &[5.0; 13]),
            ];
            if last {
                runs[1].start = 9300;
                runs.swap(1, 2);
            }
            let doc = DocText::build(&[PageText::new(0, [612.0, 792.0], runs)]);
            assert_eq!(doc.lines.len(), 1);
            doc.text(0..doc.words.len())
        };
        assert_eq!(text(false), text(true));
        assert!(text(true).contains("X\u{302}"), "{}", text(true));
    }

    #[test]
    fn a_line_over_both_columns_is_one_line() {
        let part = |x: f32, down: f32, start: u32| {
            (
                run(
                    "words of a caption that goes over",
                    start,
                    x,
                    down,
                    9.0,
                    &[7.0; 33],
                ),
                Part::Body,
            )
        };
        let mut whole = page(0, &[]);
        whole.columns = vec![
            Interval {
                start: 54.0,
                end: 299.0,
            },
            Interval {
                start: 317.0,
                end: 562.0,
            },
        ];
        // Cut a space apart on each of its lines, and read by column.
        whole.runs = vec![
            part(70.0, 100.0, 0),
            part(70.0, 111.0, 1),
            part(304.0, 100.0, 2),
            part(304.0, 111.0, 3),
        ];
        // Level lines of the two columns stay apart.
        whole
            .runs
            .push((run("left", 4, 54.0, 300.0, 9.0, &[60.0; 4]), Part::Body));
        whole
            .runs
            .push((run("right", 5, 317.0, 300.0, 9.0, &[40.0; 5]), Part::Body));
        let doc = DocText::build(&[whole]);
        assert_eq!(doc.lines.len(), 4);
        assert_eq!(doc.lines[0].words.len(), 14);
    }
}
