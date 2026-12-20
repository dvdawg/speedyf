/** What a tab's document is compared with, and what changed (versions.md
 * sec. 4).
 *
 * The new version is always the document in the tab. The old one is either
 * the version a live reload replaced, kept open in the engine for as long as
 * the tab shows its successor, or another file picked by the reader. A tab
 * keeps at most one of each, and this module closes them: when another takes
 * the place, when the tab goes (closed, or handed to another window), and
 * when comparing with a picked file ends. */
import {
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  untrack,
  type Accessor,
} from 'solid-js';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import type { Comparison } from '../../types/engine';
import { engine, isEngineError, type KnownVersion } from '../../lib/transport/engine';
import { activeTab, tabsStore, type TabRecord } from '../../stores/tabsStore';
import { askPassword, showError } from '../../stores/modalStore';
import { flashStatus } from '../../stores/statusMessage';
import { ocrCounts, refreshOcrStatus } from '../ocr/ocrStore';
import { countLabel, placeChanges, type PlacedChange } from './geometry';

/** How long the offer to look stays, as a reload's own offer does. */
const OFFER_MS = 20_000;

export type Which = 'held' | 'file';

/** `scans`: the text of some scanned pages is OCR's and that of others is
 * still to come. */
type Failure = 'failed' | 'scans';

/** The old side: an open engine document of its own. */
export interface OldVersion {
  docId: number;
  name: string;
  /** for a kept version, when it was replaced (epoch ms) */
  until: number | null;
  generation: number;
  /** page sizes by page in the file; `estimated` where not known */
  sizes: readonly (readonly [number, number])[];
  estimated: readonly [number, number];
}

interface Found {
  oldDoc: number;
  newDoc: number;
  result: Comparison;
}

interface Session {
  held: Accessor<OldVersion | null>;
  setHeld: (v: OldVersion | null) => void;
  file: Accessor<OldVersion | null>;
  setFile: (v: OldVersion | null) => void;
  /** another version of the document in the tab, found by itself */
  known: Accessor<KnownVersion | null>;
  setKnown: (v: KnownVersion | null) => void;
  /** which is being compared with, or null when not comparing */
  shown: Accessor<Which | null>;
  setShown: (v: Which | null) => void;
  found: Accessor<Found | null>;
  setFound: (v: Found | null) => void;
  failed: Accessor<Failure | null>;
  setFailed: (v: Failure | null) => void;
  /** a change's id */
  current: Accessor<number | null>;
  setCurrent: (v: number | null) => void;
  only: Accessor<boolean>;
  setOnly: (v: boolean) => void;
  /** what is being compared with */
  old: Accessor<OldVersion | null>;
  /** what came of it, once known */
  result: Accessor<Comparison | null>;
  changes: Accessor<PlacedChange[]>;
  /** the comparison being worked out, named "old:new" */
  asking: { of: string; answer: Promise<Comparison | null> } | null;
  dispose: () => void;
}

const sessions = new Map<string, Session>();

function sessionOf(tab: TabRecord): Session {
  const had = sessions.get(tab.id);
  if (had) return had;
  const session = createRoot((dispose) => {
    const [held, setHeld] = createSignal<OldVersion | null>(null);
    const [file, setFile] = createSignal<OldVersion | null>(null);
    const [known, setKnown] = createSignal<KnownVersion | null>(null);
    const [shown, setShown] = createSignal<Which | null>(null);
    const [found, setFound] = createSignal<Found | null>(null);
    const [failed, setFailed] = createSignal<Failure | null>(null);
    const [current, setCurrent] = createSignal<number | null>(null);
    const [only, setOnly] = createSignal(false);
    const old = () => (shown() === 'held' ? held() : shown() === 'file' ? file() : null);
    // Of the two documents on show, and no others.
    const result = createMemo(() => {
      const f = found();
      const { docId } = tab.documentStore.state;
      return f && f.newDoc === docId && f.oldDoc === old()?.docId ? f.result : null;
    });
    const changes = createMemo(() => {
      const r = result();
      return r ? placeChanges(r, tab.documentStore.state.pages) : [];
    });
    return {
      held,
      setHeld,
      file,
      setFile,
      known,
      setKnown,
      shown,
      setShown,
      found,
      setFound,
      failed,
      setFailed,
      current,
      setCurrent,
      only,
      setOnly,
      old,
      result,
      changes,
      asking: null,
      dispose,
    } satisfies Session;
  });
  sessions.set(tab.id, session);
  return session;
}

const close = (old: OldVersion | null) => {
  if (old) void engine.close(old.docId).catch(() => undefined);
};
const isOpen = (tab: TabRecord) => tabsStore.state.tabs.some((t) => t.id === tab.id);

/* ---- what the interface reads ---- */

export const comparing = (tab: TabRecord): boolean => sessionOf(tab).shown() !== null;
export const changesOnly = (tab: TabRecord): boolean => comparing(tab) && sessionOf(tab).only();
export const comparedWith = (tab: TabRecord): Which | null => sessionOf(tab).shown();
export const heldVersion = (tab: TabRecord): OldVersion | null => sessionOf(tab).held();
export const pickedFile = (tab: TabRecord): OldVersion | null => sessionOf(tab).file();
export const knownVersion = (tab: TabRecord): KnownVersion | null => sessionOf(tab).known();
export const changesOf = (tab: TabRecord): PlacedChange[] => sessionOf(tab).changes();
export const currentChange = (tab: TabRecord): number | null => sessionOf(tab).current();

export const oldVersion = (tab: TabRecord): OldVersion | null => sessionOf(tab).old();

/** The comparison on show, or null while it is worked out. */
export const comparisonOf = (tab: TabRecord): Comparison | null => sessionOf(tab).result();

/** Why there are no changes to show, in plain words; null when there are. */
export function nothingToShow(tab: TabRecord): string | null {
  const failed = sessionOf(tab).failed();
  if (failed === 'scans') return 'Waiting for scanned pages to be read';
  if (failed) return 'Could not compare';
  const result = comparisonOf(tab);
  if (!result) return 'Comparing...';
  if (result.noText.length === 2) return 'No text to compare in either version';
  if (result.noText.length === 1) return `No text to compare in the ${result.noText[0]} version`;
  return changesOf(tab).length === 0 ? 'No text changes' : null;
}

/** "3 references renumbered", or null. */
export function renumberedNote(tab: TabRecord): string | null {
  const n = comparisonOf(tab)?.renumbered ?? 0;
  return n === 0 ? null : `${n} reference${n === 1 ? '' : 's'} only renumbered`;
}

/** The size of a page of the old version. */
export function oldPageSize(old: OldVersion, page: number): readonly [number, number] {
  return old.sizes[page] ?? old.estimated;
}

export function setKnownVersion(tab: TabRecord, known: KnownVersion | null): void {
  sessionOf(tab).setKnown(known);
}

export function setCurrentChange(tab: TabRecord, id: number | null): void {
  sessionOf(tab).setCurrent(id);
}

export function setChangesOnly(tab: TabRecord, only: boolean): void {
  sessionOf(tab).setOnly(only);
}

/* ---- the old version ---- */

/** Keep the document `tab` shows now, which is about to be replaced by the
 * file as it has become. Resolves to whether it can be compared with. The
 * one kept before goes. */
export async function holdVersion(tab: TabRecord): Promise<boolean> {
  const doc = tab.documentStore.state;
  const { docId } = doc;
  const s = sessionOf(tab);
  if (!doc.held) {
    // Read from its file as it goes, and that file is the new version now.
    if (s.shown() === 'held') stopComparing(tab);
    close(s.held());
    s.setHeld(null);
    void engine.close(docId).catch(() => undefined);
    return false;
  }
  const sizes = doc.pages.reduce<[number, number][]>((all, p) => {
    if (p.srcIndex !== null) all[p.srcIndex] = [p.widthPt, p.heightPt];
    return all;
  }, []);
  const old: OldVersion = {
    docId,
    name: doc.name,
    until: Date.now(),
    generation: doc.generation,
    sizes,
    estimated: sizes[0] ?? [612, 792],
  };
  close(s.held());
  s.setHeld(old);
  try {
    // What the tab had asked for of it is no longer wanted.
    const generation = await engine.bumpGeneration(docId);
    if (s.held()?.docId !== docId) return false;
    s.setHeld({ ...old, generation });
    return true;
  } catch {
    if (s.held()?.docId !== docId) return false;
    if (s.shown() === 'held') stopComparing(tab);
    s.setHeld(null);
    close(old);
    return false;
  }
}

/** Work out the changes against `old`, unless they are known. Null when that
 * failed or is no longer wanted. */
async function compare(tab: TabRecord, old: OldVersion): Promise<Comparison | null> {
  const s = sessionOf(tab);
  const newDoc = tab.documentStore.state.docId;
  const had = untrack(s.found);
  if (had && had.oldDoc === old.docId && had.newDoc === newDoc) return had.result;
  const of = `${old.docId}:${newDoc}`;
  if (s.asking?.of === of) return s.asking.answer;
  s.setFailed(null);
  const wanted = () => s.asking?.of === of && tab.documentStore.state.docId === newDoc;
  const answer = engine.compareDocuments(old.docId, newDoc).then(
    (result) => {
      if (!wanted()) return null;
      s.asking = null;
      s.setFound({ oldDoc: old.docId, newDoc, result });
      return result;
    },
    async (e: unknown) => {
      const scans = isEngineError(e) && e.code === 'unsupported';
      // How far each has got, to know when to try again.
      if (scans) await Promise.all([refreshOcrStatus(old.docId), refreshOcrStatus(newDoc)]);
      if (!wanted()) return null;
      s.asking = null;
      s.setFailed(scans ? 'scans' : 'failed');
      return null;
    }
  );
  s.asking = { of, answer };
  return answer;
}

/** Say what a reload changed, and offer to show it. Nothing is said when the
 * text is the same, or cannot be compared. */
export async function announceChanges(tab: TabRecord): Promise<void> {
  const old = heldVersion(tab);
  if (!old || comparing(tab)) return; // the view works it out itself
  const result = await compare(tab, old);
  if (!result || result.changes.length === 0) return;
  if (comparing(tab) || activeTab()?.id !== tab.id || heldVersion(tab)?.docId !== old.docId) return;
  flashStatus(`Updated - ${countLabel(result.changes.length)}`, {
    ms: OFFER_MS,
    action: { label: 'Show', run: () => void showChanges(tab, 'held') },
  });
}

/** Called once the changes are on show, to go to the first. Set by the
 * motion (reveal.ts), which needs this module. */
let arrive: (tab: TabRecord) => void = () => undefined;
export function onArrive(fn: (tab: TabRecord) => void): void {
  arrive = fn;
}

/** Compare with the version kept, or the file picked. */
export async function showChanges(tab: TabRecord, which: Which): Promise<void> {
  const s = sessionOf(tab);
  const old = which === 'held' ? s.held() : s.file();
  if (!old || !isOpen(tab)) return;
  tab.viewport.setState('openings', []);
  s.setCurrent(null);
  s.setFailed(null);
  s.setShown(which);
  const result = await compare(tab, old);
  if (!result || oldVersion(tab)?.docId !== old.docId) return;
  if (s.current() === null) arrive(tab);
}

export function stopComparing(tab: TabRecord): void {
  const s = sessionOf(tab);
  s.setShown(null);
  s.setOnly(false);
  s.setCurrent(null);
  s.setFailed(null);
  close(s.file());
  s.setFile(null);
}

/** Ask for a PDF and compare the tab's document with it as the old side. */
export async function compareWithFile(tab: TabRecord): Promise<void> {
  const picked = await openDialog({
    multiple: false,
    filters: [{ name: 'PDF documents', extensions: ['pdf'] }],
  });
  if (typeof picked === 'string') await compareWithPath(tab, picked);
}

/** Compare the tab's document with the PDF at `path` as the old side. */
export async function compareWithPath(tab: TabRecord, path: string): Promise<void> {
  let password: string | undefined;
  for (;;) {
    try {
      const meta = await engine.open(path, password);
      if (!isOpen(tab)) {
        void engine.close(meta.docId);
        return;
      }
      const s = sessionOf(tab);
      close(s.file());
      s.setFile({
        docId: meta.docId,
        name: meta.name,
        until: null,
        generation: 0,
        sizes: meta.sizes.map(([w, h]) => [w, h] as const),
        estimated: meta.estimatedSize,
      });
      await showChanges(tab, 'file');
      return;
    } catch (e) {
      if (!isEngineError(e) || e.code !== 'password') {
        showError(`Could not compare: ${isEngineError(e) ? e.message : String(e)}`);
        return;
      }
      const entered = await askPassword(
        password === undefined
          ? 'This PDF is password-protected. Enter the password to compare with it.'
          : 'Incorrect password. Try again.'
      );
      if (entered === null) return;
      password = entered;
    }
  }
}

const allRead = (docId: number): boolean => {
  const { done, total } = ocrCounts(docId);
  return done >= total;
};

/** Follow the tabs for as long as the window lives: one that goes takes its
 * old versions with it, and one whose document is replaced while comparing
 * (a reload, a save) is compared again. */
export function startCompare(): () => void {
  return createRoot((dispose) => {
    createEffect(() => {
      const open = new Map(
        tabsStore.state.tabs.map((t) => [t.id, [t, t.documentStore.state.docId] as const])
      );
      untrack(() => {
        for (const [id, s] of [...sessions]) {
          const entry = open.get(id);
          if (!entry) {
            forget(id, s);
            continue;
          }
          const [tab, docId] = entry;
          const found = s.found();
          if (found && found.newDoc !== docId) {
            s.setFound(null);
            s.setCurrent(null);
            tab.viewport.setState('openings', []);
          }
          const old = oldVersion(tab);
          if (old && found?.newDoc !== docId) void compare(tab, old);
        }
      });
    });
    // Scanned pages have been read meanwhile: compared after all.
    createEffect(() => {
      for (const tab of tabsStore.state.tabs) {
        const s = sessionOf(tab);
        const old = s.old();
        if (s.failed() !== 'scans' || !old) continue;
        if (!allRead(old.docId) || !allRead(tab.documentStore.state.docId)) continue;
        const which = untrack(s.shown);
        if (which) untrack(() => void showChanges(tab, which));
      }
    });
    return dispose;
  });
}

function forget(id: string, s: Session): void {
  s.asking = null;
  close(s.held());
  close(s.file());
  sessions.delete(id);
  s.dispose();
}

export function resetCompareForTest(): void {
  for (const s of sessions.values()) s.dispose();
  sessions.clear();
}
