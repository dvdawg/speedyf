//! The tables of two versions of a document, row by row (versions.md sec. 4.8).
//!
//! `compare` reads a table as it reads prose, in reading order, so a row put
//! elsewhere or columns read in another order come out as whole rows removed
//! and added. Here the rows of each table are found by where they stand, and
//! those of its other version are taken in any order: a row that is only
//! elsewhere is not spoken of, and of a row that changed only the cells that
//! differ are.

use super::compare::{ChangeKind, ChangeLine, Comparison, DocChange};
use super::doctext::{union, Box4, DocText};
use super::figure_changes::{as_line, middle_in, ours, place_of, trim, Figure};
use std::collections::HashMap;

/// How alike two rows are, of their words, to be one row changed.
const ONE_ROW: f32 = 0.5;
/// Of the rows of the smaller, the share found again in the other, for the
/// two to be one table.
const FOUND_AGAIN: f32 = 0.5;
/// Words of a row that make it a sentence.
const PROSE_WORDS: usize = 8;
/// Fewer rows than this is not a table to read so.
const MIN_ROWS: usize = 2;

struct Row {
    at: Box4,
    /// Into `DocText::words`, left to right.
    words: Vec<usize>,
}

/// The rows of a table: its words in bands across the page, top first.
fn rows(doc: &DocText, table: &Figure) -> Option<Vec<Row>> {
    let lines = (doc.lines.iter()).filter(|l| l.page == table.page && middle_in(table.at, l.at));
    // A table set sideways is not read by its rows here.
    let mut words = Vec::new();
    for line in lines {
        if line.turned {
            return None;
        }
        // Not a caption's: one may be set close over or under it.
        let caption = |k: usize| {
            (doc.figures.iter())
                .any(|f| f.page == table.page && middle_in(f.caption, doc.words[k].at))
        };
        words.extend(
            (line.words.clone()).filter(|&k| middle_in(table.at, doc.words[k].at) && !caption(k)),
        );
    }
    let middle = |k: usize| (doc.words[k].at[1] + doc.words[k].at[3]) / 2.0;
    words.sort_by(|&a, &b| middle(a).total_cmp(&middle(b)));
    let mut out: Vec<Row> = Vec::new();
    for k in words {
        let at = doc.words[k].at;
        match out.last_mut() {
            Some(row) if middle(k) - middle(row.words[0]) < 0.45 * (at[3] - at[1]).max(2.0) => {
                row.at = union(row.at, at);
                row.words.push(k);
            }
            _ => out.push(Row { at, words: vec![k] }),
        }
    }
    for row in &mut out {
        row.words
            .sort_by(|&a, &b| doc.words[a].at[0].total_cmp(&doc.words[b].at[0]));
    }
    (out.len() >= MIN_ROWS).then_some(out)
}

/// A row's words as they are compared: a number that names something, as
/// what it names.
fn texts(doc: &DocText, names: &Names, row: &Row) -> Vec<Cell> {
    let say = |k: usize| {
        let text = &doc.words[k].text;
        Cell {
            text: text.clone(),
            now: names.1.get(text).cloned(),
            names: names.0.get(&k).cloned(),
        }
    };
    row.words.iter().map(|&k| say(k)).collect()
}

/// A word of a table: one with another when it says the same, or names the
/// same thing.
#[derive(Clone, Debug)]
struct Cell {
    text: String,
    /// The number a work cited by it has now, of an old one.
    now: Option<String>,
    names: Option<Vec<u32>>,
}

impl PartialEq for Cell {
    fn eq(&self, other: &Cell) -> bool {
        self.text == other.text
            || self.now.as_ref() == Some(&other.text)
            || other.now.as_ref() == Some(&self.text)
            || self.names.is_some() && self.names == other.names
    }
}

/// A row that reads as a sentence: not a table's, its place was taken wrong.
fn is_prose(row: &[Cell]) -> bool {
    let word = |c: &&Cell| c.text.len() >= 3 && c.text.chars().all(char::is_lowercase);
    row.iter().filter(word).count() >= PROSE_WORDS
}

/// What the words that name something name, by word; and of the old one,
/// the numbers of works cited as the new one numbers them.
type Names = (HashMap<usize, Vec<u32>>, HashMap<String, String>);

/// The numbers of works that count differently now, by how the text cites
/// them: a table may cite one without the brackets that show it is one.
fn renumbered(
    names: &[HashMap<usize, Vec<u32>>; 2],
    old: &DocText,
    new: &DocText,
) -> HashMap<String, String> {
    let digits = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
    let now: HashMap<&Vec<u32>, &str> = (names[1].iter())
        .map(|(&k, named)| (named, new.words[k].text.as_str()))
        .collect();
    let mut votes: HashMap<(&str, &str), usize> = HashMap::new();
    for (&k, named) in &names[0] {
        let was = old.words[k].text.as_str();
        if let Some(&is) = now
            .get(named)
            .filter(|&&is| is != was && digits(is) && digits(was))
        {
            *votes.entry((was, is)).or_default() += 1;
        }
    }
    let mut out: HashMap<String, (String, usize)> = HashMap::new();
    for ((was, is), n) in votes {
        let best = out.entry(was.to_string()).or_insert((is.to_string(), 0));
        if n > best.1 {
            *best = (is.to_string(), n);
        }
    }
    out.into_iter().map(|(was, (is, _))| (was, is)).collect()
}

/// Of the words of both, the share they have in common, each word as often
/// as it is in both.
fn alike<S: PartialEq + Clone>(a: &[S], b: &[S]) -> f32 {
    let mut rest = b.to_vec();
    let mut both = 0;
    for w in a {
        if let Some(k) = rest.iter().position(|r| r == w) {
            rest.swap_remove(k);
            both += 1;
        }
    }
    let all = a.len() + b.len() - both;
    both as f32 / all.max(1) as f32
}

/// For each new row, the old row it is, in any order: the same first, then
/// the most alike.
fn partners<S: PartialEq + Clone>(old: &[Vec<S>], new: &[Vec<S>]) -> Vec<Option<usize>> {
    let mut out = vec![None; new.len()];
    let mut taken = vec![false; old.len()];
    for (j, row) in new.iter().enumerate() {
        if let Some(i) = (0..old.len()).find(|&i| !taken[i] && old[i] == *row) {
            (taken[i], out[j]) = (true, Some(i));
        }
    }
    let mut all: Vec<(f32, usize, usize)> = (0..new.len())
        .filter(|&j| out[j].is_none())
        .flat_map(|j| {
            (0..old.len())
                .filter(|&i| !taken[i])
                .map(move |i| (alike(&old[i], &new[j]), i, j))
        })
        .filter(|&(like, ..)| like >= ONE_ROW)
        .collect();
    // The most alike first; of equals, the one nearest in order.
    all.sort_by(|a, b| {
        let near = |x: &(f32, usize, usize)| x.1.abs_diff(x.2);
        b.0.total_cmp(&a.0).then(near(a).cmp(&near(b)))
    });
    for (_, i, j) in all {
        if !taken[i] && out[j].is_none() {
            (taken[i], out[j]) = (true, Some(i));
        }
    }
    out
}

/// Rows left between the same two rows found again are one for one, in order,
/// when they have as many cells: a row of numbers all made anew.
fn between<S>(old: &[Vec<S>], new: &[Vec<S>], out: &mut [Option<usize>]) {
    let mut taken = vec![false; old.len()];
    out.iter().flatten().for_each(|&i| taken[i] = true);
    let mut j = 0;
    while j < new.len() {
        if out[j].is_some() {
            j += 1;
            continue;
        }
        let from = j;
        while j < new.len() && out[j].is_none() {
            j += 1;
        }
        let lo = (0..from).rev().find_map(|k| out[k]).map_or(0, |i| i + 1);
        let hi = (j..new.len()).find_map(|k| out[k]).unwrap_or(old.len());
        let free: Vec<usize> = (lo..hi.max(lo)).filter(|&i| !taken[i]).collect();
        for (k, i) in (from..j).zip(free) {
            if old[i].len() == new[k].len() {
                (taken[i], out[k]) = (true, Some(i));
            }
        }
    }
}

/// Which words of each are not in the other, each as often as it is there:
/// a cell set elsewhere in its row is not one.
fn differ<S: PartialEq>(a: &[S], b: &[S]) -> (Vec<usize>, Vec<usize>) {
    let mut used = vec![false; b.len()];
    let mut x = Vec::new();
    for (i, w) in a.iter().enumerate() {
        match (0..b.len()).find(|&j| !used[j] && b[j] == *w) {
            Some(j) => used[j] = true,
            None => x.push(i),
        }
    }
    let y = (0..b.len()).filter(|&j| !used[j]).collect();
    (x, y)
}

/// A row as a line of a change, across the table's column, with the words of
/// it that differ.
fn line_of(doc: &DocText, table: &Figure, row: &Row, which: &[usize]) -> ChangeLine {
    let mut line = as_line(doc, table, [table.at[0], row.at[1], table.at[2], row.at[3]]);
    line.words = which.iter().map(|&k| doc.words[row.words[k]].at).collect();
    line
}

fn said(doc: &DocText, row: &Row, which: &[usize]) -> String {
    let words: Vec<&str> = which
        .iter()
        .map(|&k| doc.words[row.words[k]].text.as_str())
        .collect();
    words.join(" ")
}

/// What changed in a table, row by row. None when its rows cannot be read.
fn of_table(
    old: &DocText,
    g: &Figure,
    new: &DocText,
    f: &Figure,
    names: &[Names; 2],
    elsewhere: &[Vec<Vec<Cell>>; 2],
) -> Option<Vec<DocChange>> {
    let (a, b) = (rows(old, g)?, rows(new, f)?);
    let (ta, tb): (Vec<_>, Vec<_>) = (
        a.iter().map(|r| texts(old, &names[0], r)).collect(),
        b.iter().map(|r| texts(new, &names[1], r)).collect(),
    );
    if ta.iter().chain(&tb).any(|row| is_prose(row)) {
        return None;
    }
    let partner = partners(&ta, &tb);
    // Not one table, though their captions are alike.
    let found = partner.iter().flatten().count();
    if (found as f32) < FOUND_AGAIN * a.len().min(b.len()) as f32 {
        return None;
    }
    let mut partner = partner;
    between(&ta, &tb, &mut partner);
    // A row only in one, that is in another table of the other: put there.
    let in_other = |row: &[Cell], others: &[Vec<Cell>]| others.iter().any(|o| o == row);
    let mut out: Vec<DocChange> = Vec::new();
    let join = |x: &mut String, y: String| {
        if !y.is_empty() {
            if !x.is_empty() {
                x.push(' ');
            }
            x.push_str(&y);
        }
    };
    // Rows changed or added, those next to each other as one change.
    let mut open = false;
    for (j, row) in b.iter().enumerate() {
        let (was, now) = match partner[j] {
            Some(i) => differ(&ta[i], &tb[j]),
            None if in_other(&tb[j], &elsewhere[0]) => (Vec::new(), Vec::new()),
            None => (Vec::new(), (0..row.words.len()).collect()),
        };
        if was.is_empty() && now.is_empty() {
            open = false;
            continue;
        }
        if !open {
            let line = line_of(new, f, row, &[]);
            out.push(DocChange {
                kind: ChangeKind::Added,
                page: f.page,
                at: line.at,
                old_lines: Vec::new(),
                new_lines: Vec::new(),
                new_text: String::new(),
                old_text: String::new(),
                broken: false,
                figure: false,
            });
            open = true;
        }
        let change = out.last_mut()?;
        if let Some(i) = partner[j] {
            change.kind = ChangeKind::Changed;
            change.old_lines.push(line_of(old, g, &a[i], &was));
            join(&mut change.old_text, said(old, &a[i], &was));
        }
        change.new_lines.push(line_of(new, f, row, &now));
        join(&mut change.new_text, said(new, row, &now));
    }
    // Rows removed, after the row that was over them.
    let kept: Vec<Option<usize>> = (0..a.len())
        .map(|i| partner.iter().position(|&p| p == Some(i)))
        .collect();
    let mut i = 0;
    while i < a.len() {
        if kept[i].is_some() || in_other(&ta[i], &elsewhere[1]) {
            i += 1;
            continue;
        }
        let from = i;
        while i < a.len() && kept[i].is_none() && !in_other(&ta[i], &elsewhere[1]) {
            i += 1;
        }
        let over = (0..from).rev().find_map(|k| kept[k]);
        let at = match over {
            Some(j) => line_of(new, f, &b[j], &[]).at,
            None => line_of(new, f, &b[0], &[]).at,
        };
        let all = |r: &Row| (0..r.words.len()).collect::<Vec<_>>();
        let mut old_text = String::new();
        for row in &a[from..i] {
            join(&mut old_text, said(old, row, &all(row)));
        }
        out.push(DocChange {
            kind: ChangeKind::Removed,
            page: f.page,
            at,
            old_lines: (a[from..i].iter())
                .map(|r| line_of(old, g, r, &all(r)))
                .collect(),
            new_lines: Vec::new(),
            new_text: String::new(),
            old_text,
            broken: false,
            figure: false,
        });
    }
    Some(out)
}

/// Put what changed in each table, row by row, in place of what was said of
/// its words. `pairs` are the tables of `old` and `new` that are one.
pub fn tell(out: &mut Comparison, old: &DocText, new: &DocText, pairs: &[(usize, usize)]) {
    let names = [
        (out.names[0].clone(), renumbered(&out.names, old, new)),
        (out.names[1].clone(), HashMap::new()),
    ];
    for &(i, j) in pairs {
        let (g, f) = (&old.figures[i], &new.figures[j]);
        if !(g.table && f.table) {
            continue;
        }
        // The rows of the other tables of each.
        let others = |doc: &DocText, n: &Names, me: usize| -> Vec<Vec<Cell>> {
            (doc.figures.iter().enumerate())
                .filter(|&(k, t)| t.table && k != me)
                .filter_map(|(_, t)| rows(doc, t))
                .flatten()
                .map(|r| texts(doc, n, &r))
                .filter(|r| r.len() >= 3)
                .collect()
        };
        let elsewhere = [others(old, &names[0], i), others(new, &names[1], j)];
        let Some(found) = of_table(old, g, new, f, &names, &elsewhere) else {
            continue;
        };
        let inside = |c: &DocChange| !c.figure && ours(c, (g.page, &[g.at]), (f.page, &[f.at]));
        let first = out.changes.iter().position(inside);
        out.changes.retain(|c| !inside(c));
        trim(out, (g.page, &[g.at]), (f.page, &[f.at]));
        let first = first.map(|k| k.min(out.changes.len()));
        let mut at = first;
        for change in found {
            let k = at.unwrap_or_else(|| place_of(&out.changes, &change));
            out.changes.insert(k, change);
            at = Some(k + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_found_in_any_order() {
        let old = [
            vec!["a", "1", "2"],
            vec!["b", "3", "4"],
            vec!["c", "5", "6"],
        ];
        let new = [
            vec!["c", "5", "6"],
            vec!["a", "1", "2"],
            vec!["b", "3", "9"],
        ];
        assert_eq!(partners(&old, &new), [Some(2), Some(0), Some(1)]);
    }

    fn s(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_row_made_anew_is_paired_by_its_place() {
        let old = [s(&["a", "1"]), s(&["8.7M", "4.97"]), s(&["c", "3"])];
        let new = [
            s(&["a", "1"]),
            s(&["8.9M", "4.65"]),
            s(&["z", "y", "x"]),
            s(&["c", "3"]),
        ];
        let mut found = partners(&old, &new);
        assert_eq!(found, [Some(0), None, None, Some(2)]);
        between(&old, &new, &mut found);
        assert_eq!(found, [Some(0), Some(1), None, Some(2)]);
    }

    #[test]
    fn a_cited_number_is_the_work_it_cites() {
        let cell = |text: &str, now: Option<&str>| Cell {
            text: text.into(),
            now: now.map(str::to_string),
            names: None,
        };
        assert!(cell("36", Some("37")) == cell("37", None));
        assert!(cell("3", Some("5")) == cell("3", None));
        assert!(cell("36", None) != cell("37", None));
    }

    #[test]
    fn a_row_unlike_all_is_new() {
        let old = [vec!["a", "1", "2"]];
        let new = [vec!["a", "1", "2"], vec!["z", "8", "9"]];
        assert_eq!(partners(&old, &new), [Some(0), None]);
    }

    #[test]
    fn only_the_cells_that_differ_are_marked() {
        assert_eq!(
            differ(&["lp", "0.39", "M", "55.9"], &["lp", "0.4", "M", "55.9"]),
            (vec![1], vec![1])
        );
        assert_eq!(differ(&["a", "b"], &["a", "b", "c"]), (vec![], vec![2]));
    }
}
