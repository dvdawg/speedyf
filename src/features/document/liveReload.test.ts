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
  beginCommentAt,
  cancelDraft,
  draft,
  editComment,
  editing,
  ensureLoaded,
  keepTyped,
  resetMarkupForTest,
  reviewFor,
  setMarkupTransport,
} from '../markup/markupStore';
import type { Anchor, MarkupComment } from '../markup/types';
import type { PlacedAnchor } from '../../types/engine';
import { setWindowTransferPending } from '../windows/windowController';
import { flushReviews, saveDocument } from './controller';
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
const anchorAt = (page: number, quote: string): Anchor => ({
  page,
  quads: [{ x1: 72, y1: 700, x2: 172, y2: 700, x3: 72, y3: 690, x4: 172, y4: 690 }],
  rect: null,
  quote,
});
const commentAt = (id: string, page: number, quote: string): MarkupComment => ({
  id,
  kind: 'comment',
  anchor: anchorAt(page, quote),
  body: id,
  replacement: null,
  quickmark: null,
  created: 1,
});
let place: (a: PlacedAnchor) => PlacedAnchor | null = () => null;
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([]);
  vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(engine, 'startIndexing').mockResolvedValue();
  vi.spyOn(engine, 'setActiveDocument').mockResolvedValue();
  vi.spyOn(engine, 'describeAnchors').mockImplementation(async (_d, a) => a.map(() => null));
  vi.spyOn(engine, 'placeAnchors').mockImplementation(async (_d, a) => a.map(place));
  vi.spyOn(engine, 'onDocumentChanged').mockResolvedValue(() => {});
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  setMarkupTransport({
    load: async () => ({ key: 'id-1-1', json: null, earlier: null, content: null }),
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
  setWindowTransferPending(false);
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

it('waits for a comment being written', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  beginCommentAt(PATH, anchorAt(1, 'some words'), { kind: 'comment', body: '', quickmark: null });
  const { id, spy } = reopens(5);
  documentChanged(idOf(tab));
  await settled();
  expect(spy).not.toHaveBeenCalled();
  expect(draft()).not.toBeNull();
  cancelDraft();
  await settled();
  expect(idOf(tab)).toBe(id);
});

it('takes the comments along', async () => {
  const tab = openTab();
  const old = idOf(tab);
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c1', 1, 'some words'));
  place = (a) => ({ ...a, page: 3 });
  const { id } = reopens(6, [0, 0]);
  documentChanged(old);
  await vi.waitFor(() => expect(idOf(tab)).toBe(id));
  expect(engine.describeAnchors).toHaveBeenCalledWith(old, expect.anything());
  expect(engine.placeAnchors).toHaveBeenCalledWith(id, expect.anything());
  const [c] = reviewFor(PATH)!.doc.comments;
  expect(c!.anchor.page).toBe(3);
  expect(c!.unplaced).toBeUndefined();
});

it('takes the comments along when edits are given up for the new version', async () => {
  const tab = openTab();
  const old = idOf(tab);
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c1', 1, 'some words'));
  place = (a) => ({ ...a, page: 2 });
  edit(tab);
  const next = nextDoc++;
  vi.spyOn(engine, 'open').mockResolvedValue(meta(next, 5));
  documentChanged(old);
  await settled();
  statusMessage()!.action!.run();
  await settled();
  resolveConfirm(true);
  await vi.waitFor(() => expect(idOf(tab)).toBe(next));
  expect(reviewFor(PATH)!.doc.comments[0]!.anchor.page).toBe(2);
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

it('leaves a document alone while its tab moves to another window', async () => {
  const tab = openTab();
  const old = idOf(tab);
  const { id, spy } = reopens(5);
  setWindowTransferPending(true);
  documentChanged(old);
  await settled();
  expect(spy).not.toHaveBeenCalled();
  // The move fell through.
  setWindowTransferPending(false);
  await vi.waitFor(() => expect(idOf(tab)).toBe(id));
});

it('drops a reload that a move to another window overtook', async () => {
  const tab = openTab();
  const old = idOf(tab);
  let finish!: (v: { meta: ReturnType<typeof meta>; place: null }) => void;
  vi.spyOn(engine, 'reopenDocument').mockReturnValue(new Promise((r) => (finish = r)));
  documentChanged(old);
  setWindowTransferPending(true);
  const late = nextDoc++;
  finish({ meta: meta(late, 5), place: null });
  await settled();
  expect(idOf(tab)).toBe(old);
  removeTab(tab.id);
  expect(engine.close).toHaveBeenCalledExactlyOnceWith(late);
});

it('sees a second write that came while the first was being read', async () => {
  const tab = openTab();
  const old = idOf(tab);
  const second = nextDoc++;
  const third = nextDoc++;
  let finish!: (v: { meta: ReturnType<typeof meta>; place: null }) => void;
  const spy = vi
    .spyOn(engine, 'reopenDocument')
    .mockReturnValueOnce(new Promise((r) => (finish = r)))
    .mockResolvedValue({ meta: meta(third, 4), place: null });
  documentChanged(old);
  // The engine watches the new version before the tab shows it.
  documentChanged(second);
  finish({ meta: meta(second, 5), place: null });
  await vi.waitFor(() => expect(idOf(tab)).toBe(third));
  expect(spy.mock.calls.map(([id]) => id)).toEqual([old, second]);
});

it('sees a write to a document that was still on its way here', async () => {
  documentChanged(nextDoc);
  const next = nextDoc + 1;
  vi.spyOn(engine, 'reopenDocument').mockResolvedValue({ meta: meta(next, 5), place: null });
  const tab = openTab();
  nextDoc = next + 1;
  await vi.waitFor(() => expect(idOf(tab)).toBe(next));
});

it('has the comments written down before a tab or window goes', async () => {
  openTab();
  const save = vi.fn(async () => undefined);
  setMarkupTransport({
    load: async () => ({ key: 'id-1-1', json: null, earlier: null, content: null }),
    save,
  } as never);
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c1', 1, 'some words'));
  expect(save).not.toHaveBeenCalled();
  await flushReviews();
  expect(save).toHaveBeenCalledOnce();
});

it('waits for a comment being edited in this document only', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c1', 1, 'some words'));
  editComment('/tmp/other.pdf', 'c9');
  const first = reopens(5, [0, 0]);
  documentChanged(idOf(tab));
  await vi.waitFor(() => expect(idOf(tab)).toBe(first.id));

  editComment(PATH, 'c1');
  const second = reopens(5, [0, 0]);
  second.spy.mockClear();
  documentChanged(idOf(tab));
  await settled();
  expect(second.spy).not.toHaveBeenCalled();
  editComment(null, null);
  await vi.waitFor(() => expect(idOf(tab)).toBe(second.id));
});

it('does not keep a closed document in editing', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c1', 1, 'some words'));
  editComment(PATH, 'c1');
  keepTyped(PATH, 'c1', { body: 'x', kind: 'comment', quickmark: null, replacement: null });
  expect(editing()?.typed?.body).toBe('x');
  removeTab(tab.id);
  expect(editing()).toBeNull();
});

/* ---- SpeedyF's own saves ---- */

async function saved(tab: TabRecord, pageCount: number) {
  const next = nextDoc++;
  vi.spyOn(engine, 'saveDocument').mockResolvedValue({ reopenPassword: null } as never);
  vi.spyOn(engine, 'open').mockResolvedValue(meta(next, pageCount));
  expect(await saveDocument(tab, false)).toBe(true);
  expect(idOf(tab)).toBe(next);
}
const places = () => reviewFor(PATH)!.doc.comments.map((c) => [c.id, c.anchor.page, !!c.unplaced]);

it('moves comments with their pages after its own save, without the text', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  for (const page of [0, 1, 2, 4]) addComment(PATH, commentAt(`p${page}`, page, 'scan'));
  const ids = tab.documentStore.state.pages.map((p) => p.id);
  const { apply } = tab.documentStore;
  // Another version of the paper goes in front; one page goes, one is turned.
  tab.documentStore.addSource({ docId: 900, path: '/v1.pdf', name: 'v1.pdf', pageCount: 1 });
  const { id: _, srcIndex: __, ...page } = { ...tab.documentStore.state.pages[0]! };
  apply({
    type: 'insertPages',
    index: 0,
    pages: [{ ...page, srcIndex: null, source: { docId: 900, index: 0 } }],
  });
  apply({ type: 'delete', pageId: ids[1]! });
  apply({ type: 'rotate', pageId: ids[4]!, delta: 90 });
  place = (a) => ({ ...a, quads: [[1, 2, 3, 4]] });
  await saved(tab, 5);
  expect(places()).toEqual([
    ['p0', 1, false],
    ['p1', 1, true],
    ['p2', 2, false],
    ['p4', 4, false],
  ]);
  const quads = reviewFor(PATH)!.doc.comments.map((c) => c.anchor.quads![0]!.x1);
  expect(quads).toEqual([72, 72, 72, 1]);
  // Only the one on the turned page was looked for.
  expect(vi.mocked(engine.placeAnchors).mock.calls.map(([, a]) => a.length)).toEqual([1]);
});

it('does not put a comment on a copy of its words on another page', async () => {
  const tab = openTab();
  ensureLoaded(PATH);
  await settled();
  addComment(PATH, commentAt('c', 2, 'words'));
  tab.documentStore.apply({
    type: 'rotate',
    pageId: tab.documentStore.state.pages[2]!.id,
    delta: 90,
  });
  place = (a) => ({ ...a, page: 0 });
  await saved(tab, 5);
  expect(places()).toEqual([['c', 2, true]]);
});

it('reads the comments before it saves moved pages', async () => {
  const stored = JSON.stringify({ version: 1, summary: '', comments: [commentAt('c', 1, 'w')] });
  setMarkupTransport({
    load: async () => ({ key: 'id-1-1', json: stored, earlier: null, content: null }),
    save: async () => undefined,
  } as never);
  const tab = openTab();
  const pageId = tab.documentStore.state.pages[0]!.id;
  tab.documentStore.apply({ type: 'delete', pageId });
  await saved(tab, 4);
  expect(places()).toEqual([['c', 0, false]]);
});
