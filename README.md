# SpeedyF

SpeedyF is a local-first desktop PDF viewer and focused editor built with
Tauri 2, Rust/PDFium, and SolidJS. It is designed around fast first-page
rendering, bounded caches, smooth large-document navigation, and safe saves
without moving PDF bytes or page bitmaps through JavaScript.

The current `0.1.0` foundation is usable on macOS and has cross-platform build
coverage for Windows and Linux. The full native interaction smoke test has
been performed on macOS 15.5 arm64; Windows and Linux still need equivalent
manual QA before a public release.

## What works

- Native open/save dialogs and PDF drag-and-drop
- Multiple windows, each with its own tabs and its own restored session;
  a tab's right-click menu closes its neighbours or hands it to another
  window, and a document already open somewhere raises that window rather
  than opening a second copy
- Continuous virtualized scrolling with progressive page rendering
- Fit page, fit width, anchored zoom, whole-view rotation, and large-page tiles
- Single-page or two-page spread layout, with or without a lone cover page
- Virtualized thumbnails and direct page navigation, by printed page label
  ("xii") as well as by number
- An outline for PDFs that ship none (or only a title bookmark), generated
  at idle from the document's own headings: a tagged PDF's heading
  structure, else a printed table of contents mapped onto its pages, else
  typography (size, weight, capitals, spacing and section numbering, with
  running heads, captions, theorem labels, equations, list items, references
  and title-page lines filtered out). Precision first: when the evidence is
  thin it shows nothing. Marked "Generated from headings" in the sidebar,
  cached by file fingerprint, never written into the PDF
- Selectable PDF text and incremental, normalized search
- A PDF rewritten on disk (a recompiled draft) reloads in place, at the text
  being read, with review comments moved to the same words. _Compare With..._
  and the "Updated" line show what changed, the old lines set above the new.
  Highlights and drawings saved into the old file itself are not carried over
- Hover previews for internal PDF links and DOI/arXiv citations, with optional
  local-library first-page previews
- Hover previews read from the page text, for PDFs without links: "Eq. (12)",
  "Fig. 3", "Theorem 2.1", "Sec. IV" preview their target (the display, the
  figure with its caption, the statement) and a click jumps there with Back;
  footnote marks preview their note; acronyms the Notation extension finds
  preview their long form. Nothing is drawn on the page, and a mention that is
  unsure - another paper's equation, an ambiguous number, a bibliography line -
  gets no preview at all
- Projects: a second launch screen (Home / Projects toggle) that groups the
  library's items (papers, theses, books) into projects, each with its own cite keys and a BibTeX
  file SpeedyF exports or keeps in sync. The scan tells papers from the other
  PDFs in your folders; metadata comes from the PDF itself (text, Info
  dictionary, XMP) and, only if you turn it on, from Crossref, DataCite,
  OpenAlex, arXiv, Semantic Scholar, INSPIRE, DBLP and Open Library, queued
  per service so no rate limit is tripped. A Paper panel in the reader files
  the open document and shows which of your papers it cites and which cite it.
  Library actions (filing, removing, merging, renaming, edits, triage) can
  be undone: the status bar says each one with an Undo, and Cmd+Z /
  Cmd+Shift+Z undo and redo them on the Home and Projects screens (in the
  reader they stay the document's). See `projects.md`
- Project notepad (the built-in Notepad extension, on by default, offline):
  one Markdown note per project, edited with live rendering (headings,
  emphasis, lists, quotes, KaTeX math, links, images) in a drawer beside the
  page (Cmd+Shift+N, only for a paper in a project) and on the Projects
  screen in the right-hand column while a project is selected and no item
  is (drag items onto it to cite them), the same note live in both and
  across windows. `@`
  cites an item of the project ("Attias 2022"); _Quote to Notepad_ (the
  small **Quote** button by a selection, or Cmd+Shift+E; paragraphs are
  kept, as one block quote), the
  equation button's _Send to Notepad_ (LaTeX when Math to LaTeX is on, a
  picture otherwise) and _Send Region to Notepad_ write with a link back to
  the place on the page. Saved half a second after typing stops, beside
  `library.json`, backed up, carried in project bundles, kept when a project
  is deleted. See `projects.md` sec. 13
- Highlights, freehand ink, rectangle annotations, text boxes, and notes
- Annotation select, move, resize, delete, undo, and redo
- Annotations already in a file are read back and stay editable across saves,
  and a notes panel lists them all with Markdown export
- Page drag-reorder, delete, duplicate, rotate, and add blank page
- Page assembly: select thumbnails (click, Shift-click for a range,
  Cmd/Ctrl-click to add or remove one, Cmd/Ctrl+A in the sidebar for all)
  and rotate, duplicate, delete or drag them together; **Insert Pages from
  File...** (Document menu, palette, thumbnail menu, or a PDF dropped onto
  the thumbnails in edit mode, at the drop line) adds another PDF's pages,
  password-protected ones included, as an undoable edit saved with the rest;
  **Extract Pages...** saves the selection, or a typed range such as
  `4-9, 12`, with its edits and annotations to a new PDF and offers to open it
- Add PNG/JPEG images and text with saved appearances for other PDF viewers
- AcroForm text-field editing with saved values and appearances
- Save As followed by automatic reopen of the materialized document
- Light/dark/system themes, optional hue-preserving page inversion, and a
  lower-memory cache mode
- Extensions: isolated, permission-gated third-party workers contributing
  commands, keybindings, sidebar panels, selection, citation and equation
  actions, batch document tasks, Markdown editors in a reader drawer or a
  Projects view, item-detail lines, and provider slots. See `EXTENSIONS.md` to write one, `extension_api.md`
  for the design, `extensions/` for the ones that ship with the app, and
  `examples/extensions/` for working code
- Live status counters for cache hits and skipped stale render work

## Quick start

Prerequisites:

- Node.js 20 or newer (the project is developed with Node 24)
- pnpm 9
- Rust 1.82 or newer
- `curl` and `tar` for the pinned PDFium download
- macOS: Xcode Command Line Tools
- Windows: Microsoft C++ Build Tools and WebView2
- Linux: WebKitGTK 4.1 and the other
  [Tauri 2 system prerequisites](https://v2.tauri.app/start/prerequisites/)

On Debian/Ubuntu, the current Tauri prerequisites are:

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Install dependencies and fetch the pinned `chromium/7961` PDFium binary:

```bash
pnpm install --frozen-lockfile
pnpm fetch-pdfium
```

Launch the desktop app:

```bash
export PATH="$HOME/.cargo/bin:$PATH" && cd /path/to/directory/speedyf && pnpm tauri dev
```

The Vite development port is fixed at `1420`. To load PDFium from a custom
location, set `SPEEDYF_PDFIUM_PATH` to either the library file or its
directory. Set `SPEEDYF_LOW_MEMORY=1` to start with reduced cache budgets.

Build native bundles for the current operating system:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
pnpm tauri build
```

Unsigned local bundles are written below
`src-tauri/target/release/bundle/`. Distribution builds must be signed on
their target platform; on macOS the bundled `libpdfium.dylib` must be covered
by the app signature and the final app/DMG notarized.

## Interaction guide

Open a PDF with the toolbar, the system dialog, or by dropping it onto the
window. Enable **Edit mode** to reveal per-thumbnail page controls and image
insertion. Page rotation in the sidebar changes saved page rotation; **Rotate
view** in the main toolbar is temporary display state.

**View -> Page Layout** (or the palette) switches between **Single Page**,
**Two Pages** and **Two Pages with Cover**, where page 1 stands alone on the
right and the pairs follow, as in a bound book. Spreads scroll continuously;
pages of different sizes meet at one spine and share each row's vertical
centre. Fit Page and Fit Width fit the whole spread, Page Up/Down step a
spread at a time, and the page number follows the spread's left page. The
layout is remembered per document beside its reading position; a document
opened for the first time uses the **Page layout** setting (Single Page
unless changed). Presenting and printing are unaffected.

When a PDF carries printed page labels, the page box shows the label with the
position in the file beside it, "xii (12 of 300)", and thumbnails are
captioned with labels. The page box and the command palette accept either: a
typed label goes to the page printed with it (roman numerals in any case),
and a number no label carries is a page of the file. A label wins over a
plain number, as Acrobat does with logical page numbers on, so in a book
whose body starts at 1 after front matter, 12 goes to the page printed 12;
type `#12` for the 12th page of the file.

Annotation tools use PDF page coordinates, so marks stay aligned through zoom,
scroll, and 90 degrees/180 degrees/270 degrees rotations. Click away from a text box to hide its outline
and formatting toolbar. In pointer mode, click a text box to select it for moving
or resizing. Double-click text boxes or notes to edit their content. Select an annotation and press Delete/Backspace to remove it.

Text boxes start at a compact 12-point size and grow as you type. The text
toolbar is visible while creating or editing a text box: choose
Helvetica, Times New Roman, or Courier, set the size and color, or toggle bold,
italic, and underline. Formatting applies to the whole box and is preserved
in saved PDFs. Drag a corner to set a custom width; text then wraps to that width.

Drag a document tab out of the tab strip and release it to move it into a new
window. Edits, undo/redo, zoom, and reading position move with the tab. Drag
within the strip to reorder; press Escape to cancel a drag. You can also use
**File -> New Window**, the tab-bar window buttons, or the command palette's
**New Window** and **Move Tab to New Window** commands. A tab's right-click
menu also closes the other tabs or the tabs to its right, and moves the tab
into a new window or into any other open window, edits and all. A
middle-click on a tab closes it, as its x button does.

**Reopen Closed Tab** (`Cmd+Shift+T`, or the command palette) brings back the
most recently closed tab at the page, offset, zoom and rotation it was left
at. Each window remembers its last 20 closed tabs until the app quits; closing
several at once (Close Other Tabs, Close Tabs to the Right) lets them come
back one by one in reverse order. A file that has since been moved or deleted
is skipped for the one closed before it, and a file that is open again is
focused instead (raising its window if another window has it). A tab moved to
another window was not closed and is not on the list.

Home and Projects have no toolbar; it appears with a document. Open a PDF
there with Cmd+O (Ctrl+O), Home's **Open PDF...** button or the palette. Theme, page inversion and low memory live in Home's
**Settings** panel and in the command palette's Settings group.

| Action                     | macOS                   | Windows/Linux                                   |
| -------------------------- | ----------------------- | ----------------------------------------------- |
| Open                       | `Cmd+O`                 | `Ctrl+O`                                        |
| New window                 | `Cmd+N`                 | `Ctrl+N`                                        |
| Reopen closed tab          | `Cmd+Shift+T`           | `Ctrl+Shift+T`                                  |
| Save / Save As             | `Cmd+S` / `Cmd+Shift+S` | `Ctrl+S` / `Ctrl+Shift+S`                       |
| Search                     | `Cmd+F`                 | `Ctrl+F`                                        |
| Undo / redo                | `Cmd+Z` / `Cmd+Shift+Z` | `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y`           |
| Library undo / redo        | `Cmd+Z` / `Cmd+Shift+Z` | `Ctrl+Z` / `Ctrl+Shift+Z`                       |
| Zoom in/out                | `Cmd++` / `Cmd+-`       | `Ctrl++` / `Ctrl+-`                             |
| Fit page                   | `Cmd+0`                 | `Ctrl+0`                                        |
| Fit width                  | `Cmd+Shift+9`           | `Ctrl+Shift+9`                                  |
| Actual size (100%)         | `Cmd+Shift+0`           | `Ctrl+Shift+0`                                  |
| Go to tab 1-9              | `Cmd+1` ... `Cmd+9`     | `Ctrl+1` ... `Ctrl+9`                           |
| Back / forward             | `Cmd+[` / `Cmd+]`       | `Ctrl+[` / `Ctrl+]` or `Alt+Left` / `Alt+Right` |
| Previous/next page         | Page Up / Page Down     | Page Up / Page Down                             |
| Close panel/tool/selection | Escape                  | Escape                                          |
| Command palette            | `Cmd+Shift+P`           | `Ctrl+Shift+P`                                  |
| Keyboard shortcuts         | `Cmd+/`                 | `Ctrl+/`                                        |

**Keyboard Shortcuts** (`Cmd+/`, `Ctrl+/` elsewhere, or the palette) lists
every key SpeedyF answers, grouped by area, including the ones your
extensions bind, each named with its extension. Type to filter; Escape or
`Cmd+/` again closes it.

**Selecting text.** Drag across a page to select, double-click for a word,
triple-click for the paragraph under the pointer: the lines of that block,
stopping at a paragraph gap, an indent, a heading or the edge of a column.
A paragraph selection copies and quotes like a dragged one.

**Quoting into the Notepad.** In a paper that belongs to a project, select
text and let go: a small **Quote** button appears just past the end of the
selection. Click it (or press Cmd+Shift+E, Ctrl+Shift+E elsewhere) to add the
passage to the project's notepad as a block quote, its paragraphs kept and
lines wrapped on the page rejoined, with a link back to the page on its last
line. The button goes away when you scroll, change or clear the selection,
press Escape or pick up a drawing tool; it never appears for a PDF in no
project.

**Finding in the citation graph.** On the Projects screen the search
field stays over the graph (Cmd+F, Ctrl+F elsewhere, jumps to it). Matches
by title, author, year, cite key or label stay lit and labelled while the
rest fades; nothing moves. Enter and Shift+Enter step through the matches,
left to right, selecting each; Escape clears, and a second Escape returns
to the graph. The query is shared with the list view.

Search starts returning results from the pages already indexed instead of
waiting for the whole document.

**Scanned PDFs (macOS).** A page with no usable text, only a picture of
it, is recognized on device with Apple Vision: the pages on screen first,
then the rest, in the background and never ahead of rendering; the status
bar says "Recognizing text... 4 of 30 pages" until it is done. The
recognized words then act like any text: select, copy, double-click a
word, quote, and Find, with hits highlighted where the scan shows them.
Readings are cached by the file's content, and the library's own OCR of
the same file is the same cache, so nothing is read twice. **File > Save
with Recognized Text...** writes the recognized words into a copy (or the
file itself) as invisible text, so other apps can search and select them
too; a signed PDF only ever gets this as a copy. Turn it off with
**Recognize text in scanned PDFs** in Settings; nothing goes online either
way. On Windows and Linux scanned pages stay viewable but have no text.

Hover a linked citation, section, figure, or table for a destination crop.
Choose **Add folder...** in Home's **Search** panel to index a local folder of
PDFs; recognized DOI/arXiv links can then show the matching paper's first page.
The library is local-only, and a folder is removed from the same list.

## Architecture

```text
SolidJS webview (lightweight model, virtualized DOM, vector overlays)
       | typed invoke/events                    ^ binary PNG responses
       v                                        |
Tauri Rust host -- pdfr:// protocol -- byte-budgeted raster/text caches
       | priority + generation-stamped messages
       v
one dedicated engine thread (sole owner of every PDFium handle)
```

The engine boundary is deliberately message-shaped:

1. Visible pages and tiles outrank hover previews; hover previews outrank
   thumbnails, text extraction, prefetch, and idle library scanning.
2. A zoom bucket change increments the document generation; queued work from
   older generations is skipped before PDFium touches it, while PDFium's
   progressive-render pause callback aborts a stale render already in flight.
3. Page, thumbnail, and hover-preview caches charge the encoded PNG bytes they
   actually retain and use stale-first O(log n) LRU eviction. Hover traffic has
   a separate cache, so it cannot evict pages being read. Mounted-page
   virtualization separately bounds decoded webview images.
4. Rust serves encoded PNG bytes through `pdfr://`; no base64, JSON pixels, or
   PDF buffers are held in frontend state.
5. The frontend mounts only visible pages plus an overscan window. Pages over
   about 4 million device pixels use 1024-pixel tiles culled in both axes.
   Complex tiled sheets skip the blocking whole-page preview.
6. Save serializes a small EditPlan. Rust imports source pages in the requested
   order, creates blanks, applies rotation/annotations/text/images/forms,
   writes a sibling temporary file, reopens it with PDFium, verifies the page
   count, and atomically replaces the destination.
7. Search keeps compact normalized UTF-8 text and sparse source offsets under
   its own hard budget. Selectable text geometry lives in an independent
   foreground LRU, so search truncation never disables selection or highlights.
   Query responses are globally capped and report when results were omitted.

### Why this stack is leaner

Tauri uses the operating system webview instead of shipping Chromium and Node
as Electron does. SolidJS updates the DOM without a virtual-DOM render loop.
PDFium renders and edits in Rust, so the app avoids PDF.js/Canvas heap spikes
and avoids parsing the same document again in a separate JavaScript editing
library. A pure-native Rust UI could reduce webview overhead further, but it
would make high-quality text selection, IME, accessibility, and controls much
more expensive to build. MuPDF was rejected because its AGPL/commercial
licensing does not fit this foundation.

The engine is currently a single thread because PDFium is not thread-safe.
That is intentional serialization, not a throughput oversight: priority and
cancellation keep the thread focused on visible work. If crash reports justify
isolation later, the same message boundary can move behind helper processes.

## Verification

The release gate is:

```bash
pnpm lint
pnpm format:check
pnpm typecheck
pnpm test

export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --all-features -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

pnpm tauri build
```

Generate the deterministic UI smoke fixture with:

```bash
pnpm fixture:smoke -- /tmp/speedyf-smoke.pdf
```

The Rust save tests generate their own PDFs in code and reopen the output with
PDFium to verify page order, duplication, blanks, rotation, every annotation
kind's round-trip, that annotations SpeedyF does not model survive untouched,
and atomic failure behavior.

## Benchmarks

Put private/local PDFs in `bench/corpus/` and run:

```bash
pnpm bench:release
```

Reports are written to the gitignored `bench/results/` directory. Missing
categories are explicitly skipped, never synthesized. See
[bench/README.md](bench/README.md) for naming, search-query sidecars, fields,
and interpretation, and [docs/performance.md](docs/performance.md) for the
performance model.

## Project map

- `src-tauri/src/engine/` - PDFium worker, queue, rendering, text, and save
- `src-tauri/src/cache/` - encoded-byte-cost, stale-first LRU implementation
- `src-tauri/src/search/` - incremental NFKC search index and source offsets
- `src-tauri/src/library/` - local-library index, citation resolver, paper
  records, projects, cite keys, BibTeX, and the opt-in metadata lookup
- `src-tauri/src/lib.rs` - Tauri app, custom protocol, and command registration
- `src/features/viewer/` - virtualization, progressive raster, tiles, text layer
- `src/features/document/` - document model, undo/redo, EditPlan, workflows
- `src/features/annotations/` - pointer mapping and vector edit overlays
- `src/features/citations/` - link hotspots, dwell state machine, and popover
- `src/features/projects/` - the Projects launch screen and the reader's Paper panel
- `src/lib/coordinates/` - the only page/PDF/CSS rotation conversion layer
- `src/lib/transport/engine.ts` - the frontend's typed engine boundary

## Current limitations

SpeedyF is a focused editor, not a full PDF authoring or forensic tool:

- Existing embedded text cannot be rewritten; text boxes add new text objects.
- Citation previews require real PDF link annotations or explicit DOI/arXiv
  text. External-paper previews resolve only against the configured local
  library; nothing is downloaded for them. Online metadata lookup is a
  separate, opt-in setting and is off by default.
- OCR runs only on macOS (Apple Vision, on device, English by default).
  Recognized text may contain errors, and sideways or vertical text on a
  scan is placed by its line's box only. Saved recognized text is set in a
  standard Latin font, so other scripts do not survive Save with Recognized
  Text. Windows and Linux get no OCR.
- Signature validation checks integrity, the signer's certificate and any
  embedded timestamp entirely offline: there is no OCSP or CRL revocation
  check, and chain trust is evaluated only on macOS.
- Redaction is only secure through **Redact** (Apply Redactions), which
  removes the covered content and rewrites the file. Drawing an opaque shape
  does **not** remove underlying text or image data.
- A signed PDF is saved by appending to it, so earlier signatures keep
  verifying. Edits that would rewrite it (page changes, for example) are
  saved only as a copy, in which the signatures show as broken; changing its
  protection or applying redactions asks first, then breaks them.
- Existing annotations are loaded for editing only when they are of a kind
  SpeedyF writes itself (highlights, ink, rectangles, sticky notes, text boxes,
  images); other kinds render but are left untouched.
- Viewing, rendering, selection, and search use 32-bit source indexes. Save is
  limited to 65,535 output pages; the toolbar and status bar disclose and
  enforce that limit as soon as a larger document opens.
- Ink, text boxes, and images are saved as Ink/Stamp annotations with their
  own appearance streams, so they display in other viewers and remain editable
  in SpeedyF after saving. Added text uses text stamps because PDFium cannot
  attach text objects to a FreeText annotation. Existing FreeText annotations
  are still read as editable text boxes.
- A stroke colour is never set on an annotation that carries page objects:
  `FPDFAnnot_SetColor` segfaults PDFium in that case. Ink colour and width live
  on the path objects instead, which is where the reader takes them from.
- Annotations SpeedyF cannot represent (links, form widgets, popups, XFA) are
  never adopted or rewritten, so a save leaves them exactly as they were.
- AcroForm fields are filled on the page, value and appearance together, and
  can be added or changed with **Forms > Prepare Form**. XFA forms are
  unsupported.
- Because save rebuilds a PDF from imported pages, preservation of bookmarks,
  attachments, document JavaScript, metadata, advanced forms, and unusual
  document-level structures is not guaranteed.
- PDFium and image decoding run in-process. A native decoder crash terminates
  the app; helper-process isolation is a future hardening milestone.
- No autosave, collaboration, cloud sync, or recovery journal is included.

## License and contribution

Project code is MIT-licensed. PDFium is BSD-3-Clause with permissively licensed
dependencies; `pdfium-render`, Tauri, and SolidJS are permissively licensed.
See [CONTRIBUTING.md](CONTRIBUTING.md) for invariants and the pull-request
checklist.
