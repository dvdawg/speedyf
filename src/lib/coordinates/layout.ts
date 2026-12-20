/** Continuous-scroll layout of pages at a zoom level: one page per row, or
 * two-page spreads (optionally with the first page alone as a cover).
 * Pure math — no DOM. All values are CSS px in scroll-content space. */
import type { PageGeom } from './coords';
import { pageCssDims } from './coords';

/** How pages sit in the scroll: one per row, in pairs, or in pairs after a
 * cover page that stands alone on the right (a printed book's recto). */
export type PageLayoutMode = 'single' | 'two' | 'two-cover';

export const PAGE_LAYOUT_MODES: readonly PageLayoutMode[] = ['single', 'two', 'two-cover'];

export function isPageLayoutMode(value: unknown): value is PageLayoutMode {
  return value === 'single' || value === 'two' || value === 'two-cover';
}

export interface LayoutOptions {
  /** vertical gap between rows */
  gap: number;
  /** padding around the whole stack */
  padding: number;
  /** current scroll container client width */
  containerW: number;
  /** px a page is taller by while it is opened at a line (openings.ts) */
  grown?: ReadonlyMap<number, number> | undefined;
  /** defaults to 'single' */
  mode?: PageLayoutMode;
  /** horizontal gap between the two pages of a spread; defaults to `gap` */
  gutter?: number;
}

/** One row of the scroll: a single page, or a spread. */
export interface LayoutRow {
  top: number;
  height: number;
  /** first (left) page index in the row */
  first: number;
  /** last (right) page index; equal to `first` for a lone page */
  last: number;
}

export interface Layout {
  tops: number[];
  lefts: number[];
  widths: number[];
  heights: number[];
  /** As given: `heights` stay the pages' own, so a fraction of a page means
   * the same while it is opened. */
  grown?: ReadonlyMap<number, number> | undefined;
  totalH: number;
  totalW: number;
  /** rows in scroll order; one per page in single mode. Optional so a
   * hand-built single-column layout (the thumbnail strip) can leave it out:
   * see `rowsOf`. */
  rows?: LayoutRow[];
  /** row index of each page; optional alongside `rows` */
  rowOf?: number[];
}

/** A layout's rows, or one row per page when it does not carry any. */
export function rowsOf(layout: Layout): LayoutRow[] {
  if (layout.rows) return layout.rows;
  return layout.tops.map((top, i) => ({ top, height: shownHeight(layout, i), first: i, last: i }));
}

/** [first, last] page indexes of each row for `count` pages. */
export function spreadRows(count: number, mode: PageLayoutMode = 'single'): [number, number][] {
  const rows: [number, number][] = [];
  if (mode === 'single') {
    for (let i = 0; i < count; i++) rows.push([i, i]);
    return rows;
  }
  let i = 0;
  if (mode === 'two-cover' && count > 0) {
    rows.push([0, 0]);
    i = 1;
  }
  for (; i < count; i += 2) rows.push([i, Math.min(i + 1, count - 1)]);
  return rows;
}

/** Which side a lone page of a spread row takes: the cover sits on the right
 * (as page 1 of a bound book does); a trailing odd page on the left. */
function loneOnRight(first: number, mode: PageLayoutMode): boolean {
  return mode === 'two-cover' && first === 0;
}

/** Widths of a row's left and right slots and its height. An empty slot
 * beside a lone page is as wide as the page, so the lone page keeps to its
 * side of the spine instead of drifting into the middle. */
function rowSlots(
  dims: readonly { w: number; h: number }[],
  first: number,
  last: number
): { left: number; right: number; height: number } {
  const a = dims[first]!;
  if (first === last) return { left: a.w, right: a.w, height: a.h };
  const b = dims[last]!;
  return { left: a.w, right: b.w, height: Math.max(a.h, b.h) };
}

/** A page's height on screen: its own, and what it is opened by. */
export function shownHeight(layout: Layout, page: number): number {
  return layout.heights[page]! + (layout.grown?.get(page) ?? 0);
}

export function layoutPages(pages: readonly PageGeom[], zoom: number, o: LayoutOptions): Layout {
  const mode = o.mode ?? 'single';
  const gutter = o.gutter ?? o.gap;
  const n = pages.length;
  const dims = pages.map((p) => pageCssDims(p, zoom));
  const tops = new Array<number>(n);
  const lefts = new Array<number>(n);
  const widths = dims.map((d) => d.w);
  const heights = dims.map((d) => d.h);
  const rowOf = new Array<number>(n);
  const rows: LayoutRow[] = [];

  let y = o.padding;
  let totalW = o.containerW;

  if (mode === 'single') {
    for (let i = 0; i < n; i++) {
      const { w, h } = dims[i]!;
      tops[i] = y;
      lefts[i] = Math.max(o.padding, (o.containerW - w) / 2);
      const height = h + (o.grown?.get(i) ?? 0);
      rows.push({ top: y, height, first: i, last: i });
      rowOf[i] = i;
      y += height + o.gap;
      totalW = Math.max(totalW, w + 2 * o.padding);
    }
  } else {
    const ranges = spreadRows(n, mode);
    const slots = ranges.map(([f, l]) => rowSlots(dims, f, l));
    let maxLeft = 0;
    let maxRight = 0;
    for (const s of slots) {
      maxLeft = Math.max(maxLeft, s.left);
      maxRight = Math.max(maxRight, s.right);
    }
    // One spine for every row: pages of different widths still meet at the
    // same line, centred in the view while the widest spread fits.
    const spine = Math.max(o.padding + maxLeft + gutter / 2, o.containerW / 2);
    totalW = Math.max(o.containerW, spine + gutter / 2 + maxRight + o.padding);
    ranges.forEach(([first, last], r) => {
      const own = slots[r]!.height;
      // An opened page grows downward from where it is.
      let height = own;
      for (let i = first; i <= last; i++) {
        const { w, h } = dims[i]!;
        rowOf[i] = r;
        // Pages of different heights share the row's vertical centre.
        tops[i] = y + (own - h) / 2;
        height = Math.max(height, (own - h) / 2 + h + (o.grown?.get(i) ?? 0));
        const onRight = first === last ? loneOnRight(first, mode) : i === last;
        lefts[i] = onRight ? spine + gutter / 2 : spine - gutter / 2 - w;
      }
      rows.push({ top: y, height, first, last });
      y += height + o.gap;
    });
  }

  const contentBottom = n > 0 ? y - o.gap : y;
  return {
    tops,
    lefts,
    widths,
    heights,
    ...(o.grown ? { grown: o.grown } : {}),
    totalH: contentBottom + o.padding,
    totalW,
    rows,
    rowOf,
  };
}

/** [first, last] page indexes intersecting the viewport ± overscan (inclusive).
 * Whole rows: both pages of a spread mount together.
 * Returns [0, -1] when there are no pages. */
export function visibleRange(
  layout: Layout,
  scrollTop: number,
  viewH: number,
  overscan: number
): [number, number] {
  const rows = rowsOf(layout);
  const n = rows.length;
  if (n === 0) return [0, -1];
  const top = scrollTop - overscan;
  const bottom = scrollTop + viewH + overscan;

  // first row whose bottom edge is below `top`
  let lo = 0;
  let hi = n - 1;
  let first = n - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.top + rows[mid]!.height > top) {
      first = mid;
      hi = mid - 1;
    } else {
      lo = mid + 1;
    }
  }

  // last row whose top edge is above `bottom`
  lo = 0;
  hi = n - 1;
  let last = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.top < bottom) {
      last = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }

  if (last < first) last = first;
  return [rows[first]!.first, rows[last]!.last];
}

/** Index of the row containing content-space y (gaps snap to the following
 * row; out-of-range clamps to the first/last row). */
export function rowIndexAt(layout: Layout, y: number): number {
  const rows = rowsOf(layout);
  const n = rows.length;
  if (n === 0) return 0;
  let lo = 0;
  let hi = n - 1;
  let idx = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.top <= y) {
      idx = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  if (y > rows[idx]!.top + rows[idx]!.height) idx = Math.min(idx + 1, n - 1);
  return idx;
}

/** The page a content-space y belongs to: the row's first (left) page, which
 * is what the page number tracks in a spread. */
export function pageIndexAt(layout: Layout, y: number): number {
  return rowsOf(layout)[rowIndexAt(layout, y)]?.first ?? 0;
}

/** The page under a content-space point: the row at y, then whichever of its
 * pages is nearer x (split at the middle of the gutter). */
export function pageIndexAtPoint(layout: Layout, x: number, y: number): number {
  const row = rowsOf(layout)[rowIndexAt(layout, y)];
  if (!row) return 0;
  if (row.first === row.last) return row.first;
  const rightStart = layout.lefts[row.last]!;
  const leftEnd = layout.lefts[row.first]! + layout.widths[row.first]!;
  return x >= (leftEnd + rightStart) / 2 ? row.last : row.first;
}

/** The first page of the row `direction` rows away from the one holding
 * `page`, clamped to the document: Page Up/Down by spread. */
export function stepPage(
  count: number,
  mode: PageLayoutMode,
  page: number,
  direction: 1 | -1
): number {
  if (count <= 0) return 0;
  const rows = spreadRows(count, mode);
  const at = rows.findIndex(([f, l]) => page >= f && page <= l);
  const current = at < 0 ? (page < 0 ? 0 : rows.length - 1) : at;
  const next = Math.min(rows.length - 1, Math.max(0, current + direction));
  return rows[next]![0];
}

/** The top of the row holding `page`, or undefined when there is no such
 * page. */
export function rowTopOf(layout: Layout, page: number): number | undefined {
  if (!layout.rowOf || !layout.rows) return layout.tops[page];
  const r = layout.rowOf[page];
  return r === undefined ? undefined : layout.rows[r]?.top;
}

/** Zoom that fits the row holding `page` into the view: its whole height for
 * 'fit-page', and its width either way. A spread is two pages and the gutter
 * (which does not scale) side by side; a lone page in a spread layout keeps
 * room for its empty partner, so it lands at the same size as its
 * neighbours. */
export function fitZoom(
  pages: readonly PageGeom[],
  page: number,
  fit: 'fit-page' | 'fit-width',
  view: { w: number; h: number; margin: number },
  mode: PageLayoutMode = 'single',
  gutter = 0
): number | null {
  if (pages.length === 0) return null;
  const at = Math.min(Math.max(0, page), pages.length - 1);
  const dims = pages.map((p) => pageCssDims(p, 1));
  let width: number;
  let height: number;
  let fixed = 0;
  if (mode === 'single') {
    width = dims[at]!.w;
    height = dims[at]!.h;
  } else {
    const range = spreadRows(pages.length, mode).find(([f, l]) => at >= f && at <= l)!;
    const s = rowSlots(dims, range[0], range[1]);
    width = s.left + s.right;
    height = s.height;
    fixed = gutter;
  }
  const byWidth = (view.w - 2 * view.margin - fixed) / width;
  if (fit === 'fit-width') return byWidth;
  return Math.min(byWidth, (view.h - 2 * view.margin) / height);
}
