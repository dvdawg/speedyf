/** Page assembly as edit plans: moving, deleting, rotating and duplicating a
 * selection of pages, the pages of another PDF as entries, page ranges as
 * typed ("4-9, 12"), and the plan an extraction saves. Pure; the actions that
 * drive them are in editor/pageActions.ts. */
import type { EditOp, EditPlan } from './documentStore';
import type { PageEntry, PageId, Rotation } from '../../types/model';

/** What draws a page: the document's own page `srcIndex`, or for a page
 * inserted from another PDF that document's page, at its own generation
 * (always 0: nothing ever re-renders a source). Null for a blank page. */
export function rasterSource(
  page: Pick<PageEntry, 'srcIndex' | 'source'> | undefined,
  doc: { docId: number; generation: number }
): { docId: number; srcIndex: number; generation: number } | null {
  if (!page) return null;
  if (page.source) return { docId: page.source.docId, srcIndex: page.source.index, generation: 0 };
  if (page.srcIndex === null) return null;
  return { docId: doc.docId, srcIndex: page.srcIndex, generation: doc.generation };
}

/** The reorder steps that move `moving` (kept in document order) to the
 * insertion index `to`: before the page now at `to`, or at the end when `to`
 * is the page count. Empty when nothing would change. */
export function moveOps(ids: readonly PageId[], moving: ReadonlySet<PageId>, to: number): EditOp[] {
  const at = Math.max(0, Math.min(to, ids.length));
  const final = [
    ...ids.slice(0, at).filter((id) => !moving.has(id)),
    ...ids.filter((id) => moving.has(id)),
    ...ids.slice(at).filter((id) => !moving.has(id)),
  ];
  const current = [...ids];
  const ops: EditOp[] = [];
  for (let k = 0; k < final.length; k++) {
    const id = final[k]!;
    if (current[k] === id) continue;
    // Everything before k is already in place, so `id` is further down.
    const from = current.indexOf(id, k);
    current.splice(from, 1);
    current.splice(k, 0, id);
    ops.push({ type: 'reorder', pageId: id, toIndex: k });
  }
  return ops;
}

export function rotateOps(ids: readonly PageId[], delta: 90 | 180 | 270): EditOp[] {
  return ids.map((pageId) => ({ type: 'rotate', pageId, delta }));
}

/** Each page's copy lands right after it. */
export function duplicateOps(ids: readonly PageId[]): EditOp[] {
  return ids.map((pageId) => ({ type: 'duplicate', pageId }));
}

export function deleteOps(ids: readonly PageId[]): EditOp[] {
  return ids.map((pageId) => ({ type: 'delete', pageId }));
}

/** The pages of another open PDF as entries to insert, from the sizes the
 * engine reported for them: [w, h, cropX, cropY, rotation] per page. */
export function sourceEntries(
  docId: number,
  sizes: readonly (readonly [number, number, number, number, number])[]
): Omit<PageEntry, 'id'>[] {
  return sizes.map(([w, h, cropX, cropY, rotation], index) => ({
    srcIndex: null,
    source: { docId, index },
    baseRotation: (((rotation % 360) + 360) % 360) as Rotation,
    userRotation: 0,
    widthPt: w,
    heightPt: h,
    cropX,
    cropY,
    sizeKnown: true,
  }));
}

/** A page or a range of them; a typographic dash counts as a hyphen. */
const RANGE = new RegExp('^(\\d+)(?:[-\\u2013\\u2014](\\d+))?$');

/** Pages named in `text` as 0-based indices, in document order, each once:
 * page numbers and ranges ("4-9, 12", "3 5-7"), 1-based as printed in the
 * sidebar. An error says what is wrong instead. */
export function parsePageRange(
  text: string,
  pageCount: number
): { pages: number[] } | { error: string } {
  const parts = text
    .split(/[,;\s]+/)
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return { error: 'Enter the pages to extract, such as 4-9, 12.' };
  const pages = new Set<number>();
  for (const part of parts) {
    const match = RANGE.exec(part);
    if (!match) return { error: `"${part}" is not a page or a range of pages.` };
    const first = Number(match[1]);
    const last = match[2] === undefined ? first : Number(match[2]);
    if (first < 1 || last < 1 || first > pageCount || last > pageCount) {
      return {
        error:
          pageCount === 1
            ? 'This document has only one page.'
            : `Pages run from 1 to ${pageCount}.`,
      };
    }
    if (last < first) return { error: `The range ${part} runs backwards.` };
    for (let page = first; page <= last; page++) pages.add(page - 1);
  }
  return { pages: [...pages].sort((a, b) => a - b) };
}

/** Page numbers as a range list again: [3,4,5,8] -> "4-6, 9". */
export function formatPageRange(indices: readonly number[]): string {
  const sorted = [...new Set(indices)].sort((a, b) => a - b);
  const runs: string[] = [];
  for (let i = 0; i < sorted.length;) {
    let j = i;
    while (j + 1 < sorted.length && sorted[j + 1] === sorted[j]! + 1) j++;
    const a = sorted[i]! + 1;
    const b = sorted[j]! + 1;
    runs.push(a === b ? `${a}` : `${a}-${b}`);
    i = j + 1;
  }
  return runs.join(', ');
}

/** The plan that saves only the pages at `indices` (document order), with
 * everything done to them: rotation, annotations, form values.
 *
 * Checkbox and radio states are found by page in the written file, so each
 * is moved to where its page lands in the extract, and dropped with its page.
 * A form designed in Prepare form mode is not carried: its fields are placed
 * by page, and an extract is a copy of pages, not of the form being built. */
export function extractPlan(plan: EditPlan, indices: readonly number[]): EditPlan {
  const pages = indices.map((i) => plan.pages[i]).filter((p) => p !== undefined);
  const landing = new Map<number, number>();
  pages.forEach((page, at) => {
    if (page.source === undefined && page.srcIndex !== null && !landing.has(page.srcIndex)) {
      landing.set(page.srcIndex, at);
    }
  });
  const { formDesign: _design, ...rest } = plan;
  return {
    ...rest,
    pages,
    formButtons: plan.formButtons.flatMap((button) => {
      const at = landing.get(button.page);
      return at === undefined ? [] : [{ ...button, page: at }];
    }),
  };
}
