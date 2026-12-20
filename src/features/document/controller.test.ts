import { expect, it, vi } from 'vitest';
import { engine } from '../../lib/transport/engine';
import { recentStore } from '../../stores/recentStore';
import {
  addTab,
  createTab,
  removeTab,
  setActiveId,
  tabsStore,
  type TabRecord,
} from '../../stores/tabsStore';
import { statusMessage } from '../../stores/statusMessage';
import { createDocumentStore } from './documentStore';
import { reloadTabFromDisk, saveDocument } from './controller';

it('restores editable text and its formatting immediately after saving', async () => {
  vi.spyOn(engine, 'open').mockResolvedValue({
    docId: 2,
    path: '/tmp/styled.pdf',
    name: 'styled.pdf',
    pageCount: 1,
    sizes: [[612, 792, 0, 0, 0]],
    estimatedSize: [612, 792],
  });
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([
    {
      src: 0,
      annots: [
        {
          index: 0,
          kind: 'textbox',
          rect: { x: 30, y: 40, w: 150, h: 40 },
          color: '#2255aa',
          opacity: 1,
          text: 'Saved text',
          fontSizePt: 24,
          fontFamily: 'Times-Roman',
          bold: true,
          italic: true,
          underline: true,
          strokeWidth: null,
          quads: null,
          strokes: null,
        },
      ],
    },
  ]);
  vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(engine, 'bumpGeneration').mockResolvedValue(1);
  vi.spyOn(engine, 'startIndexing').mockResolvedValue();
  vi.spyOn(engine, 'setActiveDocument').mockResolvedValue();
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  const documentStore = createDocumentStore();
  const tab = {
    documentStore,
    searchStore: { resetForDocument: vi.fn() },
    citationStore: { syncDocument: vi.fn() },
    structureStore: { syncDocument: vi.fn() },
  } as unknown as TabRecord;
  try {
    await reloadTabFromDisk(tab, '/tmp/styled.pdf');
    const page = documentStore.state.pages[0]!;
    await vi.waitFor(() => expect(documentStore.state.annotations[page.id]).toHaveLength(1));
    expect(documentStore.state.annotations[page.id]?.[0]).toMatchObject({
      pageId: page.id,
      text: 'Saved text',
      fontFamily: 'Times-Roman',
      fontSizePt: 24,
      bold: true,
      italic: true,
      underline: true,
    });
    expect(documentStore.state.dirty).toBe(false);
    expect(documentStore.buildEditPlan().pages[0]!.texts).toEqual([]);
  } finally {
    vi.restoreAllMocks();
  }
});

it('indexes the reopened document and keeps it the engine active one', async () => {
  vi.spyOn(engine, 'open').mockResolvedValue({
    docId: 7,
    path: '/tmp/a.pdf',
    name: 'a.pdf',
    pageCount: 1,
    sizes: [[612, 792, 0, 0, 0]],
    estimatedSize: [612, 792],
  });
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([]);
  vi.spyOn(engine, 'close').mockResolvedValue();
  const startIndexing = vi.spyOn(engine, 'startIndexing').mockResolvedValue();
  const setActive = vi.spyOn(engine, 'setActiveDocument').mockResolvedValue();
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  const tab = createTab();
  addTab(tab);
  setActiveId(tab.id);
  try {
    await reloadTabFromDisk(tab, '/tmp/a.pdf');
    expect(startIndexing).toHaveBeenCalledWith(7);
    expect(setActive).toHaveBeenCalledWith(7);
  } finally {
    tab.citationStore.dispose();
    removeTab(tab.id);
    setActiveId(null);
    vi.restoreAllMocks();
  }
});

const paper = (docId: number) => ({
  docId,
  path: '/tmp/a.pdf',
  name: 'a.pdf',
  pageCount: 1,
  sizes: [[612, 792, 0, 0, 0]] as [number, number, number, number, number][],
  estimatedSize: [612, 792] as [number, number],
});

/** A tab with an unsaved edit, and a save that waits to be let through. */
function savingTab() {
  vi.spyOn(engine, 'open').mockResolvedValue(paper(8));
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([]);
  vi.spyOn(engine, 'startIndexing').mockResolvedValue();
  vi.spyOn(engine, 'setActiveDocument').mockResolvedValue();
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  const close = vi.spyOn(engine, 'close').mockResolvedValue();
  let finish!: (failed?: boolean) => void;
  const save = vi.spyOn(engine, 'saveDocument').mockImplementation(
    () =>
      new Promise((resolve, reject) => {
        finish = (failed) =>
          failed ? reject(new Error('disk full')) : resolve({ reopenPassword: null } as never);
      })
  );
  const record = createTab();
  record.documentStore.initFromMeta(paper(7));
  record.documentStore.apply({ type: 'setForm', field: 'a', value: 'before' });
  addTab(record);
  setActiveId(record.id);
  const tab = tabsStore.state.tabs.find((t) => t.id === record.id)!;
  const end = () => {
    tab.citationStore.dispose();
    removeTab(tab.id);
    setActiveId(null);
    vi.restoreAllMocks();
  };
  return { tab, close, save, finish: (failed?: boolean) => finish(failed), end };
}

it('takes no edit while saving, says so, and takes them again if the save fails', async () => {
  const { tab, save, finish, end } = savingTab();
  try {
    const store = tab.documentStore;
    const saving = saveDocument(tab, false);
    await vi.waitFor(() => expect(save).toHaveBeenCalled());
    store.apply({ type: 'setForm', field: 'b', value: 'during' });
    expect(store.undo()).toBe(false);
    expect(store.state.formEdits).toEqual({ a: 'before' });
    expect(statusMessage()?.text).toContain('Saving the document');
    finish(true);
    expect(await saving).toBe(false);
    store.apply({ type: 'setForm', field: 'b', value: 'after' });
    expect(store.state.formEdits).toEqual({ a: 'before', b: 'after' });
    expect(store.state.dirty).toBe(true);
  } finally {
    end();
  }
});

it('lets the saved file go when its tab was closed during the save', async () => {
  const { tab, close, save, finish, end } = savingTab();
  try {
    const saving = saveDocument(tab, false);
    await vi.waitFor(() => expect(save).toHaveBeenCalled());
    removeTab(tab.id);
    finish();
    expect(await saving).toBe(true);
    expect(close).toHaveBeenCalledExactlyOnceWith(8);
  } finally {
    end();
  }
});

it('makes a tab ready again only once the reopened document is read', async () => {
  const { tab, end } = savingTab();
  try {
    let give!: () => void;
    vi.mocked(engine.getAnnotations).mockReturnValue(
      new Promise((resolve) => (give = () => resolve([])))
    );
    await reloadTabFromDisk(tab, '/tmp/a.pdf');
    let ready = false;
    expect(tab.ready).toBeDefined();
    void tab.ready!.then(() => (ready = true));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(ready).toBe(false);
    give();
    await tab.ready;
  } finally {
    end();
  }
});
