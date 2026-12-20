/** Thumbnail list: virtualized (only near-viewport thumbs mount an <img>),
 * current-page tracking, click navigation and selection (pageSelection.ts),
 * and edit-mode page operations on the selection (drag reorder, rotate,
 * duplicate, delete, add blank page, a PDF dropped from the desktop inserted
 * at the drop line). Auto-scrolls to keep the current page's thumbnail in
 * view as the main viewer scrolls. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
  useContext,
} from 'solid-js';
import { renderUrl } from '../../lib/rendering/renderSource';
import { pagesInverted } from '../../stores/settings';
import type { Layout } from '../../lib/coordinates/layout';
import { visibleRange } from '../../lib/coordinates/layout';
import {
  cornerDragScale,
  pageViewportFraction,
  scrollForPageFraction,
  viewportOriginFraction,
} from '../../lib/coordinates/viewportIndicator';
import IconButton from '../../components/IconButton';
import {
  IconChevronDown,
  IconChevronUp,
  IconDuplicate,
  IconPlus,
  IconRotate,
  IconTrash,
} from '../../components/icons';
import { addBlankPageAfter } from '../editor/editorActions';
import type { Rotation } from '../../types/model';
import { TabContext } from '../../app/TabContext';
import { jumpToPage } from '../viewer/navHistory';
import { popupMenu } from '../../lib/nativeMenu';
import ThumbMarks, { ThumbCount } from '../compare/ThumbMarks';
import { comparing } from '../compare/compareStore';
import { thumbnailMenuEntries } from '../viewer/pageMenu';
import { beginPointerDrag } from '../projects/pointerDrag';
import { pageLabelsOf } from '../viewer/pageLabelsStore';
import { pageDisplayLabel } from '../../lib/pageLabels';
import { thumbDropIndex } from './thumbDrop';
import { rasterSource } from '../document/pageOps';
import {
  canDeletePages,
  deletePages,
  duplicatePages,
  insertPagesFromFile,
  movePages,
  movesPages,
  rotatePages,
} from '../editor/pageActions';
import {
  clickSelection,
  NO_SELECTION,
  pageSelectionOf,
  selectAllPages,
  showsSelection,
  targetsFor,
} from './pageSelection';
import { registerThumbFileDrop } from './thumbFileDrop';
import { IS_MAC } from '../../lib/platform';

const THUMB_W = 148;
const SLOT_PAD = 30; // label + spacing
const GAP = 10;

export default function PageThumbnails() {
  const tab = useContext(TabContext)!;
  const { documentStore, viewport: vp, zoom } = tab;
  const doc = documentStore.state;
  const labels = createMemo(() => pageLabelsOf(doc));
  let scroller!: HTMLDivElement;
  const [scrollTop, setScrollTop] = createSignal(0);
  const [viewH, setViewH] = createSignal(600);
  /** Where a reorder drag would insert the page: before that index, or
   * after the last page at the page count. */
  const [dropIndex, setDropIndex] = createSignal<number | null>(null);
  const [panPage, setPanPage] = createSignal<number | null>(null);
  const [zoomPage, setZoomPage] = createSignal<number | null>(null);
  const [selection, setSelection] = pageSelectionOf(tab);
  const pageIds = () => doc.pages.map((p) => p.id);
  const isSelected = (i: number) => {
    const sel = selection();
    const id = doc.pages[i]?.id;
    return id !== undefined && sel.ids.has(id) && showsSelection(sel, vp.state.editMode);
  };
  /** What an operation on page `i` acts on: the selection, if `i` is in it. */
  const targets = (i: number) => targetsFor(selection(), pageIds(), i);
  const countLabel = (i: number, single: string, several: (n: number) => string) => {
    const n = targets(i).length;
    return n > 1 ? several(n) : single;
  };

  onMount(() => {
    setViewH(scroller.clientHeight || 600);
    const ro = new ResizeObserver((es) => {
      const h = es[0]?.contentRect.height;
      if (h) setViewH(h);
    });
    ro.observe(scroller);
    onCleanup(() => ro.disconnect());
  });

  const geom = createMemo(() =>
    doc.pages.map((p) => {
      const rot = (p.baseRotation + p.userRotation + vp.state.viewRotation) % 360;
      const [w, h] = rot % 180 === 0 ? [p.widthPt, p.heightPt] : [p.heightPt, p.widthPt];
      return { thumbH: (h / w) * THUMB_W, rot: rot as Rotation, srcIndex: p.srcIndex, id: p.id };
    })
  );

  const layout = createMemo<Layout>(() => {
    const tops: number[] = [];
    const heights: number[] = [];
    let y = 12;
    for (const g of geom()) {
      tops.push(y);
      const slotH = g.thumbH + SLOT_PAD;
      heights.push(slotH);
      y += slotH + GAP;
    }
    return {
      tops,
      heights,
      lefts: [],
      widths: [],
      totalH: y + 12,
      totalW: THUMB_W,
    };
  });

  const range = createMemo(() => visibleRange(layout(), scrollTop(), viewH(), viewH()));
  const indices = createMemo(() => {
    const [a, b] = range();
    return Array.from({ length: Math.max(0, b - a + 1) }, (_, k) => a + k);
  });

  // The main viewer's page layout, so each thumbnail can show which slice of
  // its page is on screen. Memoized on zoom / rotation / container width and
  // deliberately NOT on scrollTop: recomputing an O(pages) layout on every
  // scroll frame would make the sidebar the bottleneck on long documents.
  const mainLayout = createMemo(() => zoom.layoutFor(vp.state.zoom));

  // Follow the main viewer, but continuously rather than in page-sized steps.
  //
  // Keying this off `currentPage` alone meant nothing moved while you scrolled
  // through a page and then the sidebar snapped a whole thumbnail the instant
  // the index ticked over. Instead we track how far through the current page
  // the main view actually is, project that onto the sidebar's own layout, and
  // ease toward it — so the sidebar glides as you scroll and never lurches on
  // arrival at a page boundary.
  //
  // The deadzone is what keeps this from fighting you: while the tracked point
  // sits in the middle half of the sidebar nothing moves at all, so scrolling
  // the sidebar by hand is left alone.
  let followRaf = 0;
  let followTarget: number | null = null;
  // When the user last scrolled the sidebar themselves. The easing below
  // writes scrollTop every frame, so without this a wheel turn made while a
  // follow was in flight was pulled straight back: the sidebar "sometimes"
  // refused to scroll. Their input wins, and following waits a moment.
  let userScrolledAt = -Infinity;
  const USER_SCROLL_HOLD_MS = 1200;
  const userScrolled = () => {
    userScrolledAt = performance.now();
    followTarget = null;
    if (followRaf) {
      cancelAnimationFrame(followRaf);
      followRaf = 0;
    }
  };
  const stepFollow = () => {
    followRaf = 0;
    if (followTarget === null) return;
    const delta = followTarget - scroller.scrollTop;
    if (Math.abs(delta) < 0.5) {
      scroller.scrollTop = followTarget;
      followTarget = null;
      return;
    }
    scroller.scrollTop += delta * 0.18;
    followRaf = requestAnimationFrame(stepFollow);
  };
  onCleanup(() => {
    if (followRaf) cancelAnimationFrame(followRaf);
  });

  createEffect(() => {
    const l = layout();
    const page = vp.state.currentPage;
    const top = l.tops[page];
    const height = l.heights[page];
    if (top === undefined || height === undefined) return;
    // A drag is steering the main view from this sidebar; scrolling the
    // sidebar now would slide the thumbnail out from under the pointer.
    if (panPage() !== null || zoomPage() !== null) return;
    if (performance.now() - userScrolledAt < USER_SCROLL_HOLD_MS) return;

    // How far through the current page the main viewer sits, 0..1.
    const ml = mainLayout();
    const mTop = ml.tops[page];
    const mH = ml.heights[page];
    const progress =
      mTop === undefined || !mH ? 0 : Math.min(1, Math.max(0, (vp.state.scrollTop - mTop) / mH));

    // The same point in the sidebar's layout, and the band we keep it inside.
    const pos = top + progress * height;
    const view = viewH();
    const margin = view * 0.25;
    const from = followTarget ?? scroller.scrollTop;
    let target = from;
    if (pos - from < margin) target = pos - margin;
    else if (pos - from > view - margin) target = pos - (view - margin);
    target = Math.max(0, Math.min(Math.max(0, l.totalH - view), target));
    if (Math.abs(target - scroller.scrollTop) < 0.5) return;

    followTarget = target;
    // Honour reduced-motion by landing immediately instead of easing.
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
      scroller.scrollTop = target;
      followTarget = null;
      return;
    }
    if (!followRaf) followRaf = requestAnimationFrame(stepFollow);
  });

  const viewOf = () => ({
    scrollTop: vp.state.scrollTop,
    scrollLeft: vp.state.scrollLeft,
    containerW: vp.state.containerW,
    containerH: vp.state.containerH,
  });

  const indicatorFor = (i: number) =>
    pageViewportFraction(mainLayout(), i, {
      scrollTop: vp.state.scrollTop,
      scrollLeft: vp.state.scrollLeft,
      containerW: vp.state.containerW,
      containerH: vp.state.containerH,
    });

  // There is one zoom, so there is one grip, and it belongs on the LAST page
  // the view touches: that is where the viewport's bottom-right corner
  // actually falls. Picking by visible area instead left the grip stranded on
  // the upper page while you scrolled into the next one.
  const gripPage = createMemo(() => {
    const l = mainLayout();
    const view = {
      scrollTop: vp.state.scrollTop,
      scrollLeft: vp.state.scrollLeft,
      containerW: vp.state.containerW,
      containerH: vp.state.containerH,
    };
    const [first, last] = visibleRange(l, vp.state.scrollTop, vp.state.containerH, 0);
    for (let i = last; i >= first; i--) {
      if (pageViewportFraction(l, i, view)) return i;
    }
    return -1;
  });

  // Both drags run their listeners on `window`, not on the box: the thumbnail
  // can unmount mid-gesture — the page scrolls out of the main view, or the
  // sidebar's virtualization drops that row — and element-bound listeners
  // would take the drag down with it, stalling the gesture halfway.
  let endDrag: (() => void) | null = null;
  onCleanup(() => endDrag?.());

  const trackDrag = (onMove: (ev: PointerEvent) => void, onDone: () => void) => {
    const move = (ev: PointerEvent) => onMove(ev);
    const finish = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', finish);
      window.removeEventListener('pointercancel', finish);
      endDrag = null;
      onDone();
    };
    endDrag?.();
    endDrag = finish;
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', finish);
    window.addEventListener('pointercancel', finish);
  };

  // Drag the box to pan the main view. The new position is always the fraction
  // the box started at plus the *total* pointer delta, never an incremental
  // step, so the scroll updates we cause feeding back into the box's position
  // cannot accumulate drift.
  const startPan = (e: PointerEvent, i: number) => {
    if (vp.state.editMode) return; // edit mode: the reorder drag owns the thumb
    // The DRAWN box is clipped to the page; its origin would read 0 whenever
    // the view starts above this page, teleporting instead of panning. Anchor
    // on the unclipped viewport origin.
    const start = viewportOriginFraction(mainLayout(), i, viewOf());
    const thumbH = geom()[i]?.thumbH;
    if (!start || !thumbH) return;
    e.preventDefault();
    e.stopPropagation();

    const x0 = e.clientX;
    const y0 = e.clientY;
    setPanPage(i);

    trackDrag(
      // A drag callback is an event handler; the rule cannot see through
      // trackDrag to know that. Reading the layout as it is at each pointer
      // move is exactly the intent.
      // eslint-disable-next-line solid/reactivity
      (ev) => {
        const pos = scrollForPageFraction(
          mainLayout(),
          i,
          start.x + (ev.clientX - x0) / THUMB_W,
          start.y + (ev.clientY - y0) / thumbH
        );
        if (pos) vp.requestScrollToPosition(pos.top, pos.left);
      },
      () => setPanPage(null)
    );
  };

  // Drag the corner grip to resize the box, which *is* a zoom change: the box
  // is the viewport measured against the page, so its size is proportional to
  // 1/zoom. A bigger box means more page on screen — zoom out — and vice versa.
  const startZoomDrag = (e: PointerEvent, i: number) => {
    if (vp.state.editMode) return;
    const start = viewportOriginFraction(mainLayout(), i, viewOf());
    const thumbH = geom()[i]?.thumbH;
    const l0 = mainLayout();
    const pageW = l0.widths[i];
    const pageH = l0.heights[i];
    if (!start || !thumbH || !pageW || !pageH) return;
    e.preventDefault();
    e.stopPropagation(); // the box below this grip pans; the grip zooms

    const x0 = e.clientX;
    const y0 = e.clientY;
    // Scale against the UNCLIPPED viewport, not the drawn box. When the view
    // straddles two pages the box on the lower one is only a sliver, and
    // scaling off a sliver turns a small drag into a huge zoom jump. The
    // viewport's full size is also what makes the drag 1:1: growing it by 10px
    // moves its bottom edge — and so the grip — by exactly 10px.
    const w0 = (vp.state.containerW / pageW) * THUMB_W;
    const h0 = (vp.state.containerH / pageH) * thumbH;
    const startZoom = vp.state.zoom;
    setZoomPage(i);

    trackDrag(
      (ev) => {
        // Anchor the viewport's top-left: a bottom-right grip must grow the
        // box away from its origin, not recentre the view under the cursor.
        // setZoomAnchored clamps to the zoom limits for us.
        const scale = cornerDragScale(w0, h0, ev.clientX - x0, ev.clientY - y0);
        zoom.setZoomAnchored(startZoom / scale, { x: 0, y: 0 });

        // Then re-pin the view to the fraction this gesture STARTED at,
        // reading the zoom back so a clamp at the limits is accounted for.
        // Without this the drag walks: setZoomAnchored anchors off the live
        // scrollTop, and zooming out near the end of a document clamps that
        // value, so every pointermove compounds the last one's error until you
        // land on page one. Deriving from the start fraction makes each move
        // absolute, so the view also returns exactly where it was if you drag
        // back the other way.
        const pos = scrollForPageFraction(zoom.layoutFor(vp.state.zoom), i, start.x, start.y);
        if (pos) vp.requestScrollToPosition(pos.top, pos.left);
      },
      () => setZoomPage(null)
    );
  };

  const thumbUrl = (i: number) => {
    const g = geom()[i];
    const p = doc.pages[i];
    const from = rasterSource(p, doc);
    if (!g || !p || !from) return null;
    const rotW = g.rot % 180 === 0 ? p.widthPt : p.heightPt;
    const scale = (THUMB_W * vp.state.dpr) / rotW;
    const scaleMilli = Math.max(20, Math.round((scale * 1000) / 10) * 10);
    return renderUrl({
      docId: from.docId,
      srcIndex: from.srcIndex,
      rotation: g.rot,
      scaleMilli,
      generation: from.generation,
      kind: 'thumb',
      invert: pagesInverted(),
    });
  };

  /** The insertion index under a point, or null outside the list. */
  const dropIndexAt = (x: number, y: number): number | null => {
    const rect = scroller.getBoundingClientRect();
    if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) return null;
    return thumbDropIndex(layout(), y - rect.top + scroller.scrollTop);
  };

  /** A reorder drag, in edit mode: the page, or the whole selection when
   * the page is part of one. Pointer events, not HTML5 drag and drop, which
   * the webview hands to the native file drop (see pointerDrag.ts). */
  const startReorder = (e: PointerEvent, from: number) => {
    if (!vp.state.editMode) return;
    const moving = targets(from);
    beginPointerDrag<number>(e, {
      label: moving.length > 1 ? `${moving.length} pages` : `Page ${from + 1}`,
      // The thumbnail itself is a button; only the controls beside it, and
      // the context menu's own press, keep their pointer.
      ignore: '.thumb-ops',
      targetAt: (x, y) => {
        const to = dropIndexAt(x, y);
        return to === null || !movesPages(tab, moving, to) ? null : to;
      },
      onHover: setDropIndex,
      onDrop: (to) => movePages(tab, moving, to),
    });
  };

  // A PDF dropped from the desktop onto the list in edit mode inserts its
  // pages at the line (see thumbFileDrop.ts); elsewhere it opens as a tab.
  createEffect(() => {
    if (!vp.state.editMode || !doc.loaded) return;
    const unregister = registerThumbFileDrop({
      indexAt: dropIndexAt,
      hover: setDropIndex,
      drop: (index, path) => void insertPagesFromFile(tab, index, path),
    });
    onCleanup(unregister);
  });

  const select = (e: MouseEvent, i: number) => {
    const mods = { range: e.shiftKey, toggle: IS_MAC ? e.metaKey : e.ctrlKey };
    setSelection(clickSelection(selection(), pageIds(), i, mods));
    // A plain click is also navigation; one that edits the selection is not.
    if (!mods.range && !mods.toggle) jumpToPage(tab, i);
  };

  /** Keys while the list has focus: select all, clear, and in edit mode
   * delete the selected pages. Stopped here, so the document's own Delete
   * (a selected annotation) and the webview's Select All never see them. */
  const onListKey = (e: KeyboardEvent) => {
    const mod = IS_MAC ? e.metaKey : e.ctrlKey;
    if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      e.stopPropagation();
      setSelection(selectAllPages(pageIds()));
      return;
    }
    const sel = selection();
    if (!showsSelection(sel, vp.state.editMode)) return;
    if (e.key === 'Escape') {
      e.stopPropagation();
      setSelection(NO_SELECTION);
      return;
    }
    if (vp.state.editMode && !mod && (e.key === 'Delete' || e.key === 'Backspace')) {
      e.preventDefault();
      e.stopPropagation();
      deletePages(
        tab,
        pageIds().filter((id) => sel.ids.has(id))
      );
    }
  };

  return (
    <>
      <div
        class="sidebar-scroll"
        ref={scroller}
        onScroll={() => setScrollTop(scroller.scrollTop)}
        onWheel={userScrolled}
        onTouchStart={userScrolled}
        tabindex="-1"
        onKeyDown={(e) => {
          if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(e.key))
            userScrolled();
          onListKey(e);
        }}
        onPointerDown={(e) => {
          // A press on the scrollbar itself lands on the scroller, not a thumb.
          if (e.target === scroller) userScrolled();
          // WebKit gives a clicked button no focus; the list takes it, so
          // its keys (Select All, Delete) reach it.
          if (!(e.target as Element).closest('.thumb-ops')) scroller.focus({ preventScroll: true });
        }}
      >
        <div style={{ height: `${layout().totalH}px`, position: 'relative' }}>
          <For each={indices()}>
            {(i) => {
              const g = () => geom()[i];
              return (
                <Show when={g()}>
                  <div
                    class="thumb-slot"
                    classList={{
                      'is-current': vp.state.currentPage === i,
                      'is-selected': isSelected(i),
                      'is-drop-before': dropIndex() === i,
                      'is-drop-after': i === doc.pages.length - 1 && dropIndex() === i + 1,
                    }}
                    style={{ top: `${layout().tops[i]}px`, height: `${layout().heights[i]}px` }}
                    onPointerDown={(e) => startReorder(e, i)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      // A page outside the selection is taken on its own, as
                      // a click would; inside it, the menu acts on them all.
                      const id = doc.pages[i]?.id;
                      if (id !== undefined && !selection().ids.has(id)) {
                        setSelection(
                          clickSelection(selection(), pageIds(), i, {
                            range: false,
                            toggle: false,
                          })
                        );
                      }
                      void popupMenu(thumbnailMenuEntries(tab, i));
                    }}
                  >
                    <button
                      type="button"
                      class="thumb-btn"
                      style={{ height: `${g()!.thumbH}px` }}
                      onClick={(e) => select(e, i)}
                      aria-label={`Go to page ${i + 1}`}
                      aria-current={vp.state.currentPage === i ? 'page' : undefined}
                      aria-pressed={isSelected(i)}
                    >
                      <Show
                        when={thumbUrl(i)}
                        fallback={<div class="thumb-blank" aria-hidden="true" />}
                      >
                        <img src={thumbUrl(i)!} alt="" loading="lazy" draggable={false} />
                      </Show>
                    </button>
                    <Show when={indicatorFor(i)}>
                      {(frac) => (
                        <div
                          class="thumb-viewport"
                          classList={{
                            'is-panning': panPage() === i,
                            'is-zooming': zoomPage() === i,
                            'is-static': vp.state.editMode,
                          }}
                          style={{
                            left: `${frac().x * THUMB_W}px`,
                            top: `${frac().y * g()!.thumbH}px`,
                            width: `${frac().w * THUMB_W}px`,
                            height: `${frac().h * g()!.thumbH}px`,
                          }}
                          onPointerDown={(e) => startPan(e, i)}
                          onClick={(e) => e.stopPropagation()}
                          aria-hidden="true"
                        >
                          <Show when={gripPage() === i}>
                            <span
                              class="thumb-viewport-grip"
                              onPointerDown={(e) => startZoomDrag(e, i)}
                            />
                          </Show>
                        </div>
                      )}
                    </Show>
                    <Show when={comparing(tab)}>
                      <ThumbMarks tab={tab} page={i} width={THUMB_W} />
                    </Show>
                    <div class="thumb-meta">
                      <span class="thumb-num">{pageDisplayLabel(labels(), i)}</span>
                      <Show when={comparing(tab) && !vp.state.editMode}>
                        <ThumbCount tab={tab} page={i} />
                      </Show>
                      <Show when={vp.state.editMode}>
                        <span class="thumb-ops">
                          <IconButton
                            label={`Move page ${i + 1} up`}
                            disabled={i === 0}
                            onClick={() =>
                              documentStore.apply({
                                type: 'reorder',
                                pageId: doc.pages[i]!.id,
                                toIndex: i - 1,
                              })
                            }
                          >
                            <IconChevronUp />
                          </IconButton>
                          <IconButton
                            label={`Move page ${i + 1} down`}
                            disabled={i >= doc.pages.length - 1}
                            onClick={() =>
                              documentStore.apply({
                                type: 'reorder',
                                pageId: doc.pages[i]!.id,
                                toIndex: i + 1,
                              })
                            }
                          >
                            <IconChevronDown />
                          </IconButton>
                          <IconButton
                            label={countLabel(
                              i,
                              `Rotate page ${i + 1} 90 degrees`,
                              (n) => `Rotate ${n} selected pages 90 degrees`
                            )}
                            onClick={() => rotatePages(tab, targets(i), 90)}
                          >
                            <IconRotate />
                          </IconButton>
                          <IconButton
                            label={countLabel(
                              i,
                              `Duplicate page ${i + 1}`,
                              (n) => `Duplicate ${n} selected pages`
                            )}
                            onClick={() => duplicatePages(tab, targets(i))}
                          >
                            <IconDuplicate />
                          </IconButton>
                          <IconButton
                            label={countLabel(
                              i,
                              `Delete page ${i + 1}`,
                              (n) => `Delete ${n} selected pages`
                            )}
                            disabled={!canDeletePages(tab, targets(i))}
                            onClick={() => deletePages(tab, targets(i))}
                          >
                            <IconTrash />
                          </IconButton>
                        </span>
                      </Show>
                    </div>
                  </div>
                </Show>
              );
            }}
          </For>
        </div>
      </div>
      <Show when={vp.state.editMode}>
        <div class="sidebar-footer">
          <button
            type="button"
            class="secondary-btn"
            onClick={() => addBlankPageAfter(documentStore, vp.state.currentPage)}
          >
            <IconPlus /> Blank page
          </button>
        </div>
      </Show>
    </>
  );
}
