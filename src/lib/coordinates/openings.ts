/** A page opened between two of its lines, to set something in there: the
 * old wording of a change (features/compare). What is below the cut moves
 * down by the opening's height, and nothing else about the page changes.
 *
 * In a column the cut stays inside it: only that column moves. Pure math, in
 * points from the page's top-left; upright pages only. */

export interface Opening {
  id: string;
  /** the page's place in the tab, and the page itself */
  page: number;
  pageId: string;
  /** where the cut is, down the page */
  at: number;
  /** what moves, across the page */
  x0: number;
  x1: number;
  /** the whole width moves, not one column */
  whole: boolean;
  /** height when fully open */
  size: number;
  /** how far open it is, 0 to 1 */
  open: number;
}

/** The part of a page that has moved, and by how much. */
export interface Piece {
  x0: number;
  x1: number;
  from: number;
  /** Infinity: to the end of the page */
  to: number;
  shift: number;
}

const heightOf = (o: Opening) => o.size * o.open;
const sameStrip = (a: Opening, b: Opening) => a.x0 === b.x0 && a.x1 === b.x1;

/** How far the point has moved down. */
export function shiftAt(openings: readonly Opening[], page: number, x: number, y: number): number {
  let shift = 0;
  for (const o of openings) {
    if (o.page === page && x >= o.x0 && x <= o.x1 && y >= o.at - 0.01) shift += heightOf(o);
  }
  return shift;
}

/** How much taller the page has become. */
export function grownBy(openings: readonly Opening[], page: number): number {
  const here = openings.filter((o) => o.page === page);
  return here.reduce(
    (most, o) =>
      Math.max(
        most,
        here.filter((p) => sameStrip(o, p)).reduce((sum, p) => sum + heightOf(p), 0)
      ),
    0
  );
}

/** What the opening `id` moved: from its cut to the next one under it. */
export function pieceUnder(openings: readonly Opening[], id: string): Piece | null {
  const o = openings.find((other) => other.id === id);
  if (!o) return null;
  const next = openings
    .filter((p) => p.page === o.page && sameStrip(o, p) && p.at > o.at)
    .reduce((least, p) => Math.min(least, p.at), Infinity);
  return {
    x0: o.x0,
    x1: o.x1,
    from: o.at,
    to: next,
    shift: shiftAt(openings, o.page, (o.x0 + o.x1) / 2, o.at),
  };
}

/** The outline of what did not move, as a CSS `clip-path`, or undefined when
 * that is all of it. */
export function stillClip(
  openings: readonly Opening[],
  page: number,
  width: number,
  height: number,
  zoom: number
): string | undefined {
  const cuts = openings
    .filter((o) => o.page === page && o.open > 0)
    .sort((a, b) => a.x0 - b.x0 || a.at - b.at)
    .filter((o, i, all) => i === 0 || !sameStrip(o, all[i - 1]!));
  if (cuts.length === 0) return undefined;
  const px = (v: number) => `${v * zoom}px`;
  const points = [`0 0`, `0 ${px(height)}`];
  for (const o of cuts) {
    for (const [x, y] of [
      [o.x0, height],
      [o.x0, o.at],
      [o.x1, o.at],
      [o.x1, height],
    ] as const) {
      points.push(`${px(Math.min(width, Math.max(0, x)))} ${px(y)}`);
    }
  }
  points.push(`${px(width)} ${px(height)}`, `${px(width)} 0`);
  return `polygon(${points.join(', ')})`;
}

/** The part of the page a moved piece shows, as a CSS `clip-path`. */
export function pieceClip(piece: Piece, width: number, height: number, zoom: number): string {
  const px = (v: number) => `${Math.max(0, v) * zoom}px`;
  const bottom = piece.to === Infinity ? 0 : height - piece.to;
  return `inset(${px(piece.from)} ${px(width - piece.x1)} ${px(bottom)} ${px(piece.x0)})`;
}

/** Where `y` of the page is now, down the opened page. An opening in one
 * column has no single answer and is passed over. */
export function stretched(openings: readonly Opening[], page: number, y: number): number {
  let out = y;
  for (const o of openings) if (o.page === page && o.whole && y >= o.at) out += heightOf(o);
  return out;
}

/** The other way: what of the page stands at `y` of the opened page. Inside
 * an opening, the line it is above. */
export function squeezed(openings: readonly Opening[], page: number, y: number): number {
  return closed(
    openings.filter((o) => o.page === page && o.whole),
    y
  );
}

/** `shiftAt` undone: what of the page stands at the point, in its column. */
export function restAt(openings: readonly Opening[], page: number, x: number, y: number): number {
  return closed(
    openings.filter((o) => o.page === page && x >= o.x0 && x <= o.x1),
    y
  );
}

function closed(openings: readonly Opening[], y: number): number {
  let out = y;
  for (const o of [...openings].sort((a, b) => a.at - b.at))
    if (out > o.at) out = Math.max(o.at, out - heightOf(o));
  return out;
}
