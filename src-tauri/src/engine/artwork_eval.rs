//! What figures are cut to, over a folder of papers: how often the page has
//! a drawing for a caption, and how that differs from what its text alone
//! says. With `SPEEDYF_FIGURES_OUT`, both cuts of every figure as images.

use super::artwork::{area, drawings, overlap, Art, Bounds};
use super::floats::{drawn_figures, float_for_caption};
use super::{pdfium_init, render, text};
use pdfium_render::prelude::*;
use std::time::Instant;

#[test]
#[ignore = "needs SPEEDYF_FIGURES_DIR"]
fn figures_of_papers() {
    let Ok(dir) = std::env::var("SPEEDYF_FIGURES_DIR") else {
        return;
    };
    let out = std::env::var("SPEEDYF_FIGURES_OUT").ok();
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let mut files: Vec<_> = (std::fs::read_dir(dir).expect("folder"))
        .filter_map(|f| Some(f.ok()?.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "pdf"))
        .collect();
    files.sort();
    let (mut figures, mut found, mut cut, mut loose, mut slowest) = (0, 0, 0, 0, 0.0_f32);
    for path in &files {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let doc = render::open_document(b, &path.to_string_lossy(), None).expect("opens");
        let mut spent = 0.0;
        for i in 0..b.FPDF_GetPageCount(doc) {
            let [w, h] = render::page_display_size(b, doc, i).unwrap_or([612.0, 792.0]);
            let page = b.FPDF_LoadPage(doc, i);
            let runs = text::extract_page(b, page, w, h).runs;
            let started = Instant::now();
            let drawn = drawings(b, page, w, h);
            let with = drawn_figures(&runs, &drawn, w, h);
            spent += 1000.0 * started.elapsed().as_secs_f32();
            for block in super::floats::caption_blocks(&runs) {
                if block.table_like {
                    continue;
                }
                figures += 1;
                let at = |drawn| float_for_caption(&runs, drawn, w, h, block.x, block.top - 1.0);
                let label = block.label.replace(' ', "");
                let Some((_, Art { at: art, panels })) = with.iter().find(|(b, _)| *b == block)
                else {
                    println!("none {name} p{} {label}", i + 1);
                    if std::env::var("SPEEDYF_FIGURES_WHY").is_ok() {
                        let images = drawn.iter().filter(|d| d.image).count();
                        let all = drawn.iter().map(|d| d.at).reduce(super::artwork::union);
                        println!(
                            "  {block:?}\n  {} drawn, {images} images, {all:.0?}",
                            drawn.len()
                        );
                    }
                    continue;
                };
                found += 1;
                let (Some(old), Some(new)) = (at(&[][..]), at(&drawn[..])) else {
                    continue;
                };
                let corners = |r: [f32; 4]| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
                let kept = overlap(corners(old), *art) / area(*art).max(1.0);
                let filled = overlap(corners(old), corners(new)) / area(corners(old)).max(1.0);
                cut += usize::from(kept < 0.97);
                loose += usize::from(kept >= 0.97 && filled < 0.75);
                println!("{name} p{} {label} {art:.0?} kept {kept:.2}", i + 1);
                if std::env::var("SPEEDYF_FIGURES_WHY").is_ok() {
                    println!("  {panels:.0?} {block:?}");
                }
                let Some(out) = &out else { continue };
                for (which, r) in [("a", old), ("b", new)] {
                    let tile = super::preview::rect_to_tile(r, h, 1000);
                    let png = format!("{out}/{name}-p{:02}-{label}-{which}.png", i + 1);
                    let made =
                        render::render_page(b, page, [w, h], 1.0, 0, Some(tile), false, || false);
                    std::fs::write(png, made.expect("renders").png).expect("writes");
                }
            }
            b.FPDF_ClosePage(page);
        }
        slowest = slowest.max(spent);
        b.FPDF_CloseDocument(doc);
    }
    println!(
        "{figures} figures: drawn {found}; text alone cut {cut} of them short and was loose on {loose}; slowest paper {slowest:.0} ms"
    );
}

/// How alike each figure is in two versions of a paper (`name-v1.pdf`,
/// `name-v2.pdf`), with both as images in `SPEEDYF_FIGURES_OUT`.
#[test]
#[ignore = "needs SPEEDYF_FIGURES_DIR"]
fn figures_of_versions() {
    use super::picture::{raster, same_length, unlike, Unlike};
    use std::collections::HashSet;
    let Ok(dir) = std::env::var("SPEEDYF_FIGURES_DIR") else {
        return;
    };
    let out = std::env::var("SPEEDYF_FIGURES_OUT").ok();
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    struct Found {
        label: String,
        words: HashSet<String>,
        page: i32,
        labels: Vec<String>,
        art: Art,
        png: Vec<u8>,
    }
    let words_in = |runs: &[super::types::TextRun], at: [f32; 4]| -> Vec<String> {
        let mut words: Vec<String> = runs
            .iter()
            .filter(|r| overlap([r.x, r.y, r.x + r.w, r.y + r.h], at) > 0.5 * r.w * r.h)
            .flat_map(|r| r.text.split_whitespace().map(str::to_lowercase))
            .collect();
        words.sort();
        words
    };
    let read = |path: &std::path::Path| -> Vec<Found> {
        let doc = render::open_document(b, &path.to_string_lossy(), None).expect("opens");
        let mut found = Vec::new();
        for i in 0..b.FPDF_GetPageCount(doc) {
            let [w, h] = render::page_display_size(b, doc, i).unwrap_or([612.0, 792.0]);
            let page = b.FPDF_LoadPage(doc, i);
            let runs = text::extract_page(b, page, w, h).runs;
            for (c, art) in drawn_figures(&runs, &drawings(b, page, w, h), w, h) {
                let at = art.at;
                let r = [at[0], at[1], at[2] - at[0], at[3] - at[1]];
                let tile = super::preview::rect_to_tile(r, h, 1000);
                let png = render::render_page(b, page, [w, h], 1.0, 0, Some(tile), false, || false);
                found.push(Found {
                    label: c.label.clone(),
                    words: words_in(&runs, [c.x0, c.bottom, c.x1, c.top])
                        .into_iter()
                        .collect(),
                    page: i + 1,
                    labels: words_in(&runs, at),
                    art,
                    png: png.expect("renders").png,
                });
            }
            b.FPDF_ClosePage(page);
        }
        b.FPDF_CloseDocument(doc);
        found
    };
    // One place in each, drawn and then drawn again at one size.
    let one = |docs: [FPDF_DOCUMENT; 2], pages: [i32; 2], at: [Bounds; 2]| -> Unlike {
        let draw = |k: usize, at: Bounds, along: Option<f32>| {
            let size = render::page_display_size(b, docs[k], pages[k] - 1).expect("size");
            let page = b.FPDF_LoadPage(docs[k], pages[k] - 1);
            let drawn = raster(b, page, size, at, along);
            b.FPDF_ClosePage(page);
            drawn.expect("draws")
        };
        let (x, y) = (draw(0, at[0], None), draw(1, at[1], None));
        let first = unlike(&x, &y);
        let (Some(p), Some(q)) = (x.ink, y.ink) else {
            return first;
        };
        if !first.is_change() {
            return first;
        }
        let along = Some(same_length(p, q));
        unlike(&draw(0, p, along), &draw(1, q, along))
    };
    let mut files: Vec<_> = (std::fs::read_dir(dir).expect("folder"))
        .filter_map(|f| Some(f.ok()?.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "pdf"))
        .collect();
    files.sort();
    let paper = |p: &std::path::Path| -> String {
        let name = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        name.rsplit_once("-v").map_or(name.clone(), |n| n.0.into())
    };
    for pair in files.windows(2).filter(|p| paper(&p[0]) == paper(&p[1])) {
        let (mut old, new) = (read(&pair[0]), read(&pair[1]));
        let docs = [0, 1].map(|k: usize| {
            render::open_document(b, &pair[k].to_string_lossy(), None).expect("opens")
        });
        for f in new {
            let like = |g: &Found| {
                let both = f.words.intersection(&g.words).count() as f32;
                both / f.words.union(&g.words).count().max(1) as f32
                    + if f.label == g.label { 0.3 } else { 0.0 }
            };
            let best = (0..old.len()).max_by(|&x, &y| like(&old[x]).total_cmp(&like(&old[y])));
            let Some(k) = best.filter(|&k| like(&old[k]) > 0.5) else {
                println!("ALONE {} {} p{}", paper(&pair[1]), f.label, f.page);
                continue;
            };
            let g = old.swap_remove(k);
            let started = Instant::now();
            let pages = [g.page, f.page];
            let whole = one(docs, pages, [g.art.at, f.art.at]);
            let mut panels: Vec<Unlike> = Vec::new();
            if g.art.panels.len() == f.art.panels.len() {
                let sorted = |art: &Art| {
                    let mut p = art.panels.clone();
                    p.sort_by(|a, b| {
                        let row = |r: &Bounds| (-r[1] / 20.0).round();
                        row(a).total_cmp(&row(b)).then(a[0].total_cmp(&b[0]))
                    });
                    p
                };
                for (p, q) in sorted(&g.art).into_iter().zip(sorted(&f.art)) {
                    panels.push(one(docs, pages, [p, q]));
                }
            }
            let by_panel = panels.iter().copied().max_by_key(|u| u.worst);
            let u = by_panel.filter(|u| u.worst < whole.worst).unwrap_or(whole);
            let id = format!(
                "{}-p{:02}-{}",
                paper(&pair[1]),
                f.page,
                f.label.replace(' ', "")
            );
            println!(
                "PAIR {:.4} {:3} {:.3} {} {id} {:.0}ms {} panels, whole {}",
                u.share,
                u.worst,
                u.stretch,
                if f.labels == g.labels {
                    "same-words"
                } else {
                    "words-differ"
                },
                1000.0 * started.elapsed().as_secs_f32(),
                panels.len(),
                whole.worst
            );
            if let Some(out) = &out {
                std::fs::write(format!("{out}/{id}-a.png"), g.png).expect("writes");
                std::fs::write(format!("{out}/{id}-b.png"), f.png).expect("writes");
            }
        }
    }
}
