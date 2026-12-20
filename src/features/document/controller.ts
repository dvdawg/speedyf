/** Open / save / close orchestration for the active tab. Owns every native
 * file dialog and the post-save reload, keeping components free of workflow
 * logic. Multi-tab lifecycle (new tab / dedup-focus / close) lives in
 * tabsController.ts — this module only ever acts on the currently active
 * tab's own stores. */
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { engine, isEngineError } from '../../lib/transport/engine';
import { activeTab, setTabReady, tabRemoved, type TabRecord } from '../../stores/tabsStore';
import { askConfirm, askPassword, askUnsaved, showError } from '../../stores/modalStore';
import { recentStore } from '../../stores/recentStore';
import { flashStatus } from '../../stores/statusMessage';
import type { Annotation, DocMeta, MarkKind } from '../../types/model';
import { clearSignatures } from '../signatures/signatureStore';
import { withFormDisplay } from '../forms/formBehaviour';
import { forgetOcr, searchableCopyName } from '../ocr/ocrStore';

const SIZE_BATCH = 128;

export async function hydrateSizes(tab: TabRecord, pageCount: number) {
  const docId = tab.documentStore.state.docId;
  for (let from = 64; from < pageCount; from += SIZE_BATCH) {
    if (tab.documentStore.state.docId !== docId) return; // doc changed — stop
    try {
      const res = await engine.requestPageSizes(docId, from, SIZE_BATCH);
      if (tab.documentStore.state.docId !== docId) return;
      tab.documentStore.updateSizes(res.from, res.sizes);
    } catch {
      return; // doc closed mid-flight
    }
  }
}

/** Adopt the annotations already in the file, so they can be selected, moved
 * and deleted instead of being pixels the renderer happens to draw.
 *
 * Best effort: a document whose annotations cannot be read still opens and
 * still shows them, because PDFium draws them either way — they simply stay
 * uneditable, which is exactly how every document behaved before this existed.
 *
 * The engine hides whatever it hands over in its own render document, so the
 * page images have to be refetched or each annotation would appear twice: once
 * drawn into the raster, once by the editor on top of it. */
export async function hydrateAnnotations(tab: TabRecord, docId: number) {
  let pages;
  try {
    pages = await engine.getAnnotations(docId);
  } catch {
    return;
  }
  if (tab.documentStore.state.docId !== docId || pages.length === 0) return;

  tab.documentStore.hydrateAnnotations(
    pages.map((page) => ({
      src: page.src,
      annots: page.annots.map((a) => ({
        id: '', // replaced by the store, which owns id generation
        pageId: '',
        kind: a.kind as Annotation['kind'],
        rect: a.rect,
        color: a.color,
        opacity: a.opacity,
        srcAnnotIndex: a.index,
        ...(a.strokeWidth !== null ? { strokeWidth: a.strokeWidth } : {}),
        ...(a.quads !== null ? { quads: a.quads } : {}),
        ...(a.strokes !== null ? { strokes: a.strokes } : {}),
        ...(a.text !== null ? { text: a.text } : {}),
        ...(a.fontSizePt !== null ? { fontSizePt: a.fontSizePt } : {}),
        ...(a.signature ? { signature: a.signature } : {}),
        ...(a.mark ? { mark: a.mark as MarkKind } : {}),
        ...(a.combCells ? { combCells: a.combCells } : {}),
        fontFamily: a.fontFamily,
        bold: a.bold,
        italic: a.italic,
        underline: a.underline,
      })),
    }))
  );

  try {
    tab.documentStore.setGeneration(await engine.bumpGeneration(docId));
  } catch {
    // The annotations are editable regardless; the raster just catches up on
    // the next reason to re-render.
  }
}

/** Returns false when the user cancels. */
export async function guardUnsaved(tab: TabRecord): Promise<boolean> {
  if (!tab.documentStore.state.loaded || !tab.documentStore.state.dirty) return true;
  const choice = await askUnsaved(
    `"${tab.documentStore.state.name}" has unsaved changes. Save them before continuing?`
  );
  if (choice === 'cancel') return false;
  if (choice === 'save') return saveDocument(tab, false);
  return true; // discard
}

/** A field being typed in commits its value when it is left. */
function commitTyping(): void {
  if (typeof HTMLElement === 'undefined') return;
  const typing = document.activeElement;
  const field = 'input, textarea, select, [contenteditable]';
  if (
    typing instanceof HTMLElement &&
    typing.matches(field) &&
    typing.closest('.app-main, .form-panel')
  ) {
    typing.blur();
  }
}

/** The pages, when the keys go to them: they are out of reach during a save,
 * and the arrow keys are to scroll again after it. */
function pagesInUse(): HTMLElement | null {
  if (typeof document === 'undefined') return null;
  return document.activeElement?.closest<HTMLElement>('.viewer') ?? null;
}

/** Save (or Save As). Returns true on success.
 *
 * `breakSignatures` is the confirmed "Save a copy" of a signed document whose
 * edits cannot be appended to it: always to a new file, never over the signed
 * original.
 *
 * `recognizedText` is "Save with Recognized Text": the OCR'd pages' text
 * written in as invisible text, so other apps can search and select it.
 * Always through the save dialog; picking the document's own file replaces
 * it the way Save does (a signed one only ever goes to a copy).
 *
 * `changedCopy` is "Save a Copy..." of a document whose file something else
 * has rewritten: always to a new file. */
export async function saveDocument(
  tab: TabRecord,
  saveAs: boolean,
  opts: { breakSignatures?: boolean; recognizedText?: boolean; changedCopy?: boolean } = {}
): Promise<boolean> {
  const breakSignatures = opts.breakSignatures ?? false;
  const recognizedText = opts.recognizedText ?? false;
  const changedCopy = opts.changedCopy ?? false;
  const state = tab.documentStore.state;
  if (!state.loaded || state.saving) return false;
  const inUse = pagesInUse();
  commitTyping();
  if (!saveAs && !state.dirty) return true;
  if (state.pages.length > 65_535) {
    showError(
      `This document currently has ${state.pages.length.toLocaleString()} pages. ` +
        'PDF output is limited to 65,535 pages; delete pages below that limit before saving.'
    );
    return false;
  }
  const docId = state.docId;

  let dest = state.path;
  if (saveAs || !dest || breakSignatures) {
    const picked = await saveDialog({
      defaultPath: recognizedText
        ? searchableCopyName(state.path ?? state.name ?? 'document.pdf')
        : changedCopy
          ? (state.path ?? state.name).replace(/(\.pdf)?$/i, ' copy.pdf')
          : (state.path ?? state.name ?? 'document.pdf'),
      filters: [{ name: 'PDF documents', extensions: ['pdf'] }],
    });
    if (!picked) return false;
    if (!state.loaded || state.docId !== docId) {
      flashStatus('The document was reloaded meanwhile, so nothing was saved; try again');
      return false;
    }
    dest = picked.toLowerCase().endsWith('.pdf') ? picked : `${picked}.pdf`;
    if (breakSignatures && dest === state.path) {
      showError(
        'Choose a new name for the copy. The signed original stays as it is, so its signatures remain valid.'
      );
      return false;
    }
    if (changedCopy && dest === state.path) {
      showError('Choose a new name for the copy. The new version of the file stays as it is.');
      return false;
    }
  }

  // The comments are moved with the pages, so they must have been read.
  await readReview(state.path);
  commitTyping();
  if (!state.loaded || state.docId !== docId || state.saving) return false;
  tab.documentStore.setSaving(true);
  const rememberPage = tab.viewport.state.currentPage;
  const settle = () => {
    if (tab.documentStore.state.docId === docId) tab.documentStore.setSaving(false);
    if (inUse?.isConnected && document.activeElement === document.body) {
      inUse.focus({ preventScroll: true });
    }
  };
  let saved: Awaited<ReturnType<typeof engine.saveDocument>>;
  try {
    const plan = await withFormDisplay(docId, tab.documentStore.buildEditPlan());
    saved = await engine.saveDocument(
      docId,
      plan,
      dest,
      state.protectChange ?? undefined,
      breakSignatures,
      recognizedText
    );
  } catch (e) {
    settle();
    if (isEngineError(e) && e.code === 'signed' && !breakSignatures) {
      return offerSignedCopy(tab, recognizedText);
    }
    if (isEngineError(e) && e.code === 'changed') {
      return offerReload(tab, recognizedText);
    }
    showError(
      isEngineError(e)
        ? `Save failed: ${e.message}. The original file was not modified.`
        : `Save failed: ${String(e)}`
    );
    return false;
  }
  // A discard/open can replace the active document while the native save
  // is running. The file was saved, but its completion must not overwrite
  // the newer session's model or navigation.
  if (!state.loaded || state.docId !== docId) return true;
  tab.documentStore.markSaved();

  // The file is on disk. Reload it so it becomes the new baseline (edits are
  // baked in; undo history restarts clean). A failure here is not a failed
  // save, and must not be reported as one.
  try {
    await reloadTabFromDisk(tab, dest, saved.reopenPassword ?? undefined, true, rememberPage);
  } catch (e) {
    showError(
      `The document was saved to ${dest}, but could not be reopened: ` +
        `${isEngineError(e) ? e.message : String(e)}`
    );
    return true;
  } finally {
    settle();
  }
  return true;
}

/** Something else rewrote the file while it was open here (a recompiled
 * draft, usually). The edits belong to pages that are no longer on disk, so
 * they cannot be saved over it: they go to a copy, or the new version is
 * opened without them, or everything stays as it is. True when they were
 * saved to a copy. */
export async function offerReload(tab: TabRecord, recognizedText = false): Promise<boolean> {
  const { docId, path, name, held } = tab.documentStore.state;
  if (!path) return false;
  const changed =
    `"${name}" was changed by another program after you opened it. Your edits were made on ` +
    'the older version, so nothing was saved. ';
  // Only a version held in memory can still be written out.
  const choice = held
    ? await askUnsaved(
        `${changed}Save a copy with your edits, reload to see the new version and lose them, ` +
          'or cancel to keep them on screen.',
        { save: 'Save a Copy...', discard: 'Discard Edits and Reload' }
      )
    : (await askConfirm(
          `${changed}Reload to see the new version and lose your edits, or cancel to keep them ` +
            'on screen.',
          'Discard Edits and Reload',
          { destructive: true }
        ))
      ? 'discard'
      : 'cancel';
  if (choice === 'cancel' || tab.documentStore.state.docId !== docId) return false;
  if (choice === 'save') return saveDocument(tab, true, { changedCopy: true, recognizedText });
  const page = tab.viewport.state.currentPage;
  let password: string | undefined;
  for (;;) {
    try {
      await reloadTabFromDisk(tab, path, password, false, page);
      return false;
    } catch (e) {
      if (!isEngineError(e) || e.code !== 'password') {
        showError(`Could not reload: ${isEngineError(e) ? e.message : String(e)}`);
        return false;
      }
      const entered = await askPassword(
        password === undefined
          ? 'This PDF is password-protected. Enter the password to reload it.'
          : 'Incorrect password. Try again.'
      );
      if (entered === null) return false;
      password = entered;
    }
  }
}

/** A signed document is only ever appended to. When the edits cannot be
 * (pages deleted, reordered or inserted, or a file that has to be rewritten),
 * the signed original is left alone and the edits can go to a copy instead. */
async function offerSignedCopy(tab: TabRecord, recognizedText = false): Promise<boolean> {
  const copy = await askConfirm(
    'This document is digitally signed. Saving these changes would rewrite the file and ' +
      'break its signatures, so the signed original was left as it is. Save the changes as a ' +
      'copy instead? The signatures in the copy will show as broken.',
    'Save a Copy...'
  );
  if (!copy) return false;
  return saveDocument(tab, true, { breakSignatures: true, recognizedText });
}

/** Readies a tab's comments for the document about to replace its own, and
 * answers with what moves them. Handed in (liveReload.ts), so opening and
 * saving do not depend on the reviewing code. */
export type CarryReview = (
  tab: TabRecord,
  next: DocMeta,
  own: boolean
) => Promise<(() => void) | null>;

let carryReview: CarryReview = async () => null;

export function carryReviewsWith(carry: CarryReview): void {
  carryReview = carry;
}

let flush: (path?: string) => Promise<boolean> = async () => true;

/** Settles once every comment, or those on `path`, are written down, before
 * a tab or window goes. False when some could not be. */
export const flushReviews = (path?: string): Promise<boolean> => flush(path);

export function flushReviewsWith(fn: (path?: string) => Promise<boolean>): void {
  flush = fn;
}

let read: (path: string) => Promise<void> = async () => undefined;

const readReview = async (path: string | null): Promise<void> => {
  if (path) await read(path);
};

export function readReviewsWith(fn: (path: string) => Promise<void>): void {
  read = fn;
}

/** Reopens `dest` from disk into `tab`'s own stores in place, without
 * creating a new tab. Used after Save/Save As, and when a file changed by
 * another program is reloaded: routing either through
 * tabsController.openInNewTabOrFocus would spawn a duplicate tab for the same
 * file.
 *
 * A protected file reopens with `password`, which the save hands back: the
 * one it was opened with, or the new one it was just protected with. */
let tabPathListener: (() => void) | null = null;

/** Called whenever a reload may have changed a tab's path (tabsController
 * publishes the window's tabs from it; it cannot be imported here). */
export function onTabReloaded(listener: () => void): void {
  tabPathListener = listener;
}

export async function reloadTabFromDisk(
  tab: TabRecord,
  dest: string,
  password?: string,
  /** The file on disk is what was on screen, saved. */
  own = true,
  /** The page to come back to, or the last one when there are fewer. */
  page?: number
): Promise<void> {
  const meta = await engine.open(dest, password);
  const carry = tabRemoved(tab) ? null : await carryReview(tab, meta, own);
  if (tabRemoved(tab)) {
    // Closed meanwhile.
    void engine.close(meta.docId);
    return;
  }
  void adoptDocument(tab, meta);
  carry?.();
  if (page !== undefined) {
    tab.viewport.requestScrollToPage(Math.min(page, meta.pageCount - 1), undefined, {
      replaced: true,
    });
  }
}

/** Puts a freshly opened document in `tab` in place of the one it has, which
 * is closed unless the caller keeps it. The view is the caller's to restore; the swap itself is done
 * when this returns, and the promise settles once the rest is read. */
export function adoptDocument(
  tab: TabRecord,
  meta: DocMeta,
  opts: { keepPrevious?: boolean } = {}
): Promise<void> {
  const previousDocId = tab.documentStore.state.docId;
  clearSignatures(meta.docId);
  tab.documentStore.initFromMeta(meta);
  if (previousDocId >= 0) {
    if (!opts.keepPrevious) void engine.close(previousDocId);
    forgetOcr(previousDocId);
  }
  tab.searchStore.resetForDocument(meta.docId, meta.pageCount);
  tab.citationStore.syncDocument(meta.docId);
  tab.structureStore.syncDocument(meta.docId);
  void engine.startIndexing(meta.docId).catch(() => undefined);
  // The engine forgets its active document when that document closes; the
  // reopened one takes its place.
  if (activeTab()?.id === tab.id) void engine.setActiveDocument(meta.docId).catch(() => undefined);
  if (meta.path) recentStore.recordOpen({ path: meta.path, name: meta.name });
  // Save As gives the tab a new path: other windows must learn of it.
  tabPathListener?.();
  const ready = Promise.all([
    hydrateSizes(tab, meta.pageCount),
    hydrateAnnotations(tab, meta.docId),
  ]).then(() => undefined);
  setTabReady(tab.id, ready);
  return ready;
}
