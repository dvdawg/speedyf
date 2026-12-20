/** Noticing that the document just opened is another version of one that was
 * opened before, or of one in the library, and offering to show what changed
 * (versions.md sec. 4.6).
 *
 * Said once in the status bar, as a reload's changes are, and a few times at
 * most for the same two files. After that the version stays on the File menu
 * and in the list of what to compare with. */
import { createEffect, createRoot, untrack } from 'solid-js';
import { engine, type KnownVersion } from '../../lib/transport/engine';
import { activeTab, tabsStore, type TabRecord } from '../../stores/tabsStore';
import { flashStatus } from '../../stores/statusMessage';
import { openInNewTabOrFocus } from '../document/tabsController';
import {
  comparing,
  compareWithPath,
  heldVersion,
  knownVersion,
  setKnownVersion,
  showChanges,
} from './compareStore';
import { countLabel } from './geometry';

/** The first pages come first. */
const AFTER_MS = 1_200;
const OFFER_MS = 20_000;
/** How often the same two files are brought up, at the most. */
const MAX_OFFERS = 3;
/** Reading a book for this is not worth it. */
const MAX_PAGES = 400;

const KEY = 'speedyf-version-offers';
const MAX_PAIRS = 200;

/** [the two paths, how often they were brought up], the last first. */
type Offers = [string, number][];

function readOffers(): Offers {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(stored)
      ? stored.filter(
          (o): o is [string, number] =>
            Array.isArray(o) && typeof o[0] === 'string' && typeof o[1] === 'number'
        )
      : [];
  } catch {
    return [];
  }
}

/** Those brought up since the window opened. */
const offered = new Set<string>();

/** Whether to bring up these two files now. That counts as once. */
function mayOffer(a: string, b: string): boolean {
  const pair = [a, b].sort().join('\n');
  if (offered.has(pair)) return false;
  offered.add(pair);
  const all = readOffers();
  const times = all.find(([p]) => p === pair)?.[1] ?? 0;
  if (times >= MAX_OFFERS) return false;
  try {
    const rest = all.filter(([p]) => p !== pair);
    const next: Offers = [[pair, times + 1], ...rest];
    localStorage.setItem(KEY, JSON.stringify(next.slice(0, MAX_PAIRS)));
  } catch {
    /* no storage: once per window, then */
  }
  return true;
}

/** How many changes there are since the file at `path`; null when that
 * cannot be told without asking. */
async function countSince(path: string, docId: number): Promise<number | null> {
  try {
    const old = await engine.open(path);
    try {
      const { changes, noText } = await engine.compareDocuments(old.docId, docId);
      return noText.length > 0 ? null : changes.length;
    } finally {
      void engine.close(old.docId).catch(() => undefined);
    }
  } catch {
    return null;
  }
}

/** Two files of one name are told apart by their folders. */
function nameOf(found: KnownVersion, tab: TabRecord): string {
  if (found.name !== tab.documentStore.state.name) return found.name;
  const folder = found.path.split(/[\\/]/).at(-2);
  return folder ? `${found.name} in ${folder}` : found.name;
}

/** Show what changed between the document in `tab` and the other version of
 * it. The newer of the two is the one on the page. */
export async function compareKnown(tab: TabRecord): Promise<void> {
  if (heldVersion(tab)) return showChanges(tab, 'held');
  const known = knownVersion(tab);
  const { path } = tab.documentStore.state;
  if (!known || !path) return;
  if (!known.newer) return compareWithPath(tab, known.path);
  if (!(await openInNewTabOrFocus(known.path))) return;
  const newer = tabsStore.state.tabs.find((t) => t.documentStore.state.path === known.path);
  // Another window may have it.
  if (newer) await compareWithPath(newer, path);
}

async function look(tab: TabRecord, offer: boolean): Promise<void> {
  const doc = tab.documentStore.state;
  const { docId, path } = doc;
  if (!path) return;
  const found = await engine.findVersion(docId, path).catch(() => null);
  const here = () =>
    doc.docId === docId && tabsStore.state.tabs.some((t) => t.id === tab.id) && !comparing(tab);
  if (!here()) return;
  const changes = found && !found.newer ? await countSince(found.path, docId) : null;
  if (!here()) return;
  const known = changes === 0 ? null : found;
  setKnownVersion(tab, known);
  if (!known || !offer || activeTab()?.id !== tab.id || !mayOffer(path, known.path)) return;
  const which = known.newer ? 'a newer version' : 'an earlier version';
  const count = changes === null ? '' : ` - ${countLabel(changes)}`;
  flashStatus(`You have ${which}: ${nameOf(known, tab)}${count}`, {
    ms: OFFER_MS,
    action: {
      label: 'Show changes',
      run: () => {
        if (doc.docId === docId) void compareKnown(tab);
      },
    },
  });
}

/** Look for other versions of each document that comes to the front, for as
 * long as the window lives. */
export function startVersionOffers(): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const looked = new Set<number>();
  /** Files this window has said it about, by tab: a reload says its own. */
  const told = new Set<string>();
  const dispose = createRoot((dispose) => {
    createEffect(() => {
      const tab = activeTab();
      const doc = tab?.documentStore.state;
      clearTimeout(timer);
      if (!tab || !doc?.loaded || !doc.path || looked.has(doc.docId)) return;
      const { docId, path } = doc;
      if (untrack(() => doc.pages.length) > MAX_PAGES) return;
      timer = setTimeout(() => {
        looked.add(docId);
        const key = `${tab.id}\n${path}`;
        const first = !told.has(key);
        told.add(key);
        // Two files opened at once: the first was not in front long enough
        // to be known. It is now, before this one looks for it.
        const behind = tabsStore.state.tabs.filter((t) => {
          const d = t.documentStore.state;
          const fresh = d.loaded && d.path && !looked.has(d.docId);
          return t.id !== tab.id && fresh && d.pages.length <= MAX_PAGES;
        });
        behind.forEach((t) => looked.add(t.documentStore.state.docId));
        void (async () => {
          for (const t of behind) await look(t, false);
          await look(tab, first);
        })();
      }, AFTER_MS);
    });
    return dispose;
  });
  return () => {
    clearTimeout(timer);
    dispose();
  };
}

export function resetVersionOffersForTest(): void {
  offered.clear();
}
