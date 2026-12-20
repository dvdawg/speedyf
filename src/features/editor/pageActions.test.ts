/** A document replaced behind a file dialog: nothing is done to the new one,
 * and the status bar says so. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const openDialog = vi.fn<() => Promise<string | null>>();
const saveDialog = vi.fn<() => Promise<string | null>>();
vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: () => openDialog(),
  save: () => saveDialog(),
}));
vi.mock('../../stores/modalStore', () => ({
  askText: async () => '1',
  askPassword: vi.fn(),
  showError: vi.fn(),
}));

import { engine } from '../../lib/transport/engine';
import { dismissStatus, statusMessage } from '../../stores/statusMessage';
import { createTab, type TabRecord } from '../../stores/tabsStore';
import { extractPages, insertPagesFromFile } from './pageActions';

const meta = (docId: number) => ({
  docId,
  path: '/tmp/draft.pdf',
  name: 'draft.pdf',
  pageCount: 1,
  sizes: [[612, 792, 0, 0, 0]] as [number, number, number, number, number][],
  estimatedSize: [612, 792] as [number, number],
});

let tab: TabRecord;
/** The dialog answers once the document has been reloaded behind it. */
const reloaded = async () => {
  tab.documentStore.initFromMeta(meta(2));
  return '/tmp/other.pdf';
};

beforeEach(() => {
  tab = createTab();
  tab.documentStore.initFromMeta(meta(1));
});
afterEach(() => {
  tab.citationStore.dispose();
  dismissStatus();
  vi.restoreAllMocks();
});

it('says so when pages were to be extracted', async () => {
  const save = vi.spyOn(engine, 'saveDocument');
  saveDialog.mockImplementation(reloaded);
  await extractPages(tab);
  expect(save).not.toHaveBeenCalled();
  expect(statusMessage()?.text).toBe('The document was reloaded meanwhile; try again');
});

it('says so when pages were to be inserted', async () => {
  vi.spyOn(engine, 'open').mockResolvedValue(meta(9));
  const close = vi.spyOn(engine, 'close').mockResolvedValue();
  openDialog.mockImplementation(reloaded);
  await insertPagesFromFile(tab, 0);
  expect(close).toHaveBeenCalledWith(9);
  expect(tab.documentStore.state.pages).toHaveLength(1);
  expect(statusMessage()?.text).toBe('The document was reloaded meanwhile; try again');
});
