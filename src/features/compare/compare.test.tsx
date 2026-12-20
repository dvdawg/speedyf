// @vitest-environment happy-dom
/** Comparing in a mounted viewer, with the engine stood in for: which
 * documents are kept and closed, and what a click does. */
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { engine } from '../../lib/transport/engine';
import { TabContext } from '../../app/TabContext';
import { dismissStatus, statusMessage } from '../../stores/statusMessage';
import {
  addTab,
  createTab,
  removeTab,
  setActiveId,
  tabsStore,
  type TabRecord,
} from '../../stores/tabsStore';
import type { Comparison, DocChange, TopBox } from '../../types/engine';
import { setActiveTool as selectTool } from '../annotations/toolStore';
import Viewer from '../viewer/Viewer';
import ContextHeader from '../viewer/ContextHeader';
import ChangesSheet from './ChangesSheet';
import ThumbMarks, { ThumbCount } from './ThumbMarks';
import {
  announceChanges,
  changesOnly,
  compareWithFile,
  comparing,
  heldVersion,
  holdVersion,
  nothingToShow,
  pickedFile,
  resetCompareForTest,
  setChangesOnly,
  showChanges,
  startCompare,
} from './compareStore';
import { closeCompare, goToChange, stepChange, toggleChange } from './reveal';
import { canGoBack, goBack, jumpToPage, resetNavHistory } from '../viewer/navHistory';
import { runCommand } from '../../app/commands';
import { adoptDocument } from '../document/controller';
import { smartCopyForSelection } from '../../lib/text/copySelection';
import { applyOcrProgress } from '../ocr/ocrStore';

const dialog = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: dialog.open, save: vi.fn() }));

const W = 612;
const at = (y: number): TopBox => [0, y, W, y + 10];
const change = (page: number, y: number, c: Partial<DocChange> = {}): DocChange => ({
  kind: 'changed',
  page,
  at: at(y),
  newLines: [{ page, at: at(y), words: [[100, y, 160, y + 10]] }],
  oldLines: [{ page, at: at(y - 5), words: [[100, y - 5, 150, y + 5]] }],
  newText: 'new words',
  oldText: 'old words',
  broken: false,
  figure: false,
  ...c,
});
const RESULT: Comparison = {
  changes: [
    change(0, 300),
    change(0, 500, { kind: 'removed', newLines: [] }),
    change(2, 200, { kind: 'added', oldLines: [], newText: 'see ??', broken: true }),
  ],
  renumbered: 2,
  noText: [],
};
const meta = (docId: number, pages = 4, path = '/tmp/draft.pdf') => ({
  docId,
  path,
  name: path.split('/').pop()!,
  pageCount: pages,
  sizes: Array.from({ length: pages }, () => [W, 792, 0, 0, 0]) as [
    number,
    number,
    number,
    number,
    number,
  ][],
  estimatedSize: [W, 792] as [number, number],
  held: true,
});

let nextDoc = 500;
let stop: () => void;
let close: ReturnType<typeof vi.spyOn>;

function openTab(): TabRecord {
  const tab = createTab();
  tab.documentStore.initFromMeta(meta(nextDoc++));
  tab.viewport.setState({ zoom: 1, containerW: 800, containerH: 600 });
  addTab(tab);
  setActiveId(tab.id);
  return tabsStore.state.tabs.find((t) => t.id === tab.id)!;
}
const docOf = (tab: TabRecord) => tab.documentStore.state.docId;
/** The file was rewritten and took the old version's place. */
async function reload(tab: TabRecord): Promise<{ old: number; held: boolean }> {
  const old = docOf(tab);
  const holding = holdVersion(tab);
  void adoptDocument(tab, meta(nextDoc++), { keepPrevious: true });
  return { old, held: await holding };
}
function mount(tab: TabRecord) {
  const view = render(() => (
    <TabContext.Provider value={tab}>
      <ContextHeader />
      <Viewer />
    </TabContext.Provider>
  ));
  // happy-dom lays nothing out, so the observer may have said 0 by 0.
  tab.viewport.setState({ zoom: 1, fitMode: 'custom', containerW: 800, containerH: 600 });
  return view;
}
const closed = () => close.mock.calls.map(([id]: unknown[]) => id);
const opening = (tab: TabRecord) => tab.viewport.state.openings;

beforeEach(() => {
  vi.spyOn(window, 'matchMedia').mockImplementation(
    (query) =>
      ({
        matches: query.includes('reduced-motion'),
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      }) as unknown as MediaQueryList
  );
  close = vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(engine, 'compareDocuments').mockResolvedValue(RESULT);
  vi.spyOn(engine, 'bumpGeneration').mockResolvedValue(7);
  vi.spyOn(engine, 'getTextLayout').mockResolvedValue({
    runs: [
      { text: 'above', start: 0, x: 100, y: 600, w: 400, h: 10 },
      { text: 'below', start: 10, x: 100, y: 200, w: 400, h: 10 },
    ],
  } as never);
  stop = startCompare();
});

afterEach(() => {
  cleanup();
  stop();
  for (const tab of [...tabsStore.state.tabs]) removeTab(tab.id);
  setActiveId(null);
  resetCompareForTest();
  resetNavHistory();
  document.getSelection()?.removeAllRanges();
  dismissStatus();
  selectTool('select');
  vi.restoreAllMocks();
});

it('keeps one earlier version, and closes it with the next reload and the tab', async () => {
  const tab = openTab();
  const first = await reload(tab);
  expect(first.held).toBe(true);
  expect(closed()).toEqual([]);
  expect(heldVersion(tab)).toMatchObject({ docId: first.old, generation: 7 });
  const second = await reload(tab);
  expect(closed()).toEqual([first.old]);
  removeTab(tab.id);
  expect(closed()).toEqual([first.old, second.old]);
});

it('keeps none that the engine reads from its file, whatever size the new one is', async () => {
  const tab = openTab();
  void adoptDocument(tab, { ...meta(nextDoc++), held: false });
  close.mockClear();
  const { old, held } = await reload(tab);
  expect(held).toBe(false);
  expect(heldVersion(tab)).toBeNull();
  expect(closed()).toEqual([old]);
});

it('says how much changed and offers to show it, or says nothing', async () => {
  const tab = openTab();
  await reload(tab);
  await announceChanges(tab);
  expect(statusMessage()).toMatchObject({
    text: 'Updated - 3 changes',
    action: { label: 'Show' },
  });
  dismissStatus();

  vi.mocked(engine.compareDocuments).mockResolvedValue({ ...RESULT, changes: [] });
  await reload(tab);
  await announceChanges(tab);
  expect(statusMessage()).toBeNull();

  vi.mocked(engine.compareDocuments).mockRejectedValue({ code: 'internal', message: '' });
  await reload(tab);
  await announceChanges(tab);
  expect(statusMessage()).toBeNull();
});

it('shows the changes from the first, with a way back', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  expect(view.container.querySelector('.cmp-bar')).toBeNull();
  await showChanges(tab, 'held');
  expect(view.getByText('1 of 3')).toBeTruthy();
  expect(view.container.querySelectorAll('.cmp-bar')).toHaveLength(2); // the third is far below
  expect(opening(tab)).toMatchObject([{ page: 0, at: 298.5, open: 1, whole: true }]);

  stepChange(tab, -1);
  expect(view.getByText('3 of 3')).toBeTruthy();
  expect(statusMessage()?.text).toContain('Broken reference');
  expect(opening(tab)).toEqual([]); // nothing old to show at an addition
  expect(canGoBack(tab)).toBe(true);
  goBack(tab);
  expect(canGoBack(tab)).toBe(false);
});

it('opens the page at a click and keeps the clicked line where it was', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  await showChanges(tab, 'held');
  closeCompare(tab);
  await showChanges(tab, 'held');
  const viewer = view.container.querySelector('.viewer')!;
  toggleChange(tab, 0);
  expect(opening(tab)).toEqual([]);
  tab.zoom.setOpenings([], () => 200);
  const line = () =>
    tab.zoom.layoutFor(1).tops[0]! +
    300 +
    opening(tab).reduce((sum, o) => sum + o.size * o.open, 0) -
    viewer.scrollTop;
  const before = line();

  // Tint at 100..160 of the page, which starts 94px in and 24px down.
  fireEvent.click(viewer, { button: 0, clientX: 94 + 130, clientY: 24 + 305 - 200 });
  expect(opening(tab)).toHaveLength(1);
  expect(line()).toBeCloseTo(before, 5);
  expect(view.container.querySelectorAll('.page[data-page-index="0"]')).toHaveLength(2);
  expect(view.container.querySelector('.cmp-old')?.getAttribute('aria-label')).toBe(
    'Old version: old words'
  );
  // Each line of text is in one part of the page only.
  await new Promise((resolve) => setTimeout(resolve, 0));
  const texts = [...view.container.querySelectorAll('.page[data-page-index="0"] .text-layer span')];
  expect(texts.map((s) => s.textContent).sort()).toEqual(['above', 'below']);

  // Anywhere on the line a removal stood at, well away from its bar.
  const shift = opening(tab)[0]!.size;
  fireEvent.click(viewer, {
    button: 0,
    clientX: 94 + 250,
    clientY: 24 + 505 + shift - viewer.scrollTop,
  });
  expect(opening(tab)).toMatchObject([{ at: 498.5, open: 1 }]);
});

it('moves everything but the clicked line, frame by frame, from one change to another', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  await showChanges(tab, 'held');
  vi.mocked(window.matchMedia).mockReturnValue({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  } as unknown as MediaQueryList);
  const frames: FrameRequestCallback[] = [];
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((fn) => frames.push(fn));
  vi.spyOn(HTMLImageElement.prototype, 'decode').mockResolvedValue();
  const viewer = view.container.querySelector('.viewer')!;
  tab.zoom.setOpenings(opening(tab), () => 250);
  // The second change, under the first on the same page, which is open.
  const line = () =>
    500 + opening(tab).reduce((sum, o) => sum + o.size * o.open, 0) - viewer.scrollTop;
  const before = line();
  toggleChange(tab, 1);
  const seen: number[][] = [];
  for (let now = 0; now <= 200; now += 20) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    for (const fn of frames.splice(0)) fn(now);
    expect(line()).toBeCloseTo(before, 5);
    seen.push(opening(tab).map((o) => o.open));
  }
  expect(seen.some((open) => open.length === 2 && open.every((v) => v > 0 && v < 1))).toBe(true);
  expect(opening(tab)).toMatchObject([{ at: 498.5, open: 1 }]);
});

it('leaves the pages alone for a selection, a link, a tool, or no comparison', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  const viewer = view.container.querySelector('.viewer')!;
  fireEvent.click(viewer, { button: 0, clientX: 224, clientY: 329 });
  expect(opening(tab)).toEqual([]);
  await showChanges(tab, 'held');
  expect(opening(tab)).toHaveLength(1);
  selectTool('highlight');
  expect(opening(tab)).toEqual([]);
  expect(tab.zoom.layoutFor(1)).not.toHaveProperty('grown');
});

it('does not cut a turned page', async () => {
  const tab = openTab();
  await reload(tab);
  mount(tab);
  tab.viewport.setState('viewRotation', 90);
  await showChanges(tab, 'held');
  expect(opening(tab)).toEqual([]);
  expect(statusMessage()?.text).toContain('upright');
});

it('compares again when the document is replaced, and closes cleanly', async () => {
  const tab = openTab();
  await reload(tab);
  mount(tab);
  await showChanges(tab, 'held');
  const calls = vi.mocked(engine.compareDocuments).mock.calls;
  expect(calls).toHaveLength(1);
  const { old } = await reload(tab);
  await Promise.resolve();
  expect(calls.at(-1)).toEqual([old, docOf(tab)]);
  expect(comparing(tab)).toBe(true);
  closeCompare(tab);
  expect(comparing(tab)).toBe(false);
  expect(opening(tab)).toEqual([]);
  expect(heldVersion(tab)).not.toBeNull();
});

it('compares with a picked file, and closes it after', async () => {
  const tab = openTab();
  dialog.open.mockResolvedValue('/tmp/older.pdf');
  vi.spyOn(engine, 'open').mockResolvedValue(meta(900, 4, '/tmp/older.pdf'));
  const view = mount(tab);
  await compareWithFile(tab);
  expect(engine.compareDocuments).toHaveBeenCalledWith(900, docOf(tab));
  expect(pickedFile(tab)?.name).toBe('older.pdf');
  expect(view.getByText('older.pdf')).toBeTruthy();
  fireEvent.click(view.getByLabelText('Stop comparing'));
  expect(closed()).toContain(900);
  expect(view.container.querySelector('.cmp-tools')).toBeNull();
});

it('says so when there is no text to compare', async () => {
  const tab = openTab();
  await reload(tab);
  vi.mocked(engine.compareDocuments).mockResolvedValue({
    changes: [],
    renumbered: 0,
    noText: ['old'],
  });
  const view = mount(tab);
  await showChanges(tab, 'held');
  expect(view.getByText('No text to compare in the old version')).toBeTruthy();
});

it('marks and counts the changes on the thumbnails', async () => {
  const tab = openTab();
  await reload(tab);
  await showChanges(tab, 'held');
  const view = render(() => (
    <>
      <ThumbMarks tab={tab} page={0} width={148} />
      <ThumbCount tab={tab} page={0} />
    </>
  ));
  expect(view.getByText('2 changes')).toBeTruthy();
  const bars = view.container.querySelectorAll('.cmp-bar');
  expect([...bars].map((b) => b.getAttribute('data-tone'))).toEqual(['new', 'gone']);
  goToChange(tab, 2);
  fireEvent.click(bars[1]!);
  expect(opening(tab)).toMatchObject([{ at: 498.5 }]);
});

it('lists only the changes on one sheet, each leading to its page', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  await showChanges(tab, 'held');
  fireEvent.click(view.getByText('Changes only'));
  expect(changesOnly(tab)).toBe(true);
  const sheet = render(() => <ChangesSheet tab={tab} />);
  const hunks = sheet.container.querySelectorAll('.cmp-hunk');
  expect(hunks).toHaveLength(3);
  expect(hunks[0]!.querySelectorAll('img')).toHaveLength(2); // old above new
  expect(sheet.getByText('2 references only renumbered')).toBeTruthy();
  fireEvent.click(hunks[1]!);
  expect(changesOnly(tab)).toBe(false);
  expect(opening(tab)).toMatchObject([{ at: 498.5 }]);
});

/* ---- text on an opened page ---- */

/** Nine lines a page, in reading order, named by page and line. */
function linesOfText(at: (i: number) => [x: number, top: number, w: number]) {
  trueSelection();
  vi.mocked(engine.getTextLayout).mockImplementation(
    async (_doc, src) =>
      ({
        runs: Array.from({ length: 9 }, (_, i) => {
          const [x, top, w] = at(i);
          return { text: `p${src}L${i}`, start: i * 10, x, y: 792 - top - 10, w, h: 10 };
        }),
      }) as never
  );
}
/** happy-dom counts nodes on either side of a selection as partly in it. */
const trueSelection = () =>
  vi.spyOn(Selection.prototype, 'containsNode').mockImplementation(function (
    this: Selection,
    node: Node
  ) {
    return this.rangeCount > 0 && this.getRangeAt(0).intersectsNode(node);
  });
/** happy-dom lays nothing out: pages are where their styles put them. */
function layOut(viewer: Element) {
  const px = (v: string) => parseFloat(v) || 0;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const page = this.closest<HTMLElement>('section.page');
    if (!page) return new DOMRect(0, 0, 800, 600);
    const { left, top, width, height } = page.style;
    return new DOMRect(px(left), px(top) - viewer.scrollTop, px(width), px(height));
  });
}
const copied = (viewer: Element) =>
  smartCopyForSelection(document.getSelection()!, viewer)?.split(/\s+/).join(' ');
const names = (page: number, ...lines: number[]) => lines.map((i) => `p${page}L${i}`).join(' ');
type Spot = [x: number, top: number];
const cutOver = (tab: TabRecord, [x, top]: Spot) =>
  opening(tab).find((o) => x >= o.x0 && x <= o.x1 && top >= o.at);
/** Where a spot of page 0 is in the window, as the page is opened. */
const seenAt = (tab: TabRecord, viewer: Element, spot: Spot) => {
  const cut = cutOver(tab, spot);
  const shift = cut ? cut.size * cut.open : 0;
  return { clientX: 94 + spot[0], clientY: 24 + spot[1] + shift + 5 - viewer.scrollTop };
};
function drag(tab: TabRecord, viewer: Element, from: Spot, to: Spot) {
  const cut = cutOver(tab, from);
  // The part of the page that shows the spot is what the press lands on.
  const part = cut ? `[data-opening="${cut.id}"]` : '.viewer-canvas > [data-page-index="0"]';
  fireEvent.mouseDown(viewer.querySelector(`${part} .text-layer`)!, {
    button: 0,
    detail: 1,
    ...seenAt(tab, viewer, from),
  });
  fireEvent.mouseMove(window, seenAt(tab, viewer, to));
  fireEvent.mouseUp(window);
}
const rendered = () => new Promise((resolve) => setTimeout(resolve, 0));

it('selects across an open change only what is between, down and up', async () => {
  linesOfText((i) => [100, 100 + 60 * i, 400]);
  const tab = openTab();
  await reload(tab);
  const viewer = mount(tab).container.querySelector('.viewer')!;
  await showChanges(tab, 'held');
  await rendered();
  layOut(viewer);
  expect(opening(tab)).toMatchObject([{ at: 298.5, open: 1, whole: true }]);
  drag(tab, viewer, [90, 220], [510, 400]);
  expect(copied(viewer)).toBe(names(0, 2, 3, 4, 5));
  // Painted in the part that shows it.
  expect(viewer.querySelectorAll('[data-opening] .text-selection div').length).toBeGreaterThan(0);
  drag(tab, viewer, [510, 400], [90, 220]);
  expect(copied(viewer)).toBe(names(0, 2, 3, 4, 5));
  // Wholly in what moved.
  drag(tab, viewer, [90, 400], [510, 520]);
  expect(copied(viewer)).toBe(names(0, 5, 6, 7));
});

it('selects across a change opened in one column, then into the other', async () => {
  // L0-L4 down the left column, L5-L8 down the right.
  linesOfText((i) => (i < 5 ? [50, 100 + 100 * i, 230] : [330, 100 + 100 * (i - 5), 230]));
  const line: TopBox = [50, 300, 280, 310];
  const lines = [{ page: 0, at: line, words: [] }];
  vi.mocked(engine.compareDocuments).mockResolvedValue({
    ...RESULT,
    changes: [change(0, 300, { at: line, newLines: lines, oldLines: lines })],
  });
  const tab = openTab();
  await reload(tab);
  const viewer = mount(tab).container.querySelector('.viewer')!;
  await showChanges(tab, 'held');
  await rendered();
  layOut(viewer);
  expect(opening(tab)).toMatchObject([{ open: 1, whole: false }]);
  drag(tab, viewer, [45, 200], [290, 400]);
  expect(copied(viewer)).toBe(names(0, 1, 2, 3));
  drag(tab, viewer, [45, 400], [570, 200]);
  expect(copied(viewer)).toBe(names(0, 3, 4, 5, 6));
});

it('copies a page in order while stepping through its changes, and after', async () => {
  linesOfText((i) => [100, 100 + 60 * i, 400]);
  const tab = openTab();
  await reload(tab);
  const viewer = mount(tab).container.querySelector('.viewer')!;
  await rendered();
  const all = () => {
    const spans = [...viewer.querySelectorAll('.text-layer span')].filter((s) =>
      s.textContent!.startsWith('p0')
    );
    expect(spans).toHaveLength(9);
    const range = document.createRange();
    range.setStart(spans[0]!.firstChild!, 0);
    range.setEnd(spans[8]!.firstChild!, 4);
    document.getSelection()!.removeAllRanges();
    document.getSelection()!.addRange(range);
    return copied(viewer);
  };
  const whole = names(0, 0, 1, 2, 3, 4, 5, 6, 7, 8);
  expect(all()).toBe(whole);
  await showChanges(tab, 'held');
  stepChange(tab, 1);
  await rendered();
  expect(all()).toBe(whole);
  closeCompare(tab);
  await rendered();
  expect(all()).toBe(whole);
});

it('shows nothing of one comparison over another old version', async () => {
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  await showChanges(tab, 'held');
  dialog.open.mockResolvedValue('/tmp/older.pdf');
  vi.spyOn(engine, 'open').mockResolvedValue(meta(900, 4, '/tmp/older.pdf'));
  let answer!: (r: Comparison) => void;
  vi.mocked(engine.compareDocuments).mockReturnValue(new Promise((r) => (answer = r)));
  const comparingWith = compareWithFile(tab);
  await vi.waitFor(() => expect(pickedFile(tab)).not.toBeNull());
  expect(view.container.querySelector('.cmp-bar')).toBeNull();
  stepChange(tab, 1);
  expect(opening(tab)).toEqual([]);
  answer({ ...RESULT, changes: [change(0, 400)] });
  await comparingWith;
  expect(view.getByText('1 of 1')).toBeTruthy();
  expect(opening(tab)).toMatchObject([{ at: 398.5, open: 1 }]);
});

it('drops an opening still on its way when the comparison changes', async () => {
  const tab = openTab();
  await reload(tab);
  mount(tab);
  await showChanges(tab, 'held');
  vi.mocked(window.matchMedia).mockReturnValue({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  } as unknown as MediaQueryList);
  const frames: FrameRequestCallback[] = [];
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((fn) => frames.push(fn));
  vi.spyOn(HTMLImageElement.prototype, 'decode').mockResolvedValue();
  toggleChange(tab, 1);
  await rendered();
  for (const fn of frames.splice(0)) fn(0);
  expect(opening(tab)).toHaveLength(2);
  dialog.open.mockResolvedValue('/tmp/older.pdf');
  vi.spyOn(engine, 'open').mockResolvedValue(meta(900, 4, '/tmp/older.pdf'));
  vi.mocked(engine.compareDocuments).mockReturnValue(new Promise(() => undefined));
  void compareWithFile(tab);
  await vi.waitFor(() => expect(pickedFile(tab)).not.toBeNull());
  expect(opening(tab)).toEqual([]);
  for (const fn of frames.splice(0)) fn(60);
  expect(opening(tab)).toEqual([]);
});

it('leaves "Changes only" on any jump, but not when the file is reloaded', async () => {
  const tab = openTab();
  await reload(tab);
  const viewer = mount(tab).container.querySelector('.viewer')!;
  await showChanges(tab, 'held');
  const jumps: (() => void)[] = [
    () => jumpToPage(tab, 3), // outline, thumbnails, search
    () => tab.viewport.requestScrollToPage(1), // next page
    () => goBack(tab),
    () => tab.viewport.requestScrollToPosition(900, 0), // the box on a thumbnail
  ];
  for (const jump of jumps) {
    setChangesOnly(tab, true);
    expect(viewer.hasAttribute('inert')).toBe(true);
    jump();
    expect(changesOnly(tab)).toBe(false);
    expect(viewer.hasAttribute('inert')).toBe(false);
  }
  setChangesOnly(tab, true);
  tab.viewport.requestRestoreView(1, 0, 0, { replaced: true });
  expect(changesOnly(tab)).toBe(true);
});

/* ---- where an opening is, and what stays still ---- */

/** A change from the foot of the left column to the top of the right one. */
const acrossColumns = (top: number): DocChange => {
  const left: TopBox = [54, top, 300, top + 10];
  const right: TopBox = [318, 72, 558, 82];
  return change(0, top, {
    at: left,
    newLines: [
      { page: 0, at: left, words: [[60, top, 100, top + 10]] },
      { page: 0, at: right, words: [[320, 72, 360, 82]] },
    ],
    oldLines: [{ page: 0, at: left, words: [] }],
  });
};
async function showing(changes: DocChange[]) {
  vi.mocked(engine.compareDocuments).mockResolvedValue({ ...RESULT, changes });
  const tab = openTab();
  await reload(tab);
  const view = mount(tab);
  await showChanges(tab, 'held');
  await rendered();
  const viewer = view.container.querySelector('.viewer')!;
  return { tab, view, viewer };
}
/** Closed, and scrolled to `top`. */
function restAtTop(tab: TabRecord, top: number) {
  tab.zoom.setOpenings([], () => top);
}

it('holds the line clicked, though the page opens in the other column', async () => {
  const { tab, viewer } = await showing([acrossColumns(300)]);
  restAtTop(tab, 20);
  // The word in the right column, which an opening in the left one leaves.
  fireEvent.click(viewer, { button: 0, clientX: 94 + 330, clientY: 24 + 77 - 20 });
  expect(opening(tab)).toMatchObject([{ at: 298.5, x1: 309, open: 1 }]);
  expect(viewer.scrollTop).toBe(20);
});

it('goes to the old lines when they would open out of sight', async () => {
  const { tab, viewer } = await showing([acrossColumns(690)]);
  const lineAt = () => 24 + 690 + opening(tab)[0]!.size - viewer.scrollTop;
  restAtTop(tab, 20);
  fireEvent.click(viewer, { button: 0, clientX: 94 + 330, clientY: 24 + 77 - 20 });
  expect(lineAt()).toBeCloseTo(0.42 * 600, 5);

  // Its first line is scrolled away, and a later one is clicked.
  const long = change(0, 300, {
    newLines: [300, 312, 324, 336].map((y) => ({ page: 0, at: at(y), words: [[100, y, 160, y]] })),
  });
  cleanup();
  const next = await showing([long]);
  restAtTop(next.tab, 350);
  fireEvent.click(next.viewer, { button: 0, clientX: 94 + 130, clientY: 24 + 336 - 350 });
  expect(opening(next.tab)).toHaveLength(1);
  const top = 24 + 300 + opening(next.tab)[0]!.size - next.viewer.scrollTop;
  expect(top).toBeCloseTo(0.42 * 600, 5);
});

it('brings a change into view sideways, and only when it is out of it', async () => {
  const right: TopBox = [318, 300, 558, 310];
  const inRight = change(0, 300, {
    at: right,
    newLines: [{ page: 0, at: right, words: [[320, 300, 360, 310]] }],
  });
  const { tab, viewer } = await showing([inRight]);
  expect(viewer.scrollLeft).toBe(0);
  tab.viewport.setState('zoom', 3);
  viewer.scrollLeft = 0;
  goToChange(tab, 0);
  // 24 + 3 * 318 to 24 + 3 * 567, in 800.
  expect(viewer.scrollLeft).toBe(24 + 3 * 567 + 24 - 800);
  viewer.scrollLeft = 940;
  goToChange(tab, 0);
  expect(viewer.scrollLeft).toBe(940);
});

it('lets go of an open change without moving the page when a tool is taken', async () => {
  const { tab, viewer } = await showing(RESULT.changes);
  const { size } = opening(tab)[0]!;
  tab.zoom.setOpenings(opening(tab), () => 200);
  selectTool('highlight');
  expect(opening(tab)).toEqual([]);
  expect(viewer.scrollTop).toBeCloseTo(200 - size, 5);

  // The change is further down than the window: what is above it stays.
  selectTool('select');
  goToChange(tab, 1);
  tab.zoom.setOpenings(opening(tab), () => 0);
  tab.viewport.setState('containerH', 300);
  selectTool('highlight');
  expect(opening(tab)).toEqual([]);
  expect(viewer.scrollTop).toBe(0);
});

it('says why the old text is not shown while a tool is out', async () => {
  const { tab } = await showing(RESULT.changes);
  selectTool('highlight');
  dismissStatus();
  stepChange(tab, 1);
  expect(opening(tab)).toEqual([]);
  expect(statusMessage()?.text).toBe('Choose the Select Tool to see the old text');
  selectTool('select');
  tab.viewport.setState('editMode', true);
  goToChange(tab, 0);
  expect(statusMessage()?.text).toBe('Turn off Edit Mode to see the old text');
});

it('says a bar opens only where there is something to open', async () => {
  const { view } = await showing([
    change(0, 300),
    change(0, 400, { kind: 'added', oldLines: [] }),
    change(0, 500, { kind: 'moved' }),
  ]);
  const bars = [...view.container.querySelectorAll('.viewer .cmp-bar')];
  expect(bars.map((b) => b.getAttribute('aria-expanded'))).toEqual(['true', null, null]);
});

it('draws the tiles of what an opening moved from where it has gone', async () => {
  // Forty lines taken out, on a page large enough to be drawn in tiles.
  const taken = Array.from({ length: 40 }, (_, i) => ({
    page: 0,
    at: at(100 + 12 * i),
    words: [],
  }));
  const { tab, viewer } = await showing([
    change(0, 200, { kind: 'removed', newLines: [], oldLines: taken }),
  ]);
  tab.viewport.setState({ zoom: 1.39, dpr: 2, containerW: 900, containerH: 800 });
  await vi.waitFor(() =>
    expect(viewer.querySelector('[data-opening] .page .page-tile')).not.toBeNull()
  );
  tab.zoom.setOpenings(opening(tab), () => 24 + 1400);
  const { size } = opening(tab)[0]!;
  // The first line of the page still in the window, in the tiles' pixels.
  const first = (1400 / 1.39 - size) * 3;
  const tops = [...viewer.querySelectorAll('[data-opening] .page .page-tile')].map((img) =>
    Number(new URL(img.getAttribute('src')!).searchParams.get('ty'))
  );
  expect(Math.min(...tops)).toBeLessThanOrEqual(first);
});

/* ---- annotations among the changes ---- */

function highlight(tab: TabRecord, y: number) {
  const { id } = tab.documentStore.state.pages[0]!;
  const [y0, y1] = [792 - y - 10, 792 - y];
  tab.documentStore.apply({
    type: 'addAnnot',
    annot: {
      id: `h${y}`,
      pageId: id,
      kind: 'highlight',
      rect: { x: 100, y: y0, w: 60, h: 10 },
      color: '#ffee00',
      opacity: 0.5,
      quads: [
        {
          p1: { x: 100, y: y1 },
          p2: { x: 160, y: y1 },
          p3: { x: 100, y: y0 },
          p4: { x: 160, y: y0 },
        },
      ],
    } as never,
  });
}

it('leaves a click on an annotation to it, and the end of a drag of one', async () => {
  const { tab, viewer } = await showing(RESULT.changes);
  highlight(tab, 300);
  restAtTop(tab, 0);
  const spot = { button: 0, clientX: 94 + 130, clientY: 24 + 305 };
  const mark = viewer.querySelector('.annot-highlight')!;
  fireEvent.click(mark, spot);
  expect(opening(tab)).toEqual([]);
  // Let go over the text, the click is on what holds both.
  mark.dispatchEvent(new Event('pointerdown'));
  fireEvent.click(viewer, spot);
  expect(opening(tab)).toEqual([]);
  viewer.dispatchEvent(new Event('pointerdown'));
  fireEvent.click(viewer, spot);
  expect(opening(tab)).toHaveLength(1);
});

it('closes the page under an annotation that moved, which can then be pressed', async () => {
  const { tab, viewer } = await showing(RESULT.changes);
  highlight(tab, 400);
  tab.zoom.setOpenings(opening(tab), () => 100);
  const { size } = opening(tab)[0]!;
  const px = (v: string) => parseFloat(v) || 0;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const page = this.closest<HTMLElement>('section.page');
    if (!page) return new DOMRect(0, 0, 800, 600);
    const [left, top] = [px(page.style.left), px(page.style.top) - viewer.scrollTop];
    if (this === page) return new DOMRect(left, top, px(page.style.width), px(page.style.height));
    const { style } = this as HTMLElement;
    return new DOMRect(
      left + px(style.left),
      top + px(style.top),
      px(style.width),
      px(style.height)
    );
  });
  const moved = viewer.querySelector('[data-opening] .page .text-layer')!;
  const mark = () => viewer.querySelector('.annot-highlight')!.getBoundingClientRect();
  const y = 24 + 400 + size - 100;
  fireEvent.click(moved, { button: 0, clientX: 94 + 130, clientY: y + 60 }); // beside it
  expect(opening(tab)).toHaveLength(1);
  fireEvent.click(moved, { button: 0, clientX: 94 + 130, clientY: y + 5 });
  expect(opening(tab)).toEqual([]);
  expect(mark().top).toBeCloseTo(y, 5);
});

/* ---- the sheet ---- */

it('scrolls the sheet to its change once it is as wide as it will be', async () => {
  const { tab } = await showing(RESULT.changes);
  goToChange(tab, 1);
  setChangesOnly(tab, true);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(700);
  const widths: string[] = [];
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (this: Element) {
    widths.push(this.closest<HTMLElement>('.cmp-sheet')!.style.width);
  });
  render(() => <ChangesSheet tab={tab} />);
  expect(widths).toEqual(['652px']);
});

it('asks for the strips of the sheet as they near, and for those on a page at once', async () => {
  const { tab, viewer } = await showing(RESULT.changes);
  expect(viewer.querySelector('.cmp-old img')!.hasAttribute('loading')).toBe(false);
  const sheet = render(() => <ChangesSheet tab={tab} />);
  const strips = [...sheet.container.querySelectorAll('img')];
  expect(strips.length).toBeGreaterThan(0);
  expect(strips.every((img) => img.getAttribute('loading') === 'lazy')).toBe(true);
});

it('scrolls the sheet by Page Down and Page Up, with the keys on it', async () => {
  const { tab } = await showing(RESULT.changes);
  setChangesOnly(tab, true);
  const sheet = render(() => <ChangesSheet tab={tab} />);
  const scroller = sheet.container.querySelector('.cmp-sheet-scroll')!;
  expect(document.activeElement).toBe(scroller);
  vi.spyOn(scroller, 'clientHeight', 'get').mockReturnValue(500);
  runCommand('nav.nextPage', { tab });
  expect(changesOnly(tab)).toBe(true);
  expect(scroller.scrollTop).toBe(450);
  runCommand('nav.previousPage', { tab });
  expect(scroller.scrollTop).toBe(0);
});

/* ---- scans ---- */

it('waits for scanned pages to be read, then compares', async () => {
  const tab = openTab();
  const { old } = await reload(tab);
  const scans = { code: 'unsupported', message: 'some scanned pages have not been recognized yet' };
  const compare = vi.mocked(engine.compareDocuments).mockRejectedValue(scans);
  vi.spyOn(engine, 'getOcrStatus').mockImplementation((id) =>
    Promise.resolve(
      id === old ? { done: 2, total: 2, pages: [0, 1] } : { done: 1, total: 2, pages: [0] }
    )
  );
  await showChanges(tab, 'held');
  expect(nothingToShow(tab)).toBe('Waiting for scanned pages to be read');
  expect(compare).toHaveBeenCalledTimes(1);

  compare.mockResolvedValue(RESULT);
  applyOcrProgress({ docId: docOf(tab), done: 2, total: 2, recognized: 2, page: 1 });
  await vi.waitFor(() => expect(nothingToShow(tab)).toBeNull());
  expect(compare).toHaveBeenCalledTimes(2);
});

it('says so when comparing fails for another reason, and leaves it there', async () => {
  const tab = openTab();
  await reload(tab);
  const compare = vi.mocked(engine.compareDocuments).mockRejectedValue(new Error('no'));
  await showChanges(tab, 'held');
  expect(nothingToShow(tab)).toBe('Could not compare');
  expect(compare).toHaveBeenCalledTimes(1);
});
