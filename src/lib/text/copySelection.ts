/** Bridge from a live DOM selection to the geometry-aware rebuild in
 * `smartCopy`. Kept apart from that module so the heuristics stay pure and
 * testable, and only this thin layer touches the DOM. */
import { smartCopyText, type CopyRun } from './smartCopy';

/** Each selectable span reports the run it draws. A WeakMap keeps this from
 * pinning DOM nodes that page virtualization has already discarded.
 *
 * Registration is one-shot because both inputs are fixed for the life of the
 * span: `<For>` keys its rows by value, so neither the run nor the page index
 * of an already-created span can change under it. */
const runForSpan = new WeakMap<Element, CopyRun>();

export function registerCopyRun(element: Element, run: CopyRun): void {
  runForSpan.set(element, run);
}

/** A display equation as a span of it knows it: the box its selection is
 * (`box`, number included) and the engine's box for the equation itself
 * (`block`), both `[x, y, w, h]` in page points, y up, and its number. */
export interface SpanDisplay {
  box: readonly [number, number, number, number];
  block: readonly [number, number, number, number];
  number: string | null;
}

/** The display equation a span is part of. Set apart from the run:
 * equations are found after the text, and can change under a span that
 * stays. One object for all the spans of one display. */
const displayForSpan = new WeakMap<Element, SpanDisplay>();

export function setSpanDisplay(element: Element, display: SpanDisplay | null): void {
  if (display) displayForSpan.set(element, display);
  else displayForSpan.delete(element);
}

/** Spans that are margin line numbers (`marginNumbers`): selected along
 * with the lines beside them, since the DOM range runs through them, but
 * never part of what the selection says or where it is. */
const marginSpans = new WeakSet<Element>();

export function setSpanMargin(element: Element, margin: boolean): void {
  if (margin) marginSpans.add(element);
  else marginSpans.delete(element);
}

/** Collect the selected runs, trimming the two partially-selected spans at
 * the ends so copying half a word does not paste the whole one. */
export function selectedCopyRuns(selection: Selection, root: ParentNode): CopyRun[] {
  if (selection.isCollapsed || selection.rangeCount === 0) return [];
  const range = selection.getRangeAt(0);
  const startsInText = range.startContainer.nodeType === Node.TEXT_NODE;
  const endsInText = range.endContainer.nodeType === Node.TEXT_NODE;
  const runs: CopyRun[] = [];

  for (const span of root.querySelectorAll('.text-layer span')) {
    if (marginSpans.has(span) || !selection.containsNode(span, true)) continue;
    const run = runForSpan.get(span);
    if (!run) continue;
    const from = startsInText && span.contains(range.startContainer) ? range.startOffset : 0;
    const to = endsInText && span.contains(range.endContainer) ? range.endOffset : run.text.length;
    const text = run.text.slice(from, to);
    const display = displayForSpan.get(span);
    if (text.length > 0) runs.push({ ...run, text, ...(display ? { display: display.box } : {}) });
  }
  return runs;
}

/** Where the selection lies, page by page: one rectangle per selected run in
 * the run's own space (display page points, y-up), narrowed in proportion
 * for the two partially selected runs at the ends. For readers of the
 * selection's geometry rather than its text (`selection.glyphs`). */
export function selectedRunRects(
  selection: Selection,
  root: ParentNode
): { page: number; rect: [number, number, number, number] }[] {
  if (selection.isCollapsed || selection.rangeCount === 0) return [];
  const range = selection.getRangeAt(0);
  const startsInText = range.startContainer.nodeType === Node.TEXT_NODE;
  const endsInText = range.endContainer.nodeType === Node.TEXT_NODE;
  const out: { page: number; rect: [number, number, number, number] }[] = [];
  const displays = new Set<SpanDisplay>();
  for (const span of root.querySelectorAll('.text-layer span')) {
    if (marginSpans.has(span) || !selection.containsNode(span, true)) continue;
    const run = runForSpan.get(span);
    if (!run || run.text.length === 0) continue;
    const from = startsInText && span.contains(range.startContainer) ? range.startOffset : 0;
    const to = endsInText && span.contains(range.endContainer) ? range.endOffset : run.text.length;
    if (to <= from) continue;
    // A display equation is where it is as a whole: one box, not a
    // rectangle per row of glyphs.
    const display = displayForSpan.get(span);
    if (display) {
      if (!displays.has(display)) out.push({ page: run.page, rect: [...display.box] });
      displays.add(display);
      continue;
    }
    // Where the glyphs really are: a proportional font's characters are not
    // all one width, so spreading the run evenly misplaces a word inside it.
    const n = run.text.length;
    const at = (k: number) =>
      run.edges && run.edges.length === n + 1 ? run.x + run.edges[k]! : run.x + (run.w * k) / n;
    const left = at(from);
    const right = at(to);
    out.push({ page: run.page, rect: [left, run.y, right - left, run.h] });
  }
  return out;
}

/** One selected stretch of a run, for building a quote from its parts
 * (`quoteParts`): the whole run (its geometry, edges and math stretches),
 * the characters selected, and the display equation it is part of. */
export interface QuotePiece {
  run: CopyRun;
  from: number;
  to: number;
  display: SpanDisplay | null;
}

/** The selection as pieces of runs, in the text layer's order, margin line
 * numbers left out. */
export function selectedQuotePieces(selection: Selection, root: ParentNode): QuotePiece[] {
  if (selection.isCollapsed || selection.rangeCount === 0) return [];
  const range = selection.getRangeAt(0);
  const startsInText = range.startContainer.nodeType === Node.TEXT_NODE;
  const endsInText = range.endContainer.nodeType === Node.TEXT_NODE;
  const out: QuotePiece[] = [];
  for (const span of root.querySelectorAll('.text-layer span')) {
    if (marginSpans.has(span) || !selection.containsNode(span, true)) continue;
    const run = runForSpan.get(span);
    if (!run) continue;
    const from = startsInText && span.contains(range.startContainer) ? range.startOffset : 0;
    const to = endsInText && span.contains(range.endContainer) ? range.endOffset : run.text.length;
    if (to > from) out.push({ run, from, to, display: displayForSpan.get(span) ?? null });
  }
  return out;
}

/** The text a copy of `selection` should actually put on the clipboard, or
 * null to leave the browser's own handling alone. */
export function smartCopyForSelection(selection: Selection, root: ParentNode): string | null {
  const runs = selectedCopyRuns(selection, root);
  if (runs.length === 0) return null;
  const text = smartCopyText(runs);
  return text.length > 0 ? text : null;
}
