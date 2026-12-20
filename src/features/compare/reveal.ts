/** Going to a change, and opening the page at it.
 *
 * What moves is everything around the line the reader clicked, never the line
 * itself: the scroll takes up exactly what opens above it, frame by frame.
 * Next and previous carry each change to the same height on screen instead. */
import type { Opening } from '../../lib/coordinates/openings';
import { shiftAt } from '../../lib/coordinates/openings';
import { VIEW_PADDING } from '../../stores/viewportStore';
import type { TabRecord } from '../../stores/tabsStore';
import type { TopBox } from '../../types/engine';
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
import { preparing } from '../prepare/prepareStore';
import { acrossOf, boxToCss, hasOld, leafFor, type PlacedChange } from './geometry';
import { marksAt, type Spot } from './marksOnScreen';

const OPEN_MS = 170;
const STEP_MS = 260;
/** Where next and previous put a change: this far down the window. */
const STEP_HEIGHT = 0.42;
/** Less of the old lines in the window than this, in points, is none. */
const SEEN_PT = 10;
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

const lineOf = ({ page, change }: PlacedChange): Spot => ({ page, at: change.at });

/** Where a line is down the scrolled pages, opened as they are or as given. */
function lineTop(
  tab: TabRecord,
  { page, at }: Spot,
  openings: readonly Opening[] = tab.viewport.state.openings
): number {
  const { zoom } = tab.viewport.state;
  const geom = tab.zoom.pagesGeom()[page];
  if (!geom) return 0;
  const [x0, y0, x1, y1] = at;
  const moved = geom.rotation === 0 ? shiftAt(openings, page, (x0 + x1) / 2, (y0 + y1) / 2) : 0;
  const { tops } = tab.zoom.layoutFor(zoom, undefined, openings);
  return (tops[page] ?? 0) + boxToCss(at, geom, zoom).y + moved * zoom;
}

/** How far across to scroll for the change to be seen: no further than it
 * takes, and not at all when it is in view. */
function leftFor(tab: TabRecord, { page, change }: PlacedChange): number {
  const now = tab.zoom.scrollLeft();
  const { zoom, containerW } = tab.viewport.state;
  const geom = tab.zoom.pagesGeom()[page];
  if (!geom) return now;
  const [x0, x1] = acrossOf(change, geom.widthPt, containerW / zoom);
  const line = boxToCss([x0, change.at[1], x1, change.at[3]], geom, zoom);
  const from = (tab.zoom.layoutFor(zoom).lefts[page] ?? 0) + line.x;
  const to = from + line.w;
  const wide = line.w > containerW;
  const seen = wide ? to > now && from < now + containerW : from >= now && to <= now + containerW;
  if (seen) return now;
  const pad = wide ? VIEW_PADDING : Math.min(VIEW_PADDING, (containerW - line.w) / 2);
  return Math.max(0, wide || from < now ? from - pad : to + pad - containerW);
}

/** Why pages stay whole for now, in plain words: an opened page is for
 * reading, and whatever edits them gets them as they are. */
export function keptWhole(tab: TabRecord): string | null {
  const { editMode, editingText } = tab.viewport.state;
  if (preparing(tab)) return 'Close Prepare form to see the old text';
  if (editMode) return 'Turn off Edit Mode to see the old text';
  if (editingText !== null) return 'Finish typing to see the old text';
  if (toolState.active !== 'select') return 'Choose the Select Tool to see the old text';
  return null;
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

interface Motion {
  /** what stays where it is on screen; the change's line unless given */
  hold?: Spot | undefined;
  /** carry that to here instead, in pixels down the window, and into view */
  to?: number;
  quick?: boolean;
}

/** Open the page at `placed` and close any other, or close them all. */
export async function reveal(
  tab: TabRecord,
  placed: PlacedChange,
  open: boolean,
  { hold = lineOf(placed), to, quick = false }: Motion = {}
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

  const top = () => lineTop(tab, hold);
  const onScreen = () => top() - zoom.scrollTop();

  let openings = [...viewport.state.openings];
  const leaf = open && !keptWhole(tab) ? leafFor(placed, id, pageId, geom) : null;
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
  const x0 = zoom.scrollLeft();
  const x1 = to === undefined ? x0 : leftFor(tab, placed);
  const set = (t: number) => {
    const ease = 1 - (1 - t) ** 3;
    const next = openings
      .map((o, i): Opening => {
        const goal = leaf && o.id === id ? 1 : 0;
        return { ...o, open: from[i]! + (goal - from[i]!) * ease };
      })
      .filter((o) => t < 1 || o.open > 0);
    const left = x1 === x0 ? undefined : x0 + (x1 - x0) * ease;
    zoom.setOpenings(next, () => top() - (y0 + (y1 - y0) * ease), left);
  };
  if (still) {
    set(1);
    return;
  }
  const ms = Math.abs(y1 - y0) > 4 || x1 !== x0 ? STEP_MS : OPEN_MS;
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
  } else if (hasOld(change)) {
    const turned = tab.zoom.pagesGeom()[page]?.rotation !== 0;
    const why = turned ? 'Turn the page upright to see the old text' : keptWhole(tab);
    if (why && !changesOnly(tab)) flashStatus(why);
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
  recordJump(tab, { top: lineTop(tab, lineOf(placed)) - height });
  void reveal(tab, placed, true, { to: height, quick });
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

/** Whether the old lines would be seen if the page were opened at `placed`
 * with `hold` kept still. They are set in at the change's first line, which
 * may be in another column than the one clicked, or scrolled away. */
function opensInSight(tab: TabRecord, placed: PlacedChange, hold: Spot): boolean {
  const geom = tab.zoom.pagesGeom()[placed.page];
  const leaf = geom && !keptWhole(tab) ? leafFor(placed, '', '', geom) : null;
  if (!leaf) return true;
  const { zoom, containerH } = tab.viewport.state;
  const opened = [{ ...leaf.opening, open: 1 }];
  const y = lineTop(tab, hold) - tab.zoom.scrollTop();
  const end = y + lineTop(tab, lineOf(placed), opened) - lineTop(tab, hold, opened);
  const size = leaf.opening.size * zoom;
  const seen = Math.min(containerH, end) - Math.max(0, end - size);
  return seen >= Math.min(size, SEEN_PT * zoom);
}

/** A click on a change, at `spot`: opens it there, or closes it. */
export function toggleChange(tab: TabRecord, id: number, spot?: Spot): void {
  const placed = changesOf(tab).find((c) => c.id === id);
  if (!placed) return;
  const open = !isOpenAt(tab, id);
  if (open && !opensInSight(tab, placed, spot ?? lineOf(placed))) {
    goToChange(tab, id);
    return;
  }
  setCurrentChange(tab, id);
  if (open) explain(tab, placed);
  void reveal(tab, placed, open, { hold: spot });
}

/** What keeps a click for itself. */
const OWN = 'a, button, input, textarea, select, .form-field, .sign-field, .annot-layer';
/** What would, in the part of a page that moved, where it is drawn and no
 * more (PageView). */
const QUIET = [
  ...['highlight', 'note', 'textbox', 'signature', 'image', 'shape', 'delete'].map(
    (kind) => `.annot-${kind}`
  ),
  '.redact-mark',
  '.form-field',
  '.sign-field',
]
  .map((item) => `[inert] ${item}`)
  .join(', ');

function quietAt(part: Element, { clientX: x, clientY: y }: MouseEvent): Element | undefined {
  return [...part.querySelectorAll(QUIET)].find((el) => {
    const r = el.getBoundingClientRect();
    return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  });
}

/** A click in the viewer, from a press on `pressed`. Links, fields, buttons
 * and annotations keep theirs, and so does a selection just made. One on an
 * annotation or a field that has moved closes the page under it, after which
 * it can be used. */
export function clickChangeAt(
  tab: TabRecord,
  scroller: HTMLElement,
  e: MouseEvent,
  pressed: EventTarget | null = null
): void {
  if (e.button !== 0 || e.defaultPrevented || toolState.active !== 'select') return;
  if ([e.target, pressed].some((on) => on instanceof Element && on.closest(OWN))) return;
  const selection = document.getSelection();
  if (selection && !selection.isCollapsed) return;
  const box = scroller.getBoundingClientRect();
  const mark = marksAt(
    tab,
    e.clientX - box.left + scroller.scrollLeft,
    e.clientY - box.top + scroller.scrollTop
  );
  const part = e.target instanceof Element ? e.target.closest('[data-opening] .page') : null;
  const item = part && quietAt(part, e);
  // A drawn shape is taken by its line, and its box may hold a paragraph.
  if (item && !(mark && item.matches('.annot-shape'))) {
    const placed = openedChange(tab);
    const { left, top } = part.getBoundingClientRect();
    const { zoom } = tab.viewport.state;
    const [x, y] = [(e.clientX - left) / zoom, (e.clientY - top) / zoom];
    const hold = { page: Number(part.getAttribute('data-page-index')), at: [x, y, x, y] as TopBox };
    if (placed) void reveal(tab, placed, false, { hold });
    return;
  }
  if (mark) toggleChange(tab, mark.id, mark.spot);
}

const openedChange = (tab: TabRecord) =>
  changesOf(tab).find((c) =>
    tab.viewport.state.openings.some((o) => o.id === openingId(tab, c.id))
  );

/** Close what is open at once, with what is being read left where it is. */
export function closeOpenings(tab: TabRecord): void {
  begin(tab);
  if (tab.viewport.state.openings.length === 0) return;
  const placed = openedChange(tab);
  // What is above an opening has not moved, nor does it when it closes.
  const below =
    placed && lineTop(tab, lineOf(placed)) - tab.zoom.scrollTop() > tab.viewport.state.containerH;
  if (placed && !below) void reveal(tab, placed, false, { quick: true });
  tab.viewport.setState('openings', []);
}

/** Stop comparing, with what is being read left where it is. */
export function closeCompare(tab: TabRecord): void {
  closeOpenings(tab);
  stopComparing(tab);
}

onArrive((tab) => {
  const first = changesOf(tab)[0];
  if (first) goToChange(tab, first.id, true);
});
