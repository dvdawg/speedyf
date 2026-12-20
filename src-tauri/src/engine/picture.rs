//! Whether two pictures look the same: a figure in two versions of a
//! document, drawn again, moved, or at another size.
//!
//! Both are brought to one size and compared point by point. A line drawn a
//! hair to the side is the same line, so each point is looked for near its
//! place and not only at it.

use super::artwork::Bounds;
use pdfium_render::prelude::*;

/// Points along the longer side of a picture as it is compared.
const LONG: f32 = 560.0;
/// Smaller ones are not drawn so much larger than they are.
const MAX_SCALE: f32 = 3.0;
/// Room around a picture as it is drawn, in points.
const ROOM_PT: f32 = 2.0;
/// Lighter than this is paper.
const PAPER: u8 = 236;
/// How far from its place a point may be found.
const REACH: usize = 3;
/// How unlike two colors may be and be one, of 255.
const ALIKE: i32 = 48;
/// Points unlike in one square that are a change: a line put elsewhere is
/// about forty, softened as these are, and the least a reader sees about
/// seventy (versions.md sec. 4.7).
const SEEN: usize = 50;
/// The squares a difference is told by.
const CELL: usize = 14;

#[derive(Clone, Debug)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[u8; 3]>,
    /// Where on the page it is drawn, without the paper around it.
    pub ink: Option<Bounds>,
}

impl Raster {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        self.rgb[y * self.w + x]
    }

    /// The columns and rows that have anything on them: `[x0, y0, x1, y1]`.
    fn inked(&self) -> Option<[usize; 4]> {
        let mut out: Option<[usize; 4]> = None;
        for (i, _) in self.rgb.iter().enumerate().filter(|(_, &c)| inked(c)) {
            let (x, y) = (i % self.w, i / self.w);
            let [x0, y0, x1, y1] = out.unwrap_or([x, y, x + 1, y + 1]);
            out = Some([x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]);
        }
        out
    }

    fn trimmed(&self) -> Option<Raster> {
        let [x0, y0, x1, y1] = self.inked()?;
        let rgb = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| self.at(x, y))
            .collect();
        Some(Raster {
            w: x1 - x0,
            h: y1 - y0,
            rgb,
            ink: self.ink,
        })
    }

    /// Each point the mean of it and those around it: a thin line is one dark
    /// row or two grey ones by where it happens to fall.
    fn softened(&self) -> Raster {
        let mut rgb = Vec::with_capacity(self.rgb.len());
        for y in 0..self.h {
            for x in 0..self.w {
                let (mut sum, mut n) = ([0u32; 3], 0);
                for ty in y.saturating_sub(1)..(y + 2).min(self.h) {
                    for tx in x.saturating_sub(1)..(x + 2).min(self.w) {
                        for (s, c) in sum.iter_mut().zip(self.at(tx, ty)) {
                            *s += u32::from(c);
                        }
                        n += 1;
                    }
                }
                rgb.push(sum.map(|s| (s / n) as u8));
            }
        }
        Raster { rgb, ..*self }
    }

    /// At another size, each point the mean of those it stands for.
    fn resized(&self, w: usize, h: usize) -> Raster {
        // A row more or less is rounding: nothing is gained by blurring it.
        if self.w.abs_diff(w) <= REACH && self.h.abs_diff(h) <= REACH {
            let rgb = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| self.at(x.min(self.w - 1), y.min(self.h - 1)))
                .collect();
            return Raster {
                w,
                h,
                rgb,
                ink: self.ink,
            };
        }
        let span = |k: usize, n: usize, of: usize| {
            let from = k * of / n;
            (from, ((k + 1) * of).div_ceil(n).clamp(from + 1, of))
        };
        let mut rgb = Vec::with_capacity(w * h);
        for y in 0..h {
            let (y0, y1) = span(y, h, self.h);
            for x in 0..w {
                let (x0, x1) = span(x, w, self.w);
                let mut sum = [0u32; 3];
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        for (s, c) in sum.iter_mut().zip(self.at(sx, sy)) {
                            *s += u32::from(c);
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                rgb.push(sum.map(|s| (s / n) as u8));
            }
        }
        Raster {
            w,
            h,
            rgb,
            ink: self.ink,
        }
    }
}

fn inked(c: [u8; 3]) -> bool {
    c.iter().any(|&c| c < PAPER)
}

fn alike(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= ALIKE)
}

/// What is at `at` on a page `size`, drawn for comparing; `along` points on
/// its longer side, when that is to be what another one's is.
pub fn raster(
    b: &dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    size: [f32; 2],
    at: Bounds,
    along: Option<f32>,
) -> Option<Raster> {
    let long = (at[2] - at[0]).max(at[3] - at[1]);
    let scale = along.map_or((LONG / long).min(MAX_SCALE), |along| along / long);
    let at = [
        (at[0] - ROOM_PT).max(0.0),
        (at[1] - ROOM_PT).max(0.0),
        (at[2] + ROOM_PT).min(size[0]),
        (at[3] + ROOM_PT).min(size[1]),
    ];
    let (across, down) = (at[2] - at[0], at[3] - at[1]);
    if across < 4.0 || down < 4.0 || !scale.is_finite() || scale * across.max(down) > 4_000.0 {
        return None;
    }
    let (w, h) = (
        (across * scale).round() as i32,
        (down * scale).round() as i32,
    );
    let bitmap = b.FPDFBitmap_Create(w, h, 0);
    if bitmap.is_null() {
        return None;
    }
    b.FPDFBitmap_FillRect(bitmap, 0, 0, w, h, 0xFFFF_FFFF);
    b.FPDF_RenderPageBitmap(
        bitmap,
        page,
        (-at[0] * scale).round() as i32,
        (-(size[1] - at[3]) * scale).round() as i32,
        (size[0] * scale).round() as i32,
        (size[1] * scale).round() as i32,
        0,
        0,
    );
    let stride = b.FPDFBitmap_GetStride(bitmap) as usize;
    let buffer = b.FPDFBitmap_GetBuffer(bitmap) as *const u8;
    let out = (!buffer.is_null()).then(|| {
        // SAFETY: PDFium's buffer is `stride` by `h` until it is destroyed.
        let bytes = unsafe { std::slice::from_raw_parts(buffer, stride * h as usize) };
        let rgb = (0..h as usize)
            .flat_map(|y| (0..w as usize).map(move |x| y * stride + 4 * x))
            .map(|p| [bytes[p + 2], bytes[p + 1], bytes[p]])
            .collect();
        Raster {
            w: w as usize,
            h: h as usize,
            rgb,
            ink: None,
        }
    });
    b.FPDFBitmap_Destroy(bitmap);
    let mut out = out?;
    out.ink = out.inked().map(|px| {
        let [x0, y0, x1, y1] = px.map(|p| p as f32 / scale);
        [at[0] + x0, at[3] - y1, at[0] + x1, at[3] - y0]
    });
    Some(out)
}

/// How two pictures differ.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Unlike {
    /// Of what is drawn in either, the share that is not in the other.
    pub share: f32,
    /// The most points that differ in one square of `CELL`.
    pub worst: usize,
    /// How much wider for its height one is than the other: 1 for the same.
    pub stretch: f32,
}

impl Unlike {
    pub fn is_change(&self) -> bool {
        self.worst >= SEEN || self.stretch > 1.06
    }
}

/// How long to draw two pictures for each to be as large as the other, from
/// where they are drawn (`Raster::ink`).
pub fn same_length(a: Bounds, b: Bounds) -> f32 {
    let long = |r: Bounds| (r[2] - r[0]).max(r[3] - r[1]);
    (MAX_SCALE * long(a).min(long(b))).min(LONG)
}

pub fn unlike(a: &Raster, b: &Raster) -> Unlike {
    let (a, b) = match (a.trimmed(), b.trimmed()) {
        (Some(a), Some(b)) => (a, b),
        (None, None) => {
            return Unlike {
                stretch: 1.0,
                ..Unlike::default()
            }
        }
        _ => {
            return Unlike {
                share: 1.0,
                worst: CELL * CELL,
                stretch: 1.0,
            }
        }
    };
    let shape = |r: &Raster| r.w as f32 / r.h as f32;
    let stretch = (shape(&a) / shape(&b)).max(shape(&b) / shape(&a));
    let (w, h) = (a.w.min(b.w), a.h.min(b.h));
    let (a, b) = (a.resized(w, h).softened(), b.resized(w, h).softened());
    let (mut ink, mut bad) = (0, 0);
    let mut cells = vec![0usize; w.div_ceil(CELL) * h.div_ceil(CELL)];
    for (from, to) in [(&a, &b), (&b, &a)] {
        for y in 0..h {
            for x in 0..w {
                let point = from.at(x, y);
                if !inked(point) {
                    continue;
                }
                ink += 1;
                let found = (y.saturating_sub(REACH)..(y + REACH + 1).min(h)).any(|ty| {
                    (x.saturating_sub(REACH)..(x + REACH + 1).min(w))
                        .any(|tx| alike(point, to.at(tx, ty)))
                });
                if !found {
                    bad += 1;
                    cells[y / CELL * w.div_ceil(CELL) + x / CELL] += 1;
                }
            }
        }
    }
    Unlike {
        share: bad as f32 / ink.max(1) as f32,
        worst: cells.into_iter().max().unwrap_or(0),
        stretch,
    }
}
