/** Zoom/fit orchestration shared by Toolbar, shortcuts, and the Viewer.
 * All geometry goes through lib/coordinates; the Viewer registers its scroll
 * element so zoom changes can re-anchor the scroll position.
 * One instance per open tab (see tabsStore.ts); `createZoomController()` is
 * the factory, with a temporary module-level singleton kept below until the
 * tab-registry wiring lands. */
import { grownBy, type Opening } from '../../lib/coordinates/openings';
import type { DocumentStore } from '../document/documentStore';
import {
  clampZoom,
  PAGE_GAP,
  SPREAD_GUTTER,
  VIEW_PADDING,
  type ViewportStore,
} from '../../stores/viewportStore';
import type { AnchorPoint, PageGeom, ScrollPos } from '../../lib/coordinates/coords';
import { anchorScroll } from '../../lib/coordinates/coords';
import type { Layout, PageLayoutMode } from '../../lib/coordinates/layout';
import { fitZoom, layoutPages, pageIndexAt, rowTopOf } from '../../lib/coordinates/layout';
import type { FitMode, Rotation } from '../../types/model';

export interface ZoomController {
  registerScroller(el: HTMLElement | null): void;
  pagesGeom(): PageGeom[];
  /** `openings`: as the pages would be opened, when not as they are. */
  layoutFor(zoom: number, geoms?: PageGeom[], openings?: readonly Opening[]): Layout;
  setZoomAnchored(zoom: number, anchor?: AnchorPoint, fitMode?: FitMode): void;
  zoomStep(direction: 1 | -1): void;
  applyFit(mode: 'fit-page' | 'fit-width'): void;
  refreshFit(): void;
  /** Opens the pages as given and scrolls to where `top` says, and to `left`
   * when given, in the one frame: a step of a motion that keeps a line still
   * on screen. */
  setOpenings(openings: readonly Opening[], top: (layout: Layout) => number, left?: number): void;
  /** Where the view really is (the store lags the DOM by up to a frame). */
  scrollTop(): number;
  scrollLeft(): number;
  /** Switches between single pages and spreads, keeping the page being read
   * in view and re-fitting when a fit mode is in effect. */
  setPageLayout(mode: PageLayoutMode): void;
}

export function createZoomController(doc: DocumentStore, vp: ViewportStore): ZoomController {
  let scroller: HTMLElement | null = null;

  function pagesGeom(): PageGeom[] {
    return doc.state.pages.map((p) => ({
      widthPt: p.widthPt,
      heightPt: p.heightPt,
      rotation: ((p.baseRotation + p.userRotation + vp.state.viewRotation) % 360) as Rotation,
    }));
  }

  function layoutFor(
    zoom: number,
    geoms: PageGeom[] = pagesGeom(),
    openings: readonly Opening[] = vp.state.openings
  ): Layout {
    const grown =
      openings.length > 0
        ? new Map(openings.map((o) => [o.page, grownBy(openings, o.page) * zoom]))
        : undefined;
    return layoutPages(geoms, zoom, {
      grown,
      gap: PAGE_GAP,
      padding: VIEW_PADDING,
      containerW: vp.state.containerW,
      mode: vp.state.pageLayout,
      gutter: SPREAD_GUTTER,
    });
  }

  function setZoomAnchored(zoom: number, anchor?: AnchorPoint, fitMode: FitMode = 'custom') {
    const target = clampZoom(zoom);
    if (target === vp.state.zoom) {
      vp.setState('fitMode', fitMode);
      return;
    }
    // The scroll element is the source of truth for the current position, not
    // vp.state: the store is written from a rAF-throttled scroll handler and
    // so lags the DOM by up to a frame. Anchoring off the stale value made
    // every step of a continuous gesture compound the same offset, which is
    // what walked the page out from under the cursor mid-pinch.
    const from: ScrollPos = scroller
      ? { top: scroller.scrollTop, left: scroller.scrollLeft }
      : { top: vp.state.scrollTop, left: vp.state.scrollLeft };
    const point = anchor ?? { x: vp.state.containerW / 2, y: vp.state.containerH / 2 };
    const geoms = pagesGeom();
    const oldLayout = layoutFor(vp.state.zoom, geoms);
    const newLayout = layoutFor(target, geoms);
    const next = anchorScroll(oldLayout, newLayout, from, point);
    vp.setState({ zoom: target, fitMode });
    if (scroller) {
      // Zoom and scroll must land in the SAME frame. Handing the scroll off to
      // rAF (as this used to) let the browser paint one frame at the new zoom
      // with the old offset — a visible jump on every step of a gesture.
      //
      // Assigning here is safe because the setState above has already flushed
      // the canvas's new size to the DOM, so the browser clamps against the
      // right bounds. That holds for every caller today — rAF callbacks, the
      // ResizeObserver, and Solid's delegated event handlers all run outside
      // any batch. It would NOT hold inside an explicit batch(), where render
      // effects are deferred to the end and this would clamp to a stale
      // scrollHeight; don't wrap a zoom call in one.
      scroller.scrollTop = next.top;
      scroller.scrollLeft = next.left;
      // Publish what the browser actually settled on, so the next step of the
      // gesture and the tile-visibility math both read a current value.
      vp.setState({ scrollTop: scroller.scrollTop, scrollLeft: scroller.scrollLeft });
    }
  }

  function zoomStep(direction: 1 | -1) {
    const steps = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5, 6];
    const z = vp.state.zoom;
    const next =
      direction > 0
        ? (steps.find((s) => s > z + 1e-6) ?? steps[steps.length - 1]!)
        : ([...steps].reverse().find((s) => s < z - 1e-6) ?? steps[0]!);
    setZoomAnchored(next);
  }

  function applyFit(mode: 'fit-page' | 'fit-width') {
    // The spread holding the current page is what fits, in a spread layout.
    const zoom = fitZoom(
      pagesGeom(),
      vp.state.currentPage,
      mode,
      { w: vp.state.containerW, h: vp.state.containerH, margin: VIEW_PADDING },
      vp.state.pageLayout,
      SPREAD_GUTTER
    );
    if (zoom === null) return;
    setZoomAnchored(zoom, undefined, mode);
  }

  function setPageLayout(mode: PageLayoutMode) {
    if (mode === vp.state.pageLayout) return;
    // Hold on to the page being read, as a fraction down its row: the rows
    // themselves change, so a scroll offset would land somewhere else.
    const before = layoutFor(vp.state.zoom);
    const top = scroller ? scroller.scrollTop : vp.state.scrollTop;
    const page = vp.state.currentPage;
    const rowTop = rowTopOf(before, page);
    const rowH = before.rows?.[before.rowOf?.[page] ?? -1]?.height ?? before.heights[page];
    const fraction =
      rowTop === undefined || !rowH
        ? 0
        : Math.min(1, Math.max(0, (top + VIEW_PADDING - rowTop) / rowH));
    vp.setState('pageLayout', mode);
    refreshFit();
    const after = layoutFor(vp.state.zoom);
    const nextTop = rowTopOf(after, page);
    const r = after.rowOf?.[page];
    const nextH = (r !== undefined ? after.rows?.[r]?.height : undefined) ?? after.heights[page];
    if (nextTop === undefined || nextH === undefined) return;
    const target = Math.max(0, nextTop - VIEW_PADDING + fraction * nextH);
    if (scroller) {
      scroller.scrollTop = target;
      vp.setState({
        scrollTop: scroller.scrollTop,
        scrollLeft: scroller.scrollLeft,
        currentPage: pageIndexAt(after, scroller.scrollTop + vp.state.containerH * 0.4),
      });
    } else {
      vp.requestScrollToPosition(target, 0);
    }
  }

  function refreshFit() {
    if (vp.state.fitMode === 'fit-page' || vp.state.fitMode === 'fit-width') {
      applyFit(vp.state.fitMode);
    }
  }

  function setOpenings(
    openings: readonly Opening[],
    top: (layout: Layout) => number,
    left?: number
  ) {
    vp.setState('openings', openings);
    const next = Math.max(0, top(layoutFor(vp.state.zoom)));
    // Both in one frame, outside any batch: see setZoomAnchored.
    if (scroller) scroller.scrollTop = next;
    vp.setState('scrollTop', scroller ? scroller.scrollTop : next);
    if (left === undefined) return;
    if (scroller) scroller.scrollLeft = left;
    vp.setState('scrollLeft', scroller ? scroller.scrollLeft : left);
  }

  return {
    registerScroller(el: HTMLElement | null) {
      scroller = el;
    },
    pagesGeom,
    layoutFor,
    setZoomAnchored,
    zoomStep,
    applyFit,
    refreshFit,
    setOpenings,
    scrollTop: () => scroller?.scrollTop ?? vp.state.scrollTop,
    scrollLeft: () => scroller?.scrollLeft ?? vp.state.scrollLeft,
    setPageLayout,
  };
}
