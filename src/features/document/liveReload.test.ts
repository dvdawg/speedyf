// @vitest-environment happy-dom
/** An open document rewritten by another program: reloaded in place when
 * there is nothing to lose, offered otherwise. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { engine } from '../../lib/transport/engine';
import { dismissStatus, statusMessage } from '../../stores/statusMessage';
import { recentStore } from '../../stores/recentStore';
import { updateSettings } from '../../stores/settings';
import { askConfirm, resolveConfirm } from '../../stores/modalStore';
import {
  addTab,
  createTab,
  removeTab,
  setActiveId,
  tabsStore,
  type TabRecord,
} from '../../stores/tabsStore';
import {
  addComment,
  ensureLoaded,
  resetMarkupForTest,
  setMarkupTransport,
} from '../markup/markupStore';
import { documentChanged, startLiveReload } from './liveReload';

const PATH = '/tmp/draft.pdf';
const meta = (docId: number, pageCount: number) => ({
  docId,
  path: PATH,
  name: 'draft.pdf',
  pageCount,
  sizes: Array.from({ length: pageCount }, () => [612, 792, 0, 0, 0]) as [
    number,
    number,
    number,
    number,
    number,
  ][],
  estimatedSize: [612, 792] as [number, number],
});

let nextDoc = 100;
let stop: () => void;

function openTab(pages = 5): TabRecord {
  const tab = createTab();
  tab.documentStore.initFromMeta(meta(nextDoc++, pages));
  addTab(tab);
  setActiveId(tab.id);
  return tab;
}
const scrollTo = (tab: TabRecord, page: number, fraction = 0) => {
  const layout = tab.zoom.layoutFor(tab.viewport.state.zoom);
  tab.viewport.setState('scrollTop', layout.tops[page]! + fraction * layout.heights[page]! - 24);
};
const reopens = (pages: number, place: [number, number] | null = null) => {
  const id = nextDoc++;
  const spy = vi
    .spyOn(engine, 'reopenDocument')
    .mockResolvedValue({ meta: meta(id, pages), place });
  return { id, spy };
};
const idOf = (tab: TabRecord) => tab.documentStore.state.docId;
const edit = (tab: TabRecord) =>
  tab.documentStore.apply({
    type: 'rotatePages',
    pageIds: [tab.documentStore.state.pages[0]!.id],
    delta: 90,
  } as never);
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([]);
  vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(engine, 'startIndexing').mockResolvedValue();
  vi.spyOn(engine, 'setActiveDocument').mockResolvedValue();
  vi.spyOn(engine, 'onDocumentChanged').mockResolvedValue(() => {});
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  setMarkupTransport({
    load: async () => null,
    save: async () => undefined,
  } as never);
  stop = startLiveReload();
});

afterEach(() => {
  stop();
  for (const tab of [...tabsStore.state.tabs]) removeTab(tab.id);
  setActiveId(null);
  resetMarkupForTest();
  dismissStatus();
  updateSettings({ liveReload: true });
  vi.restoreAllMocks();
});

it('takes the new version at the text that was being read', async () => {
  const tab = openTab();
  const old = idOf(tab);
  scrollTo(tab, 2, 0.25);
  tab.viewport.setState('zoom', 1);
  const { id, spy } = reopens(6, [3, 0.5]);
  documentChanged(old);
  await settled();

  expect(spy.mock.calls[0]![0]).toBe(old);
  expect(spy.mock.calls[0]![1]![0]).toBe(2);
  expect(spy.mock.calls[0]![1]![1]).toBeCloseTo(0.25);
  expect(idOf(tab)).toBe(id);
  expect(engine.close).toHaveBeenCalledWith(old);
  expect(engine.setActiveDocument).toHaveBeenCalledWith(id);
  const request = tab.viewport.takeScrollRequest();
  expect(request).toMatchObject({ kind: 'page', page: 3 });
  expect((request as { fraction: number }).fraction).toBeCloseTo(0.5);
  expect(statusMessage()).toBeNull();
});

it('stays on the page when the text is gone, or on the last one left', async () => {
  const tab = openTab();
  scrollTo(tab, 4, 0.5);
  reopens(2);
  documentChanged(idOf(tab));
  await settled();
  expect(tab.viewport.takeScrollRequest()).toMatchObject({ page: 1, fraction: 0 });
});

it('keeps the old view while the file cannot be read, and tries again', async () => {
  const tab = openTab();
  const old = idOf(tab);
  vi.spyOn(engine, 'reopenDocument').mockRejectedValue({ code: 'malformed', message: 'half' });
  documentChanged(old);
  await settled();
  expect(idOf(tab)).toBe(old);
  expect(engine.close).not.toHaveBeenCalled();
  expect(statusMessage()).toBeNull();

  const { id } = reopens(5);
  documentChanged(old);
  await settled();
  expect(idOf(tab)).toBe(id);
});

it('never reloads over unsaved edits without asking', async () => {
  const tab = openTab();
  const old = idOf(tab);
  edit(tab);
  expect(tab.documentStore.state.dirty).toBe(true);
  const { spy } = reopens(5);
  documentChanged(old);
  await settled();
  expect(spy).not.toHaveBeenCalled();
  expect(statusMessage()?.text).toBe('draft.pdf changed on disk');

  statusMessage()!.action!.run();
  await settled();
  resolveConfirm(false);
  await settled();
  expect(idOf(tab)).toBe(old);
  expect(tab.documentStore.state.dirty).toBe(true);
});

it('drops the new version when an edit began while it was opening', async () => {
  const tab = openTab();
  const old = idOf(tab);
  let finish!: (v: { meta: ReturnType<typeof meta>; place: null }) => void;
  vi.spyOn(engine, 'reopenDocument').mockReturnValue(new Promise((r) => (finish = r)));
  documentChanged(old);
  edit(tab);
  const late = nextDoc++;
  finish({ meta: meta(late, 5), place: null });
  await settled();
  expect(idOf(tab)).toBe(old);
  expect(engine.close).toHaveBeenCalledExactlyOnceWith(late);
});

it('asks when there are comments, which a reload would misplace', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, { id: 'c1' } as never);
  const { id, spy } = reopens(5);
  documentChanged(idOf(tab));
  await settled();
  expect(spy).not.toHaveBeenCalled();
  expect(statusMessage()?.text).toContain('comments may not line up');
  statusMessage()!.action!.run();
  await settled();
  expect(idOf(tab)).toBe(id);
});

it('asks when the setting is off', async () => {
  updateSettings({ liveReload: false });
  const tab = openTab();
  const { spy } = reopens(5);
  documentChanged(idOf(tab));
  await settled();
  expect(spy).not.toHaveBeenCalled();
  expect(statusMessage()?.action?.label).toBe('Reload');
});

it('waits for a background tab to come forward', async () => {
  const tab = openTab();
  const old = idOf(tab);
  openTab();
  const { id, spy } = reopens(5);
  documentChanged(old);
  await settled();
  expect(spy).not.toHaveBeenCalled();
  setActiveId(tab.id);
  await settled();
  expect(idOf(tab)).toBe(id);
});

it('waits for a dialog to be answered', async () => {
  const tab = openTab();
  const { id, spy } = reopens(5);
  void askConfirm('Sure?');
  documentChanged(idOf(tab));
  await settled();
  expect(spy).not.toHaveBeenCalled();
  resolveConfirm(true);
  await settled();
  expect(idOf(tab)).toBe(id);
});
