//! Keeping a reader's place when a document is replaced by a newer version
//! of itself (versions.md sec. 3.3): the line at the top of the view is
//! looked for by its words, from the same page outward.

use super::types::TextRun;

/// How many pages either way the text may have moved.
const REACH: u32 = 8;
/// How many lines from the top of the view down may stand for the place: an
/// edit breaks the lines of its own paragraph, not of the next.
const TRIES: usize = 12;
/// Shorter lines ("where", "Proof.") say too little about where they are.
const MIN_CHARS: usize = 12;

/// A line of text: its words without case, spacing or punctuation, and how
/// far down the page its top is, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: String,
    pub top: f32,
}

/// The lines of a page from its runs, which are in reading order.
pub fn lines(runs: &[TextRun], page_height: f32) -> Vec<Line> {
    let mut out: Vec<(String, f32, f32)> = Vec::new(); // text, bottom, top
    for run in runs {
        let (bottom, top) = (run.y, run.y + run.h);
        let middle = (bottom + top) / 2.0;
        match out.last_mut() {
            Some(line) if middle > line.1 && middle < line.2 => {
                line.0.push_str(&run.text);
                line.1 = line.1.min(bottom);
                line.2 = line.2.max(top);
            }
            _ => out.push((run.text.clone(), bottom, top)),
        }
    }
    out.into_iter()
        .map(|(text, _, top)| Line {
            key: text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect(),
            top: (page_height - top) / page_height.max(1.0),
        })
        .collect()
}

fn without_digits(key: &str) -> String {
    key.chars().filter(|c| !c.is_numeric()).collect()
}

/// Where the place `at` (a fraction down page `page` of the old version) is
/// in the new one. None when none of the lines there can be found again.
pub fn find(
    page: u32,
    at: f32,
    new_count: u32,
    mut old: impl FnMut(u32) -> Vec<Line>,
    mut new: impl FnMut(u32) -> Vec<Line>,
) -> Option<(u32, f32)> {
    // A running head is on the same spot of every page: it would hold the
    // view where it is while the text moves on. Heads alternate, so two
    // pages either way are asked.
    let around: Vec<String> = [page.checked_sub(2), page.checked_sub(1)]
        .into_iter()
        .flatten()
        .chain([page + 1, page + 2])
        .flat_map(&mut old)
        .map(|line| without_digits(&line.key))
        .collect();
    let mut here: Vec<Line> = old(page)
        .into_iter()
        .filter(|line| line.top >= at - 0.005 && line.key.chars().count() >= MIN_CHARS)
        .filter(|line| !around.contains(&without_digits(&line.key)))
        .collect();
    here.sort_by(|a, b| a.top.total_cmp(&b.top));
    here.truncate(TRIES);

    let mut pages: Vec<(u32, Vec<Line>)> = Vec::new();
    for step in 0..=REACH {
        for candidate in [page.checked_add(step), page.checked_sub(step)] {
            if let Some(p) = candidate.filter(|p| *p < new_count) {
                if !pages.iter().any(|(seen, _)| *seen == p) {
                    pages.push((p, new(p)));
                }
            }
        }
    }
    here.iter().find_map(|line| {
        pages.iter().find_map(|(p, lines)| {
            lines
                .iter()
                .filter(|l| l.key == line.key)
                .min_by(|a, b| {
                    (a.top - line.top)
                        .abs()
                        .total_cmp(&(b.top - line.top).abs())
                })
                .map(|found| (*p, found.top - (line.top - at)))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(rows: &[(&str, f32)]) -> Vec<Line> {
        rows.iter()
            .map(|(text, top)| Line {
                key: text.replace(' ', ""),
                top: *top,
            })
            .collect()
    }

    fn look(old: &[Vec<Line>], new: &[Vec<Line>], at: (u32, f32)) -> Option<(u32, f32)> {
        let get = |doc: &[Vec<Line>], p: u32| doc.get(p as usize).cloned().unwrap_or_default();
        find(
            at.0,
            at.1,
            new.len() as u32,
            |p| get(old, p),
            |p| get(new, p),
        )
        .map(|(p, f)| (p, (f * 1000.0).round() / 1000.0))
    }

    #[test]
    fn the_line_at_the_top_is_found_where_it_went() {
        let old = [
            page(&[("the first paragraph", 0.1)]),
            page(&[("a line above the view", 0.2), ("the line being read", 0.5)]),
        ];
        // Pushed down the page, then onto the next one.
        let same = [
            old[0].clone(),
            page(&[("new text", 0.2), ("the line being read", 0.7)]),
        ];
        assert_eq!(look(&old, &same, (1, 0.48)), Some((1, 0.68)));
        let next = [
            old[0].clone(),
            page(&[("something new and long", 0.2)]),
            page(&[("the line being read", 0.1)]),
        ];
        assert_eq!(look(&old, &next, (1, 0.48)), Some((2, 0.08)));
    }

    #[test]
    fn an_edited_line_is_passed_over_for_the_next_one() {
        let old = [page(&[
            ("the old wording here", 0.3),
            ("an untouched line", 0.4),
        ])];
        let new = [page(&[
            ("the new wording here", 0.5),
            ("an untouched line", 0.6),
        ])];
        assert_eq!(look(&old, &new, (0, 0.3)), Some((0, 0.5)));
    }

    #[test]
    fn a_running_head_does_not_hold_the_view() {
        let head = |n: u32| format!("{n} a search with noise");
        let text = |n: u32, body: &str| page(&[(&head(n), 0.05), (body, 0.2)]);
        let old = [
            text(1, "the opening paragraph"),
            text(2, "the line being read"),
            text(3, "the closing paragraph"),
        ];
        let new = [
            text(1, "the opening paragraph"),
            text(2, "a whole new page of text"),
            text(3, "the line being read"),
            text(4, "the closing paragraph"),
        ];
        assert_eq!(look(&old, &new, (1, 0.0)), Some((2, 0.0)));
    }

    #[test]
    fn a_place_whose_text_is_gone_is_not_guessed() {
        let old = [page(&[("the line being read", 0.5)])];
        assert_eq!(
            look(&old, &[page(&[("all different now", 0.5)])], (0, 0.5)),
            None
        );
        assert_eq!(look(&old, &[], (0, 0.5)), None);
    }
}
