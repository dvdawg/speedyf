//! Measure the comparison (`compare`) where the answer is known: LaTeX
//! compiled, edited in one known way, and compiled again. Needs pdflatex.
//!
//!   cargo test --manifest-path src-tauri/Cargo.toml compare_synthetic -- --ignored --nocapture
//!
//! The gate (versions.md sec. 4.4): an unchanged source reports nothing,
//! every edit is found, and nothing else is reported.
//!
//! And any two files, or one against itself, with the time each part takes:
//!
//!   SPEEDYF_COMPARE="old.pdf;new.pdf" cargo test --release ... compare_files -- --ignored --nocapture

use crate::engine::compare::{compare, rows_of, ChangeKind, Comparison, DocChange};
use crate::engine::doctext::{DocText, PageText};
use crate::engine::{pdfium_init, render, text};
use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn read(b: &dyn PdfiumLibraryBindings, path: &Path) -> DocText {
    let raw = render::open_document(b, &path.to_string_lossy(), None).expect("opens");
    let pages: Vec<PageText> = (0..b.FPDF_GetPageCount(raw))
        .map(|i| {
            let size = render::page_display_size(b, raw, i).unwrap_or([612.0, 792.0]);
            let page = b.FPDF_LoadPage(raw, i);
            let runs = text::extract_page(b, page, size[0], size[1]).runs;
            b.FPDF_ClosePage(page);
            PageText::new(i as u32, size, runs)
        })
        .collect();
    b.FPDF_CloseDocument(raw);
    DocText::build(&pages)
}

/// Everything it says, for reading.
fn print(out: &Comparison) {
    for c in &out.changes {
        println!(
            "    {:?} p{} y{:.0} lines {}/{}{}\n      - {}\n      + {}",
            c.kind,
            c.page + 1,
            c.at[1],
            c.old_lines.len(),
            c.new_lines.len(),
            if c.broken { " broken" } else { "" },
            c.old_text,
            c.new_text
        );
    }
    println!(
        "    {} changes, {} renumbered",
        out.changes.len(),
        out.renumbered
    );
}

#[derive(Clone, Copy)]
enum Layout {
    One,
    Two,
}

/// A paper of some pages, all of its own words, so a match is a match. `k`
/// numbers the paragraphs.
const SECTIONS: &[(&str, &str, &[&str])] = &[
    ("Introduction", "intro", &[
        "Binary search finds an item in a sorted list of $n$ items with $L=\\lceil\\log_2 n\\rceil$ comparisons, provided that every comparison is correct. In many settings it is not: a rater misjudges two items, a sensor returns a noisy reading, or a test fails at random. A single wrong answer then sends the search into the wrong half of the list, and nothing later can bring it back \\cite{feige,karp}.",
        "The simplest remedy is to repeat each comparison. This note works out how many repetitions are enough, and what they cost in total. We assume that errors are independent, that the error probability $p$ is the same for every comparison, and that $p$ is known\\footnote{An upper bound on this probability would do, at the price of some extra comparisons in the easy cases.}. Our main result is Theorem~\\ref{thm:main}, proved in Section~\\ref{sec:method}.",
        "Earlier work considers adversarial mistakes, where an opponent may lie a bounded number of times \\cite{rivest}. The random model is gentler and leads to simpler procedures. It is also the one that fits measurements and crowds, where a mistake has no purpose.",
    ]),
    ("Method", "method", &[
        "At each of the $L$ levels the search compares the target with the middle item of the current range and keeps one half. We repeat the comparison $k$ times, with $k$ odd, and follow the majority. This keeps the probability of a wrong turn small at every level.",
        "\\begin{lemma}\\label{lem:lead} If a comparison is wrong with probability $p$, the majority of $k$ answers is wrong with probability at most $e^{-2k(1/2-p)^2}$.\\end{lemma}",
        "There are $L$ levels, so by the union bound it is enough for each level to fail with probability at most $\\delta/L$. This holds as soon as \\begin{equation}\\label{eq:k} k \\;\\ge\\; \\frac{\\log(L/\\delta)}{2\\,(1/2-p)^{2}}\\,. \\end{equation} This follows from Lemma~\\ref{lem:lead} applied at each level.",
        "\\begin{theorem}\\label{thm:main} With $k$ as in \\eqref{eq:k}, the search finds the target with probability at least $1-\\delta$ and makes $L\\,k$ comparisons.\\end{theorem}",
        "The bound is tight up to a constant. To see why, consider a list of two items: telling them apart with confidence needs a number of samples inversely proportional to the squared gap between the two outcomes, whatever the procedure is.",
    ]),
    ("Cost", "cost", &[
        "Table~\\ref{tab:cost} lists the cost for a list of one million items, so that $L=20$, with $\\delta=0.01$. \\begin{table}[t]\\centering\\begin{tabular}{rrr}\\hline $p$ & repeats $k$ & comparisons\\\\\\hline 0.1 & 25 & 500\\\\ 0.2 & 43 & 860\\\\ 0.3 & 97 & 1,940\\\\ 0.4 & 381 & 7,620\\\\\\hline\\end{tabular}\\caption{Comparisons needed for a million items.}\\label{tab:cost}\\end{table}",
        "The cost grows quickly as $p$ approaches $1/2$, where a comparison says almost nothing. For moderate noise it stays within a small factor of the noiseless search, and the factor does not depend on the length of the list except through a double logarithm.",
        "Memory is not an issue: the procedure stores the two ends of the current range and one counter. Running several searches side by side only multiplies these three numbers, which fits comfortably in the registers of any processor built this century.",
    ]),
    ("Experiments", "exp", &[
        "We drew synthetic lists of growing length and flipped each answer with a fixed probability. Every configuration ran one thousand times on a laptop, and we report the share of runs that ended at the right item together with the average number of questions asked.",
        "Figures from the simulation agree with the prediction of Theorem~\\ref{thm:main} to within two percent. The largest deviation appears for short lists, where rounding the number of levels up to an integer wastes a noticeable part of the budget.",
        "We also asked twelve volunteers to rank photographs by age. Their disagreement rate was close to fifteen percent, and the search recovered the reference order in all but one session. Fatigue was visible after roughly forty questions.",
    ]),
    ("Related models", "models", &[
        "Other authors let the error rate vary between comparisons, for example growing as two items come closer \\cite{horstein}. The analysis above still applies with the worst rate in place of the common one, though it then overstates the cost for items that are far apart.",
        "Channel coding offers a different view: the target is a message, each comparison a transmitted bit with feedback, and the capacity of the channel limits the rate. This explains the entropy that appears in sharper bounds and suggests adaptive schemes that approach them.",
    ]),
    ("Discussion", "disc", &[
        "Theorem~\\ref{thm:main} assumes that $p$ is known. When it is not, an upper bound can be used in its place. We have not tried to optimize the constants. Independence matters more: if the same comparison always gives the same wrong answer, repeating it does not help.",
        "A natural next step is to let the search back up when later answers contradict an earlier turn, rather than making every level safe by itself. Such walks are known to save a logarithmic factor \\cite{karp}, and their bookkeeping is hardly more complicated.",
    ]),
];

const BIB: &[(&str, &str)] = &[
    ("feige", "U. Feige, P. Raghavan, D. Peleg and E. Upfal. Computing with noisy information. SIAM Journal on Computing, 1994."),
    ("horstein", "M. Horstein. Sequential transmission using noiseless feedback. IEEE Transactions on Information Theory, 1963."),
    ("karp", "R. Karp and R. Kleinberg. Noisy binary search and its applications. Symposium on Discrete Algorithms, 2007."),
    ("rivest", "R. Rivest, A. Meyer and D. Kleitman. Coping with errors in binary search procedures. Journal of Computer and System Sciences, 1980."),
];

fn source(layout: Layout) -> String {
    let class = match layout {
        Layout::One => "\\documentclass[11pt]{article}\\usepackage[margin=1.4in]{geometry}",
        Layout::Two => "\\documentclass[10pt,twocolumn]{article}",
    };
    let mut out = format!(
        "{class}\\usepackage{{amsmath,amssymb,amsthm}}\n\\newtheorem{{theorem}}{{Theorem}}\\newtheorem{{lemma}}[theorem]{{Lemma}}\n\
         \\title{{Searching with Noisy Comparisons}}\\author{{A. Author}}\\date{{}}\n\\begin{{document}}\\maketitle\n\
         \\begin{{abstract}}We study binary search on a sorted list when every comparison is wrong independently with a fixed probability. Repeating each comparison a fixed number of times and taking the majority finds the target with high probability.\\end{{abstract}}\n"
    );
    for (title, label, paragraphs) in SECTIONS {
        out += &format!("%[{label}\n\\section{{{title}}}\\label{{sec:{label}}}\n");
        out += &paragraphs.join("\n\n");
        out += &format!("\n%{label}]\n\n");
    }
    out += "\\begin{thebibliography}{9}\n";
    for (key, entry) in BIB {
        out += &format!("\\bibitem{{{key}}} {entry}\n");
    }
    out + "\\end{thebibliography}\n\\end{document}\n"
}

/// Compiled twice, for its references.
fn compile(dir: &Path, name: &str, tex: &str) -> PathBuf {
    std::fs::write(dir.join(format!("{name}.tex")), tex).expect("source");
    for _ in 0..2 {
        let out = Command::new("pdflatex")
            .args(["-interaction=nonstopmode", name])
            .current_dir(dir)
            .output()
            .expect("pdflatex");
        assert!(
            dir.join(format!("{name}.pdf")).exists(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    dir.join(format!("{name}.pdf"))
}

struct Case {
    name: &'static str,
    edits: Vec<(String, String)>,
    /// Kind, and words the old and the new text have to hold.
    want: Vec<(ChangeKind, &'static str, &'static str)>,
}

fn case(
    name: &'static str,
    edits: &[(&str, &str)],
    want: &[(ChangeKind, &'static str, &'static str)],
) -> Case {
    Case {
        name,
        edits: edits
            .iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect(),
        want: want.to_vec(),
    }
}

fn section(source: &str, label: &str) -> String {
    let from = source.find(&format!("%[{label}\n")).expect("section");
    let end = format!("%{label}]\n\n");
    let to = source.find(&end).expect("section's end") + end.len();
    source[from..to].to_string()
}

const FILLER: &str = "Throughout we write logarithms to base two unless another base is shown. Constants hidden by asymptotic notation are absolute and small enough to be ignored in practice. Readers who only want the recipe may skip ahead to the table and pick the row that matches their own error rate. Nothing in that recipe depends on how the items are stored, provided that any one of them can be fetched in constant time.";

fn cases(tex: &str) -> Vec<Case> {
    use ChangeKind::{Added, Changed, Moved, Removed};
    let (models, exp) = (section(tex, "models"), section(tex, "exp"));
    let mut out = vec![
        case("unchanged recompile", &[], &[]),
        case("one word", &[("gentler and leads", "milder and leads")], &[(Changed, "gentler", "milder")]),
        case("one number", &[("within two percent", "within 3 percent")], &[(Changed, "two", "3")]),
        case("a table cell", &[("860", "840")], &[(Changed, "860", "840")]),
        case(
            "a rewritten sentence",
            &[("Fatigue was visible after roughly forty questions.", "Most of them grew tired once the session passed half an hour.")],
            &[(Changed, "Fatigue was visible", "Most of them grew tired")],
        ),
        case("a sentence more", &[("We have not tried", "Estimating it first is also possible. We have not tried")], &[(Added, "", "Estimating it first is also possible.")]),
        case("a sentence less", &[("We have not tried to optimize the constants. ", "")], &[(Removed, "We have not tried to optimize the constants.", "")]),
        case(
            "a paragraph more, moving every page break",
            &[("\n\nThe simplest remedy", &format!("\n\n{FILLER}\n\nThe simplest remedy"))],
            &[(Added, "", "Throughout we write logarithms")],
        ),
        case("a paragraph less", &[("Memory is not an issue: the procedure stores the two ends of the current range and one counter. Running several searches side by side only multiplies these three numbers, which fits comfortably in the registers of any processor built this century.", "")], &[(Removed, "Memory is not an issue", "")]),
        case("an equation", &[("{2\\,(1/2-p)^{2}}", "{4\\,(1/2-p)^{2}}")], &[(Changed, "2", "4")]),
        case("math in a sentence", &[("with $\\delta=0.01$", "with $\\delta=0.05$")], &[(Changed, "0.01", "0.05")]),
        case("a broken reference", &[("follows from Lemma~\\ref{lem:lead}", "follows from Lemma~\\ref{lem:walk}")], &[(Changed, "", "?")]),
        case(
            "a lemma before the others",
            &[("\\begin{lemma}\\label{lem:lead}", "\\begin{lemma} A fair coin lands heads half of the time.\\end{lemma}\n\n\\begin{lemma}\\label{lem:lead}")],
            &[(Added, "", "A fair coin lands heads half of the time")],
        ),
        case(
            "a new reference",
            &[("\\bibitem{horstein}", "\\bibitem{gallager} R. Gallager. Information Theory and Reliable Communication. Wiley, 1968.\n\\bibitem{horstein}")],
            &[(Added, "", "Gallager")],
        ),
        case("a section title", &[("{Experiments}", "{Simulations}")], &[(Changed, "Experiments", "Simulations")]),
        case(
            "two sections swapped",
            &[(&format!("{exp}{models}"), &format!("{models}{exp}"))],
            &[(Moved, "Other authors let", "Other authors let")],
        ),
        case(
            "a footnote reworded",
            &[("in the easy cases", "in the hard cases")],
            &[(Changed, "easy", "hard")],
        ),
        case("a larger font in a title page note", &[("A. Author", "A. Author and B. Writer")], &[(Added, "", "and B. Writer")]),
    ];
    out.push(case(
        "several at once",
        &[
            (
                "\n\nThe simplest remedy",
                &format!("\n\n{FILLER}\n\nThe simplest remedy"),
            ),
            ("860", "840"),
            ("gentler and leads", "milder and leads"),
            ("We have not tried to optimize the constants. ", ""),
            (
                "Their disagreement rate was close to fifteen percent",
                "They disagreed about one time in seven",
            ),
        ],
        &[
            (Added, "", "Throughout we write logarithms"),
            (Changed, "gentler", "milder"),
            (Changed, "860", "840"),
            (Changed, "disagreement rate", "one time in seven"),
            (Removed, "We have not tried to optimize the constants.", ""),
        ],
    ));
    out
}

fn holds(change: &DocChange, want: &(ChangeKind, &str, &str)) -> bool {
    change.kind == want.0 && change.old_text.contains(want.1) && change.new_text.contains(want.2)
}

#[test]
#[ignore]
fn compare_synthetic() {
    let mut dir = tempfile::tempdir().expect("temp dir");
    if std::env::var("SPEEDYF_COMPARE_KEEP").is_ok() {
        dir.disable_cleanup(true);
        println!("{}", dir.path().display());
    }
    // Compiled side by side; PDFium is asked about them one at a time.
    let compiled: Vec<(String, Case, PathBuf, PathBuf)> =
        [("one", Layout::One), ("two", Layout::Two)]
            .into_iter()
            .flat_map(|(name, layout)| {
                let tex = source(layout);
                let base = compile(dir.path(), &format!("{name}-base"), &tex);
                let cases = cases(&tex);
                let dir = dir.path();
                let mut out = Vec::new();
                let mut cases = cases.into_iter().enumerate().peekable();
                while cases.peek().is_some() {
                    let batch: Vec<(usize, Case)> = cases.by_ref().take(4).collect();
                    out.extend(std::thread::scope(|scope| {
                        let running: Vec<_> = batch
                            .into_iter()
                            .map(|(k, case)| {
                                let (tex, base) = (&tex, &base);
                                scope.spawn(move || {
                                    let mut edited = tex.clone();
                                    for (from, to) in &case.edits {
                                        assert_eq!(
                                            edited.matches(from.as_str()).count(),
                                            1,
                                            "{from}"
                                        );
                                        edited = edited.replace(from.as_str(), to);
                                    }
                                    let new = compile(dir, &format!("{name}-{k}"), &edited);
                                    (
                                        format!("{name} column: {}", case.name),
                                        case,
                                        base.clone(),
                                        new,
                                    )
                                })
                            })
                            .collect();
                        running
                            .into_iter()
                            .map(|thread| thread.join().expect("compiled"))
                            .collect::<Vec<_>>()
                    }));
                }
                out
            })
            .collect();

    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let (mut wanted, mut found, mut extra, mut noise) = (0, 0, 0, 0);
    for (name, case, base, new) in &compiled {
        let (old, new) = (read(b, base), read(b, new));
        let same = compare(&old, &old).changes.len() + compare(&new, &new).changes.len();
        let out = compare(&old, &new);
        let missing: Vec<_> = case
            .want
            .iter()
            .filter(|want| !out.changes.iter().any(|c| holds(c, want)))
            .collect();
        let over = out
            .changes
            .iter()
            .filter(|c| !case.want.iter().any(|want| holds(c, want)))
            .count();
        // And back: the same edits the other way round.
        let back = compare(&new, &old).changes.len();
        wanted += case.want.len();
        found += case.want.len() - missing.len();
        extra += over;
        noise += same;
        if case.want.is_empty() {
            noise += out.changes.len();
        }
        let ok = missing.is_empty() && over == 0 && same == 0 && back == case.want.len();
        println!("{} {name} ({back} back)", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("    missing {missing:?}");
            print(&out);
        }
        extra += back.saturating_sub(case.want.len());
        if case.name == "a broken reference" {
            assert!(out.changes.iter().any(|c| c.broken), "{name}");
        }
    }
    println!("{found} of {wanted} edits found, {extra} reported beside them, {noise} where nothing changed");
    assert_eq!((found, extra, noise), (wanted, 0, 0));
}

#[test]
#[ignore]
fn compare_files() {
    let Ok(list) = std::env::var("SPEEDYF_COMPARE") else {
        return;
    };
    let paths: Vec<&str> = list.split(';').filter(|s| !s.trim().is_empty()).collect();
    let (first, last) = (paths[0], paths[paths.len() - 1]);
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let start = Instant::now();
    let old = read(b, Path::new(first));
    let reading = start.elapsed();
    let new = read(b, Path::new(last));
    let start = Instant::now();
    let out = compare(&old, &new);
    println!(
        "{} pages, {} words; read in {reading:.0?}, compared in {:.0?}",
        old.sizes.len(),
        old.words.len(),
        start.elapsed()
    );
    if std::env::var("SPEEDYF_COMPARE_ROWS").is_ok() {
        for doc in [&old, &new] {
            rows_of(doc).iter().for_each(|row| println!("{row}"));
        }
    }
    print(&out);
}
