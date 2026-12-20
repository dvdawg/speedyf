/** Page assembly on a tab: operations on the selected pages, inserting the
 * pages of another PDF, and extracting pages to a new one. The edit plans
 * themselves are built in document/pageOps.ts; this module adds the dialogs,
 * the engine, and what the status bar says. */
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import { engine, isEngineError } from '../../lib/transport/engine';
import { askPassword, askText, showError } from '../../stores/modalStore';
import { flashStatus } from '../../stores/statusMessage';
import type { TabRecord } from '../../stores/tabsStore';
import type { DocMeta, PageId } from '../../types/model';
import type { EditOp } from '../document/documentStore';
import { deniedReason } from '../protect/permissions';
import { withFormDisplay } from '../forms/formBehaviour';
import {
  deleteOps,
  duplicateOps,
  extractPlan,
  formatPageRange,
  moveOps,
  parsePageRange,
  rotateOps,
  sourceEntries,
} from '../document/pageOps';
import {
  pageSelectionOf,
  selectedIndices,
  showsSelection,
  targetsFor,
} from '../outline/pageSelection';

/** A live reload can replace the document behind a file dialog. */
const REPLACED = 'The document was reloaded meanwhile; try again';

/** Engine page-size requests are capped at this many pages each. */
const SIZE_BATCH = 256;

const pageIds = (tab: TabRecord) => tab.documentStore.state.pages.map((p) => p.id);

/** The pages a page command acts on: those selected in the sidebar when
 * there are several, else the one at `index` (by default the current page),
 * or the selection if `index` is part of it. */
export function pageTargets(tab: TabRecord, index?: number): PageId[] {
  const ids = pageIds(tab);
  const [selection] = pageSelectionOf(tab);
  if (index !== undefined) return targetsFor(selection(), ids, index);
  const picked = selectedIndices(selection(), ids);
  if (picked.length > 1) return picked.map((i) => ids[i]!);
  const current = Math.min(tab.viewport.state.currentPage, ids.length - 1);
  return current >= 0 ? [ids[current]!] : [];
}

const plural = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n} ${one}s`);

/** One undo step: the edit itself when there is one, else a batch. */
function applyAll(tab: TabRecord, ops: EditOp[]): void {
  if (ops.length === 0) return;
  tab.documentStore.apply(ops.length === 1 ? ops[0]! : { type: 'batch', ops });
}

export function rotatePages(tab: TabRecord, ids: readonly PageId[], delta: 90 | 270): void {
  applyAll(tab, rotateOps(ids, delta));
}

export function duplicatePages(tab: TabRecord, ids: readonly PageId[]): void {
  applyAll(tab, duplicateOps(ids));
}

/** Whether deleting `ids` would leave a page: a document with none is not a
 * document. */
export function canDeletePages(tab: TabRecord, ids: readonly PageId[]): boolean {
  const total = tab.documentStore.state.pages.length;
  return ids.length > 0 && new Set(ids).size < total;
}

export function deletePages(tab: TabRecord, ids: readonly PageId[]): void {
  if (ids.length === 0) return;
  if (!canDeletePages(tab, ids)) {
    flashStatus('A document needs at least one page');
    return;
  }
  applyAll(tab, deleteOps(ids));
  const [selection, setSelection] = pageSelectionOf(tab);
  const gone = new Set(ids);
  const kept = [...selection().ids].filter((id) => !gone.has(id));
  setSelection({ ids: new Set(kept), anchor: kept[0] ?? null });
}

/** Move `ids` (kept in document order) to the insertion index `to`. */
export function movePages(tab: TabRecord, ids: readonly PageId[], to: number): void {
  applyAll(tab, moveOps(pageIds(tab), new Set(ids), to));
}

/** Whether moving `ids` to `to` would change the order at all. */
export function movesPages(tab: TabRecord, ids: readonly PageId[], to: number): boolean {
  return moveOps(pageIds(tab), new Set(ids), to).length > 0;
}

/** Open the PDF at `path` for its pages, asking for its password when it has
 * one. Null when cancelled or unreadable (said so). */
async function openSource(path: string): Promise<DocMeta | null> {
  let password: string | undefined;
  for (;;) {
    try {
      return await engine.open(path, password);
    } catch (e) {
      if (isEngineError(e) && e.code === 'password') {
        const entered = await askPassword(
          password === undefined
            ? 'The PDF to insert is password-protected. Enter the password to open it.'
            : 'Incorrect password. Try again.'
        );
        if (entered === null) return null;
        password = entered;
        continue;
      }
      showError(isEngineError(e) ? e.message : `Could not open ${path}: ${String(e)}`);
      return null;
    }
  }
}

/** Insert every page of another PDF before page index `at` (the page count
 * appends). Without `path`, asks for the file. The pages are an edit like
 * any other: undone, rotated, moved, deleted and saved with the rest. */
export async function insertPagesFromFile(
  tab: TabRecord,
  at: number,
  path?: string
): Promise<void> {
  const store = tab.documentStore;
  const state = store.state;
  if (!state.loaded) return;
  const denied = deniedReason(state.protection, 'assemble');
  if (denied) {
    flashStatus(denied);
    return;
  }
  const docId = state.docId;
  const file =
    path ??
    (await openDialog({
      multiple: false,
      filters: [{ name: 'PDF documents', extensions: ['pdf'] }],
    }));
  if (typeof file !== 'string') return;
  const meta = await openSource(file);
  if (!meta) return;
  const abandon = () => void engine.close(meta.docId).catch(() => undefined);
  const sizes = [...meta.sizes];
  try {
    for (let from = sizes.length; from < meta.pageCount; from += SIZE_BATCH) {
      const batch = await engine.requestPageSizes(meta.docId, from, SIZE_BATCH);
      sizes.push(...batch.sizes);
    }
  } catch (e) {
    abandon();
    showError(`Could not read the pages of ${meta.name}: ${String(e)}`);
    return;
  }
  // The document may have been closed or replaced while the file was read.
  if (!state.loaded || state.docId !== docId) {
    abandon();
    flashStatus(REPLACED);
    return;
  }
  const index = Math.max(0, Math.min(at, state.pages.length));
  store.addSource({ docId: meta.docId, path: file, name: meta.name, pageCount: meta.pageCount });
  store.apply({
    type: 'insertPages',
    index,
    pages: sourceEntries(meta.docId, sizes.slice(0, meta.pageCount)),
  });
  // Refused (the store has already said why and let the source go).
  if (!state.sources[String(meta.docId)]) return;
  const inserted = state.pages.slice(index, index + meta.pageCount).map((p) => p.id);
  const [, setSelection] = pageSelectionOf(tab);
  setSelection({ ids: new Set(inserted), anchor: inserted[0] ?? null });
  tab.viewport.requestScrollToPage(index);
  flashStatus(`Inserted ${plural(meta.pageCount, 'page')} from ${meta.name}`);
}

function folderOf(path: string | null): string {
  if (!path) return '';
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  return cut >= 0 ? path.slice(0, cut + 1) : '';
}

function stemOf(name: string): string {
  return name.replace(/\.pdf$/i, '') || 'document';
}

/** The pages Extract Pages... takes: the selection when one shows, else the
 * ones typed into the page range prompt. Null when cancelled. */
async function pagesToExtract(tab: TabRecord): Promise<number[] | null> {
  const state = tab.documentStore.state;
  const [selection] = pageSelectionOf(tab);
  const picked = selectedIndices(selection(), pageIds(tab));
  if (picked.length > 0 && showsSelection(selection(), tab.viewport.state.editMode)) {
    return picked;
  }
  let message = `Pages to save as a new PDF, from 1 to ${state.pages.length}.`;
  let value = String(Math.min(tab.viewport.state.currentPage, state.pages.length - 1) + 1);
  for (;;) {
    const typed = await askText(message, {
      title: 'Extract Pages',
      fieldLabel: 'Pages',
      value,
      confirmLabel: 'Extract...',
    });
    if (typed === null) return null;
    const parsed = parsePageRange(typed, state.pages.length);
    if ('pages' in parsed) return parsed.pages;
    message = parsed.error;
    value = typed;
  }
}

/** Save some of the pages, with every edit made to them, as a new PDF, and
 * offer to open it. The document itself is left as it is. */
export async function extractPages(tab: TabRecord): Promise<void> {
  const store = tab.documentStore;
  const state = store.state;
  if (!state.loaded || state.saving) return;
  const denied = deniedReason(state.protection, 'assemble');
  if (denied) {
    flashStatus(denied);
    return;
  }
  const docId = state.docId;
  const indices = await pagesToExtract(tab);
  if (!indices || indices.length === 0) return;
  if (state.docId !== docId) {
    flashStatus(REPLACED);
    return;
  }
  const range = formatPageRange(indices);
  const picked = await saveDialog({
    defaultPath: `${folderOf(state.path)}${stemOf(state.name)} (${indices.length === 1 ? 'page' : 'pages'} ${range}).pdf`,
    filters: [{ name: 'PDF documents', extensions: ['pdf'] }],
  });
  if (!picked) return;
  if (!state.loaded || state.docId !== docId) {
    flashStatus(REPLACED);
    return;
  }
  const dest = picked.toLowerCase().endsWith('.pdf') ? picked : `${picked}.pdf`;
  if (dest === state.path) {
    showError('Choose a new name for the extracted pages. The document itself stays as it is.');
    return;
  }
  try {
    const plan = extractPlan(await withFormDisplay(docId, store.buildEditPlan()), indices);
    // A new file of some of the pages: a signed original is never touched,
    // so the copy may break what it carries of its signatures.
    await engine.saveDocument(docId, plan, dest, undefined, true);
  } catch (e) {
    showError(
      isEngineError(e)
        ? `Could not extract the pages: ${e.message}`
        : `Could not extract the pages: ${String(e)}`
    );
    return;
  }
  const name = dest.slice(Math.max(dest.lastIndexOf('/'), dest.lastIndexOf('\\')) + 1);
  flashStatus(`Saved ${plural(indices.length, 'page')} to ${name}`, {
    action: {
      label: 'Open',
      run: () => {
        // Loaded on demand: the tab controller imports most of the app.
        void import('../document/tabsController').then(({ openInNewTabOrFocus }) =>
          openInNewTabOrFocus(dest)
        );
      },
    },
  });
}
