/** Live reload: an open document whose file something else rewrote, usually
 * the reader's own draft, recompiled.
 *
 * With nothing to lose the new version simply takes the old one's place, at
 * the text that was being read. Otherwise the old one stays, and a line in
 * the status bar offers the reload. The engine decides what counts as a
 * change, so SpeedyF's own saves never come through here.
 *
 * A tab in the background waits until it is brought forward. */
import { createEffect, createRoot, on, onCleanup, untrack } from 'solid-js';
import { engine, isEngineError } from '../../lib/transport/engine';
import { activeTab, tabsStore, type TabRecord } from '../../stores/tabsStore';
import { modal } from '../../stores/modalStore';
import { settings } from '../../stores/settings';
import { flashStatus } from '../../stores/statusMessage';
import {
  copyPlaces,
  draft,
  editing,
  flushSaves,
  keepPlaces,
  loadReview,
  prepareCarry,
  reviewFor,
  type MovedPage,
} from '../markup/markupStore';
import { preparing } from '../prepare/prepareStore';
import { presentingDocId } from '../present/presentStore';
import { printState } from '../print/printStore';
import { certState } from '../sign/certificate/certStore';
import { announceChanges, holdVersion } from '../compare/compareStore';
import { windowTransferPending } from '../windows/windowController';
import type { PageEntry } from '../../types/model';
import { captureView } from '../viewer/navHistory';
import {
  adoptDocument,
  carryReviewsWith,
  flushReviewsWith,
  offerReload,
  readReviewsWith,
  type CarryReview,
} from './controller';

/** How long the offer stays: the reader may be looking at their editor. */
const OFFER_MS = 20_000;
/** A document just put in a tab is given this long to come to rest at its
 * place before it is replaced again. */
const REST_MS = 100;

/** Engine ids of documents whose file has changed since they were opened.
 * Some are no tab's here: another window's, or one that is about to be, as
 * the engine watches a file from before a tab has it. */
const changed = new Set<number>();
/** Those being reopened right now. */
const reopening = new Set<number>();

/** Something is under way on the document that a swap would pull the page
 * out from under. It is looked at again when that ends. */
function busy(tab: TabRecord): boolean {
  const doc = tab.documentStore.state;
  return (
    tab.opening ||
    // On its way to another window, document and all.
    windowTransferPending() ||
    doc.saving ||
    tab.viewport.state.editingText !== null ||
    draft()?.path === doc.path ||
    editing()?.path === doc.path ||
    preparing(tab) ||
    presentingDocId() === doc.docId ||
    (printState.open && printState.sourceDocId === doc.docId) ||
    certState.open ||
    modal.kind !== null
  );
}

/** Where a save put each page of the file it was made from. */
function pageMap(pages: readonly PageEntry[]): (page: number) => MovedPage | null {
  const at = new Map<number, MovedPage>();
  pages.forEach((p, page) => {
    if (p.srcIndex === null || p.source) return;
    const had = at.get(p.srcIndex);
    const turned = p.userRotation !== 0;
    // Of a page and its copies, the first that was not turned.
    if (!had || (had.turned && !turned)) at.set(p.srcIndex, { page, turned });
  });
  return (page) => at.get(page) ?? null;
}

/** The same for a file reopened by a save or after the dialog. Saved, its
 * comments go where their pages went, and by the text only on pages that
 * were turned; another program's version goes by the text. */
const carryReopened: CarryReview = async (tab, next, own) => {
  const { path, docId, pages } = tab.documentStore.state;
  if (!path) return null;
  if (!own) return prepareCarry(path, docId, next.docId, false);
  const moved =
    pages.some((p, i) => p.srcIndex !== i || p.userRotation !== 0) ||
    reviewFor(path)?.doc.comments.some((c) => c.anchor.page >= next.pageCount);
  if (next.path && next.path !== path) {
    const copy = next.path;
    if (moved || !reviewFor(path)?.begun) return null;
    await copyPlaces(path, copy);
    return () => void loadReview(copy);
  }
  return moved
    ? prepareCarry(path, docId, next.docId, true, pageMap(pages))
    : () => keepPlaces(path);
};

/** Swap the tab to its file as it is now. False when it stays as it was: the
 * file cannot be read yet (a compile that failed or is still writing), or
 * the tab moved on meanwhile. */
export async function reloadChanged(tab: TabRecord): Promise<boolean> {
  const doc = tab.documentStore.state;
  const docId = doc.docId;
  if (reopening.has(docId)) return false;
  reopening.add(docId);
  try {
    const before = captureView(tab);
    const place =
      before && before.src !== null && tab.viewport.state.viewRotation === 0
        ? ([before.src, before.fraction] as [number, number])
        : null;
    const { meta, place: found } = await engine.reopenDocument(docId, place);
    // The text that was being read is in both: the same document.
    const carry = doc.path ? await prepareCarry(doc.path, docId, meta.docId, found !== null) : null;
    const open = tabsStore.state.tabs.some((t) => t.id === tab.id);
    if (!open || doc.docId !== docId || doc.dirty || busy(tab)) {
      // An edit was begun, or the tab closed, while the file was opening.
      void engine.close(meta.docId);
      return false;
    }
    // The view may have been scrolled since it was asked about.
    const now = captureView(tab);
    const moved =
      before && now && found && now.page === before.page
        ? { page: found[0], fraction: found[1] + now.fraction - before.fraction }
        : null;
    changed.delete(docId);
    const query = tab.viewport.state.searchOpen ? tab.searchStore.state.query : '';
    const left = tab.viewport.state.scrollLeft;
    // The version it replaces is kept to compare with, in place of any before.
    const holding = holdVersion(tab);
    void adoptDocument(tab, meta, { keepPrevious: true });
    carry?.();
    void holding.then((held) => (held ? announceChanges(tab) : undefined));
    if (query) tab.searchStore.setQuery(query);
    const at = moved ?? now;
    if (at) {
      const page = Math.min(at.page, meta.pageCount - 1);
      const fraction = page === at.page ? at.fraction : 0;
      tab.viewport.requestRestoreView(page, fraction, left, { replaced: true });
    }
    return true;
  } catch (e) {
    // Old view kept; the next write to the file asks again.
    if (isEngineError(e) && e.code === 'password') {
      flashStatus(`${doc.name} changed and now has another password`, { ms: OFFER_MS });
    }
    return false;
  } finally {
    reopening.delete(docId);
  }
}

/** Reload a changed document that is in front, or offer to. */
function settle(tab: TabRecord): void {
  const doc = tab.documentStore.state;
  if (!doc.loaded || !changed.has(doc.docId) || busy(tab)) return;
  if (!doc.dirty && settings.liveReload) {
    void reloadChanged(tab);
    return;
  }
  const docId = doc.docId;
  flashStatus(`${doc.name} changed on disk`, {
    ms: OFFER_MS,
    action: {
      label: 'Reload',
      run: () => {
        if (doc.docId !== docId) return;
        // Asks before it discards edits.
        void (doc.dirty ? offerReload(tab) : reloadChanged(tab));
      },
    },
  });
}

/** The engine says the file behind `docId` is not what was opened. */
export function documentChanged(docId: number): void {
  changed.add(docId);
  const tab = activeTab();
  if (tab?.documentStore.state.docId === docId) settle(tab);
}

/** Listen for changes, for as long as the window lives. Returns the way to
 * stop. */
export function startLiveReload(): () => void {
  carryReviewsWith(carryReopened);
  flushReviewsWith(flushSaves);
  readReviewsWith(loadReview);
  let stop: (() => void) | undefined;
  let stopped = false;
  void engine
    .onDocumentChanged(documentChanged)
    .then((unlisten) => {
      if (stopped) unlisten();
      else stop = unlisten;
    })
    .catch(() => undefined);
  // A change waits for its tab to come forward, and for whatever was under
  // way on it to end.
  const dispose = createRoot((disposeRoot) => {
    createEffect(
      on(
        () => {
          const tab = activeTab();
          return tab ? ([tab.id, busy(tab)] as const) : null;
        },
        () => {
          const tab = untrack(activeTab);
          if (tab) untrack(() => settle(tab));
        }
      )
    );
    // It may have changed again before the tab had it.
    createEffect(
      on(
        () => activeTab()?.documentStore.state.docId,
        (docId) => {
          if (docId === undefined || !changed.has(docId)) return;
          const timer = setTimeout(() => {
            const tab = activeTab();
            if (tab?.documentStore.state.docId === docId) settle(tab);
          }, REST_MS);
          onCleanup(() => clearTimeout(timer));
        }
      )
    );
    return disposeRoot;
  });
  return () => {
    stopped = true;
    stop?.();
    dispose();
  };
}
