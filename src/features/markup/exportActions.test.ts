// @vitest-environment happy-dom
/** Exporting a review names the document it was laid out for, so that the
 * engine can refuse a file that is another version by now. */
import { beforeEach, expect, it, vi } from 'vitest';

const flashStatus = vi.fn();
const exportPdf = vi.fn();
const doc = { docId: 7, name: 'draft.pdf', pages: [] };
const review = { version: 1, summary: 'Good.', comments: [] };

vi.mock('@tauri-apps/plugin-dialog', () => ({ save: async () => '/papers/out.pdf' }));
vi.mock('../../stores/tabsStore', () => ({
  activeTab: () => ({ documentStore: { state: doc } }),
}));
vi.mock('../../stores/statusMessage', () => ({
  flashStatus: (...args: unknown[]) => flashStatus(...args),
}));
vi.mock('../document/tabsController', () => ({ openInNewTabOrFocus: vi.fn() }));
vi.mock('../extensions/readerContext', () => ({ readerItem: () => null }));
vi.mock('./mathHtml', () => ({ loadMath: async () => {}, mathRenderer: () => null }));
vi.mock('./exportBuild', () => ({
  DEFAULT_MARGIN_PT: 180,
  buildExportRequest: async (input: { source: string; dest: string }) => {
    doc.docId = 8; // reloaded while it is laid out
    return { source: input.source, dest: input.dest, marginPt: 180, marks: [], sheets: [] };
  },
}));
vi.mock('./markupStore', () => ({
  activePath: () => '/papers/draft.pdf',
  citeIndex: () => ({ byKey: new Map() }),
  ensureLoaded: vi.fn(),
  entriesOf: () => [],
  flushSaves: async () => {},
  reviewFor: () => ({ status: 'ready', doc: review }),
  settleLabelSources: async () => {},
}));

const { exportMarkupPdf, setExportDeps } = await import('./exportActions');

beforeEach(() => {
  vi.clearAllMocks();
  doc.docId = 7;
  setExportDeps({ transport: { load: vi.fn(), save: vi.fn(), exportPdf } });
});

it('names the document that was laid out', async () => {
  exportPdf.mockResolvedValue({ path: '/papers/out.pdf', pages: 1, links: 0 });
  expect(await exportMarkupPdf()).toBe('/papers/out.pdf');
  expect(exportPdf.mock.calls[0]![0]).toMatchObject({ source: '/papers/draft.pdf', docId: 7 });
});

it('says why the engine refused', async () => {
  exportPdf.mockRejectedValue({ code: 'changed', message: 'the file changed on disk' });
  expect(await exportMarkupPdf()).toBeNull();
  expect(flashStatus).toHaveBeenLastCalledWith(
    'Could not export the review: the file changed on disk'
  );
});
