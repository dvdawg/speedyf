/** Where a change is drawn: its marks on the new page, the opening its old
 * lines are set in, and the strips cut from either version. Pure math. */
import type { ChangeLine, Comparison, DocChange, TopBox } from '../../types/engine';
import type { CssRect, PageGeom } from '../../lib/coordinates/coords';
import { bucketForScale, pdfRectToCssRect } from '../../lib/coordinates/coords';
import type { TileRect } from '../../lib/coordinates/coords';
import type { Opening } from '../../lib/coordinates/openings';

/** Room kept above and below a cut line, in points. */
const PAD = 1.5;
/** A column wider than this share of the page is the page's only one. */
const WHOLE = 0.7;
/** The bar stands this far right of the text. */
const BAR_GAP = 6;
/** The most the engine renders in one piece, in device pixels. */
const MAX_TILE = 4096;

/** A change and the page it is on in the tab, as its pages are now. */
export interface PlacedChange {
  /** its place in the comparison */
  id: number;
  change: DocChange;
  page: number;
}

/** The changes whose page is still in the tab, in the tab's page order. */
export function placeChanges(
  found: Comparison,
  pages: readonly { srcIndex: number | null }[]
): PlacedChange[] {
  const at = new Map<number, number>();
  pages.forEach((p, i) => {
    if (p.srcIndex !== null && !at.has(p.srcIndex)) at.set(p.srcIndex, i);
  });
  return found.changes
    .flatMap((change, id) => {
      const page = at.get(change.page);
      return page === undefined ? [] : [{ id, change, page }];
    })
    .sort((a, b) => a.page - b.page || a.id - b.id);
}

export type MarkTone = 'new' | 'gone' | 'broken';

export function toneOf(change: DocChange): MarkTone {
  if (change.broken) return 'broken';
  return change.kind === 'removed' ? 'gone' : 'new';
}

/** Marks of one change on one page of the file, in the page's points. */
export interface PageMarks {
  tints: TopBox[];
  bars: TopBox[];
  /** the line a removal is clicked by */
  line: TopBox | null;
}

const isWhole = (at: TopBox, width: number) => at[2] - at[0] > WHOLE * width;

/** `right`: where the page's text ends, for a line that is in no column. */
export function marksOn(change: DocChange, src: number, width: number, right: number): PageMarks {
  const barAt = (at: TopBox): TopBox => {
    const x = Math.min(width - 4, (isWhole(at, width) ? right : at[2]) + BAR_GAP);
    return [x, at[1], x, at[3]];
  };
  if (change.newLines.length === 0) {
    if (change.page !== src) return { tints: [], bars: [], line: null };
    const [x0, y0, x1, y1] = change.at;
    return { tints: [], bars: [barAt(change.at)], line: [x0, y0 - 5, x1, y1 + 2] };
  }
  const lines = change.newLines.filter((line) => line.page === src);
  return {
    tints: lines.flatMap((line) => line.words),
    bars: runsOf(lines).map((run) => barAt(unionOf(run.map((l) => l.at)))),
    line: null,
  };
}

function unionOf(boxes: readonly TopBox[]): TopBox {
  return boxes.reduce((a, b) => [
    Math.min(a[0], b[0]),
    Math.min(a[1], b[1]),
    Math.max(a[2], b[2]),
    Math.max(a[3], b[3]),
  ]);
}

/** Lines that follow one another down one column. */
function runsOf(lines: readonly ChangeLine[]): ChangeLine[][] {
  const out: ChangeLine[][] = [];
  for (const line of lines) {
    const last = out[out.length - 1]?.at(-1);
    const step = last ? line.at[1] - last.at[3] : 0;
    const follows =
      last !== undefined &&
      last.page === line.page &&
      Math.abs(last.at[0] - line.at[0]) < 3 &&
      line.at[1] >= last.at[1] &&
      step < 1.2 * (line.at[3] - line.at[1]);
    if (follows) out[out.length - 1]!.push(line);
    else out.push([line]);
  }
  return out;
}

const VERB = { changed: 'Changed', added: 'Added', removed: 'Removed', moved: 'Moved' } as const;

/** What a change is, in a few words: "Figure 3 changed", "Removed: the". */
export function describeChange(change: DocChange): string {
  const text = change.newText || change.oldText;
  if (change.figure) return `${text} ${VERB[change.kind].toLowerCase()}`;
  const said = change.broken ? 'Broken reference' : VERB[change.kind];
  return `${said}: ${text.length > 80 ? `${text.slice(0, 80)}...` : text}`;
}

/** Lines to cut from a page in one piece. */
export interface Strip {
  page: number;
  at: TopBox;
  words: TopBox[];
}

export function stripsOf(lines: readonly ChangeLine[]): Strip[] {
  return runsOf(lines).map((run) => {
    const at = unionOf(run.map((l) => l.at));
    return {
      page: run[0]!.page,
      at: [at[0], Math.max(0, at[1] - PAD), at[2], at[3] + PAD],
      words: run.flatMap((l) => l.words),
    };
  });
}

/** Where the right edge of a page's text is, from its runs. */
export function textRight(runs: readonly { x: number; w: number }[], width: number): number {
  if (runs.length === 0) return width * 0.84;
  const rights = runs.map((r) => r.x + r.w).sort((a, b) => a - b);
  return rights[Math.floor(0.97 * (rights.length - 1))]!;
}

/** Whether a change has old lines to open the page for. */
export const hasOld = (change: DocChange) => change.kind !== 'moved' && change.oldLines.length > 0;

/** What of a change's line is to be seen, across the page: the line and its
 * bar, or only the words that differ when that is more than `room`. */
export function acrossOf(change: DocChange, width: number, room: number): [number, number] {
  const [x0, , x1] = change.at;
  const end = Math.min(width, x1 + BAR_GAP + 3);
  const line = change.newLines[0] ?? change.oldLines[0];
  if (end - x0 <= room || !line || line.words.length === 0) return [x0, end];
  const by = change.newLines.length > 0 ? 0 : x0 - line.at[0];
  const words = unionOf(line.words);
  return [words[0] + by, words[2] + by];
}

/** An opening, with the old strips that go in it. Each is cut as wide as
 * what moves, its column over the column it replaces. */
export interface OldLeaf {
  opening: Opening;
  strips: Strip[];
}

/** Null when there is nothing old to show at the change, or the page is
 * turned, where a cut across it would not run along its lines. */
export function leafFor(
  placed: PlacedChange,
  id: string,
  pageId: string,
  geom: PageGeom
): OldLeaf | null {
  const { change } = placed;
  if (!hasOld(change) || geom.rotation !== 0) return null;
  const width = geom.widthPt;
  const [left, y0, right] = change.at;
  const whole = isWhole(change.at, width);
  // Out to the edge of the page where there is no other column, and to the
  // middle of the gap, with the bar, where there is.
  const x0 = whole || left < 0.25 * width ? 0 : left - 6;
  const x1 = whole || right > 0.75 * width ? width : right + BAR_GAP + 3;
  const strips = stripsOf(change.oldLines).map((strip) => {
    const from = strip.at[0] + (x0 - left);
    return { ...strip, at: [from, strip.at[1], from + x1 - x0, strip.at[3]] as TopBox };
  });
  return {
    opening: {
      id,
      page: placed.page,
      pageId,
      at: Math.max(0, y0 - PAD),
      x0,
      x1,
      whole: x0 === 0 && x1 === width,
      size: strips.reduce((sum, s) => sum + s.at[3] - s.at[1], 0),
      open: 0,
    },
    strips,
  };
}

/** The raster that covers `at`, and where it goes over it in points. */
export function cropOf(
  at: TopBox,
  page: readonly [number, number],
  deviceScale: number
): { scaleMilli: number; tile: TileRect; place: CssRect } | null {
  const x0 = Math.max(0, at[0]);
  const y0 = Math.max(0, at[1]);
  const x1 = Math.min(page[0], at[2]);
  const y1 = Math.min(page[1], at[3]);
  if (x1 - x0 < 1 || y1 - y0 < 1) return null;
  const most = (MAX_TILE - 2) / Math.max(x1 - x0, y1 - y0);
  const scale = Math.floor(Math.min(bucketForScale(deviceScale), most) * 1000) / 1000;
  const x = Math.floor(x0 * scale);
  const y = Math.floor(y0 * scale);
  const w = Math.min(Math.ceil(x1 * scale), Math.round(page[0] * scale)) - x;
  const h = Math.min(Math.ceil(y1 * scale), Math.round(page[1] * scale)) - y;
  return {
    scaleMilli: Math.round(scale * 1000),
    tile: { x, y, w, h },
    place: { x: x / scale, y: y / scale, w: w / scale, h: h / scale },
  };
}

/** A box of the page as the file has it, on the page as it is shown. */
export function boxToCss(box: TopBox, geom: PageGeom, zoom: number): CssRect {
  return pdfRectToCssRect(
    { x: box[0], y: geom.heightPt - box[3], w: box[2] - box[0], h: box[3] - box[1] },
    geom,
    zoom
  );
}

export function countLabel(n: number): string {
  return `${n} change${n === 1 ? '' : 's'}`;
}
