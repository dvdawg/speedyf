/** Where things go in the presenter's view, from the window's size and the
 * current slide's shape.
 *
 * The current slide takes what a right-hand column leaves it, but never so
 * much height that the status block under it goes below its minimum. The
 * column (next slide, notes) runs the full height. A 16:9 slide on a 16:10
 * screen is limited by width; a 4:3 or portrait page by height, which hands
 * the column the difference instead of leaving a gap.
 */

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PresenterLayout {
  current: Box;
  column: Box;
  status: Box;
}

export const MARGIN = 28;
export const GAP = 28;
/** Below this the next slide and notes stop being readable. */
export const COLUMN_MIN = 320;
/** Room for the strip, the progress line, the counter and timer, and the
 * buttons. */
export const STATUS_MIN = 200;
const STATUS_GAP = 24;

export function presenterLayout(width: number, height: number, aspect: number): PresenterLayout {
  const ratio = Number.isFinite(aspect) && aspect > 0 ? aspect : 16 / 9;
  const columnMin = Math.min(COLUMN_MIN, Math.max(200, width * 0.28));
  const maxW = Math.max(100, width - 2 * MARGIN - GAP - columnMin);
  const maxH = Math.max(60, height - 2 * MARGIN - STATUS_GAP - STATUS_MIN);
  const w = Math.floor(Math.min(maxW, maxH * ratio));
  const h = Math.floor(w / ratio);
  const columnX = MARGIN + w + GAP;
  const statusY = MARGIN + h + STATUS_GAP;
  return {
    current: { x: MARGIN, y: MARGIN, w, h },
    column: {
      x: columnX,
      y: MARGIN,
      w: Math.max(0, width - MARGIN - columnX),
      h: height - 2 * MARGIN,
    },
    status: { x: MARGIN, y: statusY, w, h: Math.max(0, height - MARGIN - statusY) },
  };
}

/** The largest box of `aspect` inside `w` x `h`, centred. */
export function fitBox(w: number, h: number, aspect: number): Box {
  const ratio = Number.isFinite(aspect) && aspect > 0 ? aspect : 16 / 9;
  const bw = Math.min(w, h * ratio);
  const bh = bw / ratio;
  return { x: (w - bw) / 2, y: (h - bh) / 2, w: bw, h: bh };
}
