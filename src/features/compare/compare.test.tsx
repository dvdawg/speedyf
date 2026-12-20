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
  pickedFile,
  resetCompareForTest,
  showChanges,
  startCompare,
} from './compareStore';
import { closeCompare, goToChange, stepChange, toggleChange } from './reveal';
import { canGoBack, goBack, resetNavHistory } from '../viewer/navHistory';
import { adoptDocument } from '../document/controller';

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
  vi.spyOn(engine, 'fileMetadata').mockResolvedValue({ sizeBytes: 1000, modifiedMs: 0 });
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

it('keeps none whose file was too large to be held in memory', async () => {
  vi.mocked(engine.fileMetadata).mockResolvedValue({ sizeBytes: 1e9, modifiedMs: 0 });
  const tab = openTab();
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
