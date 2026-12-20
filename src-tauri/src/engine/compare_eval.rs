//! Measure the comparison (`compare`) where the answer is known: LaTeX
//! compiled, edited in one known way, and compiled again. Needs pdflatex.
//!
//!   cargo test --manifest-path src-tauri/Cargo.toml compare_synthetic -- --ignored --nocapture
//!
//! The gate (versions.md sec. 4.4): an unchanged source reports nothing,
//! every edit is found, and nothing else is reported.
//!
//! Where comments go (`anchors`), by the same edits: `anchors_synthetic`.
//!
//! And any two files, or one against itself, with the time each part takes:
//!
//!   SPEEDYF_COMPARE="old.pdf;new.pdf" cargo test --release ... compare_files -- --ignored --nocapture

use crate::engine::anchors::{describe, place, AnchorDto, Haystack};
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
            let drawn = crate::engine::artwork::drawings(b, page, size[0], size[1]);
            let figures = crate::engine::figure_changes::of_page(i as u32, size, &runs, &drawn);
            b.FPDF_ClosePage(page);
            let page = PageText::new(i as u32, size, runs).with_figures(figures);
            if std::env::var("SPEEDYF_COMPARE_RUNS").is_ok() {
                print_runs(&page);
            }
            page
        })
        .collect();
    b.FPDF_CloseDocument(raw);
    DocText::build(&pages)
}

/// A page's runs as they were extracted, for tracing one.
fn print_runs(page: &PageText) {
    println!("page {} columns {:?}", page.page + 1, page.columns);
    for (r, part) in &page.runs {
        println!(
            "r{} {part:?} @{} {:.0},{:.0} {:.0}x{:.1} {:?} {:?}",
            page.page + 1,
            r.start,
            r.x,
            page.size[1] - r.y - r.h,
            r.w,
            r.h,
            r.text,
            r.math
        );
    }
}

/// Marks of two changes that lie over each other on the new page: their
/// tints, and their lines.
fn print_overlaps(out: &Comparison) {
    let over = |a: [f32; 4], b: [f32; 4]| {
        let w = a[2].min(b[2]) - a[0].max(b[0]);
        let h = a[3].min(b[3]) - a[1].max(b[1]);
        w > 0.5 && h > 0.5 * (a[3] - a[1]).min(b[3] - b[1])
    };
    let (mut tints, mut lines) = (0, 0);
    for (k, a) in out.changes.iter().enumerate() {
        for b in &out.changes[k + 1..] {
            for x in &a.new_lines {
                for y in b.new_lines.iter().filter(|y| y.page == x.page) {
                    if over(x.at, y.at) {
                        lines += 1;
                        if std::env::var("SPEEDYF_OVERLAPS").is_ok() {
                            println!(
                                "  over p{} {:.0?} {:?} / {:?}",
                                x.page + 1,
                                x.at,
                                a.new_text,
                                b.new_text
                            );
                        }
                    }
                    tints += (x.words.iter())
                        .filter(|&&w| y.words.iter().any(|&v| over(w, v)))
                        .count();
                }
            }
        }
    }
    println!("overlaps: tints {tints}, lines {lines}");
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

/// Another paper, with what the first has none of: contents, lists, aligned
/// displays, figures, subsections.
fn second_source(layout: Layout) -> String {
    let class = match layout {
        Layout::One => r"\documentclass[12pt]{article}",
        Layout::Two => {
            r"\documentclass[9pt,twocolumn]{extarticle}\usepackage[margin=0.75in]{geometry}"
        }
    };
    format!("{class}{SECOND}")
}

const SECOND: &str = r"
\usepackage{amsmath,amssymb,amsthm,graphicx}
\newtheorem{proposition}{Proposition}
\title{Caching Pages in Two Levels}\author{C. Writer}\date{}
\begin{document}\maketitle\tableofcontents
\section{Setting}\label{s:set}
A small fast memory sits in front of a large slow one. Each request names a page; a request for a page that is not in the fast memory is a miss and costs one unit, and the policy decides which page to give up in return. We ask how much a second, middle level helps when its size is limited and its speed lies between the two.

The following are fixed throughout:
\begin{enumerate}
\item the number of pages the first level holds, written $h$;
\item the number of pages the second level holds, written $m$, with $m>h$;
\item the price of a miss in both levels, which we take as one.
\end{enumerate}
\subsection{Requests}\label{s:req}
Requests arrive one at a time and are not known ahead. We write $r_t$ for the request at time $t$ and assume nothing about how the sequence was made, so every guarantee below holds for the worst sequence there is.
\subsection{Policies}
A policy is lazy when it moves a page only on a miss. Any policy can be made lazy without raising its cost, as Section~\ref{s:req} allows us to delay each move until it is needed. Figure~\ref{f:levels} shows the three places a page can be in.
\begin{figure}[t]\centering\setlength{\unitlength}{1mm}\begin{picture}(60,22)\put(0,5){\framebox(16,10){first}}\put(22,5){\framebox(16,10){second}}\put(44,5){\framebox(16,10){slow}}\end{picture}\caption{A page is in one of three places. Arrows between them are the moves a policy can make, each paid for once.}\label{f:levels}\end{figure}
\section{Bounds}\label{s:bounds}
Let $C_A(\sigma)$ be the cost of policy $A$ on the sequence $\sigma$. Splitting the sequence into phases of $h$ distinct pages gives
\begin{align}
C_A(\sigma) &\le h\,P(\sigma) + m, \label{e:up}\\
C_B(\sigma) &\ge P(\sigma) - 1, \label{e:low}
\end{align}
where $P(\sigma)$ counts the phases and $B$ is any policy that knows the future.
\begin{proposition}\label{p:main} Every lazy policy that evicts the least recent page satisfies $C_A(\sigma)\le h\,C_B(\sigma)+h+m$.\end{proposition}
\begin{proof} Combine \eqref{e:up} with \eqref{e:low}: the first bounds what we pay in a phase, and the second says that nobody pays less than once for each. The leftover phase accounts for the constant.\end{proof}
The middle level enters only through the constant, which is a little disappointing. Proposition~\ref{p:main} cannot be improved for lazy policies, because a sequence that cycles over one page more than fits defeats all of them at once.
\begin{figure}[t]\centering\rule{50mm}{22mm}\caption{Misses against the size of the second level. The curve flattens once the working set fits.}\label{f:curve}\end{figure}
\section{Measurements}\label{s:meas}
We replayed the traces of four machines over a week. Figure~\ref{f:curve} plots the misses: doubling the middle level removes about a third of them until the working set fits, and nothing after that. The policy's own bookkeeping took under 2\% of the running time on every trace.

Three things stood out:
\begin{itemize}
\item long scans empty the first level and are best sent around it;
\item the price of a move matters less than its timing;
\item the order in which equal pages are given up hardly matters.
\end{itemize}
Two of the traces came from database servers, whose request streams are far from the worst case of Section~\ref{s:bounds}. Their miss rates stayed below a tenth of what the bound in \eqref{e:up} allows, and a simpler policy would have served them equally well.
\section{Conclusion}
A middle level is worth having for what it does in practice rather than for what can be proved about it. Whether randomness helps here, as it does with a single level, is open. So is the question of sharing the middle level between several first levels, which modern machines do as a matter of course.
\end{document}
";

/// Edits of the second paper. One that lengthens the contents is seen there
/// too, which is right.
fn second_cases() -> Vec<Case> {
    use ChangeKind::{Added, Changed, Removed};
    let conclusion = &SECOND
        [SECOND.find(r"\section{Conclusion}").unwrap()..SECOND.find(r"\end{document}").unwrap()];
    vec![
        case("unchanged recompile", &[], &[]),
        case("a paragraph split in two", &[("Whether randomness", "\n\nWhether randomness")], &[]),
        case("a subsection before another", &[(r"\subsection{Requests}", "\\subsection{Units}\nCosts are counted in misses and times in requests, which makes both whole numbers.\n\\subsection{Requests}")], &[(Added, "", "Units"), (Added, "", "Costs are counted in misses")]),
        case("a section before all", &[(r"\section{Setting}", &format!("\\section{{Notation}}\n{FILLER}\n\\section{{Setting}}"))], &[(Added, "", "Notation"), (Added, "", "Throughout we write logarithms")]),
        case("a list item more", &[(r"\item the number of pages the second", "\\item the length of a block, the same at all levels;\n\\item the number of pages the second")], &[(Added, "", "the length of a block, the same at all levels;")]),
        case("a list item less", &[("\\item the price of a move matters less than its timing;\n", "")], &[(Removed, "the price of a move matters less than its timing;", "")]),
        case("an equation before the others", &[("Splitting the sequence", r"The plain cost is \begin{equation} C_0(\sigma) = |\sigma|. \end{equation} Splitting the sequence")], &[(Added, "", "The plain cost is")]),
        case("one row of an aligned display", &[(r"P(\sigma) - 1,", r"P(\sigma) - 2,")], &[(Changed, "1", "2")]),
        case("a caption", &[("The curve flattens once", "The curve stays flat once")], &[(Changed, "flattens", "stays flat")]),
        case("a figure more", &[(r"\section{Measurements}", "\\begin{figure}[t]\\centering\\rule{40mm}{30mm}\\caption{A phase ends when one page more is asked for than fits.}\\end{figure}\n\\section{Measurements}")], &[(Added, "", "A phase ends when one page more")]),
        case("a percentage", &[(r"under 2\%", r"under 3\%")], &[(Changed, "2", "3")]),
        case("two words far apart in one sentence", &[("removes about a third", "removes nearly a third"), ("nothing after that", "little after that")], &[(Changed, "about", "nearly"), (Changed, "nothing", "little")]),
        case("a word less", &[("a little disappointing", "disappointing")], &[(Removed, "a little", "")]),
        case("a reference to another thing", &[(r"worst case of Section~\ref{s:bounds}", r"worst case of Section~\ref{s:set}")], &[(Changed, "2", "1")]),
        case("a section less", &[(conclusion, "")], &[(Removed, "Conclusion", ""), (Removed, "A middle level is worth having", "")]),
    ]
}

/// Compiled until its references and contents settle.
fn compile(dir: &Path, name: &str, tex: &str) -> PathBuf {
    std::fs::write(dir.join(format!("{name}.tex")), tex).expect("source");
    for _ in 0..3 {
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

fn file_name(paper: &str) -> String {
    paper.replace(" column, ", "-")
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
    let papers = [("one", Layout::One), ("two", Layout::Two)]
        .into_iter()
        .flat_map(|(columns, layout)| {
            let first = source(layout);
            let of_first = cases(&first);
            [
                (format!("{columns} column, first"), first, of_first),
                (
                    format!("{columns} column, second"),
                    second_source(layout),
                    second_cases(),
                ),
            ]
        });
    let compiled: Vec<(String, Case, PathBuf, PathBuf)> = papers
        .flat_map(|(name, tex, cases)| {
            let base = compile(dir.path(), &format!("{}-base", file_name(&name)), &tex);
            let dir = dir.path();
            let mut out = Vec::new();
            let mut cases = cases.into_iter().enumerate().peekable();
            while cases.peek().is_some() {
                let batch: Vec<(usize, Case)> = cases.by_ref().take(4).collect();
                out.extend(std::thread::scope(|scope| {
                    let running: Vec<_> = batch
                        .into_iter()
                        .map(|(k, case)| {
                            let (name, tex, base) = (&name, &tex, &base);
                            scope.spawn(move || {
                                let mut edited = tex.clone();
                                for (from, to) in &case.edits {
                                    assert_eq!(edited.matches(from.as_str()).count(), 1, "{from}");
                                    edited = edited.replace(from.as_str(), to);
                                }
                                let new =
                                    compile(dir, &format!("{}-{k}", file_name(name)), &edited);
                                (format!("{name}: {}", case.name), case, base.clone(), new)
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

/// Edits nobody chose: in each case three sentences of a paper, far apart,
/// have a word replaced, are taken out, or get a sentence put before them.
/// Every one has to be told, and nothing else.
#[test]
#[ignore]
fn compare_random() {
    let dir = tempfile::tempdir().expect("temp dir");
    // SPEEDYF_COMPARE_SEED for other edits than the usual ones.
    let mut seed = std::env::var("SPEEDYF_COMPARE_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .unwrap_or(20_261_219_u64);
    let mut next = move |n: usize| {
        // xorshift
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut jobs = Vec::new();
    for (name, tex) in [
        ("one-a", source(Layout::One)),
        ("two-a", source(Layout::Two)),
        ("one-b", second_source(Layout::One)),
        ("two-b", second_source(Layout::Two)),
    ] {
        // Plain sentences only: an edit inside a command is another source.
        let sentences: Vec<&str> = tex
            .lines()
            .flat_map(|line| line.split_inclusive(". "))
            .filter(|s| s.len() > 50 && !s.contains(['\\', '$', '~', '{', '}']))
            .collect();
        assert!(sentences.len() >= 9, "{name}");
        for k in 0..6 {
            let mut edited = tex.clone();
            let mut marks = Vec::new();
            let third = sentences.len() / 3;
            for part in 0..3 {
                let sentence = sentences[part * third + next(third)];
                let words: Vec<&str> = sentence.split(' ').collect();
                let mark = format!("zeb{k}ra{part}");
                let to = match next(3) {
                    0 => {
                        let at = 1 + next(words.len() - 3);
                        let mut words = words.clone();
                        words[at] = &mark;
                        marks.push(mark.clone());
                        words.join(" ")
                    }
                    1 => {
                        marks.push(words[1..4].join(" "));
                        String::new()
                    }
                    _ => {
                        marks.push(mark.clone());
                        format!("Here is {mark} for good measure. {sentence}")
                    }
                };
                edited = edited.replacen(sentence, &to, 1);
            }
            jobs.push((format!("{name}-r{k}"), tex.clone(), edited, marks));
        }
    }
    let mut pdfs = Vec::new();
    for batch in jobs.chunks(4) {
        std::thread::scope(|scope| {
            let running: Vec<_> = batch
                .iter()
                .map(|(name, tex, edited, _)| {
                    let dir = dir.path();
                    scope.spawn(move || {
                        let old = compile(dir, &format!("{name}-old"), tex);
                        (old, compile(dir, name, edited))
                    })
                })
                .collect();
            pdfs.extend(running.into_iter().map(|t| t.join().expect("compiled")));
        });
    }
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let (mut wanted, mut found, mut extra) = (0, 0, 0);
    for ((name, _, _, marks), (old, new)) in jobs.iter().zip(&pdfs) {
        let out = compare(&read(b, old), &read(b, new));
        let tells =
            |c: &DocChange, mark: &String| c.new_text.contains(mark) || c.old_text.contains(mark);
        let told = |mark: &&String| out.changes.iter().any(|c| tells(c, mark));
        let here = marks.iter().filter(told).count();
        let over = (out.changes.iter())
            .filter(|c| !marks.iter().any(|mark| tells(c, mark)))
            .count();
        wanted += marks.len();
        found += here;
        extra += over;
        if here < marks.len() || over > 0 {
            println!("FAIL {name} {marks:?}");
            print(&out);
            // SPEEDYF_COMPARE_KEEP is a folder to look into those from.
            if let Ok(keep) = std::env::var("SPEEDYF_COMPARE_KEEP") {
                let keep = Path::new(&keep);
                std::fs::copy(old, keep.join("old.pdf")).expect("kept");
                std::fs::copy(new, keep.join("new.pdf")).expect("kept");
            }
        }
    }
    println!("{found} of {wanted} random edits found, {extra} reported beside them");
    assert_eq!((found, extra), (wanted, 0));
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
    let mut out = compare(&old, &new);
    let compared = start.elapsed();
    let docs = [first, last].map(|p| render::open_document(b, p, None).expect("opens"));
    let draw = |side: usize, src: u32, at: [f32; 4], along: Option<f32>| {
        let doc = docs[side];
        let size = render::page_display_size(b, doc, src as i32)?;
        let page = b.FPDF_LoadPage(doc, src as i32);
        let at = crate::engine::figure_changes::flipped(at, size[1]);
        let drawn = crate::engine::picture::raster(b, page, size, at, along);
        b.FPDF_ClosePage(page);
        drawn
    };
    let seen = crate::engine::figure_changes::see(&old.figures, &new.figures, draw);
    crate::engine::figure_changes::tell(&mut out, &old, &new, &seen);
    let tables = crate::engine::figure_changes::pairs(&old.figures, &new.figures);
    if std::env::var("SPEEDYF_NO_TABLES").is_err() {
        crate::engine::table_changes::tell(&mut out, &old, &new, &tables);
    }
    let n = |d: &DocText| d.figures.iter().filter(|f| f.table).count();
    println!(
        "{} tables, {} paired",
        n(&new),
        tables
            .iter()
            .filter(|&&(_, j)| new.figures[j].table)
            .count()
    );
    print_overlaps(&out);
    docs.into_iter().for_each(|doc| b.FPDF_CloseDocument(doc));
    let figures = seen.iter().filter(|s| s.2 == Some(true)).count();
    println!(
        "{} figures, {} paired, {figures} changed; compared in {compared:.2?}, looked in {:.2?}",
        new.figures.len(),
        seen.len(),
        start.elapsed() - compared
    );
    println!(
        "{} pages, {} words; read in {reading:.2?}, compared in {compared:.2?}",
        old.sizes.len(),
        old.words.len(),
    );
    if std::env::var("SPEEDYF_COMPARE_ROWS").is_ok() {
        for doc in [&old, &new] {
            rows_of(doc).iter().for_each(|row| println!("{row}"));
        }
    }
    print(&out);
}

/// A small edit planted at word `k`, and what it did; none where it does not
/// apply.
fn plant(doc: &DocText, k: usize, kind: usize, far: usize) -> Option<(DocText, String)> {
    let mut words: Vec<Option<crate::engine::doctext::Word>> =
        doc.words.iter().cloned().map(Some).collect();
    let text = doc.words[k].text.clone();
    let number = text.chars().all(|c| c.is_ascii_digit() || c == '.');
    let set = |words: &mut Vec<Option<crate::engine::doctext::Word>>, at: usize, to: String| {
        if let Some(word) = words[at].as_mut() {
            word.text = to;
        }
    };
    let did = match kind {
        0 if number => {
            let digit = text.chars().next_back().filter(char::is_ascii_digit)?;
            let other = char::from(b'0' + (digit as u8 - b'0' + 3) % 10);
            let to = format!("{}{other}", &text[..text.len() - 1]);
            set(&mut words, k, to.clone());
            format!("number {text} => {to}")
        }
        1 if text.len() >= 4 && text.chars().all(char::is_alphabetic) => {
            set(&mut words, k, "zebra".into());
            format!("word {text} => zebra")
        }
        2 if text.len() >= 2 && text.chars().all(char::is_alphabetic) => {
            words[k] = None;
            format!("without {text}")
        }
        3 => {
            // Two words, or two numbers, that trade places.
            let other = (k + 1..(k + far).min(doc.words.len())).rev().find(|&o| {
                let to = &doc.words[o].text;
                let alike = |c: char| c.is_ascii_digit() || c == '.';
                doc.lines[doc.words[o].line].page == doc.lines[doc.words[k].line].page
                    && *to != text
                    && if number {
                        to.chars().all(alike) && to.len() > 1 && text.len() > 1
                    } else {
                        to.chars().all(char::is_alphabetic)
                            && text.chars().all(char::is_alphabetic)
                            && to.len().min(text.len()) >= 4
                    }
            })?;
            let to = doc.words[other].text.clone();
            set(&mut words, k, to.clone());
            set(&mut words, other, text.clone());
            format!("trade {text} <-> {to}, {} apart", other - k)
        }
        4 if matches!(
            text.as_str(),
            "-" | "\u{2212}" | "=" | "<" | ">" | "+" | "%"
        ) =>
        {
            let numbers = |at: Option<&crate::engine::doctext::Word>| {
                at.is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit()))
            };
            if text == "-" && !numbers(doc.words.get(k + 1)) {
                return None;
            }
            words[k] = None;
            format!("without {text}")
        }
        _ => return None,
    };
    let mut out = DocText {
        sizes: doc.sizes.clone(),
        ..DocText::default()
    };
    for line in &doc.lines {
        let start = out.words.len();
        let kept = words[line.words.clone()]
            .iter_mut()
            .filter_map(Option::take);
        let at = out.lines.len();
        out.words.extend(kept.map(|mut word| {
            word.line = at;
            word
        }));
        if out.words.len() > start {
            let mut line = line.clone();
            line.words = start..out.words.len();
            out.lines.push(line);
        }
    }
    Some((out, did))
}

/// Small edits planted one at a time in real papers, the folder of them in
/// `SPEEDYF_COMPARE_DIR`: each has to be told, and little beside it.
#[test]
#[ignore]
fn compare_planted() {
    let Ok(dir) = std::env::var("SPEEDYF_COMPARE_DIR") else {
        return;
    };
    let each: usize = (std::env::var("SPEEDYF_COMPARE_EACH").ok())
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("folder")
        .filter_map(|f| Some(f.ok()?.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "pdf"))
        .collect();
    files.sort();
    let docs: Vec<(String, DocText)> = {
        let _guard = pdfium_init::test_guard();
        let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
        files
            .iter()
            .map(|f| {
                (
                    f.file_stem().unwrap_or_default().to_string_lossy().into(),
                    f,
                )
            })
            .map(|(name, f)| (name, read(pdfium.bindings(), f)))
            .collect()
    };
    let (mut all, mut missed, mut beside) = ([0; 5], [0; 5], 0);
    for (n, (name, doc)) in docs.iter().enumerate() {
        let mut seed = 77 + n as u64;
        let mut draw = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below.max(1) as u64) as usize
        };
        for kind in 0..5 {
            let mut done = 0;
            for _ in 0..each * 200 {
                if done == each {
                    break;
                }
                let k = draw(doc.words.len());
                let Some((new, did)) = plant(doc, k, kind, 4 + draw(30)) else {
                    continue;
                };
                done += 1;
                all[kind] += 1;
                let out = compare(doc, &new);
                if out.changes.is_empty() {
                    missed[kind] += 1;
                    let around = &doc.words[k.saturating_sub(6)..(k + 8).min(doc.words.len())];
                    let around: Vec<&str> = around.iter().map(|w| w.text.as_str()).collect();
                    let page = doc.lines[doc.words[k].line].page + 1;
                    println!("MISSED {name} p{page} {did} | {}", around.join(" "));
                }
                beside += out
                    .changes
                    .len()
                    .saturating_sub(if kind == 3 { 2 } else { 1 });
            }
        }
    }
    println!("planted {all:?}, missed {missed:?}, {beside} reported beside them");
}

/// A comment on words of `doc`, as the window would keep it.
fn comment_on(doc: &DocText, words: std::ops::Range<usize>) -> Option<AnchorDto> {
    let boxes = doc.boxes(words.clone());
    let page = boxes.first()?.0;
    if boxes.iter().any(|(p, _)| *p != page) {
        return None;
    }
    let h = doc.sizes[page as usize][1];
    let mut anchor = AnchorDto {
        page,
        quads: boxes
            .iter()
            .map(|(_, b)| [b[0], h - b[3], b[2], h - b[1]])
            .collect(),
        rect: None,
        quote: doc.text(words),
        place: None,
    };
    anchor.place = describe(doc, &anchor);
    Some(anchor)
}

/// The longest run of characters in both.
fn shared(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut best = 0;
    for i in 0..a.len() {
        for j in 0..b.len() {
            let run = a[i..]
                .iter()
                .zip(&b[j..])
                .take_while(|(x, y)| x == y)
                .count();
            best = best.max(run);
        }
    }
    best
}

/// Comments all over both papers, long and short, taken through every edit.
/// One placed has to be on its own words, or on an edited passage with the
/// same text beside it; on an unchanged paper every one has to come back.
#[test]
#[ignore]
fn anchors_synthetic() {
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let dir = tempfile::tempdir().expect("dir");
    let (mut all, mut lost, mut edited, mut wrong) = (0, 0, 0, Vec::new());
    for layout in [Layout::One, Layout::Two] {
        let first = source(layout);
        let second = second_source(layout);
        for (tex, cases) in [(&first, cases(&first)), (&second, second_cases())] {
            let old = read(b, &compile(dir.path(), "old", tex));
            let comments: Vec<AnchorDto> = (0..old.words.len().saturating_sub(12))
                .step_by(9)
                .flat_map(|i| [(i, 12), (i + 4, 1)])
                .filter_map(|(i, n)| comment_on(&old, i..i + n))
                .filter(|a| a.place.as_ref().is_some_and(|p| !p.text.is_empty()))
                .collect();
            for case in cases {
                let mut next = tex.clone();
                for (from, to) in &case.edits {
                    assert!(next.contains(from), "{}: {from}", case.name);
                    next = next.replacen(from, to, 1);
                }
                let new = read(b, &compile(dir.path(), "new", &next));
                let hay = Haystack::new(&new);
                let everything = new.compact(0..new.words.len());
                let mut unplaced = 0;
                for comment in &comments {
                    all += 1;
                    let was = comment.place.as_ref().expect("described");
                    let Some(now) = place(&hay, comment) else {
                        unplaced += 1;
                        continue;
                    };
                    let is = now.place.as_ref().expect("described");
                    if case.edits.is_empty() && is.text != was.text {
                        wrong.push(format!("{}: moved: {}", case.name, comment.quote));
                    }
                    // Beside the same text as before, give or take a number.
                    let near = |a: String, b: String| shared(&a, &b) >= 8;
                    let end = |s: &str| {
                        let n = s.chars().count();
                        s.chars().skip(n.saturating_sub(16)).collect::<String>()
                    };
                    let start = |s: &str| s.chars().take(16).collect::<String>();
                    let beside = near(end(&was.before), end(&is.before))
                        || near(start(&was.after), start(&is.after));
                    // An edited passage still has much of what it had.
                    let kept = is.text != was.text
                        && 2 * shared(&was.text, &is.text) >= was.text.chars().count();
                    edited += usize::from(is.text != was.text);
                    // The only place that says it, whatever is beside it now.
                    let only = is.text == was.text
                        && was.text.chars().count() >= 12
                        && everything.matches(was.text.as_str()).count() == 1;
                    if !beside && !kept && !only {
                        wrong.push(format!(
                            "{}: [{}] became [{}] in [{}|{}], was [{}|{}]",
                            case.name,
                            was.text,
                            is.text,
                            is.before,
                            is.after,
                            was.before,
                            was.after
                        ));
                    }
                }
                lost += unplaced;
                println!("{unplaced:4} of {} unplaced: {}", comments.len(), case.name);
                if case.edits.is_empty() && unplaced > 0 {
                    wrong.push(format!("{}: {unplaced} lost", case.name));
                }
            }
        }
    }
    println!("{all} comments, {lost} unplaced, {edited} on edited words");
    for w in &wrong {
        println!("  ? {w}");
    }
    assert!(wrong.is_empty(), "{} to look at", wrong.len());
}

/// Which of the files in `SPEEDYF_COMPARE_DIR` are taken for versions of one
/// another (`library::kin`). Their names say: `paper-v1.pdf`, `paper-v2.pdf`.
#[test]
#[ignore = "needs SPEEDYF_COMPARE_DIR"]
fn versions_are_found() {
    use crate::library::identifiers::{arxiv_stamp, strip_version};
    use crate::library::kin::{joined, pick, sketch, Seen};
    let Ok(dir) = std::env::var("SPEEDYF_COMPARE_DIR") else {
        return;
    };
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let mut files: Vec<PathBuf> = (std::fs::read_dir(dir).expect("folder"))
        .filter_map(|f| Some(f.ok()?.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "pdf"))
        .collect();
    files.sort();
    let (mut seen, mut slowest) = (Vec::new(), 0.0_f32);
    for (k, path) in files.iter().enumerate() {
        let doc = read(b, path);
        let raw = render::open_document(b, &path.to_string_lossy(), None).expect("opens");
        let size = render::page_display_size(b, raw, 0).unwrap_or([612.0, 792.0]);
        let page = b.FPDF_LoadPage(raw, 0);
        let first = text::extract_page(b, page, size[0], size[1]).runs;
        let first = joined(first.iter().map(|r| (r.start, r.text.as_str())));
        b.FPDF_ClosePage(page);
        b.FPDF_CloseDocument(raw);
        let words: Vec<&str> = doc.words.iter().map(|w| w.text.as_str()).collect();
        let text = words.join(" ");
        let started = Instant::now();
        let Some(sketch) = sketch(&text) else {
            println!("too short: {}", path.display());
            continue;
        };
        slowest = slowest.max(started.elapsed().as_secs_f32());
        let stamp = arxiv_stamp(&first);
        seen.push(Seen {
            // Told by the text alone: no name says a version.
            path: format!("/x/{k}.pdf").into(),
            content: k.to_string(),
            sketch,
            arxiv: stamp.as_ref().map(|s| strip_version(&s.id).to_owned()),
            version: stamp.and_then(|s| s.version),
            modified: 0,
        });
    }
    let name = |path: &Path| -> String {
        let k: usize = (path.file_stem().and_then(|s| s.to_str()))
            .and_then(|s| s.parse().ok())
            .expect("ours");
        files[k]
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into()
    };
    let paper = |name: &str| name.rsplit_once("-v").map_or(name, |n| n.0).to_owned();
    let (mut found, mut missed, mut wrong, mut turned) = (0, 0, 0, 0);
    for with_ids in [true, false] {
        for this in &seen {
            let mut all = seen.clone();
            let mut this = this.clone();
            if !with_ids {
                all.iter_mut().for_each(|s| s.arxiv = None);
                this.arxiv = None;
            }
            let mine = name(&this.path);
            let has = all
                .iter()
                .any(|s| s.path != this.path && paper(&name(&s.path)) == paper(&mine));
            match pick(&this, all.iter()) {
                Some(kin) if paper(&name(&kin.path)) == paper(&mine) => {
                    found += 1;
                    if with_ids && this.version.is_some() && kin.newer != (name(&kin.path) > mine) {
                        turned += 1;
                        println!("turned {mine} {}", name(&kin.path));
                    }
                }
                Some(kin) => {
                    wrong += 1;
                    println!("wrong {mine} taken for {}", name(&kin.path));
                }
                None if has => {
                    missed += 1;
                    println!("missed {mine} (with ids: {with_ids})");
                }
                None => {}
            }
        }
    }
    let stamped = seen.iter().filter(|s| s.version.is_some()).count();
    println!(
        "{} files, {stamped} stamped; found {found}, missed {missed}, wrong {wrong}, wrong way round {turned}; slowest sketch {:.0} ms",
        seen.len(),
        1000.0 * slowest
    );
    assert_eq!((wrong, turned), (0, 0));
}

/// The links on the first page of `SPEEDYF_LINKS`, as they are drawn.
#[test]
#[ignore = "needs SPEEDYF_LINKS"]
fn links_of_a_page() {
    let Ok(path) = std::env::var("SPEEDYF_LINKS") else {
        return;
    };
    let _guard = pdfium_init::test_guard();
    let pdfium = Pdfium::new(pdfium_init::init_bindings(&[]).expect("pdfium"));
    let b = pdfium.bindings();
    let raw = render::open_document(b, &path, None).expect("opens");
    let page = b.FPDF_LoadPage(raw, 0);
    let size = render::page_display_size(b, raw, 0).expect("size");
    let boxes = text::extract_page(b, page, size[0], size[1]).boxes;
    let words = b.FPDFText_LoadPage(page);
    for link in crate::engine::links::extract_links(b, raw, page, words, size, &boxes, 1) {
        println!("{:.1?} {:?}", link.rect, link.target);
    }
}
