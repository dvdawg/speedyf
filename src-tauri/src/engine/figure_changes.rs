//! The figures of two versions of a document (versions.md sec. 4.7).
//!
//! `compare` reads words, and of a figure those are only its labels: a curve
//! drawn again says nothing, and a tick put elsewhere says too much. Here
//! each figure is found again by its caption, and looked at. One that looks
//! the same is not spoken of; one that does not is one change, as a whole.

use super::artwork::{area, overlap, Bounds, Drawing};
use super::compare::{ChangeKind, ChangeLine, Comparison, DocChange};
use super::doctext::{union, Box4, DocText};
use super::floats::drawn_floats;
use super::picture::{same_length, unlike, Raster, Unlike};
use super::types::TextRun;
use std::collections::HashSet;

/// The figures of a page that have a drawing, and not only a table's rules;
/// and its tables that have rules.
pub fn of_page(page: u32, size: [f32; 2], runs: &[TextRun], drawn: &[Drawing]) -> Vec<Figure> {
    let h = size[1];
    drawn_floats(runs, drawn, size[0], h)
        .into_iter()
        .filter(|(c, art)| {
            if c.table_like {
                return true;
            }
            let [x0, y0, x1, y1] = art.at;
            let (w, tall) = (0.2 * (x1 - x0), 0.2 * (y1 - y0));
            drawn.iter().any(|d| {
                let inside = overlap(d.at, art.at) > 0.5 * area(d.at);
                inside && (d.image || d.at[2] - d.at[0] > w && d.at[3] - d.at[1] > tall)
            })
        })
        .map(|(c, art)| {
            let caption = [c.x0, c.bottom, c.x1, c.top];
            let words = (runs.iter())
                .filter(|r| overlap([r.x, r.y, r.x + r.w, r.y + r.h], caption) > 0.5 * r.w * r.h)
                .flat_map(|r| r.text.split(|c: char| !c.is_alphanumeric()))
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect();
            Figure {
                page,
                label: c.label,
                words,
                caption: flipped(caption, h),
                at: flipped(art.at, h),
                panels: art.panels.iter().map(|&p| flipped(p, h)).collect(),
                table: c.table_like,
            }
        })
        .collect()
}

/// Whether each figure of `old` paired with one of `new` changed, by drawing
/// both; None for one that could not be drawn.
pub fn see(
    old: &[Figure],
    new: &[Figure],
    mut draw: impl Draw,
) -> Vec<(usize, usize, Option<bool>)> {
    pairs(old, new)
        .into_iter()
        .filter(|&(i, _)| !old[i].table)
        .map(|(i, j)| {
            let seen = look(&old[i], &new[j], &mut draw);
            (i, j, seen.map(|u| u.is_change()))
        })
        .collect()
}

/// A figure with a drawing. All boxes are from the page's top-left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub page: u32,
    /// "Figure 3"
    pub label: String,
    /// The words of its caption.
    pub words: HashSet<String>,
    pub caption: Box4,
    /// Its drawings and the labels around them.
    pub at: Box4,
    /// Each of its drawings that stands apart, without labels.
    pub panels: Vec<Box4>,
    /// A table: compared by its rows (`table_changes`), not looked at.
    pub table: bool,
}

/// How alike two captions are for their figures to be one, with
/// `SAME_LABEL` for the same number.
const ONE: f32 = 0.5;
const SAME_LABEL: f32 = 0.3;
/// A change of this many words inside a figure is text that someone reads: a
/// prompt in a frame, a list. Its words say more than its picture.
const READ: usize = 8;

/// Which figure of `old` each of `new` is, as (old, new).
pub fn pairs(old: &[Figure], new: &[Figure]) -> Vec<(usize, usize)> {
    let like = |g: &Figure, f: &Figure| {
        let both = g.words.intersection(&f.words).count() as f32;
        let all = g.words.union(&f.words).count().max(1) as f32;
        let label = if g.label.eq_ignore_ascii_case(&f.label) {
            SAME_LABEL
        } else {
            0.0
        };
        both / all + label
    };
    let mut all: Vec<(f32, usize, usize)> = (old.iter().enumerate())
        .flat_map(|(i, g)| (new.iter().enumerate()).map(move |(j, f)| (like(g, f), i, j)))
        .filter(|&(like, i, j)| like > ONE && old[i].table == new[j].table)
        .collect();
    // The most alike first.
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut taken, mut given) = (vec![false; old.len()], vec![false; new.len()]);
    let mut out = Vec::new();
    for (_, i, j) in all {
        if !taken[i] && !given[j] {
            (taken[i], given[j]) = (true, true);
            out.push((i, j));
        }
    }
    out.sort_by_key(|&(_, j)| j);
    out
}

/// Draws what is at a place on a page of the old version (0) or the new (1),
/// as `picture::raster` does. The place is from the top-left corner.
pub trait Draw: FnMut(usize, u32, Box4, Option<f32>) -> Option<Raster> {}
impl<F: FnMut(usize, u32, Box4, Option<f32>) -> Option<Raster>> Draw for F {}

/// How the pictures of a figure differ, None when they cannot be drawn.
pub fn look(old: &Figure, new: &Figure, draw: &mut impl Draw) -> Option<Unlike> {
    let pages = [old.page, new.page];
    let mut one = |at: [Box4; 2]| -> Option<Unlike> {
        let x = draw(0, pages[0], at[0], None)?;
        let y = draw(1, pages[1], at[1], None)?;
        let first = unlike(&x, &y);
        let (Some(p), Some(q)) = (x.ink, y.ink) else {
            return Some(first);
        };
        if !first.is_change() {
            return Some(first);
        }
        // Once more at one size, with nothing around them.
        let along = Some(same_length(p, q));
        let x = draw(0, pages[0], p, along)?;
        let y = draw(1, pages[1], q, along)?;
        Some(unlike(&x, &y))
    };
    let whole = one([old.at, new.at])?;
    if !whole.is_change() || old.panels.len() != new.panels.len() {
        return Some(whole);
    }
    // Their parts may only stand elsewhere: set further apart, their names
    // moved. Then each is as it was.
    let mut worst: Option<Unlike> = None;
    for at in in_order(&old.panels).into_iter().zip(in_order(&new.panels)) {
        let panel = one([at.0, at.1])?;
        if panel.is_change() {
            return Some(whole);
        }
        if worst.is_none_or(|w| panel.worst > w.worst) {
            worst = Some(panel);
        }
    }
    Some(worst.unwrap_or(whole))
}

/// Row by row.
fn in_order(panels: &[Box4]) -> Vec<Box4> {
    let mut out = panels.to_vec();
    out.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let mut from = 0;
    for k in 1..=out.len() {
        // In the next row: under the middle of the one this began with.
        if k == out.len() || out[k][1] > (out[from][1] + out[from][3]) / 2.0 {
            out[from..k].sort_by(|a, b| a[0].total_cmp(&b[0]));
            from = k;
        }
    }
    out
}

pub(super) fn middle_in(at: Box4, of: Box4) -> bool {
    let (x, y) = ((of[0] + of[2]) / 2.0, (of[1] + of[3]) / 2.0);
    x > at[0] - 2.0 && x < at[2] + 2.0 && y > at[1] - 2.0 && y < at[3] + 2.0
}

/// Whether all a change marks on these lines is inside `at`.
pub(super) fn all_in(lines: &[ChangeLine], page: u32, at: &[Box4]) -> bool {
    lines.iter().all(|line| {
        let words: &[Box4] = if line.words.is_empty() {
            std::slice::from_ref(&line.at)
        } else {
            &line.words
        };
        line.page == page && words.iter().all(|&w| at.iter().any(|&at| middle_in(at, w)))
    })
}

/// Whether all a change marks is in a float: on the new page when it marks
/// anything there, else on the old one. What it took from elsewhere to put
/// there goes with it.
pub(super) fn ours(c: &DocChange, old: (u32, &[Box4]), new: (u32, &[Box4])) -> bool {
    if c.new_lines.is_empty() {
        !c.old_lines.is_empty() && all_in(&c.old_lines, old.0, old.1)
    } else {
        all_in(&c.new_lines, new.0, new.1)
    }
}

/// What a change that runs into a float marks there is the float's to say:
/// its lines there are left out of it, and a change with none left goes.
pub(super) fn trim(out: &mut Comparison, old: (u32, &[Box4]), new: (u32, &[Box4])) {
    let off = |lines: &mut Vec<ChangeLine>, (page, at): (u32, &[Box4])| {
        lines.retain(|line| !all_in(std::slice::from_ref(line), page, at));
    };
    out.changes.retain_mut(|c| {
        if c.figure {
            return true;
        }
        let had = c.new_lines.len() + c.old_lines.len();
        off(&mut c.new_lines, new);
        off(&mut c.old_lines, old);
        if let Some(first) = c.new_lines.first() {
            (c.page, c.at) = (first.page, first.at);
        }
        if c.kind == ChangeKind::Changed && c.old_lines.is_empty() {
            c.kind = ChangeKind::Added;
        } else if c.kind == ChangeKind::Changed && c.new_lines.is_empty() {
            c.kind = ChangeKind::Removed;
        }
        had == c.new_lines.len() + c.old_lines.len()
            || !(c.new_lines.is_empty() && c.old_lines.is_empty())
    });
}

/// The words in a place, whatever their order.
fn labels(doc: &DocText, page: u32, at: Box4) -> Vec<&str> {
    let mut out: Vec<&str> = (doc.lines.iter())
        .filter(|line| line.page == page)
        .flat_map(|line| &doc.words[line.words.clone()])
        .filter(|word| middle_in(at, word.at))
        .map(|word| word.text.as_str())
        .collect();
    out.sort_unstable();
    out
}

fn reads(text: &str) -> bool {
    let word = |w: &&str| w.len() >= 3 && w.chars().all(char::is_lowercase);
    text.split_whitespace().filter(word).count() >= READ
}

/// The figure as a line of a change: across its column.
pub(super) fn as_line(doc: &DocText, figure: &Figure, at: Box4) -> ChangeLine {
    let column = (doc.lines.iter())
        .filter(|l| l.page == figure.page && !l.turned && middle_in(figure.caption, l.at))
        .map(|l| l.column)
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
    let [x0, x1] = column.unwrap_or([at[0], at[2]]);
    ChangeLine {
        page: figure.page,
        at: [x0.min(at[0]), at[1], x1.max(at[2]), at[3]],
        words: Vec::new(),
    }
}

/// Put what was seen of the figures in place of what their labels said.
/// `seen` is each pair with whether it changed, None when it was not seen.
pub fn tell(
    out: &mut Comparison,
    old: &DocText,
    new: &DocText,
    seen: &[(usize, usize, Option<bool>)],
) {
    for &(i, j, changed) in seen {
        let (g, f) = (&old.figures[i], &new.figures[j]);
        let Some(changed) = changed else { continue };
        if !changed && labels(old, g.page, g.at) != labels(new, f.page, f.at) {
            // A label was set anew, and that is what is said.
            continue;
        }
        let within = take(out, |c| ours(c, (g.page, &[g.at]), (f.page, &[f.at])));
        let Some((_, first)) = within else { continue };
        if !changed {
            continue;
        }
        trim(out, (g.page, &[g.at]), (f.page, &[f.at]));
        let line = as_line(new, f, f.at);
        let change = DocChange {
            kind: ChangeKind::Changed,
            page: f.page,
            at: line.at,
            old_lines: vec![as_line(old, g, g.at)],
            new_lines: vec![line],
            new_text: f.label.clone(),
            old_text: g.label.clone(),
            broken: false,
            figure: true,
        };
        let at = first.unwrap_or_else(|| place_of(&out.changes, &change));
        out.changes.insert(at, change);
    }
    // One that is only in one of them, with its caption.
    let paired =
        |side: usize, k: usize| seen.iter().any(|s| k == if side == 0 { s.0 } else { s.1 });
    for (side, doc) in [(0, old), (1, new)] {
        let unpaired = |&(k, f): &(usize, &Figure)| !f.table && !paired(side, k);
        for (_, f) in doc.figures.iter().enumerate().filter(unpaired) {
            let here: &[Box4] = &[f.at, f.caption];
            let is = |c: &DocChange| match side {
                0 => ours(c, (f.page, here), (f.page, &[])) && c.new_lines.is_empty(),
                _ => ours(c, (f.page, &[]), (f.page, here)) && !c.new_lines.is_empty(),
            };
            let place = (out.changes.iter())
                .find(|c| !c.figure && is(c))
                .map(|c| (c.page, c.at));
            let Some((page, at)) = place else { continue };
            let Some((_, Some(first))) = take(out, is) else {
                continue;
            };
            match side {
                0 => trim(out, (f.page, here), (f.page, &[])),
                _ => trim(out, (f.page, &[]), (f.page, here)),
            }
            let line = as_line(doc, f, union(f.at, f.caption));
            let (kind, page, at, old_lines, new_lines) = match side {
                0 => (ChangeKind::Removed, page, at, vec![line], Vec::new()),
                _ => (ChangeKind::Added, f.page, line.at, Vec::new(), vec![line]),
            };
            let text = |of: usize| {
                if side == of {
                    f.label.clone()
                } else {
                    String::new()
                }
            };
            let change = DocChange {
                kind,
                page,
                at,
                old_lines,
                new_lines,
                old_text: text(0),
                new_text: text(1),
                broken: false,
                figure: true,
            };
            out.changes.insert(first, change);
        }
    }
}

/// Take out the changes that `is` says are a figure's, unless one is text to
/// be read: then all stay, and None comes back. Else how many there were, and
/// where the first was.
fn take(out: &mut Comparison, is: impl Fn(&DocChange) -> bool) -> Option<(usize, Option<usize>)> {
    let mine: Vec<usize> = (0..out.changes.len())
        .filter(|&k| !out.changes[k].figure && is(&out.changes[k]))
        .collect();
    let text = |k: &usize| reads(&out.changes[*k].new_text) || reads(&out.changes[*k].old_text);
    if mine.iter().any(text) {
        return None;
    }
    let mut k = 0;
    out.changes.retain(|_| {
        k += 1;
        !mine.contains(&(k - 1))
    });
    Some((mine.len(), mine.first().copied()))
}

/// Where a change goes among the others, in reading order.
pub(super) fn place_of(changes: &[DocChange], change: &DocChange) -> usize {
    let after = |c: &DocChange| {
        let side = c.at[0] >= change.at[2] - 4.0;
        let before = c.at[2] <= change.at[0] + 4.0;
        c.page > change.page
            || c.page == change.page && !before && (side || c.at[1] >= change.at[1])
    };
    changes.iter().position(after).unwrap_or(changes.len())
}

/// Where a span of a page is from its top, and the same the other way.
pub fn flipped(at: Bounds, page_h: f32) -> Box4 {
    [at[0], page_h - at[3], at[2], page_h - at[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::doctext::{Line, Word};

    fn figure(label: &str, caption: &str, at: Box4) -> Figure {
        Figure {
            page: 0,
            label: label.into(),
            words: caption.split(' ').map(str::to_string).collect(),
            caption: [at[0], at[3] + 4.0, at[2], at[3] + 14.0],
            at,
            panels: vec![at],
            table: false,
        }
    }

    /// A page of words, each its own line, in one column.
    fn doc(words: &[(&str, Box4)], figures: Vec<Figure>) -> DocText {
        let (words, lines) = (words.iter().enumerate())
            .map(|(k, &(text, at))| {
                let word = Word {
                    text: text.into(),
                    at,
                    line: k,
                    math: false,
                };
                let line = Line {
                    page: 0,
                    at,
                    words: k..k + 1,
                    column: [72.0, 540.0],
                    display: false,
                    turned: false,
                };
                (word, line)
            })
            .unzip();
        DocText {
            words,
            lines,
            sizes: vec![[612.0, 792.0]],
            figures,
        }
    }

    fn change(kind: ChangeKind, old: Option<Box4>, new: Option<Box4>, text: &str) -> DocChange {
        let line = |at: Box4| ChangeLine {
            page: 0,
            at,
            words: vec![at],
        };
        DocChange {
            kind,
            page: 0,
            at: new.or(old).unwrap_or_default(),
            old_lines: old.map(line).into_iter().collect(),
            new_lines: new.map(line).into_iter().collect(),
            new_text: new.map(|_| text.to_string()).unwrap_or_default(),
            old_text: old.map(|_| text.to_string()).unwrap_or_default(),
            broken: false,
            figure: false,
        }
    }

    fn told(out: &Comparison) -> Vec<(ChangeKind, String, bool)> {
        let text = |c: &DocChange| c.new_text.clone().max(c.old_text.clone());
        out.changes
            .iter()
            .map(|c| (c.kind, text(c), c.figure))
            .collect()
    }

    const ART: Box4 = [100.0, 100.0, 300.0, 300.0];
    const TICK: Box4 = [120.0, 280.0, 130.0, 288.0];
    const PROSE: Box4 = [72.0, 500.0, 120.0, 510.0];

    fn found() -> Comparison {
        Comparison {
            changes: vec![
                change(ChangeKind::Changed, Some(TICK), Some(TICK), "10"),
                change(ChangeKind::Changed, Some(PROSE), Some(PROSE), "words"),
            ],
            renumbered: 0,
            no_text: Vec::new(),
            names: Default::default(),
        }
    }

    #[test]
    fn figures_are_paired_by_their_captions() {
        let old = [
            figure("Figure 1", "loss over steps", ART),
            figure("Figure 2", "an overview of the model", ART),
        ];
        // One was put first, and the other is named anew.
        let new = [
            figure("Figure 1", "an overview of the whole model", ART),
            figure("Figure 2", "loss over training steps", ART),
            figure("Figure 3", "samples", ART),
        ];
        assert_eq!(pairs(&old, &new), [(1, 0), (0, 1)]);
    }

    #[test]
    fn a_figure_that_looks_the_same_says_nothing_of_its_labels() {
        let fig = || vec![figure("Figure 1", "loss", ART)];
        let old = doc(&[("10", TICK)], fig());
        let new = doc(&[("20", TICK)], fig());
        let mut out = found();
        tell(&mut out, &old, &new, &[(0, 0, Some(false))]);
        // Its labels differ: what is said of them stays.
        assert_eq!(out.changes.len(), 2);
        let new = doc(&[("10", TICK)], fig());
        tell(&mut out, &old, &new, &[(0, 0, Some(false))]);
        assert_eq!(told(&out), [(ChangeKind::Changed, "words".into(), false)]);
    }

    #[test]
    fn a_figure_drawn_anew_is_one_change_across_its_column() {
        let fig = || vec![figure("Figure 1", "loss", ART)];
        let (old, new) = (doc(&[], fig()), doc(&[], fig()));
        let mut out = found();
        tell(&mut out, &old, &new, &[(0, 0, Some(true))]);
        assert_eq!(
            told(&out),
            [
                (ChangeKind::Changed, "Figure 1".into(), true),
                (ChangeKind::Changed, "words".into(), false)
            ]
        );
        let line = &out.changes[0].new_lines[0];
        assert_eq!(
            (line.at, line.words.len()),
            ([100.0, 100.0, 300.0, 300.0], 0)
        );
        // Not seen: nothing is said in its place.
        let mut out = found();
        tell(&mut out, &old, &new, &[(0, 0, None)]);
        assert_eq!(out.changes.len(), 2);
    }

    #[test]
    fn text_to_be_read_in_a_figure_is_kept() {
        let fig = || vec![figure("Figure 1", "a prompt", ART)];
        let (old, new) = (doc(&[], fig()), doc(&[], fig()));
        let mut out = found();
        out.changes[0].new_text = "you are a helpful model that answers every question".into();
        tell(&mut out, &old, &new, &[(0, 0, Some(true))]);
        assert_eq!(out.changes.len(), 2);
        assert!(out.changes.iter().all(|c| !c.figure));
    }

    #[test]
    fn a_new_figure_is_told_as_one() {
        let new = doc(&[], vec![figure("Figure 4", "samples", ART)]);
        let mut out = found();
        out.changes[0] = change(ChangeKind::Added, None, Some(TICK), "10");
        out.changes.push(change(
            ChangeKind::Added,
            None,
            Some([100.0, 310.0, 160.0, 312.0]),
            "Figure",
        ));
        tell(&mut out, &doc(&[], Vec::new()), &new, &[]);
        assert_eq!(
            told(&out),
            [
                (ChangeKind::Added, "Figure 4".into(), true),
                (ChangeKind::Changed, "words".into(), false)
            ]
        );
    }

    #[test]
    fn panels_are_taken_row_by_row() {
        let a = [0.0, 0.0, 10.0, 10.0];
        let b = [20.0, 1.0, 30.0, 10.0];
        let c = [0.0, 20.0, 10.0, 30.0];
        assert_eq!(in_order(&[c, b, a]), [a, b, c]);
    }
}
