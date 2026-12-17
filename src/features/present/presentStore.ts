/** The presentation this window is giving, if any.
 *
 * Window-level and single: the presenting window owns every decision (which
 * page, blanking, the timer) and the projector window only shows what it is
 * sent. The deck is derived, never stored, so a document edited or reloaded
 * mid-talk is presented as it now is.
 */
import {
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  on,
  onCleanup,
  untrack,
} from 'solid-js';
import { createStore } from 'solid-js/store';
import { emitTo, listen } from '@tauri-apps/api/event';
import type { Rotation } from '../../types/model';
import type { OutlineNode } from '../../types/engine';
import { tabsStore, type TabRecord } from '../../stores/tabsStore';
import { presentApi, type DisplayInfo } from '../../lib/transport/present';
import { pauseBounds } from '../windows/windowState';
import { jumpToPage } from '../viewer/navHistory';
import { showError } from '../../stores/modalStore';
import { advance, buildDeck, endPageOf, pageForSlideNumber, retreat, type Deck } from './deck';
import type { SlideHints } from '../extensions/slideProvider';
import { flushNotes, loadNotes } from './notesStore';
import {
  AUDIENCE_GONE_EVENT,
  AUDIENCE_LABEL,
  FRAME_EVENT,
  READY_EVENT,
  type AudienceFrame,
  type Blank,
  type SlideRef,
} from './frame';

export type PresentView = 'presenter' | 'slides';

interface PresentState {
  active: boolean;
  /** Display page index on screen. */
  page: number;
  /** Next was pressed once on the talk's last page. */
  held: boolean;
  blank: Blank;
  /** What this window shows: the presenter's view, or the slides themselves
   * (one display, or by choice). */
  view: PresentView;
  grid: boolean;
  /** Pages a followed link left from; Back returns to the last. */
  back: number[];
  /** A slide number being typed, until Return or Escape. */
  typed: string;
  presenter: number | null;
  /** The projector's display; null with one display. */
  audience: number | null;
  startedAt: number;
  pausedAt: number | null;
  /** The talk's length, for the timer; null when not set. */
  targetMin: number | null;
  /** Points at the top of the screen to keep clear (a MacBook's notch). */
  safeTop: number;
}

const [state, setState] = createStore<PresentState>({
  active: false,
  page: 0,
  held: false,
  blank: null,
  view: 'presenter',
  grid: false,
  back: [],
  typed: '',
  presenter: null,
  audience: null,
  startedAt: 0,
  pausedAt: null,
  targetMin: null,
  safeTop: 0,
});
export { state as present };

const [tab, setTab] = createSignal<TabRecord | null>(null);
export { tab as presentingTab };

/* ---- what a slide provider adds ---- */

/** Hints a slide provider (an extension that knows a format, such as Beamer)
 * contributed for a document: which pages are one slide, where the talk
 * ends, notes. Core knows only pages and the outline. */
const [contributed, setContributed] = createSignal<{ docId: number; hints: SlideHints } | null>(
  null
);
export function storeSlideHints(docId: number, hints: SlideHints | null): void {
  setContributed(hints ? { docId, hints } : null);
}
function hintsNow(): SlideHints | null {
  const c = contributed();
  const doc = tab()?.documentStore.state;
  return c && doc && c.docId === doc.docId ? c.hints : null;
}

/** The document being presented, for the slide provider to be asked about. */
export function presentingDocId(): number | null {
  const doc = tab()?.documentStore.state;
  return state.active && doc?.loaded ? doc.docId : null;
}

/** The provider's notes for display page `page`, if any. */
export function providedNotes(page: number): string | null {
  return hintsNow()?.notes[page] ?? null;
}

/** Top-level outline entries, as display pages. An outline generated from
 * headings is too fine-grained to be a talk's sections and is left out. */
function outlineSections(t: TabRecord): { title: string; page: number }[] {
  const structure = t.structureStore.state;
  if (structure.outlineGenerated) return [];
  const pages = t.documentStore.state.pages;
  const bySrc = new Map<number, number>();
  pages.forEach((p, i) => {
    if (p.srcIndex !== null && !bySrc.has(p.srcIndex)) bySrc.set(p.srcIndex, i);
  });
  const out: { title: string; page: number }[] = [];
  const visit = (nodes: readonly OutlineNode[]) => {
    for (const node of nodes) {
      const page = node.page === null ? undefined : bySrc.get(node.page);
      if (page !== undefined) out.push({ title: node.title, page });
    }
  };
  visit(structure.outline);
  return out;
}

export const deck = createRoot(() => {
  const memo = createMemo<Deck>(() => {
    const t = tab();
    if (!t) return buildDeck(0);
    const count = t.documentStore.state.pages.length;
    const hints = hintsNow();
    return buildDeck(count, {
      ...(hints?.slideStarts ? { slideStarts: hints.slideStarts } : {}),
      ...(hints && hints.endPage !== undefined ? { endPage: hints.endPage } : {}),
      sections: hints?.sections ?? outlineSections(t),
    });
  });
  return memo;
});

/** Whether a tab's document looks like a slide deck: more than one page,
 * most of them landscape. Only such a document offers Present in the
 * toolbar; any document can still be presented from the menu. */
export function looksLikeDeck(t: TabRecord | null): boolean {
  const doc = t?.documentStore.state;
  if (!doc?.loaded || doc.pages.length < 2) return false;
  let wide = 0;
  for (const p of doc.pages) {
    const turned = (p.baseRotation + p.userRotation) % 180 !== 0;
    const w = turned ? p.heightPt : p.widthPt;
    const h = turned ? p.widthPt : p.heightPt;
    if (w >= h * 1.15) wide += 1;
  }
  return wide > doc.pages.length / 2;
}

/** Everything needed to draw display page `page` anywhere. */
export function slideRef(page: number): SlideRef | null {
  const t = tab();
  if (!t) return null;
  const doc = t.documentStore.state;
  const p = doc.pages[page];
  if (!p) return null;
  return {
    docId: doc.docId,
    generation: doc.generation,
    src: p.srcIndex,
    rotation: ((p.baseRotation + p.userRotation) % 360) as Rotation,
    widthPt: p.widthPt,
    heightPt: p.heightPt,
    clip: hintsNow()?.slideRegion ?? null,
  };
}

/** Where the page goes from here: the two after it, then the one before. */
export function upcoming(page: number): number[] {
  const count = deck().pageCount;
  return [page + 1, page + 2, page - 1].filter((p) => p >= 0 && p < count);
}

/* ---- the timer ---- */

const [now, setNow] = createSignal(Date.now());
/** The time, ticking while presenting. */
export const presentNow = now;
export function elapsedSeconds(): number {
  if (!state.active) return 0;
  return Math.max(0, Math.floor(((state.pausedAt ?? now()) - state.startedAt) / 1000));
}

const LENGTH_KEY = 'speedyf-present-length';
function storedLength(path: string | null): number | null {
  if (!path) return null;
  try {
    const all = JSON.parse(localStorage.getItem(LENGTH_KEY) ?? '{}') as Record<string, unknown>;
    const v = all[path];
    return typeof v === 'number' && v > 0 && v < 1000 ? v : null;
  } catch {
    return null;
  }
}
function storeLength(path: string | null, minutes: number | null): void {
  if (!path) return;
  try {
    const all = JSON.parse(localStorage.getItem(LENGTH_KEY) ?? '{}') as Record<string, unknown>;
    if (minutes === null) delete all[path];
    else all[path] = minutes;
    localStorage.setItem(LENGTH_KEY, JSON.stringify(all));
  } catch {
    /* session only */
  }
}

export function setTalkLength(minutes: number | null): void {
  const clean =
    minutes !== null && Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes) : null;
  setState('targetMin', clean);
  storeLength(tab()?.documentStore.state.path ?? null, clean);
}

export function toggleTimer(): void {
  if (state.pausedAt === null) setState('pausedAt', Date.now());
  else setState({ startedAt: state.startedAt + (Date.now() - state.pausedAt), pausedAt: null });
}

export function resetTimer(): void {
  setState({ startedAt: Date.now(), pausedAt: state.pausedAt === null ? null : Date.now() });
  setNow(Date.now());
}

/* ---- starting and stopping ---- */

function pickDisplays(displays: DisplayInfo[]): {
  presenter: number | null;
  audience: number | null;
} {
  const here = displays.find((d) => d.current) ?? displays[0] ?? null;
  const other = displays.find((d) => d !== here) ?? null;
  return { presenter: here?.index ?? null, audience: other?.index ?? null };
}

/** A start waiting on the display list: a second start meanwhile (a double
 * press) must not run the whole start again. */
let starting = false;

export async function startPresenting(t: TabRecord): Promise<void> {
  const doc = t.documentStore.state;
  if (starting || state.active || !doc.loaded || doc.pages.length === 0) return;
  starting = true;
  let displays: DisplayInfo[];
  try {
    setTab(t);
    displays = await presentApi.displays().catch(() => [] as DisplayInfo[]);
  } finally {
    starting = false;
  }
  const { presenter, audience } = pickDisplays(displays);
  const start = Date.now();
  setNow(start);
  setState({
    active: true,
    page: Math.min(Math.max(0, t.viewport.state.currentPage), doc.pages.length - 1),
    held: false,
    blank: null,
    view: audience === null ? 'slides' : 'presenter',
    grid: false,
    back: [],
    typed: '',
    presenter,
    audience,
    startedAt: start,
    pausedAt: null,
    targetMin: storedLength(doc.path),
  });
  pauseBounds(true);
  void loadNotes(doc.path, doc.docId);
  try {
    await presentApi.start(presenter, audience);
    setState('safeTop', await presentApi.safeTop());
  } catch (err) {
    await stopPresenting();
    showError(`Could not start presenting: ${String(err)}`);
  }
}

export async function stopPresenting(): Promise<void> {
  if (!state.active) return;
  const t = tab();
  const page = state.page;
  setState({ active: false, grid: false, typed: '', blank: null, safeTop: 0 });
  await flushNotes();
  await presentApi.stop().catch(() => undefined);
  pauseBounds(false);
  setTab(null);
  if (t && tabsStore.state.tabs.includes(t) && page < t.documentStore.state.pages.length) {
    jumpToPage(t, page);
  }
}

/** The other display arrangement: with a projector, swap which display shows
 * what; with one display, switch between the presenter's view and the
 * slides. A projector plugged in since the start is picked up here. */
export async function swapDisplays(): Promise<void> {
  if (!state.active) return;
  const displays = await presentApi.displays().catch(() => [] as DisplayInfo[]);
  if (displays.length < 2) {
    setState({ view: state.view === 'presenter' ? 'slides' : 'presenter', audience: null });
    return;
  }
  let presenter: number | null;
  let audience: number | null;
  if (state.audience !== null && displays.some((d) => d.index === state.audience)) {
    presenter = state.audience;
    audience = state.presenter;
  } else {
    ({ presenter, audience } = pickDisplays(displays));
  }
  setState({ presenter, audience, view: 'presenter' });
  try {
    await presentApi.start(presenter, audience);
    setState('safeTop', await presentApi.safeTop());
  } catch (err) {
    showError(`Could not move the presentation: ${String(err)}`);
  }
}

/* ---- moving ---- */

function goToPage(page: number): void {
  const count = deck().pageCount;
  if (count === 0) return;
  setState({ page: Math.min(Math.max(0, page), count - 1), held: false, typed: '' });
}

/** Next. A blanked screen comes back first, without moving. */
export function next(): void {
  if (state.blank) {
    setState('blank', null);
    return;
  }
  const step = advance(deck(), state.page, state.held);
  setState({ page: step.page, held: step.held, typed: '' });
}

export function previous(): void {
  if (state.blank) {
    setState('blank', null);
    return;
  }
  goToPage(retreat(state.page));
}

export function goTo(page: number): void {
  goToPage(page);
}

export function firstSlide(): void {
  goToPage(0);
}

export function endOfTalk(): void {
  goToPage(endPageOf(deck()));
}

/** A link on a slide: go there, and remember where from. */
export function followToPage(page: number): void {
  if (page === state.page) return;
  setState('back', (b) => [...b.slice(-19), state.page]);
  goToPage(page);
}

export function goBackFromLink(): void {
  const stack = state.back;
  const last = stack[stack.length - 1];
  if (last === undefined) return;
  setState('back', stack.slice(0, -1));
  goToPage(last);
}

export function toggleBlank(kind: 'black' | 'white'): void {
  setState('blank', state.blank === kind ? null : kind);
}

export function setGrid(open: boolean): void {
  setState({ grid: open, typed: '' });
}

export function typeDigit(digit: string): void {
  setState('typed', (t) => (t + digit).slice(-4));
}

export function clearTyped(): void {
  setState('typed', '');
}

/** Return after a typed number: to that slide. */
export function commitTyped(): boolean {
  if (!state.typed) return false;
  const page = pageForSlideNumber(deck(), Number(state.typed));
  setState('typed', '');
  if (page === null) return false;
  goToPage(page);
  setState('grid', false);
  return true;
}

/* ---- keeping the projector in step ---- */

function frame(): AudienceFrame {
  return {
    slide: slideRef(state.page),
    preload: upcoming(state.page)
      .map(slideRef)
      .filter((r): r is SlideRef => r !== null),
    blank: state.blank,
  };
}

createRoot(() => {
  // The timer's clock, ticking only while presenting.
  createEffect(
    on(
      () => state.active,
      (active) => {
        if (!active) return;
        const id = setInterval(() => setNow(Date.now()), 500);
        onCleanup(() => clearInterval(id));
      }
    )
  );

  createEffect(() => {
    if (!state.active || state.audience === null) return;
    const payload = frame();
    void emitTo(AUDIENCE_LABEL, FRAME_EVENT, payload).catch(() => undefined);
  });

  // The presenting tab closed, or its document went away: the talk is over.
  createEffect(() => {
    if (!state.active) return;
    const t = tab();
    if (!t || !tabsStore.state.tabs.includes(t) || !t.documentStore.state.loaded) {
      void stopPresenting();
      return;
    }
    const count = t.documentStore.state.pages.length;
    if (count > 0 && state.page >= count) setState('page', count - 1);
  });
});

let listening = false;
/** Answer a projector window that has just loaded, and notice one that has
 * gone (a display unplugged). Called once by a document window. */
export function installPresentEvents(): void {
  if (listening) return;
  listening = true;
  const answerReady = () =>
    untrack(() => {
      if (state.active && state.audience !== null) {
        void emitTo(AUDIENCE_LABEL, FRAME_EVENT, frame()).catch(() => undefined);
      }
    });
  const forgetAudience = () =>
    untrack(() => {
      if (state.active) setState('audience', null);
    });
  void listen(READY_EVENT, answerReady).catch(() => undefined);
  void listen(AUDIENCE_GONE_EVENT, forgetAudience).catch(() => undefined);
}
