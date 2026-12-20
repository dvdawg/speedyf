/** Saving a file that another program rewrote while it was open: the engine
 * refuses, and the user chooses between the new version and their edits. */
import { afterEach, expect, it, vi } from 'vitest';

const askConfirm = vi.fn<(message: string, label?: string, options?: object) => Promise<boolean>>();
const askPassword = vi.fn<(message: string) => Promise<string | null>>();
const showError = vi.fn<(message: string) => void>();
vi.mock('../../stores/modalStore', () => ({
  askConfirm: (message: string, label?: string, options?: object) =>
    askConfirm(message, label, options),
  askPassword: (message: string) => askPassword(message),
  askUnsaved: vi.fn(),
  showError: (message: string) => showError(message),
}));
const saveDialog = vi.fn<() => Promise<string | null>>();
vi.mock('@tauri-apps/plugin-dialog', () => ({ save: () => saveDialog() }));

import { engine } from '../../lib/transport/engine';
import type { TabRecord } from '../../stores/tabsStore';
import { createDocumentStore } from './documentStore';
import { saveDocument } from './controller';
import { recentStore } from '../../stores/recentStore';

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

function draftTab() {
  const documentStore = createDocumentStore();
  documentStore.initFromMeta(meta(3, 5));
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
  for (const mock of [askConfirm, askPassword, showError, saveDialog]) mock.mockReset();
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
