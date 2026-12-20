//! What figures are cut to, over a folder of papers: how often the page has
//! a drawing for a caption, and how that differs from what its text alone
//! says. With `SPEEDYF_FIGURES_OUT`, both cuts of every figure as images.

use super::artwork::{area, drawings, overlap};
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
                let Some((_, art)) = with.iter().find(|(b, _)| *b == block) else {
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
