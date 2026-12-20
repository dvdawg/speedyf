//! Finding a comment's place again in a newer version of its document
//! (versions.md sec. 3.5). A comment is about words, so it is looked for by
//! them; a wrong place is worse than none, so a tie is no answer.

use super::doctext::{compact, Box4, DocText};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;

/// How much of the text either side is kept.
const CONTEXT: usize = 40;
/// Shorter words than this are found only together with what is round them.
const SAYS_ENOUGH: usize = 12;
/// How alike a changed passage must be to still be the one commented on.
const ALIKE: f32 = 0.7;
/// How much better than the next best.
const CLEARLY: f32 = 0.15;

/// What a place is known by, kept with its comment.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceDto {
    /// The words themselves, as they are looked for.
    pub text: String,
    pub before: String,
    pub after: String,
    /// For a region: the line above it and the one below, and how far their
    /// tops are from the region's top, downward.
    pub above: String,
    pub above_dy: f32,
    pub below: String,
    pub below_dy: f32,
}

/// A comment's anchor. Boxes are `[x0, y0, x1, y1]`, y up from the page's
/// bottom, as the window keeps them.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AnchorDto {
    pub page: u32,
    /// One per line of text; empty for a region.
    pub quads: Vec<Box4>,
    pub rect: Option<Box4>,
    pub quote: String,
    #[serde(default)]
    pub place: Option<PlaceDto>,
}

fn flip(at: Box4, page_h: f32) -> Box4 {
    [at[0], page_h - at[3], at[2], page_h - at[1]]
}

fn height(doc: &DocText, page: u32) -> f32 {
    doc.sizes.get(page as usize).map_or(792.0, |s| s[1])
}

fn tail(text: &str, n: usize) -> String {
    let skip = text.chars().count().saturating_sub(n);
    text.chars().skip(skip).collect()
}

/// What `anchor` is known by in `doc`, the document it was made on.
pub fn describe(doc: &DocText, anchor: &AnchorDto) -> Option<PlaceDto> {
    let h = height(doc, anchor.page);
    if let Some(rect) = anchor.rect {
        let rect = flip(rect, h);
        let lines = || {
            doc.lines
                .iter()
                .filter(|l| l.page == anchor.page)
                .filter(|l| l.at[0] < rect[2] && l.at[2] > rect[0])
                .map(|l| (l, doc.compact(l.words.clone())))
                .filter(|(_, text)| text.chars().count() >= SAYS_ENOUGH)
        };
        let above = lines()
            .filter(|(l, _)| l.at[3] <= rect[1] + 2.0)
            .max_by(|a, b| a.0.at[1].total_cmp(&b.0.at[1]));
        let below = lines()
            .filter(|(l, _)| l.at[1] >= rect[3] - 2.0)
            .min_by(|a, b| a.0.at[1].total_cmp(&b.0.at[1]));
        let mut place = PlaceDto::default();
        if let Some((line, text)) = above {
            place.above = text;
            place.above_dy = line.at[1] - rect[1];
        }
        if let Some((line, text)) = below {
            place.below = text;
            place.below_dy = line.at[1] - rect[1];
        }
        return (!place.above.is_empty() || !place.below.is_empty()).then_some(place);
    }
    let quads: Vec<Box4> = anchor.quads.iter().map(|q| flip(*q, h)).collect();
    let inside: Vec<usize> = (0..doc.words.len())
        .filter(|&i| doc.page_of(i) == anchor.page)
        .filter(|&i| {
            let at = doc.words[i].at;
            let (x, y) = ((at[0] + at[2]) / 2.0, (at[1] + at[3]) / 2.0);
            quads
                .iter()
                .any(|q| x > q[0] - 1.0 && x < q[2] + 1.0 && y > q[1] && y < q[3])
        })
        .collect();
    let range = *inside.first()?..inside.last()? + 1;
    let from = range.start.saturating_sub(CONTEXT);
    let to = (range.end + CONTEXT).min(doc.words.len());
    Some(PlaceDto {
        text: doc.compact(range.clone()),
        before: tail(&doc.compact(from..range.start), CONTEXT),
        after: doc.compact(range.end..to).chars().take(CONTEXT).collect(),
        ..PlaceDto::default()
    })
}

/// A document's words run together, to look for text in.
pub struct Haystack<'a> {
    doc: &'a DocText,
    chars: Vec<char>,
    /// The word each character is of.
    word: Vec<usize>,
}

impl<'a> Haystack<'a> {
    pub fn new(doc: &'a DocText) -> Self {
        let (mut chars, mut word) = (Vec::new(), Vec::new());
        for (i, w) in doc.words.iter().enumerate() {
            for c in compact(&w.text).chars() {
                chars.push(c);
                word.push(i);
            }
        }
        Self { doc, chars, word }
    }

    fn all(&self, needle: &str) -> Vec<Range<usize>> {
        let needle: Vec<char> = needle.chars().collect();
        let Some(first) = needle.first() else {
            return Vec::new();
        };
        (0..(self.chars.len() + 1).saturating_sub(needle.len()))
            .filter(|&i| self.chars[i] == *first && self.chars[i..i + needle.len()] == needle[..])
            .map(|i| i..i + needle.len())
            .collect()
    }

    /// How many characters round `at` read as they did.
    fn agreement(&self, at: &Range<usize>, place: &PlaceDto) -> usize {
        let before = self.chars[..at.start]
            .iter()
            .rev()
            .zip(place.before.chars().rev())
            .take_while(|(a, b)| **a == *b)
            .count();
        let after = self.chars[at.end..]
            .iter()
            .zip(place.after.chars())
            .take_while(|(a, b)| **a == *b)
            .count();
        before + after
    }

    /// Pages away, then points down the page.
    fn distance(&self, at: &Range<usize>, from: (u32, f32)) -> f32 {
        let word = self.word[at.start];
        let pages = self.doc.page_of(word).abs_diff(from.0) as f32;
        pages * 1000.0 + (self.doc.words[word].at[1] - from.1).abs()
    }

    fn exact(&self, text: &str, place: &PlaceDto, from: (u32, f32)) -> Option<Range<usize>> {
        let mut found: Vec<(usize, f32, Range<usize>)> = self
            .all(text)
            .into_iter()
            .map(|at| (self.agreement(&at, place), self.distance(&at, from), at))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
        let known = !place.before.is_empty() || !place.after.is_empty();
        let (agrees, near, at) = found.first()?.clone();
        // A short word alone could be anywhere.
        if text.chars().count() < SAYS_ENOUGH {
            let enough = if known {
                agrees >= SAYS_ENOUGH
            } else {
                near < 1000.0
            };
            if !enough {
                return None;
            }
        }
        if let Some((next_agrees, next_near, _)) = found.get(1) {
            let by_words = agrees >= next_agrees + 4;
            let by_place = agrees == *next_agrees && near * 2.0 + 20.0 < *next_near;
            if !by_words && !by_place {
                return None;
            }
        }
        Some(at)
    }

    /// The passage between what stood before and after, if it still reads
    /// much the same.
    fn between(&self, text: &str, place: &PlaceDto) -> Option<Range<usize>> {
        let one = |needle: String| {
            let found = self.all(&needle);
            (needle.chars().count() >= SAYS_ENOUGH && found.len() == 1).then(|| found[0].clone())
        };
        let before = one(tail(&place.before, 24))?;
        let after = one(place.after.chars().take(24).collect())?;
        let (n, span) = (text.chars().count(), before.end..after.start);
        let fits = span.start < span.end && span.len() <= 3 * n && 3 * span.len() >= n;
        (fits && self.alike(text, &span) >= ALIKE - 0.2).then_some(span)
    }

    /// How much of `text` and the passage is the same. Where the document's
    /// own words would cut the text is not known once it is run together, so
    /// both are compared in pairs of characters.
    fn alike(&self, text: &str, span: &Range<usize>) -> f32 {
        let pairs = |chars: &[char]| -> Vec<(char, char)> {
            chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
        };
        let text: Vec<char> = text.chars().collect();
        let (a, b) = (pairs(&text), pairs(&self.chars[span.clone()]));
        2.0 * in_common(&a, &b).0 as f32 / (a.len() + b.len()).max(1) as f32
    }
}

/// How many items `a` and `b` have in common in the same order, and the steps
/// taken to count them. 64 items of `b` are one step (Hyyro 2004): a comment
/// can be on a whole chapter.
fn in_common<T: Eq + Hash>(a: &[T], b: &[T]) -> (usize, usize) {
    let blocks = b.len().div_ceil(64);
    let mut places: HashMap<&T, Vec<u64>> = HashMap::new();
    for item in a {
        places.entry(item).or_default();
    }
    for (j, item) in b.iter().enumerate() {
        if let Some(at) = places.get_mut(item) {
            at.resize(blocks, 0);
            at[j / 64] |= 1 << (j % 64);
        }
    }
    // A bit is clear where one more item of `b` is in common.
    let mut row = vec![u64::MAX; blocks];
    let mut steps = 0;
    for item in a {
        let mut carry = false;
        for (bits, at) in row.iter_mut().zip(&places[item]) {
            let both = *bits & at;
            let (sum, over) = bits.overflowing_add(both);
            let (sum, over_again) = sum.overflowing_add(u64::from(carry));
            carry = over || over_again;
            *bits = sum | (*bits & !at);
            steps += 1;
        }
    }
    let common = (0..b.len())
        .filter(|j| row[j / 64] & (1 << (j % 64)) == 0)
        .count();
    (common, steps)
}

/// The stretch of `doc` most like `quote`, word for word, when it is alike
/// enough and nothing else is nearly as alike.
fn closest(doc: &DocText, quote: &str) -> Option<Range<usize>> {
    let wanted: Vec<String> = quote
        .split(|c: char| !c.is_alphanumeric())
        .map(compact)
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.len() < 5 {
        return None;
    }
    let spoken: Vec<(usize, String)> = doc
        .words
        .iter()
        .enumerate()
        .filter(|(_, w)| w.text.chars().any(char::is_alphanumeric))
        .map(|(i, w)| (i, compact(&w.text)))
        .collect();
    let n = wanted.len();
    if spoken.len() < n {
        return None;
    }
    // Words in common with each window, counted as it slides.
    let mut need: HashMap<&str, i32> = HashMap::new();
    for w in &wanted {
        *need.entry(w).or_default() += 1;
    }
    let mut common = 0_i32;
    let mut scores = Vec::with_capacity(spoken.len() - n + 1);
    for i in 0..spoken.len() {
        if let Some(left) = need.get_mut(spoken[i].1.as_str()) {
            common += i32::from(*left > 0);
            *left -= 1;
        }
        if i >= n {
            if let Some(left) = need.get_mut(spoken[i - n].1.as_str()) {
                *left += 1;
                common -= i32::from(*left > 0);
            }
        }
        if i + 1 >= n {
            scores.push(common as f32 / n as f32);
        }
    }
    let best =
        (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b]).then(b.cmp(&a)))?;
    let next = (0..scores.len())
        .filter(|i| i.abs_diff(best) >= n)
        .map(|i| scores[i])
        .fold(0.0, f32::max);
    if scores[best] < ALIKE || scores[best] - next < CLEARLY {
        return None;
    }
    // In order as well as in common, over a little more than the window.
    let window = best.saturating_sub(n / 4)..(best + n + n / 4).min(spoken.len());
    let words: Vec<&str> = spoken[window.clone()]
        .iter()
        .map(|w| w.1.as_str())
        .collect();
    let as_wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
    if (in_common(&as_wanted, &words).0 as f32) < ALIKE * n as f32 {
        return None;
    }
    let wanted: HashSet<&str> = as_wanted.into_iter().collect();
    let matched: Vec<usize> = window
        .filter(|&i| wanted.contains(spoken[i].1.as_str()))
        .collect();
    Some(spoken[*matched.first()?].0..spoken[*matched.last()?].0 + 1)
}

/// Where `anchor` is in `hay`'s document, or None when that is not clear.
pub fn place(hay: &Haystack, anchor: &AnchorDto) -> Option<AnchorDto> {
    let doc = hay.doc;
    let known = anchor.place.clone().unwrap_or_default();
    if let Some(rect) = anchor.rect {
        let old = flip(rect, height(doc, anchor.page));
        let at = |text: &str, dy: f32| -> Option<(u32, f32)> {
            if text.is_empty() {
                return None;
            }
            let mut found: Vec<&super::doctext::Line> = doc
                .lines
                .iter()
                .filter(|l| doc.compact(l.words.clone()) == text)
                .collect();
            found.sort_by_key(|l| l.page.abs_diff(anchor.page));
            match found[..] {
                [line] => Some((line.page, line.at[1] - dy)),
                _ => None,
            }
        };
        let (page, top) = match (
            at(&known.above, known.above_dy),
            at(&known.below, known.below_dy),
        ) {
            (Some(a), Some(b)) if a.0 == b.0 && (a.1 - b.1).abs() < 4.0 => a,
            // What is between them changed size, or went elsewhere.
            (Some(_), Some(_)) => return None,
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => return None,
        };
        let h = height(doc, page);
        let moved = [old[0], top, old[2], top + old[3] - old[1]];
        if moved[1] < 0.0 || moved[3] > h {
            return None;
        }
        return Some(described(
            doc,
            AnchorDto {
                page,
                rect: Some(flip(moved, h)),
                ..anchor.clone()
            },
        ));
    }
    let text = if known.text.is_empty() {
        compact(&anchor.quote)
    } else {
        known.text.clone()
    };
    let top = anchor
        .quads
        .iter()
        .map(|q| flip(*q, height(doc, anchor.page))[1])
        .fold(f32::MAX, f32::min);
    let words = hay
        .exact(&text, &known, (anchor.page, top))
        .or_else(|| hay.between(&text, &known))
        .map(|at| hay.word[at.start]..hay.word[at.end - 1] + 1)
        .or_else(|| closest(doc, &anchor.quote))?;
    let boxes = doc.boxes(words);
    let page = boxes.first()?.0;
    // An anchor is on one page: the part after a page break is let go.
    let h = height(doc, page);
    let quads = boxes
        .into_iter()
        .filter(|(p, _)| *p == page)
        .map(|(_, at)| flip(at, h))
        .collect();
    Some(described(
        doc,
        AnchorDto {
            page,
            quads,
            ..anchor.clone()
        },
    ))
}

fn described(doc: &DocText, anchor: AnchorDto) -> AnchorDto {
    let place = describe(doc, &anchor).or(anchor.place.clone());
    AnchorDto { place, ..anchor }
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

    /// An anchor on the `nth` time `words` stand in `doc`, described there.
    fn on(doc: &DocText, words: &str, nth: usize) -> AnchorDto {
        let hay = Haystack::new(doc);
        let at = hay.all(&compact(words))[nth].clone();
        let boxes = doc.boxes(hay.word[at.start]..hay.word[at.end - 1] + 1);
        let page = boxes[0].0;
        described(
            doc,
            AnchorDto {
                page,
                quads: boxes.iter().map(|b| flip(b.1, 792.0)).collect(),
                rect: None,
                quote: words.into(),
                place: None,
            },
        )
    }

    fn found(new: &DocText, anchor: &AnchorDto) -> Option<(u32, String)> {
        let placed = place(&Haystack::new(new), anchor)?;
        Some((placed.page, placed.place.unwrap().text))
    }

    /// As `toEngineAnchor` (carry.ts) sends them.
    #[test]
    fn the_windows_anchors_are_read_and_answered_in_its_names() {
        let json = r#"{"page":2,"quads":[[1.0,2.0,3.0,4.0]],"rect":null,"quote":"a","place":
            {"text":"a","before":"","after":"","above":"","aboveDy":1.5,"below":"","belowDy":0.0}}"#;
        let anchor: AnchorDto = serde_json::from_str(json).unwrap();
        assert_eq!(anchor.place.as_ref().unwrap().above_dy, 1.5);
        let back = serde_json::to_value(&anchor).unwrap();
        assert_eq!(
            back,
            serde_json::from_str::<serde_json::Value>(json).unwrap()
        );
        let bare = r#"{"page":0,"quads":[],"rect":[1,2,3,4],"quote":"","place":null}"#;
        assert!(serde_json::from_str::<AnchorDto>(bare)
            .unwrap()
            .place
            .is_none());
    }

    const OLD: &[&[&str]] = &[
        &[
            "We repeat each comparison and take the majority of them.",
            "This keeps the error small at every level of the search.",
            "Let p be known. The bound then follows.",
            "Here p is not known. The bound is an estimate.",
        ],
        &["The last page closes the argument with a remark."],
    ];

    #[test]
    fn words_are_found_where_they_moved_and_however_they_break() {
        let old = doc(OLD);
        let note = on(&old, "keeps the error small at every level", 0);
        let new = doc(&[
            &["A new page before everything else in the paper."],
            &[
                "So this keeps the error sm-",
                "all at every level of the search.",
            ],
        ]);
        assert_eq!(
            found(&new, &note),
            Some((1, "keepstheerrorsmallateverylevel".into()))
        );
        let placed = place(&Haystack::new(&new), &note).unwrap();
        assert_eq!(placed.quads.len(), 2, "a box per line");
    }

    #[test]
    fn a_repeated_word_is_told_apart_by_what_is_round_it() {
        let old = doc(OLD);
        let second = on(&old, "bound", 1);
        let new = doc(&[&[
            "Here p is not known. The bound is an estimate.",
            "Let p be known. The bound then follows.",
        ]]);
        let placed = place(&Haystack::new(&new), &second).unwrap();
        assert!(placed.place.unwrap().after.starts_with("isanestimate"));
        // The words round it are gone and there are two: no guess.
        let new = doc(&[&["One bound.", "", "", "Another bound."]]);
        assert_eq!(found(&new, &second), None);
        // Gone altogether.
        assert_eq!(found(&doc(&[&["Nothing of it is left."]]), &second), None);
    }

    #[test]
    fn an_edited_passage_is_still_the_one() {
        let old = doc(OLD);
        let note = on(&old, "repeat each comparison and take the majority", 0);
        let new = doc(&[&[
            "We repeat every comparison and take the majority of them.",
            "This keeps the error small at every level of the search.",
        ]]);
        assert_eq!(found(&new, &note).unwrap().0, 0);
        let gone = doc(&[&[
            "We stop as soon as one answer leads by a fixed margin.",
            "This keeps the error small at every level of the search.",
        ]]);
        assert_eq!(found(&gone, &note), None);
    }

    #[test]
    fn a_region_moves_with_the_lines_round_it() {
        let lines = [
            "The line just above the figure here.",
            "",
            "",
            "",
            "The caption just below the figure.",
        ];
        let old = doc(&[&lines]);
        let region = described(
            &old,
            AnchorDto {
                page: 0,
                quads: Vec::new(),
                rect: Some([80.0, 660.0, 200.0, 690.0]),
                quote: String::new(),
                place: None,
            },
        );
        let mut pushed = vec!["One more line of text at the top.", ""];
        pushed.extend(lines);
        let placed = place(&Haystack::new(&doc(&[&pushed])), &region).unwrap();
        assert_eq!(placed.rect, Some([80.0, 632.0, 200.0, 662.0]));
        // The room between the two lines changed: the figure may have too.
        let mut apart = lines.to_vec();
        apart.insert(1, "");
        assert!(place(&Haystack::new(&doc(&[&apart])), &region).is_none());
    }

    #[test]
    fn what_is_in_common_is_counted_in_few_steps() {
        let slowly = |a: &[u32], b: &[u32]| {
            let mut row = vec![0; b.len() + 1];
            for x in a {
                let mut corner = 0;
                for (j, y) in b.iter().enumerate() {
                    let up: usize = row[j + 1];
                    row[j + 1] = if x == y { corner + 1 } else { up.max(row[j]) };
                    corner = up;
                }
            }
            row[b.len()]
        };
        let mut seed = 7_u32;
        let mut some = |n: usize, of: u32| -> Vec<u32> {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) % of
            };
            (0..n).map(|_| next()).collect()
        };
        for (n, k, of) in [
            (0, 5, 3),
            (1, 1, 1),
            (63, 64, 4),
            (65, 130, 9),
            (300, 200, 40),
        ] {
            let (a, b) = (some(n, of), some(k, of));
            assert_eq!(in_common(&a, &b).0, slowly(&a, &b), "{n} {k} {of}");
        }
        let (a, b) = (some(9000, 900), some(9000, 900));
        assert!(in_common(&a, &b).1 <= 9000 * (9000 / 64 + 1));
    }
}
