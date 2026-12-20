/** Going to a change, and opening the page at it.
 *
 * What moves is everything around the line the reader clicked, never the line
 * itself: the scroll takes up exactly what opens above it, frame by frame.
 * Next and previous carry each change to the same height on screen instead. */
import type { Opening } from '../../lib/coordinates/openings';
import { shiftAt } from '../../lib/coordinates/openings';
import type { Layout } from '../../lib/coordinates/layout';
import { VIEW_PADDING } from '../../stores/viewportStore';
import type { TabRecord } from '../../stores/tabsStore';
import { flashStatus } from '../../stores/statusMessage';
import { toolState } from '../annotations/toolStore';
import { recordJump } from '../viewer/navHistory';
import {
  changesOf,
  changesOnly,
  comparisonOf,
  currentChange,
  onArrive,
  setChangesOnly,
  setCurrentChange,
  stopComparing,
} from './compareStore';
import { boxToCss, leafFor, type PlacedChange } from './geometry';
import { marksAt } from './marksOnScreen';

const OPEN_MS = 170;
const STEP_MS = 260;
/** Where next and previous put a change: this far down the window. */
const STEP_HEIGHT = 0.42;
/** Longest wait for the pictures of a part before it moves. */
const PICTURE_MS = 500;

export const openingId = (tab: TabRecord, id: number) => `${tab.id}/${id}`;

/** Each tab's motion under way; a later one takes over from where it is. */
const runs = new Map<string, number>();
const begin = (tab: TabRecord) => {
  const run = (runs.get(tab.id) ?? 0) + 1;
  runs.set(tab.id, run);
  return () => runs.get(tab.id) === run;
};

export function isOpenAt(tab: TabRecord, id: number): boolean {
  return tab.viewport.state.openings.some((o) => o.id === openingId(tab, id) && o.open > 0);
}

/** Where the change's line is down the scrolled pages, as they stand. */
function lineTop(tab: TabRecord, placed: PlacedChange, layout: Layout): number {
  const { zoom, openings } = tab.viewport.state;
  const geom = tab.zoom.pagesGeom()[placed.page];
  if (!geom) return 0;
  const at = boxToCss(placed.change.at, geom, zoom);
  const [x0, y, x1] = placed.change.at;
  const moved = geom.rotation === 0 ? shiftAt(openings, placed.page, (x0 + x1) / 2, y) : 0;
  return (layout.tops[placed.page] ?? 0) + at.y + moved * zoom;
}

const stillMotion = () =>
  typeof window === 'undefined' ||
  window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;

/** The pictures of what is about to move, so nothing flashes as it does. */
async function picturesOf(id: string): Promise<void> {
  const images = [...document.querySelectorAll<HTMLImageElement>('[data-opening] img')].filter(
    (img) => img.closest<HTMLElement>('[data-opening]')?.dataset.opening === id
  );
  if (images.length === 0) return;
  await Promise.race([
    Promise.all(images.map((img) => img.decode?.().catch(() => undefined))),
    new Promise((resolve) => setTimeout(resolve, PICTURE_MS)),
  ]);
}

/** Open the page at `placed` and close any other, or close them all.
 * Its line stays where it is on screen, or is carried to `to`, in pixels
 * down the window. */
export async function reveal(
  tab: TabRecord,
  placed: PlacedChange,
  open: boolean,
  to: number | null = null,
  quick = false
): Promise<void> {
  const latest = begin(tab);
  const comparison = comparisonOf(tab);
  // Nothing of one comparison is opened over another.
  const current = () => latest() && comparisonOf(tab) === comparison;
  const { zoom, viewport } = tab;
  const id = openingId(tab, placed.id);
  const doc = tab.documentStore.state;
  const geom = zoom.pagesGeom()[placed.page];
  const pageId = doc.pages[placed.page]?.id;
  if (!geom || pageId === undefined) return;

  const top = () => lineTop(tab, placed, zoom.layoutFor(viewport.state.zoom));
  const onScreen = () => top() - zoom.scrollTop();

  let openings = [...viewport.state.openings];
  const leaf = open ? leafFor(placed, id, pageId, geom) : null;
  if (leaf && !openings.some((o) => o.id === id)) {
    const y = onScreen();
    // Two cuts of one page move together only when they cut the same strip.
    openings = openings.filter(
      (o) =>
        o.open > 0 &&
        (o.page !== placed.page || (o.x0 === leaf.opening.x0 && o.x1 === leaf.opening.x1))
    );
    zoom.setOpenings([...openings, leaf.opening], () => top() - y);
    openings = [...openings, leaf.opening];
  }

  const far = Math.abs(onScreen() - (to ?? onScreen())) > 2 * viewport.state.containerH;
  const still = quick || far || stillMotion();
  if (!still && leaf) {
    await picturesOf(id);
    if (!current()) return;
  }

  const from = openings.map((o) => o.open);
  const y0 = onScreen();
  const y1 = to ?? y0;
  const set = (t: number) => {
    const ease = 1 - (1 - t) ** 3;
    const next = openings
      .map((o, i): Opening => {
        const goal = leaf && o.id === id ? 1 : 0;
        return { ...o, open: from[i]! + (goal - from[i]!) * ease };
      })
      .filter((o) => t < 1 || o.open > 0);
    zoom.setOpenings(next, () => top() - (y0 + (y1 - y0) * ease));
  };
  if (still) {
    set(1);
    return;
  }
  const ms = Math.abs(y1 - y0) > 4 ? STEP_MS : OPEN_MS;
  await new Promise<void>((done) => {
    let t0: number | null = null;
    const tick = (now: number) => {
      if (!current()) return done();
      t0 ??= now;
      const t = Math.min(1, (now - t0) / ms);
      set(t);
      if (t < 1) requestAnimationFrame(tick);
      else done();
    };
    requestAnimationFrame(tick);
  });
}

/** What the page itself does not say about a change. */
function explain(tab: TabRecord, { change, page }: PlacedChange): void {
  if (change.broken) {
    flashStatus('Broken reference: "??" is a label LaTeX did not find');
  } else if (change.kind === 'moved') {
    const from = change.oldLines[0]?.page;
    flashStatus(from === undefined ? 'Moved' : `Moved here from page ${from + 1}`);
  } else if (change.oldLines.length > 0 && tab.zoom.pagesGeom()[page]?.rotation !== 0) {
    flashStatus('Turn the page upright to see the old text');
  }
}

/** Go to a change on the full page, opened, as a jump Back returns from. */
export function goToChange(tab: TabRecord, id: number, quick = false): void {
  const placed = changesOf(tab).find((c) => c.id === id);
  if (!placed) return;
  setCurrentChange(tab, id);
  explain(tab, placed);
  if (changesOnly(tab)) return; // the sheet scrolls to it
  const height = tab.viewport.state.containerH * STEP_HEIGHT;
  const layout = tab.zoom.layoutFor(tab.viewport.state.zoom);
  recordJump(tab, {
    page: placed.page,
    offsetCss: lineTop(tab, placed, layout) - layout.tops[placed.page]! - height + VIEW_PADDING,
  });
  void reveal(tab, placed, true, height, quick);
}

/** The change after or before the current one, round to the other end. */
export function stepChange(tab: TabRecord, by: 1 | -1): void {
  const list = changesOf(tab);
  if (list.length === 0) return;
  const at = list.findIndex((c) => c.id === currentChange(tab));
  const next = at < 0 ? (by > 0 ? 0 : list.length - 1) : (at + by + list.length) % list.length;
  goToChange(tab, list[next]!.id);
}

/** From the sheet of changes to the same change on its page. */
export function showOnPage(tab: TabRecord, id: number): void {
  setChangesOnly(tab, false);
  goToChange(tab, id, true);
}

/** A click on a change, where it is: opens it there, or closes it. */
export function toggleChange(tab: TabRecord, id: number): void {
  const placed = changesOf(tab).find((c) => c.id === id);
  if (!placed) return;
  const open = !isOpenAt(tab, id);
  setCurrentChange(tab, id);
  if (open) explain(tab, placed);
  void reveal(tab, placed, open);
}

/** A click in the viewer. Links, fields and buttons keep theirs, and so does
 * a selection just made. */
export function clickChangeAt(tab: TabRecord, scroller: HTMLElement, e: MouseEvent): void {
  if (e.button !== 0 || e.defaultPrevented || toolState.active !== 'select') return;
  if (e.target instanceof Element && e.target.closest('a, button, input, textarea, select')) return;
  const selection = document.getSelection();
  if (selection && !selection.isCollapsed) return;
  const box = scroller.getBoundingClientRect();
  const id = marksAt(
    tab,
    e.clientX - box.left + scroller.scrollLeft,
    e.clientY - box.top + scroller.scrollTop
  );
  if (id !== null) toggleChange(tab, id);
}

/** Stop comparing, with what is being read left where it is. */
export function closeCompare(tab: TabRecord): void {
  const { openings } = tab.viewport.state;
  begin(tab);
  if (openings.length > 0) {
    const placed = changesOf(tab).find((c) => openings.some((o) => o.id === openingId(tab, c.id)));
    if (placed) void reveal(tab, placed, false, null, true);
    tab.viewport.setState('openings', []);
  }
  stopComparing(tab);
}

onArrive((tab) => {
  const first = changesOf(tab)[0];
  if (first) goToChange(tab, first.id, true);
});
