/** Saving a file that another program rewrote while it was open: the engine
 * refuses, and the user chooses between the new version and their edits. */
import { afterEach, expect, it, vi } from 'vitest';

const askConfirm = vi.fn<(message: string, label?: string, options?: object) => Promise<boolean>>();
const askUnsaved =
  vi.fn<(message: string, labels?: object) => Promise<'save' | 'discard' | 'cancel'>>();
const askPassword = vi.fn<(message: string) => Promise<string | null>>();
const showError = vi.fn<(message: string) => void>();
vi.mock('../../stores/modalStore', () => ({
  askConfirm: (message: string, label?: string, options?: object) =>
    askConfirm(message, label, options),
  askPassword: (message: string) => askPassword(message),
  askUnsaved: (message: string, labels?: object) => askUnsaved(message, labels),
  showError: (message: string) => showError(message),
}));
const saveDialog = vi.fn<(options?: { defaultPath?: string }) => Promise<string | null>>();
vi.mock('@tauri-apps/plugin-dialog', () => ({
  save: (options?: { defaultPath?: string }) => saveDialog(options),
}));

import { engine } from '../../lib/transport/engine';
import type { TabRecord } from '../../stores/tabsStore';
import { createDocumentStore } from './documentStore';
import { saveDocument } from './controller';
import { recentStore } from '../../stores/recentStore';
import { statusMessage } from '../../stores/statusMessage';

const meta = (docId: number, pageCount: number) => ({
  docId,
  path: '/tmp/draft.pdf',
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

function draftTab(held = false) {
  const documentStore = createDocumentStore();
  documentStore.initFromMeta({ ...meta(3, 5), held });
  documentStore.apply({ type: 'setForm', field: 'a', value: 'mine' });
  const requestScrollToPage = vi.fn();
  const tab = {
    documentStore,
    viewport: { state: { currentPage: 4 }, requestScrollToPage },
    searchStore: { resetForDocument: vi.fn() },
    citationStore: { syncDocument: vi.fn() },
    structureStore: { syncDocument: vi.fn() },
  } as unknown as TabRecord;
  vi.spyOn(engine, 'saveDocument').mockRejectedValue({ code: 'changed', message: 'changed' });
  vi.spyOn(engine, 'getAnnotations').mockResolvedValue([]);
  vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(recentStore, 'recordOpen').mockImplementation(() => {});
  saveDialog.mockResolvedValue('/tmp/elsewhere.pdf');
  return { tab, requestScrollToPage };
}

afterEach(() => {
  vi.restoreAllMocks();
  for (const mock of [askConfirm, askUnsaved, askPassword, showError, saveDialog]) mock.mockReset();
});

it('keeps the edits on screen when the reload is declined', async () => {
  const { tab } = draftTab();
  const open = vi.spyOn(engine, 'open');
  askConfirm.mockResolvedValue(false);

  expect(await saveDocument(tab, true)).toBe(false);
  expect(askConfirm.mock.calls[0]![0]).toContain('changed by another program');
  expect(askConfirm.mock.calls[0]![2]).toEqual({ destructive: true });
  expect(open).not.toHaveBeenCalled();
  expect(tab.documentStore.state.docId).toBe(3);
  expect(tab.documentStore.state.saving).toBe(false);
  expect(showError).not.toHaveBeenCalled();
});

it('reloads the original, not the save target, and stays near the page', async () => {
  const { tab, requestScrollToPage } = draftTab();
  const open = vi.spyOn(engine, 'open').mockResolvedValue(meta(9, 2));
  askConfirm.mockResolvedValue(true);

  // Not a save: whoever asked for one (closing the tab) must not go on.
  expect(await saveDocument(tab, true)).toBe(false);
  expect(open).toHaveBeenCalledWith('/tmp/draft.pdf', undefined);
  expect(tab.documentStore.state.docId).toBe(9);
  expect(tab.documentStore.state.saving).toBe(false);
  expect(requestScrollToPage).toHaveBeenCalledWith(1, undefined, { replaced: true });
});

it('asks for the password of a protected file, and keeps the old view if none is given', async () => {
  const { tab } = draftTab();
  vi.spyOn(engine, 'open').mockRejectedValue({ code: 'password', message: 'protected' });
  askConfirm.mockResolvedValue(true);
  askPassword.mockResolvedValueOnce('wrong').mockResolvedValueOnce(null);

  expect(await saveDocument(tab, true)).toBe(false);
  expect(askPassword).toHaveBeenCalledTimes(2);
  expect(tab.documentStore.state.docId).toBe(3);
  expect(showError).not.toHaveBeenCalled();
});

it('saves the edits to a copy from the version it still holds', async () => {
  const { tab } = draftTab(true);
  vi.mocked(engine.saveDocument)
    .mockReset()
    .mockRejectedValueOnce({ code: 'changed', message: 'changed' })
    .mockResolvedValue({ reopenPassword: null } as never);
  vi.spyOn(engine, 'open').mockResolvedValue({ ...meta(9, 5), path: '/tmp/mine.pdf' });
  askUnsaved.mockResolvedValue('save');
  saveDialog.mockResolvedValue('/tmp/mine.pdf');

  expect(await saveDocument(tab, false)).toBe(true);
  expect(askUnsaved.mock.calls[0]![0]).toContain('changed by another program');
  expect(askUnsaved.mock.calls[0]![1]).toEqual({
    save: 'Save a Copy...',
    discard: 'Discard Edits and Reload',
  });
  expect(saveDialog.mock.calls[0]![0]!.defaultPath).toBe('/tmp/draft copy.pdf');
  const [docId, plan, dest] = vi.mocked(engine.saveDocument).mock.calls[1]!;
  expect([docId, dest]).toEqual([3, '/tmp/mine.pdf']);
  expect(plan.form).toEqual([['a', 'mine']]);
  expect(tab.documentStore.state.path).toBe('/tmp/mine.pdf');
});

it('never saves the copy over the new version, and keeps the edits', async () => {
  const { tab } = draftTab(true);
  askUnsaved.mockResolvedValue('save');
  saveDialog.mockResolvedValue('/tmp/draft.pdf');
  expect(await saveDocument(tab, false)).toBe(false);
  expect(engine.saveDocument).toHaveBeenCalledOnce();
  expect(showError.mock.calls[0]![0]).toContain('Choose a new name');
  expect(tab.documentStore.state).toMatchObject({ docId: 3, dirty: true, saving: false });
});

it('says so when the document was reloaded behind the save dialog', async () => {
  const { tab } = draftTab();
  saveDialog.mockImplementation(async () => {
    tab.documentStore.initFromMeta(meta(4, 5));
    return '/tmp/elsewhere.pdf';
  });
  expect(await saveDocument(tab, true)).toBe(false);
  expect(engine.saveDocument).not.toHaveBeenCalled();
  expect(statusMessage()?.text).toContain('nothing was saved');
});
