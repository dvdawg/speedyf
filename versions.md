# SpeedyF Versions - design plan

**Status:** planned 2026-12-19; all six steps of sec. 5 are built as of
2026-12-20. The synthetic gate of sec. 4.4 passes. On 21 real arXiv pairs most
papers meet the gate; those full of drawings and equations do not (sec. 4.5).
12 more, not looked at while the rules were made, hold up.
Nobody has looked at it in the running app yet.

**What it is:** SpeedyF noticing that a document changed, keeping your place and
your comments when it does, and showing what is different. The first user is
someone recompiling their own draft with the PDF open. Reading other people's
updated papers comes after.

**What it is not:** version control. No commits, no branches, no nagging. A PDF
that never changes never shows any of this.

This doc covers phase 1 (live reload and comments that survive) and phase 2
(Compare). Later phases are listed in sec. 6 so these two do not block them.

---

## 1. Decisions

| Question           | Decision                                                                                         |
| ------------------ | ------------------------------------------------------------------------------------------------ |
| First use case     | Recompiling your own drafts                                                                      |
| Core or extension  | Core: it needs the watcher, the engine and the comment store                                     |
| Which files        | Any open PDF, in the library or not                                                              |
| What is compared   | Text, not pixels: one added line reflows every page after it                                     |
| Comments on reload | Re-attached by their quoted text. One that cannot be placed is listed as unplaced, never dropped |
| Unsaved edits      | Never discarded by a reload, and never saved over a newer file without asking                    |
| Network            | None in phases 1 and 2                                                                           |

## 2. What is wrong today

**Comments are lost on every recompile.** A review is stored under the PDF's
`/ID[0]` plus its page count (`commands/markup.rs`, `storage_key`). Tested on
2026-12-19 with the installed TeX: pdfLaTeX, XeLaTeX and LuaLaTeX each write a
new `/ID[0]` on every compile, even with the source unchanged. So the key
changes and the next load finds nothing. The old JSON is still in app data,
under a key nothing looks up.

**An open PDF does not notice the change.** `library/watch.rs` watches library
folders only, and `reloadTabFromDisk` runs only after SpeedyF's own save.

**The open document is sitting on a file being rewritten.** All three engines
overwrite the PDF in place (same inode). The engine opens by path with
`FPDF_LoadDocument`, which reads from the file as it needs it, so a page first
rendered after a recompile can read new bytes at old offsets. Reproduced in a
test: the page came back blank. Fixed by sec. 3.2.

**Saving can mix two versions.** `do_save` builds its output from the path on
disk and has no check that the file is still the one that was opened. Edits
made against the old pages could be applied to the new ones.

## 3. Phase 1: live reload

### 3.1 Noticing

Built as `engine/open_watch.rs`, at 300 and 200 ms. With pdfLaTeX on a short
paper the change is noticed about 0.5 s after the compile ends, once. The
engine compares the file with what it opened, so SpeedyF's own saves need no
special case. A file that does not end like a finished PDF is not opened:
PDFium would repair it and show the pages it found.

- Watch the parent folder of each open document, not the file, so a replace by
  rename is seen as well as a write in place. Reuse `notify` and the
  `Debouncer` from `library/watch.rs` (quiet, then two equal stats).
- The library's timings (1500 ms quiet, 500 ms recheck) are slow for a
  compile loop. Start at 300 and 200 ms and tune on a real `latexmk -pvc` run.
- LaTeX can pause mid-write and a failed compile can leave a broken file. Open
  the new file first; swap only if it opens and has pages. Otherwise keep the
  old view and wait for the next event.
- A deleted file is not an update. Keep the old view; `latexmk -C` followed by
  a build should look like one reload.
- SpeedyF's own saves are recognized by the stamp (mtime and size) recorded
  when the save finishes, and ignored.

### 3.2 Holding the old version

The old document must stay readable while the file changes under it, both to
keep drawing and to compare against. Built: files up to 64 MB (16 MB in low
memory mode) are read into memory and opened with `FPDF_LoadMemDocument64`;
larger ones stay on disk and are redrawn only after the swap. The buffer lives
in `DocState` beside the PDFium handle, so it is freed after closing.

Reading annotations, form values and hidden information still goes back to the
path. Saving and printing do too, and refuse a changed file.

### 3.3 Swapping

Built: `do_reopen` and `engine/place.rs`, and `liveReload.ts` in the window. A
save still returns to the page only.

Extend `reloadTabFromDisk` rather than adding a second path:

- Open the new document, then swap, then close the old one (already its order).
- Keep zoom, rotation, the sidebar and the search query.
- Keep the place by text: find the line at the top of the view in the new
  document, searching outward from the same page. Fall back to the same page
  and fraction, clamped. After a save it only returns to the page today; use
  the same code for both.
- Keep the old tiles up until the new visible page has rendered. No flash.
- A protected file reopens with the password it was opened with.
- Background tabs are marked changed and reload when activated.

### 3.4 Unsaved edits

If the tab is dirty, do not reload. Show a quiet line in the status bar:
"draft.pdf changed on disk", with _Reload_, which asks before it discards the
edits. Ignoring it keeps them. A reload also waits while a dialog is open, or
while printing, presenting, signing or preparing a form.

Separately, and already built: the file's stamp and fingerprint are taken at
open and checked before a save builds its output, and again before it replaces
the file. A mismatch is `AppError::Changed`, and the dialog offers _Discard
Edits and Reload_ or _Cancel_. A new modification time over the same content is
not a change. _Save a copy_ needs the old version's bytes, so it waits for
sec. 3.2.

### 3.5 Carrying comments

Built: `commands/markup.rs` keeps the keys, `engine/anchors.rs` finds the
places, `markupStore.ts` (`prepareCarry`) moves the comments.

**Finding the old review.** `paths.json` beside the reviews maps each canonical
path to the key last used there. On load, if the current key has no review and
the index names another, that one is the candidate. It is copied forward under
the new key; the old file is left alone.

**Is it the same document?** A path can be reused for something unrelated
(`download.pdf`). Comments are carried automatically when at least half of the
quoted ones are found in the new text, or, on a live reload, when the text being
read is found in it. Otherwise the review is left empty and the drawer says
"Comments from an earlier file at this path", with _Bring over_.

**Placing a comment.** In order, taking the first that gives one clear answer:

1. The exact quote, ignoring case, whitespace, ligatures and line-end hyphens.
2. Several exact matches: the one whose surrounding words agree, then the one
   nearest the old position.
3. The passage between the same surrounding words, or a close match, when it is
   alike enough and nothing else nearly is.
4. Otherwise unplaced.

A wrong placement is worse than an unplaced one, so ties are unplaced. An
unplaced comment is looked for again at every reload.

**Model changes** (`markup/types.ts`), both optional so old reviews still read:

- `anchor.place`: what the anchor is known by. For words, their text and about 40
  characters either side; for a region, the lines above and below it. Recorded
  when the comment is written, renewed when it is placed, and filled in from the
  old document just before a reload when it is missing.
- `unplaced: true` on the comment: the anchor is the last known one. Nothing is
  drawn on the page.

**In the drawer:** an _Unplaced_ group at the end, shown only when non-empty,
with the old quote and _Place on selection_. An exported PDF leaves them out and
says how many; _Copy as text_ lists them.

**Timing.** Review saves are delayed by 500 ms. `markup_save` takes the key the
review was loaded under, and a reload writes the review under the old key before
anything moves. The reload waits up to a few seconds for the places; on a longer
document the comments are unplaced until they arrive. A comment being written
holds the reload back.

### 3.6 Not carried in phase 1

Highlights and drawings saved into the PDF itself are part of the file, and
the compiler throws them away with the old one. Recovering them would mean
editing the new file. Out of scope; note it in the README.

## 4. Phase 2: Compare

### 4.1 Getting to it

- Palette and File menu: _Compare With..._, for any two PDFs.
- After a live reload, the status line reads "Updated - 12 changes" and opens
  the same view. The old side is the held version from sec. 3.2, so this works
  for the last reload in this session only. A reload with no text changes says
  nothing.

### 4.2 The diff

In Rust, off the PDFium thread once the text is extracted:

1. **Lines**, in reading order (`reading_order.rs`), without running heads,
   page numbers and arXiv stamps. The order is already solved; dropping the
   running matter needs its own rule.
2. **Paragraphs**, joined across lines, columns and pages, hyphenation undone.
   Each word keeps its page and boxes so a change can be drawn.
3. **Match paragraphs.** Identical ones first, as fixed points; then the gaps
   between them by word overlap. Splits and merges are allowed. A paragraph
   matched out of order is "moved".
4. **Diff words** inside each matched pair. Nearby edits join into one change,
   so a rewritten sentence is one entry and not nine.
5. **Headings** from `outline_gen` group the result by section.

Renumbering is noise: "Theorem 3" to "Theorem 4" and "[12]" to "[13]" are
folded into one "Renumbered references" line when nothing else in the sentence
changed.

Math is compared as a unit. An equation whose characters differ is reported as
"equation changed", with both versions cropped. Figures are out of phase 2,
except that a changed caption shows as text. If either file has no text layer,
say so and stop; do not guess.

### 4.3 Showing it

Settled on 2026-12-19 over three rounds of a clickable mock. The new version
stays the reading surface; the old one appears only where it is asked for.

**On the page.** Changed words get a quiet green tint and a thin bar in the
right margin. A bar with no tint means something was removed
there; it is red. A broken reference ("??") is amber and explained in the
status bar.

**Opening a change.** Click the tint or the bar and the page opens at that
line. For a removal the whole line it stood at takes the click, so the bar
does not have to be hit exactly. The old lines are set above the new ones, cut from the old page at the
same size and margins, on a faint red ground. Click again to close. One change
is open at a time.

**The clicked line does not move.** The scroll takes up exactly what opens
above it, so the earlier text slides up and the line under the pointer stays.
Opening one change and closing another is a single motion, about 170 ms, or
none under reduced motion. At the top of the document there may be no room to
scroll, and the line moves by what is missing. It also moves when the old lines
would otherwise open out of sight. Next and previous bring each
change to the same height on screen, about 260 ms.

**Sidebar.** No list and no new button. The Pages view marks the changes on its
thumbnails, with a count under each page; a click on a mark goes to it.

**Header row.** _Compared with_ (which earlier version), _Full pages_ or
_Changes only_, "4 of 8", previous, next, close. _Changes only_ is the git-like
view: one continuous sheet, old lines above new, unchanged text left out. A
click there goes to that change on the full page.

**There is no "mark as read".** Looking at a diff does not mean being done with
it. The reader picks the version to compare with, and the default is the one
before this.

Tried and dropped: old text in a side column (crops looked unnatural), a list
grouped by math, numbers and wording (cryptic), replacing the new text with the
old in place (both should be visible).

Cutting a page needs a clean gap between lines. Where there is none, as beside
a figure or across two columns, the cut must stay inside its column; this is built
and tested only on made-up pages. A full-width figure below a cut in two columns
is torn while the change is open. Moved text is marked but does not open.

Jumps go through normal navigation, so Back works.

### 4.4 Will it be good enough

This is the main risk: two-column, math-heavy papers. Before any UI, build the
diff with a test harness in the style of the existing `*_eval.rs` files:

- Synthetic pairs: compile a source, make a known edit, compile again. The
  right answer is known exactly. Include one-column and two-column, an edit
  that moves a page break, a swapped section and a renumbered theorem.
- About ten real arXiv v1/v2 pairs, checked by hand. Downloaded by the
  developer, not committed.
- The same file against itself, and against a recompile of unchanged source:
  zero changes. This one is a hard gate.

Gate for starting the UI: every known edit found in the synthetic set, and on
the real pairs no more than about one false change per ten reported.

### 4.5 How good it is

Measured 2026-12-20. Synthetic: 78 of 78 planted edits and 72 of 72 random ones
found, with nothing false beside them. Every real file against itself: zero.

21 arXiv pairs, 1626 changes reported. The false ones were counted by reading
the list, in full for the short papers and by sample for the long ones, so
these are estimates:

| Papers                                                | False      |
| ----------------------------------------------------- | ---------- |
| Most: plain prose, tables, some math                  | under 1/10 |
| SimCLR, WRN, GCN, BERT, DenseNet, YOLO, Maldacena     | about 1/10 |
| Mask R-CNN (4 of 21, captions of side-by-side tables) | about 1/5  |
| Surface codes (diagrams, matrices, stabilizer tables) | about 1/5  |
| Diphoton (axis labels, a font that drops letters)     | about 2/5  |

The rules were tuned on these papers. 12 others (ResNeXt, PPO, WGAN,
Transformer-XL, neural ODEs, LoRA, DDPM, XLNet, two physics papers, Green-Tao,
a quantum one) were compared afterwards: nearly every change read was real. PPO
was the worst, where plots were drawn again with other numbers on their axes.

**What is missed.** `compare_planted` makes single edits in the text of all 33
papers, 1675 of each kind, and asks for each to be reported:

| Edit                          | Missed | Which                               |
| ----------------------------- | ------ | ----------------------------------- |
| a word, or a deletion         | 0      |                                     |
| a number                      | 75     | numbers of sections, figures, notes |
| two words or results swapped  | 79     | mostly in references and floats     |
| a minus sign or a hyphen lost | 170    | hyphens in names, as in "CIFAR-10"  |

Not reported, on purpose:

- A number that only counts sections, figures, equations or notes, and a hyphen
  lost from a name.
- A passage that only passed eight words or fewer, or went between the body and
  a footnote or float. Words and results that trade places are reported, but
  for about one in twenty.
- One-letter labels that only stand elsewhere in a drawing.
- Entries in the list of references that only changed order.

Known to be wrong at times: labels in figures, matrices, captions beside each
other, footnote numbers that shifted, and citation numbers in table cells.

### 4.6 Offering it

Built: `library/kin.rs` and `compare/versionOffer.ts`. Nobody should have to
look for the other file. A moment after a document comes to the front, SpeedyF
looks for another version of it among the documents opened before (the last 400)
and those in the library, and says so in the status bar: "You have an earlier
version: paper-v1.pdf - 42 changes", with _Show changes_. With the older one on
the page it offers the newer one, and opens it to compare.

- **Known by its words, not its name.** A sketch of each document's phrases is
  kept in `seen.json`, not its text. Nothing is opened to find a match, and
  nothing goes online.
- **Which is newer:** the arXiv stamp, then `v1` and `v2` in the names, then when
  the files were written.
- **Quiet.** Nothing is said when the words are the same. The same two files are
  brought up once per window and three times in all; after that the version
  stays in the File menu and under _Compared with_.
- **Measured** on 67 papers by text alone and with their stamps
  (`versions_are_found`), and on a library of 395: no two different papers taken
  for one. Short texts (under 200 phrases) and books over 400 pages are left out.
- **Not found:** a file never opened here and not in the library, a paper
  rewritten almost whole, and a draft written over while it was closed, as the
  old one is gone. Filled-in forms that share all their words can be taken for
  versions.

Folders are not searched: macOS would ask for access to Downloads.

### 4.7 Figures

Built: `engine/artwork.rs`, `picture.rs` and `figure_changes.rs`. Of a figure, the
words are only its labels: a curve drawn again says nothing, and a tick moved
says too much. So the figures themselves are compared.

- **Where a figure is:** from what is drawn on the page (lines, fills, images)
  near its caption, not from the gaps in the text. Of 479 figures in 67 papers,
  464 are found; most of the rest are sentences that name a figure.
- **Which is which:** by the words of the captions, and the same number counts
  for a little. A figure that was renumbered is still the same figure.
- **Looked at:** both are drawn small and grey, softened, and laid over each
  other, and square by square what still differs after a shift of up to three
  points is counted. When that says they differ, they are drawn again at one
  size, and panel by panel when both have the same panels, so moved panels or
  a rescaled figure do not count.
- **What is said:** a figure that looks the same is not spoken of, unless its
  labels have other words. A figure that does not is one change, "Figure 3
  changed", with its bar down the margin and no tint over the picture. Opening
  it shows the old figure, whole, above the new one. A new or removed figure is
  one change, with its caption. Text to be read in a figure, such as a prompt in
  a frame, is still compared word by word.
- **Measured** on 218 figure pairs in 11 papers: a redrawn plot, a scale bar
  added, a recolored panel are found; moved labels and small shifts are not.
  It adds at most 0.3 s to a comparison.
- **Not done:** saying what in the figure changed (an axis, a curve). Scans are
  not looked at.

### 4.8 Tables

Built: `engine/table_changes.rs`. Read as prose, a table whose rows were put
in another order, or whose columns are read in another order, came out as whole
rows removed and added, and their marks lay over each other.

- **Which:** tables with rules, paired by their captions, as figures are.
- **By rows:** the words of each in bands across the page. Rows are found
  again in any order: the same first, then the most alike, then those left
  between the same two rows one for one. A row only elsewhere is not spoken of.
- **By cells:** of a row found again, only the cells not in the other are
  marked, wherever in the row they stand. A cited number counts as the work it
  cites, so a table citing [36] as [37] after the list grew says nothing.
- **Kept to itself:** what the text said inside the table goes, and a change
  that runs into it from outside is cut at its edge, so no two marks lie over
  each other.
- **Left as text:** a table without rules, one set sideways, one whose rows
  read as sentences, and two whose rows are mostly not found again.

## 5. Build order

1. Stamp check in `do_save`, with its error and dialog.
2. Test rendering while the file is rewritten; then the in-memory open.
3. Watcher for open documents, the swap, and keeping the place.
4. Review path index, keyed saves, quote placement, the Unplaced group.
5. Diff core and harness. Stop here if the gate fails.
6. Page tints and bars, opening a change, marked thumbnails, _Changes only_,
   _Compare With..._, and the "Updated" line.

Steps 1 to 4 are phase 1 and ship without 5 and 6.

Measured by `compare_eval.rs` (needs pdflatex, so its tests are ignored):
`compare_synthetic` and `compare_random` for the diff, `anchors_synthetic` for
where comments go. `compare_planted` needs no pdflatex, but a folder of PDFs in
`SPEEDYF_COMPARE_DIR`; `SPEEDYF_COMPARE_EACH` is the number of edits per file.

Scans are compared by their recognized text. While some pages are still to be
read, Compare waits for them. A scan replaced before all of it was read cannot
be compared with.

Tests that matter most in phase 1: a recompile keeps every comment whose text
survived; a half-written PDF never replaces a good view; a dirty tab is never
reloaded; SpeedyF's own save does not trigger a reload; an unrelated file at
the same path does not inherit comments.

## 6. Later

- **3. Versions list** for library items, from the grouping that exists
  (`mainfile.rs`, `versions.rs`), each pair openable in Compare.
- **4. Kept history.** Old text saved per version by default, whole PDFs only
  if opted in, with a size cap.
- **5. Online check** for a newer arXiv version or a published copy. Opt-in,
  off by default, like metadata lookup.

## 7. Open questions

None blocks phase 1. Settled on 2026-12-19: a reload happens on its own when
nothing is unsaved, with a setting to turn it off; and comments do not follow a
file saved under a new name, until the Versions list.

- On a long document, should Pages be able to show only the pages with changes?
- Is 64 MB the right limit for holding a file in memory? Default: measure in
  step 2.
