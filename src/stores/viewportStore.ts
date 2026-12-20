/** Viewport state: zoom, fit mode, view rotation, scroll, current page.
 * Lightweight values only — layout geometry is derived in components.
 * One instance per open tab (see tabsStore.ts); `createViewportStore()` is
 * the factory, with a temporary module-level singleton kept below until the
 * tab-registry wiring lands. */
import { createStore, type SetStoreFunction } from 'solid-js/store';
import type { Opening } from '../lib/coordinates/openings';
import type { FitMode, PageId, Rotation } from '../types/model';
import type { PageLayoutMode } from '../lib/coordinates/layout';

export interface ViewportState {
  zoom: number;
  fitMode: FitMode;
  /** whole-view rotation applied on top of per-page rotation */
  viewRotation: Rotation;
  /** single pages, or two-page spreads (with or without a lone cover) */
  pageLayout: PageLayoutMode;
  scrollTop: number;
  scrollLeft: number;
  containerW: number;
  containerH: number;
  dpr: number;
  currentPage: number;
  searchOpen: boolean;
  formPanelOpen: boolean;
  /** the digital signatures panel (features/signatures) */
  signaturesPanelOpen: boolean;
  editMode: boolean;
  /** Active text editor, separate from an annotation selected for moving. */
  editingText: { pageId: PageId; annotId: string } | null;
  /** bumped to request programmatic page navigation or exact view restore */
  scrollRequest: ScrollRequest | null;
  /** where the current text selection sits, so the context header can follow
   * what is being read rather than what is merely on screen. Null when there
   * is no selection inside the document. */
  selectionAnchor: { page: number; y: number } | null;
  /** Lines the pages are opened at (lib/coordinates/openings.ts). */
  openings: readonly Opening[];
}

export type ScrollRequest =
  | {
      kind: 'page';
      page: number;
      offsetCss?: number;
      /** 0..1 down the page, resolved against the layout at apply time so a
       * restore is correct whatever zoom the document settles at */
      fraction?: number;
      /** wait for the initial fit before applying (see Viewer) */
      settle?: boolean;
      /** horizontal scroll to restore alongside (Back/Forward) */
      left?: number;
      /** the document was replaced under the reader, who went nowhere */
      replaced?: boolean;
      seq: number;
    }
  | { kind: 'position'; top: number; left: number; seq: number };

/** `replaced`: not a jump, the same place in a new version. */
export interface ScrollOptions {
  replaced?: boolean;
}

export const MIN_ZOOM = 0.2;
export const MAX_ZOOM = 6;
export const PAGE_GAP = 16;
/** Between the two pages of a spread: the same step as between rows. */
export const SPREAD_GUTTER = PAGE_GAP;
export const VIEW_PADDING = 24;

export function clampZoom(z: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));
}

export interface ViewportStore {
  state: ViewportState;
  setState: SetStoreFunction<ViewportState>;
  requestScrollToPage(page: number, offsetCss?: number, opts?: ScrollOptions): void;
  /** Restores a remembered reading position once the initial fit has settled. */
  requestRestorePosition(page: number, fraction: number): void;
  requestScrollToPosition(top: number, left: number): void;
  /** Returns to an exact view: `fraction` down `page`, and `left` across.
   * Resolved against the layout when applied, so it holds after a zoom. */
  requestRestoreView(page: number, fraction: number, left: number, opts?: ScrollOptions): void;
  /** Returns and clears the pending request. Scroll requests are one-shot commands. */
  takeScrollRequest(): ScrollRequest | null;
  rotateView(): void;
}

function emptyState(): ViewportState {
  return {
    zoom: 1,
    fitMode: 'fit-width',
    viewRotation: 0,
    pageLayout: 'single',
    scrollTop: 0,
    scrollLeft: 0,
    containerW: 800,
    containerH: 600,
    dpr: typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1,
    currentPage: 0,
    searchOpen: false,
    formPanelOpen: false,
    signaturesPanelOpen: false,
    editMode: false,
    editingText: null,
    scrollRequest: null,
    selectionAnchor: null,
    openings: [],
  };
}

export function createViewportStore(): ViewportStore {
  const [state, setState] = createStore<ViewportState>(emptyState());
  let scrollSeq = 0;

  return {
    // getter, not a data property — see the note in tabsStore.ts
    get state() {
      return state;
    },
    setState,

    requestScrollToPage(page: number, offsetCss?: number, opts?: ScrollOptions) {
      setState('scrollRequest', {
        kind: 'page',
        page,
        seq: ++scrollSeq,
        ...(opts?.replaced ? { replaced: true } : {}),
        ...(offsetCss !== undefined ? { offsetCss } : {}),
      });
    },

    requestRestorePosition(page: number, fraction: number) {
      setState('scrollRequest', {
        kind: 'page',
        page,
        fraction,
        settle: true,
        seq: ++scrollSeq,
      });
    },

    requestRestoreView(page: number, fraction: number, left: number, opts?: ScrollOptions) {
      setState('scrollRequest', {
        kind: 'page',
        page,
        fraction,
        left: Math.max(0, left),
        seq: ++scrollSeq,
        ...(opts?.replaced ? { replaced: true } : {}),
      });
    },

    requestScrollToPosition(top: number, left: number) {
      setState('scrollRequest', {
        kind: 'position',
        top: Math.max(0, top),
        left: Math.max(0, left),
        seq: ++scrollSeq,
      });
    },

    takeScrollRequest() {
      const request = state.scrollRequest;
      if (!request) return null;

      // Copy before clearing: nested store values are proxies whose backing
      // object must not be kept alive as an asynchronous scroll command.
      const snapshot: ScrollRequest =
        request.kind === 'page'
          ? {
              kind: 'page',
              page: request.page,
              seq: request.seq,
              ...(request.offsetCss !== undefined ? { offsetCss: request.offsetCss } : {}),
              ...(request.fraction !== undefined ? { fraction: request.fraction } : {}),
              ...(request.settle !== undefined ? { settle: request.settle } : {}),
              ...(request.left !== undefined ? { left: request.left } : {}),
              ...(request.replaced ? { replaced: true } : {}),
            }
          : { kind: 'position', top: request.top, left: request.left, seq: request.seq };
      setState('scrollRequest', null);
      return snapshot;
    },

    rotateView() {
      setState('viewRotation', ((state.viewRotation + 90) % 360) as Rotation);
    },
  };
}
