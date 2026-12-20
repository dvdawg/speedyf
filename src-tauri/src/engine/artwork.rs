//! What is drawn on a page: where its figures really are.
//!
//! `floats` reads a figure from the text around it, and text says nothing of
//! where a picture ends. The page's own lines, shapes and images do. They are
//! gathered here, put together where they stand together, and given to the
//! caption they stand by.

use super::floats::CaptionBlock;
use super::render::{apply, compose, Matrix, IDENTITY};
use super::text::DispMapper;
use super::types::TextRun;
use pdfium_render::prelude::*;

/// `[x0, y0, x1, y1]`, y-up.
pub type Bounds = [f32; 4];

/// One image, shape or line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawing {
    pub at: Bounds,
    pub image: bool,
}

const PATH: i32 = 2;
const IMAGE: i32 = 3;
const SHADING: i32 = 4;
const FORM: i32 = 5;
const MAX_DEPTH: u8 = 8;
/// A map or a scatter plot can have more; these already say where it is.
const MAX_OBJECTS: usize = 200_000;
const MAX_CLIP_POINTS: i32 = 64;
/// As much of the page as this is its background.
const BACKGROUND: f32 = 0.85;

/// Drawings this near one another are one picture.
const TOGETHER_PT: f32 = 14.0;
/// The same for a caption left without one: a circuit of a few small boxes.
const APART_PT: f32 = 60.0;
/// Smaller than this is a rule, a bullet, a fraction bar.
const MIN_SIDE_PT: f32 = 25.0;
const MIN_SHAPES: usize = 4;
/// Labels this near a picture are its own: ticks, the names of axes.
const LABEL_GAP_PT: f32 = 8.0;
/// The farthest a picture is from its caption.
const MAX_GAP_PT: f32 = 260.0;

pub fn union(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

pub fn area(a: Bounds) -> f32 {
    (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0)
}

pub fn overlap(a: Bounds, b: Bounds) -> f32 {
    let both = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    area(both)
}

fn near(a: Bounds, b: Bounds, gap: f32) -> bool {
    a[0] - gap < b[2] && b[0] - gap < a[2] && a[1] - gap < b[3] && b[1] - gap < a[3]
}

fn around(points: impl Iterator<Item = (f32, f32)>) -> Option<Bounds> {
    points.map(|(x, y)| [x, y, x, y]).reduce(union)
}

/// What an object is cut to, in the space it is in.
fn clip_of(b: &dyn PdfiumLibraryBindings, object: FPDF_PAGEOBJECT) -> Option<Bounds> {
    let clip = b.FPDFPageObj_GetClipPath(object);
    if clip.is_null() {
        return None;
    }
    let mut out: Option<Bounds> = None;
    for path in 0..b.FPDFClipPath_CountPaths(clip).clamp(0, 16) {
        let points = b.FPDFClipPath_CountPathSegments(clip, path);
        if !(2..=MAX_CLIP_POINTS).contains(&points) {
            continue;
        }
        let at = around((0..points).filter_map(|k| {
            let (mut x, mut y) = (0.0, 0.0);
            let segment = b.FPDFClipPath_GetPathSegment(clip, path, k);
            (b.FPDFPathSegment_GetPoint(segment, &mut x, &mut y) != 0).then_some((x, y))
        }));
        if let Some(at) = at {
            out = Some(out.map_or(at, |o| {
                [
                    o[0].max(at[0]),
                    o[1].max(at[1]),
                    o[2].min(at[2]),
                    o[3].min(at[3]),
                ]
            }));
        }
    }
    out
}

/// Whether a path leaves a mark: it is stroked, or filled with a color.
fn marks(b: &dyn PdfiumLibraryBindings, object: FPDF_PAGEOBJECT) -> bool {
    let (mut fill, mut stroke) = (0, 0);
    if b.FPDFPath_GetDrawMode(object, &mut fill, &mut stroke) == 0 || stroke != 0 {
        return true;
    }
    let (mut red, mut green, mut blue, mut alpha) = (0, 0, 0, 255);
    let known = b.FPDFPageObj_GetFillColor(object, &mut red, &mut green, &mut blue, &mut alpha);
    fill != 0 && (known == 0 || alpha > 0 && red.min(green).min(blue) < 250)
}

/// A rule across the head or the foot of the page, as a journal's is.
fn is_page_rule(at: Bounds, w: f32, h: f32) -> bool {
    at[3] - at[1] < 2.0 && at[2] - at[0] > 0.6 * w && (at[3] < 0.1 * h || at[1] > 0.9 * h)
}

/// Everything drawn on a page `w` by `h`, but its text and its background.
pub fn drawings(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, w: f32, h: f32) -> Vec<Drawing> {
    let mapper = DispMapper::new(b, page, w, h);
    let mut stack: Vec<(FPDF_PAGEOBJECT, Matrix, u8)> = (0..b.FPDFPage_CountObjects(page))
        .map(|i| (b.FPDFPage_GetObject(page, i), IDENTITY, 0))
        .collect();
    let (mut out, mut seen) = (Vec::new(), 0);
    while let Some((object, to_page, depth)) = stack.pop() {
        seen += 1;
        if seen > MAX_OBJECTS {
            break;
        }
        if object.is_null() {
            continue;
        }
        let kind = b.FPDFPageObj_GetType(object);
        if kind == FORM && depth < MAX_DEPTH {
            let mut m = FS_MATRIX {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                e: 0.0,
                f: 0.0,
            };
            let inner = if b.FPDFPageObj_GetMatrix(object, &mut m) != 0 {
                [m.a, m.b, m.c, m.d, m.e, m.f]
            } else {
                IDENTITY
            };
            let inside = compose(&to_page, &inner);
            for i in 0..b.FPDFFormObj_CountObjects(object).max(0) {
                let child = b.FPDFFormObj_GetObject(object, i as std::os::raw::c_ulong);
                stack.push((child, inside, depth + 1));
            }
            continue;
        }
        if ![PATH, IMAGE, SHADING].contains(&kind) || kind == PATH && !marks(b, object) {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (0.0, 0.0, 0.0, 0.0);
        if b.FPDFPageObj_GetBounds(object, &mut x0, &mut y0, &mut x1, &mut y1) == 0 {
            continue;
        }
        if let Some(clip) = clip_of(b, object) {
            (x0, y0) = (x0.max(clip[0]), y0.max(clip[1]));
            (x1, y1) = (x1.min(clip[2]), y1.min(clip[3]));
        }
        if x1 < x0 || y1 < y0 {
            continue;
        }
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let Some(at) = around(corners.into_iter().map(|(x, y)| apply(&to_page, x, y))) else {
            continue;
        };
        let (x, y, width, height) =
            mapper.map_box(at[0] as f64, at[2] as f64, at[1] as f64, at[3] as f64);
        let at = [
            x.max(0.0),
            y.max(0.0),
            (x + width).min(w),
            (y + height).min(h),
        ];
        if at[2] < at[0] || at[3] < at[1] || area(at) > BACKGROUND * w * h || is_page_rule(at, w, h)
        {
            continue;
        }
        out.push(Drawing {
            at,
            image: kind == IMAGE,
        });
    }
    out
}

/// A figure as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    /// With the labels around it.
    pub at: Bounds,
    /// Its drawings without them, each that stands apart.
    pub panels: Vec<Bounds>,
}

impl Art {
    /// Add a panel. A figure stands over its caption or under it, not both:
    /// when there is one over it, what was taken from under it is not its.
    /// What reaches into its caption from over it, or from under it, ends
    /// there: a frame drawn round the whole float, the box of an image.
    fn cut_at(&mut self, caption: &CaptionBlock) {
        let cut = |at: &mut Bounds| {
            let across = at[0] < caption.x1 && caption.x0 < at[2];
            let over = at[3] > caption.top && at[1] < caption.top && at[1] >= caption.bottom - 2.0;
            let under =
                at[1] < caption.bottom && at[3] > caption.bottom && at[3] <= caption.top + 2.0;
            if across && over {
                at[1] = caption.top;
            } else if across && under {
                at[3] = caption.bottom;
            }
        };
        cut(&mut self.at);
        self.panels.iter_mut().for_each(cut);
        self.panels.retain(|p| p[2] > p[0] && p[3] > p[1]);
    }

    fn add(to: &mut Option<Art>, at: Bounds, caption: &CaptionBlock) {
        let over = |at: &Bounds| at[1] >= caption.top - 6.0;
        if let Some(art) = to.as_mut().filter(|_| !caption.table_like && over(&at)) {
            art.panels.retain(|p| p[3] > caption.bottom + 6.0);
            match art.panels.iter().copied().reduce(union) {
                Some(rest) => art.at = rest,
                None => *to = None,
            }
        }
        let art = to.get_or_insert(Art {
            at,
            panels: Vec::new(),
        });
        art.at = union(art.at, at);
        art.panels.push(at);
    }
}

/// Drawings that stand together.
#[derive(Clone, Debug)]
struct Picture {
    at: Bounds,
    parts: Vec<Drawing>,
}

impl Picture {
    fn is_picture(&self) -> bool {
        self.at[2] - self.at[0] > MIN_SIDE_PT
            && self.at[3] - self.at[1] > MIN_SIDE_PT
            && (self.parts.len() >= MIN_SHAPES || self.parts.iter().any(|p| p.image))
    }

    /// More than a table's rules: an image, a curve or a shape across a good
    /// part of it.
    fn is_drawn(&self) -> bool {
        let part = |from: usize| 0.2 * (self.at[from + 2] - self.at[from]);
        let (w, h) = (part(0), part(1));
        self.parts
            .iter()
            .any(|p| p.image || p.at[2] - p.at[0] > w && p.at[3] - p.at[1] > h)
    }
}

fn bounds_of(block: &CaptionBlock) -> Bounds {
    [block.x0, block.bottom, block.x1, block.top]
}

/// The drawings put together, never over any of `apart`, the page's captions
/// and text: what is on either side of one is two figures.
fn pictures<'a>(
    drawings: impl Iterator<Item = &'a Drawing>,
    apart: &[Bounds],
    gap: f32,
) -> Vec<Picture> {
    let covers = |a: Bounds, c: Bounds| overlap(a, c) > 0.5 * area(c);
    let mut out: Vec<Picture> = Vec::new();
    for drawing in drawings {
        let mut picture = Picture {
            at: drawing.at,
            parts: vec![*drawing],
        };
        let mut i = 0;
        while i < out.len() {
            let both = union(out[i].at, picture.at);
            let over_text = || {
                apart
                    .iter()
                    .any(|&c| covers(both, c) && !covers(out[i].at, c) && !covers(picture.at, c))
            };
            if near(out[i].at, picture.at, gap) && !over_text() {
                let mut other = out.swap_remove(i);
                if other.parts.len() < picture.parts.len() {
                    std::mem::swap(&mut other, &mut picture);
                }
                picture.at = both;
                picture.parts.append(&mut other.parts);
                i = 0;
            } else {
                i += 1;
            }
        }
        out.push(picture);
    }
    out.retain(Picture::is_picture);
    out
}

/// Whether a figure's caption is set beside the picture, level with it.
fn beside(picture: Bounds, caption: &CaptionBlock) -> bool {
    let [x0, y0, x1, y1] = picture;
    let level = caption.top < y1 + 6.0 && caption.bottom > y0 - 6.0;
    let gap = (x0 - caption.x1).max(caption.x0 - x1);
    !caption.table_like && level && (0.0..40.0).contains(&gap)
}

/// How far a picture is from a figure as far as it is known: its caption, and
/// the pictures already given to it. None when it cannot be part of it.
fn distance(
    picture: Bounds,
    caption: &CaptionBlock,
    art: Option<Bounds>,
    apart: &[Bounds],
) -> Option<f32> {
    let [x0, y0, x1, y1] = picture;
    let known = art.map_or(bounds_of(caption), |art| union(art, bounds_of(caption)));
    let across = x1.min(known[2] + 40.0) - x0.max(known[0] - 40.0);
    let share = across / (x1 - x0).min(known[2] - known[0] + 80.0);
    if share < 0.2 {
        return None;
    }
    // Over its caption, as figures are, or else under it or beside it.
    let (gap, between, cost) = if y0 >= known[3] - 6.0 {
        let cost = if caption.table_like { 12.0 } else { 0.0 };
        (y0 - known[3], [known[3], y0], cost)
    } else if y1 <= known[1] + 6.0 {
        let has_one_over = art.is_some_and(|art| art[1] >= caption.top - 6.0);
        let gap = known[1] - y1;
        let cost = match (caption.table_like, has_one_over) {
            (true, _) if art.is_none() => 0.0,
            (true, _) => 150.0,
            (false, false) => 40.0 + 0.5 * gap,
            // What is under it is another's.
            (false, true) => return None,
        };
        (gap, [y1, known[1]], cost)
    } else {
        (0.0, [0.0, 0.0], 0.0)
    };
    let text_between = apart.iter().any(|p| {
        let middle = (p[1] + p[3]) / 2.0;
        middle > between[0] && middle < between[1] && p[0] < x1 && x0 < p[2]
    });
    (gap < MAX_GAP_PT && !text_between).then_some(gap + cost + 60.0 * (1.0 - share.min(1.0)))
}

/// The picture of each caption that has one, its labels with it; `prose` is
/// the page's lines of running text, its captions left out.
pub fn of_captions(
    drawings: &[Drawing],
    captions: &[CaptionBlock],
    runs: &[TextRun],
    prose: &[Bounds],
) -> Vec<Option<Art>> {
    let mut out: Vec<Option<Art>> = vec![None; captions.len()];
    if captions.is_empty() || drawings.is_empty() {
        return out;
    }
    let apart: Vec<Bounds> = (prose.iter().copied())
        .chain(captions.iter().map(bounds_of))
        .collect();
    let all: Vec<usize> = (0..captions.len()).collect();
    let close = pictures(drawings.iter(), &apart, TOGETHER_PT);
    give(close, captions, &all, &apart, &mut out);
    let without: Vec<usize> = (all.into_iter())
        .filter(|&k| out[k].is_none() && !captions[k].table_like)
        .collect();
    if !without.is_empty() {
        let given: Vec<Bounds> = out.iter().flatten().map(|art| art.at).collect();
        let free = (drawings.iter()).filter(|d| !given.iter().any(|&g| near(g, d.at, 1.0)));
        let loose = pictures(free, &apart, APART_PT);
        give(loose, captions, &without, &apart, &mut out);
    }
    for (k, art) in out.iter_mut().enumerate() {
        if let Some(art) = art {
            art.at = with_labels(art.at, k, captions, runs, prose);
            art.cut_at(&captions[k]);
        }
    }
    out
}

/// Give each picture to the caption of `to` it stands by.
fn give(
    mut left: Vec<Picture>,
    captions: &[CaptionBlock],
    to: &[usize],
    apart: &[Bounds],
    out: &mut [Option<Art>],
) {
    let reach = |art: &Option<Art>| art.as_ref().map(|art| art.at);
    // Beside its caption, when no other is near over or under it.
    left.retain(|picture| {
        let of = to
            .iter()
            .find(|&&k| out[k].is_none() && beside(picture.at, &captions[k]));
        let other = to.iter().any(|&k| {
            distance(picture.at, &captions[k], reach(&out[k]), apart).is_some_and(|far| far < 100.0)
        });
        let Some(&k) = of.filter(|_| !other) else {
            return true;
        };
        Art::add(&mut out[k], picture.at, &captions[k]);
        false
    });
    // The nearest first: a figure of several rows is found row by row.
    loop {
        let mut nearest: Option<(f32, usize, usize)> = None;
        for (i, picture) in left.iter().enumerate() {
            for &k in to {
                let drawn = captions[k].table_like && picture.is_drawn();
                let cost = if drawn { 60.0 } else { 0.0 };
                let far =
                    distance(picture.at, &captions[k], reach(&out[k]), apart).map(|far| far + cost);
                if let Some(far) = far.filter(|&far| nearest.is_none_or(|n| far < n.0)) {
                    nearest = Some((far, i, k));
                }
            }
        }
        let Some((_, i, best)) = nearest else {
            return;
        };
        let picture = left.swap_remove(i);
        // Figures side by side, drawn close: each drawing is of the caption
        // it is over.
        let first = &captions[best];
        let level: Vec<usize> = (to.iter().copied())
            .filter(|&k| {
                let c = &captions[k];
                c.table_like == first.table_like
                    && (c.top - first.top).abs() < 1.5 * first.line_h
                    && c.x0 < picture.at[2]
                    && c.x1 > picture.at[0]
            })
            .collect();
        if level.len() < 2 {
            Art::add(&mut out[best], picture.at, first);
            continue;
        }
        let mut split: Vec<Option<Bounds>> = vec![None; captions.len()];
        for part in &picture.parts {
            let middle = (part.at[0] + part.at[2]) / 2.0;
            let off = |k: usize| {
                let c = &captions[k];
                (c.x0 - middle).max(middle - c.x1).max(0.0)
            };
            if let Some(&k) = level.iter().min_by(|&&a, &&b| off(a).total_cmp(&off(b))) {
                split[k] = Some(split[k].map_or(part.at, |at| union(at, part.at)));
            }
        }
        for (k, at) in split.into_iter().enumerate() {
            if let Some(at) = at {
                Art::add(&mut out[k], at, &captions[k]);
            }
        }
    }
}

/// The picture with the labels around it, and what stands between it and its
/// caption: the names of its parts.
fn with_labels(
    mut at: Bounds,
    of: usize,
    captions: &[CaptionBlock],
    runs: &[TextRun],
    prose: &[Bounds],
) -> Bounds {
    let caption = &captions[of];
    let boxed = |r: &TextRun| [r.x, r.y, r.x + r.w, r.y + r.h];
    let labels: Vec<Bounds> = runs
        .iter()
        .filter(|r| r.w > 0.0 && r.h > 0.0 && !r.text.trim().is_empty())
        .map(boxed)
        .filter(|r| {
            let on = |b: Bounds| overlap(*r, b) > 0.3 * area(*r);
            !captions.iter().any(|c| on(bounds_of(c))) && !prose.iter().any(|&p| on(p))
        })
        .collect();
    for _ in 0..3 {
        for &label in &labels {
            if near(at, label, LABEL_GAP_PT) {
                at = union(at, label);
            }
        }
    }
    // Its titles, set a little over it; not a heading, at the text's edge.
    let edge = |x: f32| {
        (prose.iter().map(|p| p[0]))
            .chain([caption.x0])
            .any(|edge| (edge - x).abs() < 3.0)
    };
    let over = at;
    for &label in &labels {
        let gap = label[1] - over[3];
        let inside = label[0] > over[0] - 4.0 && label[2] < over[2] + 4.0;
        if inside && gap > 0.0 && gap < 1.5 * (label[3] - label[1]) && !edge(label[0]) {
            at = union(at, label);
        }
    }
    for &label in &labels {
        let middle = (label[1] + label[3]) / 2.0;
        let between =
            middle > caption.top && middle < at[1] || middle < caption.bottom && middle > at[3];
        if between && label[0] < at[2] && at[0] < label[2] {
            at = union(at, label);
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caption(label: &str, x0: f32, x1: f32, top: f32) -> CaptionBlock {
        CaptionBlock {
            label: label.into(),
            table_like: label.starts_with('T'),
            x: x0,
            x0,
            x1,
            top,
            bottom: top - 10.0,
            line_h: 10.0,
        }
    }

    /// A plot: its frame and what is in it.
    fn plot(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Drawing> {
        let line = |at| Drawing { at, image: false };
        vec![
            line([x0, y0, x1, y0]),
            line([x0, y1, x1, y1]),
            line([x0, y0, x0, y1]),
            line([x1, y0, x1, y1]),
            line([x0 + 5.0, y0 + 5.0, x1 - 5.0, y1 - 5.0]),
        ]
    }

    fn places(
        drawings: &[Drawing],
        captions: &[CaptionBlock],
        runs: &[TextRun],
        prose: &[Bounds],
    ) -> Vec<Option<Bounds>> {
        (of_captions(drawings, captions, runs, prose).into_iter())
            .map(|art| art.map(|art| art.at))
            .collect()
    }

    fn run(text: &str, x: f32, y: f32, w: f32) -> TextRun {
        TextRun {
            text: text.into(),
            start: 0,
            x,
            y,
            w,
            h: 8.0,
            edges: Vec::new(),
            math: Vec::new(),
        }
    }

    #[test]
    fn a_figure_is_its_drawing_with_its_labels() {
        let captions = [caption("Figure 1", 100.0, 500.0, 400.0)];
        let runs = [
            run("0.5", 150.0, 450.0, 12.0),
            run("steps", 250.0, 428.0, 30.0),
            run("(a) Loss", 250.0, 408.0, 40.0),
            run("Title", 250.0, 611.0, 40.0),
            run("Heading", 100.0, 625.0, 60.0),
        ];
        let found = places(&plot(165.0, 440.0, 400.0, 600.0), &captions, &runs, &[]);
        assert_eq!(found, [Some([150.0, 408.0, 400.0, 619.0])]);
    }

    #[test]
    fn captions_part_one_figure_from_another() {
        let captions = [
            caption("Figure 1", 100.0, 300.0, 500.0),
            caption("Figure 2", 100.0, 300.0, 300.0),
        ];
        let mut drawn = plot(100.0, 502.0, 300.0, 600.0);
        drawn.extend(plot(100.0, 302.0, 300.0, 489.0));
        let found = places(&drawn, &captions, &[], &[]);
        assert_eq!(found[0], Some([100.0, 502.0, 300.0, 600.0]));
        assert_eq!(found[1], Some([100.0, 302.0, 300.0, 489.0]));
        // Side by side, and drawn close together.
        let captions = [
            caption("Figure 1", 100.0, 290.0, 500.0),
            caption("Figure 2", 310.0, 500.0, 500.0),
        ];
        let mut drawn = plot(100.0, 510.0, 298.0, 600.0);
        drawn.extend(plot(304.0, 510.0, 500.0, 600.0));
        let found = places(&drawn, &captions, &[], &[]);
        assert_eq!(found[0], Some([100.0, 510.0, 298.0, 600.0]));
        assert_eq!(found[1], Some([304.0, 510.0, 500.0, 600.0]));
    }

    #[test]
    fn a_figure_of_small_parts_set_apart_is_found() {
        let captions = [
            caption("Table 1", 100.0, 500.0, 420.0),
            caption("Figure 1", 100.0, 500.0, 200.0),
        ];
        let part = |x: f32, y: f32| Drawing {
            at: [x, y, x + 20.0, y + 20.0],
            image: false,
        };
        let circuit = [
            part(150.0, 220.0),
            part(200.0, 220.0),
            part(150.0, 270.0),
            part(200.0, 270.0),
        ];
        let found = places(&circuit, &captions, &[], &[]);
        assert_eq!(found, [None, Some([150.0, 220.0, 220.0, 290.0])]);
    }

    #[test]
    fn a_figure_ends_at_its_caption() {
        let captions = [caption("Figure 1", 100.0, 500.0, 400.0)];
        // Its frame reaches down over the caption's first line.
        let drawn = plot(100.0, 395.0, 500.0, 600.0);
        let found = places(&drawn, &captions, &[], &[]);
        assert_eq!(found, [Some([100.0, 400.0, 500.0, 600.0])]);
    }

    #[test]
    fn a_table_close_under_a_caption_is_not_its_figure() {
        let captions = [caption("Figure 1", 100.0, 500.0, 400.0)];
        // The table is the nearer: its figure's names of parts are between.
        let mut drawn = plot(100.0, 480.0, 500.0, 600.0);
        drawn.extend(plot(100.0, 330.0, 500.0, 385.0));
        let found = places(&drawn, &captions, &[], &[]);
        assert_eq!(found, [Some([100.0, 480.0, 500.0, 600.0])]);
    }

    #[test]
    fn a_caption_may_stand_beside_its_figure() {
        let captions = [caption("Figure 1", 330.0, 520.0, 515.0)];
        let found = places(&plot(60.0, 400.0, 315.0, 520.0), &captions, &[], &[]);
        assert_eq!(found, [Some([60.0, 400.0, 315.0, 520.0])]);
    }

    #[test]
    fn rows_of_panels_are_one_figure() {
        let captions = [
            caption("Figure 1", 100.0, 500.0, 700.0),
            caption("Figure 2", 100.0, 500.0, 200.0),
        ];
        // The first has its picture; the rows under it are the second's,
        // the top one nearer the first.
        let mut drawn = plot(100.0, 710.0, 500.0, 780.0);
        for y in [220.0, 380.0, 540.0] {
            drawn.extend(plot(100.0, y, 280.0, y + 135.0));
            drawn.extend(plot(320.0, y, 500.0, y + 135.0));
        }
        let found = places(&drawn, &captions, &[], &[]);
        assert_eq!(found[0], Some([100.0, 710.0, 500.0, 780.0]));
        assert_eq!(found[1], Some([100.0, 220.0, 500.0, 675.0]));
        let art = of_captions(&drawn, &captions, &[], &[]).swap_remove(1);
        assert_eq!(art.map(|art| art.panels.len()), Some(6));
    }

    #[test]
    fn text_between_means_it_is_not_the_captions() {
        let captions = [caption("Figure 1", 100.0, 500.0, 400.0)];
        let drawn = plot(100.0, 500.0, 500.0, 600.0);
        let prose = [[100.0, 450.0, 500.0, 460.0]];
        assert_eq!(places(&drawn, &captions, &[], &prose), [None]);
        // A table's rules are the table's.
        let captions = [
            caption("Table 1", 100.0, 500.0, 480.0),
            caption("Figure 1", 100.0, 500.0, 200.0),
        ];
        let found = places(&plot(100.0, 380.0, 500.0, 465.0), &captions, &[], &[]);
        assert_eq!((found[0].is_some(), found[1]), (true, None));
    }
}
