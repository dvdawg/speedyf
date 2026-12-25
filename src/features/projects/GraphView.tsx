/** The citation graph of the middle column's scope: who cites whom among
 * the items of a project, or of the whole library under All items.
 *
 * One engine read gives the nodes and the edges between them (projects.md
 * §8); graphLayout.ts says where they go (a force layout spaced for the
 * labels, roughly oldest to newest left to right, untangled to cut edge
 * crossings); this draws them as inline SVG and handles the pointer and the
 * keyboard. Only items with a citation inside the set are drawn; the rest
 * are counted in one chip that leads to the list.
 *
 * Quiet by default, emphatic on request. At rest the edges are faint,
 * barely curved and without arrowheads, and every item is labelled by its
 * alpha label ("ZD24a") when the graph is small enough to label whole; in a
 * larger one only the most cited are. Hovering shows a small card and
 * a ring, nothing else. Emphasis follows the selection, from a click, the
 * keyboard, or the list: the selected item's citations come forward with
 * arrowheads, what it cites solid and what cites it dashed, its neighbours
 * are labelled, and the rest recedes. A click on the background lets the
 * emphasis go and keeps the store's selection, so the detail column stays;
 * Escape lets the selection itself go.
 * Nothing lights up during a pan or a drag but the dragged node.
 *
 * A label sits beside its dot, right or left, or above or below it,
 * whichever side is clear of other labels and dots and crosses the
 * fewest edges (graphLayout.ts placeLabels); it keeps its side until
 * another is clearly better, so zooming does not make labels hop.
 *
 * Zoom spreads the positions, not the drawing: dots, strokes and labels
 * keep their size, so zooming in makes room and more labels fit. Zoom
 * buttons, Fit and the first arrival animate briefly, unless reduced
 * motion is asked for. A dragged node stays where it was put, across
 * sessions (graphPositions.ts), until Reset layout.
 *
 * A small graph fills its canvas the same way: its positions are spread,
 * x and y each by a capped factor (graphFit.ts), before zoom and pan, and
 * Fit frames the spread drawing. Positions are kept in layout units, so a
 * resize respreads without rerunning the layout or touching a dragged
 * node's stored place. Time order is only the layout's quiet bias; no
 * axis or older / newer hint is drawn.
 *
 * The data is read when the view mounts, when the scope changes, and on
 * every library:changed, sequenced like the store's reads so a slow earlier
 * answer never overwrites a later one.
 *
 * Pointer handling is pointer events, like the rest of the screen
 * (pointerDrag.ts says why): a press that moves under the threshold is a
 * click; past it, on a node it moves the node, on the background it pans.
 *
 * Two extras, both off until asked for. Missing works (the Missing toggle)
 * are references several items cite that the library lacks: ghost nodes,
 * a dashed outline and no fill, unlabelled until hovered or picked, joined
 * to their citers by edges in the ordinary rest style. They take part in
 * the layout and its untangling but are never persisted. A focus (Show in
 * graph, from the detail column) narrows the graph to one item's
 * neighbourhood, one or two citation steps out, with the item pinned in
 * the middle; its dragged positions are kept under their own key, and
 * Escape or × goes back to the scope's graph.
 *
 * Cited with (the View popover, in a project) adds ghosts for works the
 * library often cites alongside the members (CitedWith.tsx). They are
 * drawn in the missing works' ghost style but take no part in the layout:
 * each sits near the members it is cited with, joined to them by faint
 * dashed lines, so turning them on moves nothing.
 *
 * The View popover also picks how busy the rest is: every edge or only
 * those of the hovered or selected node, many labels or few or none until
 * hovered, and whether items with no edge are drawn (in rows under the
 * layout, which is not rerun) or counted in the chip. The choices are kept
 * across sessions (graphViewPrefs.ts); the defaults draw today's graph.
 *
 * Find (the middle column's search field, which shows over the graph too)
 * spotlights rather than filters: the matches keep their strength and
 * their labels, the rest and their edges fade as for a selection, and
 * nothing moves. Enter and Shift+Enter step through the matches in
 * reading order, panning to each and selecting it.
 *
 * Hover, labels and emphasis touch only the nodes they change: each is a
 * selector or a keyed store read per node, and the layout never reruns for
 * any of them. */
import {
  createEffect,
  createMemo,
  createSelector,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from 'solid-js';
import { createStore, reconcile, unwrap } from 'solid-js/store';
import { engine } from '../../lib/transport/engine';
import type {
  CoCitedWork,
  ItemSuggestion,
  Graph,
  GraphEdge,
  MissingWork,
  Paper,
  PaperRow,
} from '../../types/engine';
import GraphHoverCard, { GhostHoverCard } from './GraphHoverCard';
import {
  LABEL_GAP,
  LABEL_GAP_Y,
  LABEL_HEIGHT,
  labelWidth,
  layoutGraph,
  nodeLabel,
  placeLabels,
  uniqueLabels,
} from './graphLayout';
import type { LabelBox, LabelObstacles, LabelSide, NodeBox, Point } from './graphLayout';
import { clearPositions, loadPositions, positionsKey, savePositions } from './graphPositions';
import { registerGraphControls, registerGraphFind } from './screenIntents';
import { fold, matchesTerms, queryTerms, rowSearchText } from './itemMatch';
import { ghostId, ghostLabel, referenceText } from './MissingWorks';
import { openPaper } from './openPaper';
import { IconClose } from '../../components/icons';
import MathText, { plainMath } from '../../components/MathText';
import { DRAG_THRESHOLD } from './pointerDrag';
import { projectsStore } from './projectsStore';
import { citedWithLabel, citedWithText, withGhostId } from './CitedWith';
import ViewMenu from './GraphViewMenu';
import FolderMenu from './GraphFolderMenu';
import {
  HUB_FROM,
  cloudRadius,
  fanOffset,
  layoutHubs,
  planHubs,
  satelliteOffset,
} from './graphHubs';
import {
  boundsOf,
  fitTransform as frame,
  NO_SPREAD,
  spreadFor,
  spreadPoint,
  unspreadPoint,
} from './graphFit';
import type { Spread, Transform } from './graphFit';

/** Room around the drawing when it is fitted, in pixels: the controls and
 * the chip sit along the top, the legend low on the right. Label widths
 * are part of what is fitted, so this is clear space. */
const PAD = { top: 44, right: 32, bottom: 28, left: 32 };
/** What the canvas is taken to be before it has been measured, or where
 * nothing can measure it. */
const FALLBACK = { width: 640, height: 480 };
const MIN_ZOOM = 0.25;
const MAX_ZOOM = 6;
/** Node radii by cited-by count within the view, on a square-root scale. */
const RADIUS_MIN = 3.5;
const RADIUS_MAX = 7.5;
/** A missing work's dot: small, whoever cites it. */
const GHOST_RADIUS = 4;
/** An item drawn beside its hub, at rest: a small filled dot. */
const SATELLITE_RADIUS = 2.2;
/** From this zoom a hub's dots get labels too, room permitting. */
const SATELLITE_LABEL_ZOOM = 1.6;
/** Every node answers clicks within this radius, however small its dot is
 * drawn. Ghosts have no fill, and an unfilled circle only takes clicks on
 * its outline, which made missing works nearly impossible to hit. */
const HIT_RADIUS = 12;
/** How far an edge bows from the straight line, as a share of its length;
 * a citation running both ways bows further so the pair separates. */
const BOW = 0.06;
const BOW_MUTUAL = 0.22;
/** The arrowhead's length. An emphasised edge stops at the head's base and
 * the head runs on to just short of the rim, so the line never shows past
 * the narrowing tip or through a translucent head. */
const ARROW = 6;
/** The head sits this far (px) ahead of where its line stops, clear of the
 * line's round cap. */
const ARROW_GAP = 1;
/** Labels under Few: the most cited this many. */
const TOP_LABELS = 8;
/** Up to this many connected items, every label is a candidate at rest:
 * the layout leaves room for all of them at zoom 1. */
export const LABEL_ALL = 40;
const CARD_WIDTH = 272;
const CARD_GAP = 10;
const CARD_MARGIN = 8;
/** The hover card waits this long to appear, and this long to go. */
export const SHOW_DELAY = 250;
export const HIDE_DELAY = 120;
/** Past this many edges the rest state gets fainter still. */
const DENSE_EDGES = 60;
const ZOOM_STEP = 1.5;
const TWEEN_MS = 200;
const SETTLE_MS = 400;
/** A cited-with ghost's distance from the middle of its members. */
const WITH_REACH = 34;
/** Items with no edge, when drawn: rows of this pitch under the layout. */
const LOOSE_PITCH = { x: 96, y: 28 };
const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5));
/** Find's reading order takes nodes this close in x (px) as one column. */
const FIND_COLUMN = 24;
/** Stepping to a match off the canvas zooms in to this, if further out:
 * below it a match is hard to pick out among its neighbours. */
const READABLE_ZOOM = 0.6;

const IDENTITY: Transform = { k: 1, x: 0, y: 0 };

const clamp = (value: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, value));
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

let instances = 0;

function reducedMotion(): boolean {
  try {
    return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
  } catch {
    return false;
  }
}

/** Calls `step` with an eased 0..1 over `ms`, one frame at a time; at once
 * with 1 under reduced motion or where there are no frames. Returns a
 * cancel. */
function tween(ms: number, step: (t: number) => void, done?: () => void): () => void {
  if (reducedMotion() || typeof requestAnimationFrame !== 'function') {
    step(1);
    done?.();
    return () => {};
  }
  let frame = 0;
  let start: number | null = null;
  const tick = (now: number) => {
    if (start === null) start = now;
    const t = Math.min(1, (now - start) / ms);
    step(1 - (1 - t) ** 3);
    if (t < 1) frame = requestAnimationFrame(tick);
    else done?.();
  };
  frame = requestAnimationFrame(tick);
  return () => cancelAnimationFrame(frame);
}

/** A press that may become a drag. Below the threshold the release is a
 * click, which the element handles as usual; past it the element captures
 * the pointer and `move` gets each position until the release. Escape,
 * a lost pointer and a blurred window all end it. */
function press(
  down: PointerEvent,
  element: Element,
  handlers: { move: (x: number, y: number) => void; end: (dragged: boolean) => void }
): void {
  if (down.button !== 0) return;
  const pointerId = down.pointerId;
  const startX = down.clientX;
  const startY = down.clientY;
  let dragging = false;
  const cleanup = () => {
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', onUp);
    window.removeEventListener('pointercancel', onLost);
    window.removeEventListener('blur', onLost);
    window.removeEventListener('keydown', onKey, true);
  };
  const finish = () => {
    cleanup();
    try {
      element.releasePointerCapture(pointerId);
    } catch {
      // Never captured, or released already.
    }
    handlers.end(dragging);
  };
  const onMove = (e: PointerEvent) => {
    if (e.pointerId !== pointerId) return;
    if (!dragging) {
      if (Math.hypot(e.clientX - startX, e.clientY - startY) < DRAG_THRESHOLD) return;
      dragging = true;
      try {
        element.setPointerCapture(pointerId);
      } catch {
        // A pointer the browser no longer tracks; the moves still bubble.
      }
    }
    handlers.move(e.clientX, e.clientY);
  };
  const onUp = (e: PointerEvent) => {
    if (e.pointerId === pointerId) finish();
  };
  const onLost = () => finish();
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !dragging) return;
    e.preventDefault();
    e.stopPropagation();
    finish();
  };
  window.addEventListener('pointermove', onMove);
  window.addEventListener('pointerup', onUp);
  window.addEventListener('pointercancel', onLost);
  window.addEventListener('blur', onLost);
  window.addEventListener('keydown', onKey, true);
}

const plural = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;

export default function GraphView(props: { onMoveFocus?: (dir: -1 | 1) => void }) {
  const store = projectsStore;
  const uid = ++instances;
  const outArrow = `graph-arrow-out-${uid}`;
  const inArrow = `graph-arrow-in-${uid}`;
  const cardDomId = `graph-card-${uid}`;

  const [graph, setGraph] = createSignal<Graph | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  const [size, setSize] = createSignal(FALLBACK);
  const [view, setView] = createSignal<Transform>(IDENTITY);
  /** The node under the pointer or the keyboard focus. */
  const [hover, setHover] = createSignal<string | null>(null);
  const [cardId, setCardId] = createSignal<string | null>(null);
  const [dragging, setDragging] = createSignal<string | null>(null);
  const [panning, setPanning] = createSignal(false);
  /** 0 → 1 as the first layout of a scope arrives from a compact start. */
  const [settle, setSettle] = createSignal(1);
  /** The selection whose emphasis a background click let go. */
  const [dismissed, setDismissed] = createSignal<string | null>(null);
  /** Where the user put a node, in layout space (pixels at zoom 1). */
  const [moved, setMoved] = createStore<Record<string, Point>>({});
  /** The subfolders ticked in the Folders menu; none ticked shows all. */
  const [folderPick, setFolderPick] = createSignal<ReadonlySet<string>>(new Set());
  /** Full records read for the hover card, for the life of the view. */
  const [papers, setPapers] = createSignal<ReadonlyMap<string, Paper | null>>(new Map());
  let canvas: HTMLDivElement | undefined;
  let svg: SVGSVGElement | undefined;
  let cardEl: HTMLDivElement | undefined;

  /* ---- data ---- */
  const projectId = () => store.graphProjectId();
  const focus = () => store.state.focus;
  /** Where dragged positions are kept: per scope, and per focus item. */
  const scopeKey = () => positionsKey(store.state.scope, focus());

  let seq = 0;
  /** The next answer is the scope's first: it settles in and is fitted. */
  let arriving = true;
  /** `quiet` is a background refresh (the library changed): the graph on
   * screen stays put and nothing flips into a loading state, so a backlog
   * of small changes does not make the view jump. */
  const load = async (quiet = false) => {
    const mine = ++seq;
    const id = projectId();
    const f = focus();
    if (!quiet || !untrack(graph)) setLoading(true);
    try {
      const result = await (f
        ? engine.libraryGraph(id, { paperId: f.paperId, depth: f.depth })
        : engine.libraryGraph(id));
      if (mine !== seq) return;
      setGraph(result);
      setError(null);
      if (arriving) {
        arriving = false;
        arrive();
      }
    } catch (e) {
      if (mine !== seq) return;
      setError(store.reportError(e));
    } finally {
      if (mine === seq) setLoading(false);
    }
  };

  let requested = new Set<string>();
  let paperGen = 0;
  const fetchPaper = (id: string) => {
    if (requested.has(id)) return;
    requested.add(id);
    const gen = paperGen;
    const keep = (paper: Paper | null) => {
      if (gen !== paperGen || disposed) return;
      setPapers((map) => new Map(map).set(id, paper));
    };
    engine.libraryPaper(id).then(keep, () => keep(null));
  };

  createEffect(
    on([scopeKey, () => focus()?.depth], ([key]) => {
      stopViewTween();
      stopSettle();
      arriving = true;
      setMoved(reconcile(loadPositions(key)));
      setFolderPick(new Set<string>());
      setDismissed(null);
      dropCard();
      void load();
    })
  );
  // A new selection is emphasised even if the last one was let go.
  createEffect(
    on([() => store.state.selectedId, () => store.state.ghostKey], () => setDismissed(null), {
      defer: true,
    })
  );

  /** The records may have changed: forget them, and the graph is read
   * again. An open card asks for its record afresh. */
  // Changes arrive in bursts (the References extension rebuilding every
  // reference list sends one per document). Re-read at most every
  // REFRESH_EVERY_MS, trailing, so the graph settles instead of twitching.
  const REFRESH_EVERY_MS = 2000;
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  let lastRefresh = 0;
  function refreshQuietly() {
    refreshTimer = undefined;
    lastRefresh = Date.now();
    requested = new Set();
    paperGen += 1;
    setPapers(new Map());
    const open = untrack(cardId);
    if (open) fetchPaper(open);
    void load(true);
  }
  function onLibraryChanged() {
    if (refreshTimer !== undefined) return;
    const wait = Math.max(0, lastRefresh + REFRESH_EVERY_MS - Date.now());
    refreshTimer = setTimeout(refreshQuietly, wait);
  }
  onCleanup(() => clearTimeout(refreshTimer));

  let disposed = false;
  let unlisten: (() => void) | null = null;
  onMount(() => {
    void engine.onLibraryChanged(onLibraryChanged).then((off) => {
      if (disposed) off();
      else unlisten = off;
    });
    if (!canvas) return;
    const measure = () => {
      const width = canvas?.clientWidth ?? 0;
      const height = canvas?.clientHeight ?? 0;
      if (width > 0 && height > 0) setSize({ width, height });
    };
    measure();
    if (typeof ResizeObserver === 'function') {
      const observer = new ResizeObserver(measure);
      observer.observe(canvas);
      onCleanup(() => observer.disconnect());
    }
  });
  onCleanup(() => {
    disposed = true;
    seq += 1;
    unlisten?.();
    stopViewTween();
    stopSettle();
    clearTimers();
  });

  /* ---- derived ---- */
  const folderOf = () => graph()?.folders ?? {};
  /** The project's subfolders with their item counts, by name. */
  const folderCounts = createMemo(() => {
    const counts = new Map<string, number>();
    for (const name of Object.values(folderOf())) counts.set(name, (counts.get(name) ?? 0) + 1);
    return [...counts].sort((a, b) => a[0].localeCompare(b[0]));
  });
  /** The graph's items, narrowed to the ticked subfolders when any are. */
  const allNodes = createMemo(() => {
    const nodes = graph()?.nodes ?? [];
    const pick = folderPick();
    if (pick.size === 0) return nodes;
    const of = folderOf();
    return nodes.filter((n) => pick.has(of[n.id] ?? ''));
  });
  const edges = createMemo<GraphEdge[]>(() => {
    const known = new Set(allNodes().map((n) => n.id));
    return (graph()?.edges ?? []).filter(
      (e) => known.has(e.from) && known.has(e.to) && e.from !== e.to
    );
  });
  /** Missing works with a citer among the nodes, while asked for. */
  const ghosts = createMemo<MissingWork[]>(() => {
    if (!store.state.missing.on) return [];
    const known = new Set(allNodes().map((n) => n.id));
    return store.state.missingWorks.filter((w) => w.citedBy.some((id) => known.has(id)));
  });
  const ghostOf = createMemo(() => new Map(ghosts().map((w) => [ghostId(w.key), w] as const)));
  const ghostEdges = createMemo<GraphEdge[]>(() => {
    const known = new Set(allNodes().map((n) => n.id));
    return ghosts().flatMap((w) =>
      w.citedBy.filter((id) => known.has(id)).map((id) => ({ from: id, to: ghostId(w.key) }))
    );
  });
  const allEdges = createMemo(() => [...edges(), ...ghostEdges()]);
  /** What is drawn and lit: the laid-out edges and the cited-with ones. */
  const drawnEdges = () => [...allEdges(), ...withEdges(), ...suggestedEdges()];
  const shown = createMemo(() => {
    const linked = new Set<string>();
    for (const e of allEdges()) {
      linked.add(e.from);
      linked.add(e.to);
    }
    // The focus is drawn even with nothing around it: it is the point.
    const f = focus()?.paperId;
    if (f) linked.add(f);
    return allNodes().filter((n) => linked.has(n.id));
  });
  const prefs = () => store.state.viewPrefs;
  /** Items with no edge, drawn only when asked for. */
  const loose = createMemo<PaperRow[]>(() => {
    if (prefs().unlinked !== 'show') return [];
    const linked = new Set(shown().map((n) => n.id));
    return allNodes().filter((n) => !linked.has(n.id));
  });
  /** Every item drawn: the linked, then the loose. */
  const drawnNodes = createMemo(() => (loose().length === 0 ? shown() : [...shown(), ...loose()]));
  const isolatedCount = () => allNodes().length - drawnNodes().length;
  const rowOf = createMemo(() => new Map(drawnNodes().map((n) => [n.id, n] as const)));
  /** Items outside the project the citation graph suggests for it, with
   * a member they tie to drawn: faint, beside those members, never laid
   * out. A project's whole graph only; around a focus every item may be a
   * node already. Drawn under the item's own id, so the card, the
   * selection and opening treat it as the item it is. */
  const suggested = createMemo<ItemSuggestion[]>(() => {
    if (!store.state.suggestedOn || projectId() === null || focus()) return [];
    const drawn = rowOf();
    return store
      .visibleSuggestions()
      .filter((s) => !drawn.has(s.row.id) && s.linked.some((id) => drawn.has(id)));
  });
  const suggestedOf = createMemo(() => new Map(suggested().map((s) => [s.row.id, s] as const)));
  /** Member to suggestion, or suggestion to the member it cites. */
  const suggestedEdges = createMemo<GraphEdge[]>(() => {
    const drawn = rowOf();
    return suggested().flatMap((s) =>
      s.linked
        .filter((id) => drawn.has(id))
        .map((id) =>
          s.cited.includes(id) ? { from: s.row.id, to: id } : { from: id, to: s.row.id }
        )
    );
  });
  /** Works cited with the project's members, with a member drawn; an item
   * already drawn (around a focus, or as a suggestion) is not drawn twice. */
  const withGhosts = createMemo<CoCitedWork[]>(() => {
    if (!store.state.citedWith.on) return [];
    const drawn = rowOf();
    const asked = suggestedOf();
    return store.state.coCited.filter(
      (w) =>
        w.members.some((id) => drawn.has(id)) &&
        !(w.paperId && (drawn.has(w.paperId) || asked.has(w.paperId)))
    );
  });
  const withOf = createMemo(
    () => new Map(withGhosts().map((w) => [withGhostId(w.key), w] as const))
  );
  /** Member to cited-with ghost: drawn, never laid out. */
  const withEdges = createMemo<GraphEdge[]>(() => {
    const drawn = rowOf();
    return withGhosts().flatMap((w) =>
      w.members.filter((id) => drawn.has(id)).map((id) => ({ from: id, to: withGhostId(w.key) }))
    );
  });
  const isGhost = (id: string) => ghostOf().has(id) || withOf().has(id);
  /** Layout order: the items, then the ghosts. */
  const indexOf = createMemo(() => {
    const map = new Map(shown().map((n, i) => [n.id, i] as const));
    ghosts().forEach((w, i) => map.set(ghostId(w.key), shown().length + i));
    return map;
  });
  const labelText = createMemo(() => uniqueLabels(drawnNodes()));
  // The missing works' cited-by lists name items as the graph does.
  createEffect(() => {
    const texts = labelText();
    const labels: Record<string, string> = {};
    for (const n of allNodes()) labels[n.id] = texts.get(n.id) ?? nodeLabel(n);
    store.setGraphLabels(labels);
  });
  /** What a node's label says: its alpha label, or a ghost's count. */
  const labelFor = (id: string): string => {
    const ghost = ghostOf().get(id);
    if (ghost) return ghostLabel(ghost);
    const work = withOf().get(id);
    if (work) return citedWithLabel(work);
    const s = suggestedOf().get(id);
    if (s) return nodeLabel(s.row);
    return labelText().get(id) ?? '';
  };
  const degrees = createMemo(() => {
    const into = new Map<string, number>();
    const out = new Map<string, number>();
    for (const e of edges()) {
      into.set(e.to, (into.get(e.to) ?? 0) + 1);
      out.set(e.from, (out.get(e.from) ?? 0) + 1);
    }
    return { into, out };
  });
  const maxIn = createMemo(() => Math.max(0, ...degrees().into.values()));
  const neighbours = createMemo(() => {
    const map = new Map<string, Set<string>>();
    const add = (a: string, b: string) => {
      if (!map.has(a)) map.set(a, new Set());
      map.get(a)!.add(b);
    };
    for (const e of drawnEdges()) {
      add(e.from, e.to);
      add(e.to, e.from);
    }
    return map;
  });
  const mutual = createMemo(() => {
    const set = new Set(edges().map((e) => `${e.from}\u0000${e.to}`));
    return (e: GraphEdge) => set.has(`${e.to}\u0000${e.from}`);
  });

  /* ---- hubs: a large graph drawn round its most cited items ---- */
  /** Null for a graph small enough to draw whole, or around a focus. */
  const plan = createMemo(() => {
    if (focus() || shown().length < HUB_FROM) return null;
    return planHubs(
      shown().map((n) => n.id),
      edges(),
      degrees().into
    );
  });
  const isSatellite = (id: string) => plan()?.anchor.has(id) ?? false;
  /** The hub whose dots are fanned out: the emphasised hub, or the hub
   * of an emphasised dot. */
  const fanHub = (): string | null => {
    const p = plan();
    const f = focusId();
    if (!p || !f) return null;
    if (p.members.has(f)) return f;
    return p.anchor.get(f) ?? null;
  };
  const isFanned = (id: string) => {
    const hub = fanHub();
    return hub !== null && plan()?.anchor.get(id) === hub;
  };
  /** A dot drawn full size: in hand, hovered, lit, fanned or found. */
  const isProminent = (id: string) =>
    store.state.selectedId === id ||
    hot() === id ||
    neighbourFlag[id] === true ||
    isFanned(id) ||
    findFlag[id] === 'match';
  /** The radius drawn: a dot at rest is small, whatever it is cited. */
  const dotRadius = (id: string) =>
    isSatellite(id) && !isProminent(id) ? SATELLITE_RADIUS : radius(id);
  const hubRadius = (id: string) => {
    const max = maxIn();
    if (max === 0) return RADIUS_MIN;
    return RADIUS_MIN + (RADIUS_MAX - RADIUS_MIN) * Math.sqrt((degrees().into.get(id) ?? 0) / max);
  };
  /** How far a hub's dots reach, and room for its label beside them. */
  const hubReach = (id: string) => cloudRadius(plan()?.members.get(id)?.length ?? 0, hubRadius(id));

  const radius = (id: string) => {
    if (isGhost(id)) return GHOST_RADIUS;
    if (isSatellite(id)) return RADIUS_MIN;
    const max = maxIn();
    if (max === 0) return RADIUS_MIN;
    return RADIUS_MIN + (RADIUS_MAX - RADIUS_MIN) * Math.sqrt((degrees().into.get(id) ?? 0) / max);
  };
  /** What a node's drawing covers around its centre: the halo to the left,
   * the dot, the gap and the label to the right. */
  const boxOf = (id: string): NodeBox => {
    const p = plan();
    if (p?.members.has(id)) {
      const cloud = hubReach(id);
      const label = radius(id) + LABEL_GAP + labelWidth(labelText().get(id) ?? '');
      return {
        left: cloud,
        right: Math.max(cloud, label),
        height: Math.max(LABEL_HEIGHT, 2 * cloud),
      };
    }
    return plainBox(id);
  };
  const plainBox = (id: string): NodeBox => ({
    left: radius(id) + 4,
    // A ghost's label shows only on hover, over whatever is there; at rest
    // it is a dot, and the layout spaces it as one.
    right: radius(id) + (isGhost(id) ? 4 : LABEL_GAP + labelWidth(labelText().get(id) ?? '')),
    height: LABEL_HEIGHT,
  });
  /** The canvas less the fit's padding: what the drawing may fill. */
  const room = () => ({
    width: Math.max(1, size().width - PAD.left - PAD.right),
    height: Math.max(1, size().height - PAD.top - PAD.bottom),
  });
  /** Its shape, in tenths, so a few pixels do not count as a change. */
  const roomAspect = () => Math.round((room().width / room().height) * 10) / 10;
  const layout = createMemo(() => {
    const centre = focus()?.paperId;
    const p = plan();
    if (p) {
      const reach = new Map(p.hubs.map((hub) => [hub, hubReach(hub) + LABEL_HEIGHT] as const));
      const freeNodes = p.free.map((id) => {
        const row = rowOf().get(id);
        return { id, year: row ? (row.year ?? row.yearFloor ?? null) : null, box: plainBox(id) };
      });
      const drawn = layoutHubs(
        p,
        shown().map((n) => n.id),
        edges(),
        reach,
        freeNodes
      );
      const at = (id: string) => drawn.points.get(id) ?? drawn.points.get(p.anchor.get(id) ?? '');
      const firstCiter = (w: MissingWork) => w.citedBy.map(at).find((q) => q !== undefined);
      return {
        points: [
          ...shown().map((n) => at(n.id) ?? { x: 0, y: 0 }),
          ...ghosts().map((w) => firstCiter(w) ?? { x: 0, y: 0 }),
        ],
        width: drawn.width,
        height: drawn.height,
        crossings: { before: 0, after: 0 },
      };
    }
    return layoutGraph(
      [
        ...shown().map((n) => ({
          id: n.id,
          // The soft time pull uses the year its references give when the
          // item has none.
          year: n.year ?? n.yearFloor ?? null,
          box: boxOf(n.id),
          pinned: n.id === centre,
        })),
        // No time pull without a year: where it sits is its citers' doing.
        ...ghosts().map((w) => ({ id: ghostId(w.key), year: w.year, box: boxOf(ghostId(w.key)) })),
      ],
      allEdges(),
      // The canvas's shape as the layout last saw it: a resize spreads the
      // drawing (below) and never reruns this.
      { aspect: untrack(roomAspect) }
    );
  });
  /** Every drawn id: the items, then the ghosts. */
  const drawnIds = createMemo(() => [
    ...shown().map((n) => n.id),
    ...ghosts().map((w) => ghostId(w.key)),
    ...loose().map((n) => n.id),
    ...withGhosts().map((w) => withGhostId(w.key)),
    ...suggested().map((s) => s.row.id),
  ]);
  /** The loose items per row under the layout, at its unspread width. */
  const loosePerRow = () =>
    Math.max(1, Math.floor(Math.max(layout().width, LOOSE_PITCH.x) / LOOSE_PITCH.x));
  /** How far the drawing reaches past its outermost centres: the widest
   * box each way, and the loose rows under it. */
  const reach = () => {
    let left = 0;
    let right = 0;
    for (const id of indexOf().keys()) {
      const box = boxOf(id);
      left = Math.max(left, box.left);
      right = Math.max(right, box.right);
    }
    const rows = Math.ceil(loose().length / loosePerRow());
    const below = rows === 0 ? 0 : LOOSE_PITCH.y * (0.5 + rows);
    return { left, right, top: LABEL_HEIGHT / 2, bottom: LABEL_HEIGHT / 2 + below };
  };
  /** How far the layout's distances are stretched to fill the canvas: 1
   * for a graph that fills it already (graphFit.ts). From the layout's own
   * places, not the dragged ones, so a drag never rescales the rest. */
  const spread = createMemo<Spread>(
    () => spreadFor(boundsOf(layout().points), reach(), room()),
    NO_SPREAD,
    { equals: (a, b) => a.x === b.x && a.y === b.y }
  );
  /** The loose items' places, spread: rows of a fixed pitch under the
   * spread layout, in list order. */
  const loosePlaces = createMemo(() => {
    const map = new Map<string, Point>();
    const items = loose();
    if (items.length === 0) return map;
    const s = spread();
    const { points } = layout();
    const left = points.length > 0 ? Math.min(...points.map((p) => p.x)) * s.x : 0;
    const bottom = points.length > 0 ? Math.max(...points.map((p) => p.y)) * s.y : 0;
    const perRow = loosePerRow();
    items.forEach((n, i) => {
      map.set(n.id, {
        x: left + (i % perRow) * LOOSE_PITCH.x,
        y: bottom + LOOSE_PITCH.y * (1.5 + Math.floor(i / perRow)),
      });
    });
    return map;
  });
  /** Where a node rests, spread. The layout and the dragged positions are
   * in layout units; the spread is applied here and nowhere else. */
  const basePosition = (id: string): Point => {
    const placed = moved[id];
    if (placed) return spreadPoint(placed, spread());
    const loosePlace = loosePlaces().get(id);
    if (loosePlace) return loosePlace;
    return spreadPoint(layout().points[indexOf().get(id) ?? 0] ?? { x: 0, y: 0 }, spread());
  };
  /** A cited-with ghost sits near the middle of its drawn members, turned
   * by its rank so two never land on one spot; it follows them when they
   * are dragged. */
  const withPlace = (id: string): Point => {
    const work = withOf().get(id);
    return nearMembers(work?.members ?? [], withGhosts().indexOf(work!));
  };
  /** A suggested item sits like a cited-with ghost, on the far side. */
  const suggestedPlace = (id: string): Point => {
    const s = suggestedOf().get(id);
    return nearMembers(s?.linked ?? [], suggested().indexOf(s!), Math.PI);
  };
  /** Near the middle of the drawn `members`, turned by `rank` (and `turn`)
   * so two never land on one spot. */
  const nearMembers = (all: readonly string[], rank: number, turn = 0): Point => {
    const drawn = rowOf();
    const members = all.filter((m) => drawn.has(m));
    if (members.length === 0) return { x: 0, y: 0 };
    let x = 0;
    let y = 0;
    for (const m of members) {
      // With hubs a dot is not in the layout: it sits by its hub.
      const p = plan() ? positionOf(m) : basePosition(m);
      x += p.x;
      y += p.y;
    }
    const angle = rank * GOLDEN_ANGLE + Math.PI / 2 + turn;
    return {
      x: x / members.length + Math.cos(angle) * WITH_REACH,
      y: y / members.length + Math.sin(angle) * WITH_REACH,
    };
  };
  /** A dot beside its hub: round it at rest, on a ring when fanned out.
   * It follows its hub when the hub is dragged. */
  const satellitePlace = (id: string): Point => {
    const p = plan()!;
    const hub = p.anchor.get(id)!;
    const h = basePosition(hub);
    const { width, height } = layout();
    const s = spread();
    const away = Math.atan2(h.y - (height / 2) * s.y, h.x - (width / 2) * s.x);
    const list = p.members.get(hub)!;
    const rank = list.indexOf(id);
    if (fanHub() === hub) {
      // A fan is sized on screen, whatever the zoom.
      const o = fanOffset(rank, list.length, away);
      const k = zoom();
      return { x: h.x + o.x / k, y: h.y + o.y / k };
    }
    const o = satelliteOffset(rank, hubRadius(hub), away);
    return { x: h.x + o.x, y: h.y + o.y };
  };
  /** Where a node rests, spread, before zoom and pan. */
  const positionOf = (id: string): Point => {
    if (plan()) {
      if (isSatellite(id)) return satellitePlace(id);
      const ghost = ghostOf().get(id);
      if (ghost) return nearMembers(ghost.citedBy, ghosts().indexOf(ghost));
    }
    if (moved[id]) return basePosition(id);
    if (withOf().has(id)) return withPlace(id);
    if (suggestedOf().has(id)) return suggestedPlace(id);
    return basePosition(id);
  };
  /** A spread position before zoom and pan; `s` < 1 draws the arrival's
   * compact start, gathered toward the middle of the drawing. */
  const toPixels = (u: Point, s = 1): Point => {
    if (s >= 1) return u;
    const { width, height } = layout();
    const cx = (width / 2) * spread().x;
    const cy = (height / 2) * spread().y;
    const f = 0.3 + 0.7 * s;
    return { x: cx + (u.x - cx) * f, y: cy + (u.y - cy) * f };
  };
  /** A memo of the zoom alone, so a pan (which changes only x and y)
   * moves one group transform and recomputes nothing per node. */
  const zoom = createMemo(() => view().k);
  /** Where each node rests, before zoom: what labels and Fit go by. */
  const rest = createMemo(() => {
    const map = new Map<string, Point>();
    for (const id of drawnIds()) map.set(id, toPixels(positionOf(id)));
    return map;
  });
  /** A memo of the zoom alone, so a pan (which changes only x and y)
   * moves one group transform and recomputes nothing per node. */

  /** Where each node is drawn, inside the panned group. */
  const screen = createMemo(() => {
    const s = settle();
    const k = zoom();
    const resting = rest();
    const map = new Map<string, Point>();
    for (const id of drawnIds()) {
      const p = s >= 1 ? resting.get(id)! : toPixels(positionOf(id), s);
      map.set(id, { x: p.x * k, y: p.y * k });
    }
    return map;
  });

  /** From the citing node's rim toward the cited node's, bowed to the
   * left of its direction; the reverse of a mutual pair bows the other
   * way because its direction is reversed. */
  const edgePath = (e: GraphEdge, arrow: boolean): string => {
    const a = screen().get(e.from);
    const b = screen().get(e.to);
    if (!a || !b) return '';
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const length = Math.hypot(dx, dy);
    if (length < 1) return '';
    const ux = dx / length;
    const uy = dy / length;
    const bow = mutual()(e) ? BOW_MUTUAL : BOW;
    const cx = (a.x + b.x) / 2 - uy * length * bow;
    const cy = (a.y + b.y) / 2 + ux * length * bow;
    const toward = (from: Point, r: number) => {
      const tx = cx - from.x;
      const ty = cy - from.y;
      const t = Math.hypot(tx, ty) || 1;
      return { x: from.x + (tx / t) * r, y: from.y + (ty / t) * r };
    };
    const start = toward(a, dotRadius(e.from) + 1);
    const end = toward(b, dotRadius(e.to) + (arrow ? ARROW + ARROW_GAP + 1 : 1.5));
    return `M${start.x} ${start.y}Q${cx} ${cy} ${end.x} ${end.y}`;
  };

  /* ---- find ---- */
  /** The query's words, the store's immediate value (its debounce is for
   * the list's rows). Equal while the words are, so a typed space
   * recomputes nothing. */
  const terms = createMemo(() => queryTerms(store.state.query), [], {
    equals: (a, b) => a.length === b.length && a.every((t, i) => t === b[i]),
  });
  const finding = () => terms().length > 0;
  /** The node the last find step landed on: a ring fades in on it once
   * (the CSS), so the eye finds it after the pan. */
  const [stepped, setStepped] = createSignal<string | null>(null);
  const isStepped = (id: string) => finding() && stepped() === id;
  /** Each drawn node's searchable text, folded once per graph: an item's
   * fields and label as drawn ("ZD24a"), a ghost's reference and ids. */
  const findText = createMemo(() => {
    const texts = labelText();
    const map = new Map<string, string>();
    for (const n of drawnNodes()) map.set(n.id, rowSearchText(n, texts.get(n.id)));
    const ids = (w: { doi: string | null; arxiv: string | null }) =>
      `${w.doi ?? ''} ${w.arxiv ?? ''}`;
    for (const w of ghosts()) map.set(ghostId(w.key), fold(`${referenceText(w)} ${ids(w)}`));
    for (const w of withGhosts()) {
      map.set(withGhostId(w.key), fold(`${citedWithText(w)} ${ids(w)}`));
    }
    for (const s of suggested()) map.set(s.row.id, rowSearchText(s.row, nodeLabel(s.row)));
    return map;
  });
  /** What the query matches among the drawn; null without a query. Never
   * a relayout: the spotlight is classes and labels. */
  const matched = createMemo<ReadonlySet<string> | null>(() => {
    const t = terms();
    if (t.length === 0) return null;
    const set = new Set<string>();
    for (const [id, text] of findText()) if (matchesTerms(text, t)) set.add(id);
    return set;
  });
  const [findFlag, setFindFlag] = createStore<Record<string, 'match' | 'faded'>>({});
  createEffect(() => {
    const m = matched();
    const flags: Record<string, 'match' | 'faded'> = {};
    if (m) for (const id of findText().keys()) flags[id] = m.has(id) ? 'match' : 'faded';
    setFindFlag(reconcile(flags));
  });
  /** An edge stays only between two matches. */
  const edgeFaded = (e: GraphEdge) => findFlag[e.from] === 'faded' || findFlag[e.to] === 'faded';
  /** The matches in reading order, as stepping visits them: left to
   * right, then top to bottom within a column. */
  const findOrder = createMemo<string[]>(() => {
    const m = matched();
    if (!m) return [];
    const resting = rest();
    const place = (id: string) => resting.get(id) ?? { x: 0, y: 0 };
    return [...m].sort((a, b) => {
      const p = place(a);
      const q = place(b);
      const column = Math.round(p.x / FIND_COLUMN) - Math.round(q.x / FIND_COLUMN);
      return column || p.y - q.y || p.x - q.x;
    });
  });

  /* ---- emphasis, hover, labels ---- */
  const isSelected = createSelector(() => store.state.selectedId);
  /** The picked missing work, as its node id, when it is drawn. */
  const ghostPicked = createMemo(() => {
    const key = store.state.ghostKey;
    if (!key) return null;
    // A cited-with work's picked key is its ghost's id.
    if (key.startsWith('with:')) return withOf().has(key) ? key : null;
    const id = ghostId(key);
    return ghostOf().has(id) ? id : null;
  });
  const isGhostPicked = createSelector(ghostPicked);
  const isCentre = createSelector(() => focus()?.paperId ?? null);
  /** What the emphasis follows: a picked missing work, else the selection. */
  const focusId = createMemo(() => {
    const ghost = ghostPicked();
    if (ghost) return ghost === dismissed() ? null : ghost;
    const id = store.state.selectedId;
    if (!id || id === dismissed() || !rowOf().has(id)) return null;
    return id;
  });
  /** The hovered node, except while a pan or a drag is under way. */
  const hot = createMemo(() => (dragging() !== null || panning() ? null : hover()));
  const isHot = createSelector(hot);
  const isDragged = createSelector(dragging);
  const hasCard = createSelector(cardId);

  const [neighbourFlag, setNeighbourFlag] = createStore<Record<string, true>>({});
  createEffect(() => {
    const f = focusId();
    const flags: Record<string, true> = {};
    if (f) for (const id of neighbours().get(f) ?? []) flags[id] = true;
    setNeighbourFlag(reconcile(flags));
  });
  const focusEdges = createMemo(() => {
    const f = focusId();
    if (!f) return [];
    return drawnEdges()
      .filter((e) => e.from === f || e.to === f)
      .map((edge) => ({ edge, out: edge.from === f }));
  });

  /** The rest-style edges drawn: every one, or under Edges: Selected only
   * those of the hovered or emphasised node; the others are not drawn. */
  const touching = (list: GraphEdge[]) => {
    if (prefs().edges === 'all') return list;
    const ends = new Set([hot(), focusId()].filter((id): id is string => id !== null));
    if (ends.size === 0) return [];
    return list.filter((e) => ends.has(e.from) || ends.has(e.to));
  };
  /** With hubs, at rest: the edges among hubs and free items, and each
   * dot's own edge to its hub; the rest wait for a selection. */
  const restEdges = createMemo(() => {
    const p = plan();
    if (!p) return touching(edges());
    const hub = (id: string) => p.anchor.get(id);
    return touching(
      edges().filter((e) => {
        const a = hub(e.from);
        const b = hub(e.to);
        if (a === undefined && b === undefined) return true;
        return a === e.to || b === e.from;
      })
    );
  });
  const isStub = (e: GraphEdge) => isSatellite(e.from) || isSatellite(e.to);
  const restGhostEdges = createMemo(() => touching(ghostEdges()));
  const restWithEdges = createMemo(() => touching(withEdges()));
  const restSuggestedEdges = createMemo(() => touching(suggestedEdges()));

  /** Cited ones first, most cited first, by position in the set on ties. */
  const ranked = createMemo(() => {
    const into = degrees().into;
    const index = indexOf();
    return shown()
      .map((n) => n.id)
      .filter((id) => (into.get(id) ?? 0) > 0)
      .sort((a, b) => into.get(b)! - into.get(a)! || index.get(a)! - index.get(b)!);
  });
  /** What labels keep clear of, at the zoom, before pan: every drawn
   * dot, every drawn edge as the two halves of its curve, and the frame
   * Fit allowed for, so a label never spills past what Fit shows. */
  const labelObstacles = createMemo<LabelObstacles>(() => {
    const k = zoom();
    const resting = rest();
    const dots: { id: string; x: number; y: number; r: number }[] = [];
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const [id, p] of resting) {
      const x = p.x * k;
      const y = p.y * k;
      dots.push({ id, x, y, r: dotRadius(id) });
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    }
    const segments: [number, number, number, number][] = [];
    const lines = [
      ...restEdges(),
      ...restGhostEdges(),
      ...restWithEdges(),
      ...restSuggestedEdges(),
      ...focusEdges().map((lit) => lit.edge),
    ];
    for (const e of lines) {
      const a = resting.get(e.from);
      const b = resting.get(e.to);
      if (!a || !b) continue;
      const [ax, ay, bx, by] = [a.x * k, a.y * k, b.x * k, b.y * k];
      // The curve's middle, from its control point as edgePath sets it.
      const bow = mutual()(e) ? BOW_MUTUAL : BOW;
      const cx = (ax + bx) / 2 - (by - ay) * bow;
      const cy = (ay + by) / 2 + (bx - ax) * bow;
      const mx = (ax + 2 * cx + bx) / 4;
      const my = (ay + 2 * cy + by) / 4;
      segments.push([ax, ay, mx, my], [mx, my, bx, by]);
    }
    const r = reach();
    const frame =
      dots.length === 0
        ? undefined
        : { minX: minX - r.left, maxX: maxX + r.right, minY: minY - r.top, maxY: maxY + r.bottom };
    return { dots, segments, frame };
  });
  const labelled = createMemo(() => {
    const k = zoom();
    const resting = rest();
    const texts = labelText();
    const boxes: LabelBox[] = [];
    const held = dragging();
    const add = (id: string, force: boolean) => {
      const p = resting.get(id);
      if (!p) return;
      boxes.push({
        id,
        x: p.x * k,
        y: p.y * k,
        r: dotRadius(id),
        width: labelWidth(isGhost(id) ? labelFor(id) : (texts.get(id) ?? '')),
        force,
        prefer: untrack(() => labelSide[id]) ?? (id === held ? 'right' : undefined),
        fixed: id === held,
      });
    };
    // A dragged node keeps its label in view, on the side it had, so it
    // neither hops nor vanishes under the pointer.
    if (held) add(held, true);
    const place = () => placeLabels(boxes, labelObstacles());
    const h = hot();
    if (h) add(h, true);
    const selected = store.state.selectedId;
    if (selected) add(selected, true);
    const ghost = ghostPicked();
    if (ghost) add(ghost, true);
    const f = focusId();
    const m = matched();
    if (m) {
      // Finding: the matches speak, whatever Labels says, and the rest
      // stay quiet. Forced while few enough to read side by side.
      const force = m.size <= LABEL_ALL;
      for (const id of findOrder()) add(id, force);
      return place();
    }
    // Ghost neighbours stay unlabelled: only the hovered or picked one speaks.
    if (f) for (const id of neighbours().get(f) ?? []) if (!isGhost(id)) add(id, true);
    // A fan's labels take what room there is, most cited first.
    const fanned = fanHub();
    if (fanned) for (const id of plan()?.members.get(fanned) ?? []) add(id, false);
    const mode = prefs().labels;
    const p = plan();
    if (p && mode === 'many') {
      // The hubs and the free items first, most cited first; a hub's dots
      // join once zoomed in far enough to have room.
      for (const id of p.hubs) add(id, false);
      for (const id of p.free) add(id, false);
      if (k >= SATELLITE_LABEL_ZOOM) {
        for (const hub of p.hubs) for (const id of p.members.get(hub)!) add(id, false);
      }
      return place();
    }
    // Hover: nothing speaks until hovered or picked.
    if (mode === 'hover') return place();
    // Few: the most cited, whatever the zoom.
    if (mode === 'few') {
      for (const id of ranked().slice(0, TOP_LABELS)) add(id, false);
      return place();
    }
    const n = drawnNodes().length;
    if (n <= LABEL_ALL) {
      // Small enough to label whole: the most cited first, then the rest.
      for (const id of ranked()) add(id, false);
      for (const node of drawnNodes()) add(node.id, false);
      return place();
    }
    // Every cited item is a candidate, most cited first; placement hides
    // what has no clear side. Zooming in raises the quota, until
    // everything that fits is shown.
    const order = ranked();
    const quota = Math.max(
      order.length,
      k <= 1 ? 0 : TOP_LABELS + Math.round(n * Math.min(1, (k - 1) / 1.5))
    );
    for (const id of order.slice(0, quota)) add(id, false);
    // The uncited get a label in a graph small enough to label whole, or
    // once zoomed in; at rest in a large one they would be an arbitrary few.
    if ((n <= TOP_LABELS || k > 1) && quota > order.length) {
      for (const node of drawnNodes().slice(0, quota)) add(node.id, false);
    }
    return place();
  });
  const [labelOn, setLabelOn] = createStore<Record<string, true>>({});
  /** Each label's side, kept after it hides, so a fading label stays put. */
  const [labelSide, setLabelSide] = createStore<Record<string, LabelSide>>({});
  createEffect(() => {
    const flags: Record<string, true> = {};
    const sides: Record<string, LabelSide> = {};
    for (const [id, side] of labelled()) {
      flags[id] = true;
      if (untrack(() => labelSide[id]) !== side) sides[id] = side;
    }
    setLabelOn(reconcile(flags));
    if (Object.keys(sides).length > 0) setLabelSide(sides);
  });
  /** The label's place against its dot, by its side. */
  const labelAttrs = (id: string, r: number) => {
    const side = labelSide[id] ?? 'right';
    const offset = r + LABEL_GAP;
    const offsetY = r + LABEL_GAP_Y + LABEL_HEIGHT / 2;
    return {
      x: side === 'right' ? offset : side === 'left' ? -offset : 0,
      y: side === 'above' ? -offsetY : side === 'below' ? offsetY : 0,
      'text-anchor': side === 'right' ? 'start' : side === 'left' ? 'end' : 'middle',
      'data-side': side,
    } as const;
  };

  /* ---- hover card ---- */
  let showTimer: ReturnType<typeof setTimeout> | undefined;
  let hideTimer: ReturnType<typeof setTimeout> | undefined;
  const clearTimers = () => {
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
  };
  const showCard = (id: string) => {
    setCardId(id);
    if (!isGhost(id)) fetchPaper(id);
  };
  const want = (id: string) => {
    if (dragging() !== null || panning()) return;
    clearTimers();
    // Already showing one: swap in place, no second wait.
    if (cardId() !== null) showCard(id);
    else showTimer = setTimeout(() => showCard(id), SHOW_DELAY);
  };
  const unwant = () => {
    clearTimeout(showTimer);
    if (cardId() === null) return;
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => setCardId(null), HIDE_DELAY);
  };
  function dropCard() {
    clearTimers();
    setCardId(null);
  }

  const [cardHeight, setCardHeight] = createSignal(96);
  createEffect(() => {
    cardId();
    papers();
    if (cardEl) setCardHeight(cardEl.offsetHeight || 96);
  });
  /** Beside the node, right if it fits and left if not, and kept inside
   * the canvas vertically. */
  const cardBox = createMemo(() => {
    const id = cardId();
    if (!id) return null;
    const row = rowOf().get(id) ?? suggestedOf().get(id)?.row ?? null;
    const ghost = ghostOf().get(id) ?? null;
    const p = screen().get(id);
    // A cited-with ghost speaks through its label; the panel says the rest.
    if ((!row && !ghost) || !p) return null;
    const t = view();
    const { width: W, height: H } = size();
    const width = Math.min(CARD_WIDTH, W - 2 * CARD_MARGIN);
    const x = t.x + p.x;
    const y = t.y + p.y;
    // Clear of the node's own label when it sits on the card's side.
    const label = untrack(() => (labelOn[id] ? labelSide[id] : undefined));
    const past = labelWidth(labelFor(id) || (row ? nodeLabel(row) : '')) + LABEL_GAP;
    const reachRight = radius(id) + CARD_GAP + (label === 'right' ? past : 0);
    const reachLeft = radius(id) + CARD_GAP + (label === 'left' ? past : 0);
    let side: 'left' | 'right' = 'right';
    let left = x + reachRight;
    if (left + width > W - CARD_MARGIN && x - reachLeft - width >= CARD_MARGIN) {
      side = 'left';
      left = x - reachLeft - width;
    }
    left = clamp(left, CARD_MARGIN, Math.max(CARD_MARGIN, W - width - CARD_MARGIN));
    const top = clamp(y - 16, CARD_MARGIN, Math.max(CARD_MARGIN, H - cardHeight() - CARD_MARGIN));
    return { id, row, ghost, left, top, width, side };
  });

  /* ---- view ---- */
  let stopViewAnimation: (() => void) | null = null;
  let viewTarget: Transform | null = null;
  function stopViewTween() {
    stopViewAnimation?.();
    stopViewAnimation = null;
    viewTarget = null;
  }
  const animateView = (target: Transform) => {
    stopViewTween();
    const from = view();
    viewTarget = target;
    stopViewAnimation = tween(
      TWEEN_MS,
      (t) =>
        setView({
          k: lerp(from.k, target.k, t),
          x: lerp(from.x, target.x, t),
          y: lerp(from.y, target.y, t),
        }),
      () => {
        viewTarget = null;
        stopViewAnimation = null;
      }
    );
  };
  let stopSettleAnimation: (() => void) | null = null;
  function stopSettle() {
    stopSettleAnimation?.();
    stopSettleAnimation = null;
    setSettle(1);
  }
  /** Everything at rest, labels included, framed with the padding,
   * centred. */
  const fitTransform = (): Transform => {
    const resting = rest();
    if (resting.size === 0) return IDENTITY;
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const [id, p] of resting) {
      const box = boxOf(id);
      minX = Math.min(minX, p.x - box.left);
      maxX = Math.max(maxX, p.x + box.right);
      minY = Math.min(minY, p.y - box.height / 2);
      maxY = Math.max(maxY, p.y + box.height / 2);
    }
    // Around a focus the frame is symmetric about it, so it sits in the
    // middle of the canvas.
    const centre = focus() ? resting.get(focus()!.paperId) : undefined;
    if (centre) {
      const hx = Math.max(centre.x - minX, maxX - centre.x);
      const hy = Math.max(centre.y - minY, maxY - centre.y);
      minX = centre.x - hx;
      maxX = centre.x + hx;
      minY = centre.y - hy;
      maxY = centre.y + hy;
    }
    // Never past zoom 1: the layout is spaced for its labels at 1, and the
    // label quota counts zoom from there. The spread fills the rest.
    return frame({ minX, minY, maxX, maxY }, size(), PAD, MIN_ZOOM);
  };
  /** Whether the view is as Fit left it: a resize then fits again. A
   * pan, a zoom or a find step lets it go. */
  let fitted = false;
  const fit = () => {
    fitted = true;
    animateView(fitTransform());
  };
  function arrive() {
    fitted = true;
    setView(fitTransform());
    stopSettleAnimation?.();
    if (reducedMotion()) {
      setSettle(1);
      return;
    }
    setSettle(0);
    stopSettleAnimation = tween(SETTLE_MS, setSettle, () => {
      stopSettleAnimation = null;
    });
  }
  // A resize changes the spread, never the layout. A view as Fit left it
  // is fitted again; one the user moved keeps the point at the middle of
  // the canvas there. At once: a resize is already continuous motion.
  createEffect(
    on(
      spread,
      (next, prev) => {
        if (!prev || !untrack(graph)) return;
        if (fitted) {
          stopViewTween();
          setView(untrack(fitTransform));
          return;
        }
        const t = untrack(view);
        const { width: W, height: H } = untrack(size);
        const ux = (W / 2 - t.x) / t.k / prev.x;
        const uy = (H / 2 - t.y) / t.k / prev.y;
        stopViewTween();
        setView({ k: t.k, x: W / 2 - ux * next.x * t.k, y: H / 2 - uy * next.y * t.k });
      },
      { defer: true }
    )
  );
  const zoomBy = (factor: number) => {
    fitted = false;
    const t = viewTarget ?? view();
    const cx = size().width / 2;
    const cy = size().height / 2;
    const k = clamp(t.k * factor, MIN_ZOOM, MAX_ZOOM);
    const ratio = k / t.k;
    animateView({ k, x: cx - (cx - t.x) * ratio, y: cy - (cy - t.y) * ratio });
  };
  const hasMoved = () => Object.keys(moved).length > 0;
  const persist = () => {
    savePositions(scopeKey(), { ...unwrap(moved) }, new Set(allNodes().map((n) => n.id)));
  };
  const resetLayout = () => {
    clearPositions(scopeKey());
    setMoved(reconcile({}));
    fit();
  };
  // The palette's Fit Graph and Reset Graph Layout reach the graph on
  // screen through here.
  onCleanup(registerGraphControls({ fit, resetLayout, hasMoved }));

  /* ---- notes ---- */
  const externalNote = () => {
    const n = graph()?.external ?? 0;
    if (n === 0) return null;
    const where = projectId() === null ? 'the library' : 'this project';
    return `${plural(n, 'citation')} lead${n === 1 ? 's' : ''} outside ${where}`;
  };
  const unindexedNote = () => {
    const n = graph()?.unindexed ?? 0;
    if (n === 0) return null;
    return `${plural(n, 'item')} not indexed yet, ${n === 1 ? 'its' : 'their'} citations are not known`;
  };
  const emptyNote = () =>
    allNodes().length > 0 && edges().length === 0 ? 'No citations between these items yet' : null;
  const missingNote = () => {
    if (!store.state.missing.on) return null;
    const n = ghosts().length;
    return n === 0
      ? `Nothing missing is cited by $\\geq ${store.state.missing.min}$`
      : `${plural(n, 'missing work')} cited by $\\geq ${store.state.missing.min}$`;
  };
  const withNote = () => {
    if (!store.state.citedWith.on || projectId() === null) return null;
    const n = withGhosts().length;
    const min = store.state.citedWith.min;
    return n === 0
      ? `Nothing is often cited with $\\geq ${min}$ of these`
      : `${plural(n, 'work')} cited with $\\geq ${min}$ of these`;
  };
  const suggestedNote = () => {
    if (!store.state.suggestedOn || projectId() === null || focus()) return null;
    const n = suggested().length;
    return n === 0 ? 'Nothing to suggest' : `${plural(n, 'suggested item')}, dashed`;
  };
  const folderNote = () => {
    const pick = [...folderPick()].sort((a, b) => a.localeCompare(b));
    if (pick.length === 0) return null;
    const names = pick.length <= 3 ? pick.join(', ') : `${pick.length} folders`;
    return `Only ${names}`;
  };
  const notes = createMemo(() =>
    [
      folderNote(),
      emptyNote(),
      externalNote(),
      unindexedNote(),
      missingNote(),
      withNote(),
      suggestedNote(),
    ].filter((t): t is string => t !== null)
  );

  const ariaLabel = (node: PaperRow) => {
    const parts = [`${labelText().get(node.id) ?? nodeLabel(node)}: ${node.title}`];
    if (node.missing) parts.push('file missing');
    if (node.projectIds.length > 1) parts.push(`in ${node.projectIds.length} projects`);
    return parts.join(', ');
  };

  /* ---- pointer ---- */
  /** Set by a drag's release, cleared a tick later: the click the browser
   * fires after that release must not select, and no click may follow. */
  let justDragged = false;
  const markDragged = () => {
    justDragged = true;
    setTimeout(() => {
      justDragged = false;
    }, 0);
  };
  /** True while a press focuses its node by hand: that focus is the
   * pointer's, which has its own hover, not the keyboard's. */
  let pointerFocusing = false;

  const onNodePointerDown = (node: { id: string }, e: PointerEvent) => {
    const element = e.currentTarget as SVGGElement;
    // Cancelled so WebKit begins no text selection under the drag; the
    // focus the press would have given is given by hand (pointerDrag.ts).
    e.preventDefault();
    pointerFocusing = true;
    element.focus?.({ preventScroll: true });
    pointerFocusing = false;
    let lastX = e.clientX;
    let lastY = e.clientY;
    // A dot goes where its hub goes: it is clicked, not dragged.
    const pinnedDot = isSatellite(node.id);
    press(e, element, {
      move: (x, y) => {
        if (pinnedDot) return;
        if (dragging() === null) {
          setDragging(node.id);
          setHover(null);
          dropCard();
          stopViewTween();
          stopSettle();
        }
        // On screen the node is spread; it is kept in layout units, so
        // it stays put under a later spread.
        const k = view().k;
        const u = positionOf(node.id);
        setMoved(
          node.id,
          unspreadPoint({ x: u.x + (x - lastX) / k, y: u.y + (y - lastY) / k }, spread())
        );
        lastX = x;
        lastY = y;
      },
      end: (dragged) => {
        if (!dragged || pinnedDot) return;
        markDragged();
        setDragging(null);
        persist();
      },
    });
  };

  const isBackground = (target: EventTarget | null) =>
    target === svg || (target instanceof Element && target.classList.contains('graph-backdrop'));

  const onBackgroundPointerDown = (e: PointerEvent) => {
    if (!svg || !isBackground(e.target)) return;
    e.preventDefault();
    stopViewTween();
    const start = view();
    const startX = e.clientX;
    const startY = e.clientY;
    press(e, svg, {
      move: (x, y) => {
        if (!panning()) {
          fitted = false;
          setPanning(true);
          setHover(null);
          dropCard();
        }
        setView({ k: start.k, x: start.x + (x - startX), y: start.y + (y - startY) });
      },
      end: (dragged) => {
        setPanning(false);
        // A click on nothing lets the emphasis go; the selection stays.
        if (!dragged) setDismissed(ghostPicked() ?? store.state.selectedId);
      },
    });
  };

  const onWheel = (e: WheelEvent) => {
    if (!svg) return;
    e.preventDefault();
    stopViewTween();
    const rect = svg.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;
    const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    const t = view();
    const k = clamp(t.k * Math.exp(-delta * 0.0015), MIN_ZOOM, MAX_ZOOM);
    if (k === t.k) return;
    fitted = false;
    const ratio = k / t.k;
    setView({ k, x: mx - (mx - t.x) * ratio, y: my - (my - t.y) * ratio });
  };

  const choose = (id: string) => {
    setDismissed(null);
    const ghost = ghostOf().get(id);
    if (ghost) store.selectGhost(ghost.key);
    else if (withOf().has(id)) store.selectGhost(id);
    else store.select(id);
  };
  /** The match the selection is on, as an index into findOrder; -1 for
   * none. */
  const currentMatch = createMemo(() => {
    const id = ghostPicked() ?? store.state.selectedId;
    return id ? findOrder().indexOf(id) : -1;
  });
  /** Pans the node to the middle of the canvas, zoom kept unless it was
   * off the canvas at a zoom too far out to read it there. */
  const reveal = (id: string) => {
    const p = rest().get(id);
    if (!p) return;
    const t = viewTarget ?? view();
    const { width: W, height: H } = size();
    const x = t.x + p.x * t.k;
    const y = t.y + p.y * t.k;
    const off = x < PAD.left || x > W - PAD.right || y < PAD.top || y > H - PAD.bottom;
    const k = off && t.k < READABLE_ZOOM ? READABLE_ZOOM : t.k;
    const cx = PAD.left + (W - PAD.left - PAD.right) / 2;
    const cy = PAD.top + (H - PAD.top - PAD.bottom) / 2;
    fitted = false;
    animateView({ k, x: cx - p.x * k, y: cy - p.y * k });
  };
  const stepFind = (dir: 1 | -1) => {
    const order = findOrder();
    if (order.length === 0) return;
    const at = currentMatch();
    const next =
      at < 0 ? (dir > 0 ? 0 : order.length - 1) : (at + dir + order.length) % order.length;
    const id = order[next]!;
    choose(id);
    reveal(id);
    setStepped(id);
  };
  /** The keyboard back to the drawing: the selected node, else the first. */
  const focusCanvas = () => {
    const id = ghostPicked() ?? store.state.selectedId;
    const all = Array.from(svg?.querySelectorAll<SVGGElement>('.graph-node') ?? []);
    (all.find((g) => g.getAttribute('data-id') === id) ?? all[0])?.focus();
  };
  // The search field above reads the count and steps through here.
  onCleanup(
    registerGraphFind({
      status: () => (matched() ? { total: findOrder().length, current: currentMatch() + 1 } : null),
      step: stepFind,
      focusCanvas,
    })
  );

  const onNodeClick = (node: { id: string }) => {
    if (justDragged) return;
    choose(node.id);
  };
  const onNodeDblClick = (node: PaperRow) => {
    if (justDragged) return;
    void openPaper(node.id);
  };
  const onNodeKeyDown = (node: { id: string }, e: KeyboardEvent) => {
    switch (e.key) {
      case 'Enter':
        e.preventDefault();
        choose(node.id);
        break;
      case ' ':
        e.preventDefault();
        if (!isGhost(node.id)) void openPaper(node.id);
        break;
      case 'ArrowLeft':
        e.preventDefault();
        props.onMoveFocus?.(-1);
        break;
      case 'ArrowRight':
        e.preventDefault();
        props.onMoveFocus?.(1);
        break;
    }
  };
  const onNodeEnter = (node: { id: string }) => {
    if (dragging() !== null || panning()) return;
    setHover(node.id);
    want(node.id);
  };
  const onNodeLeave = (node: { id: string }) => {
    setHover((h) => (h === node.id ? null : h));
    unwant();
  };
  const onNodeFocus = (node: { id: string }) => {
    if (pointerFocusing) return;
    setHover(node.id);
    want(node.id);
  };

  /** The focus item's name in the header: its label in this graph. */
  const focusLabel = () => {
    const id = focus()?.paperId;
    if (!id) return '';
    const row = allNodes().find((n) => n.id === id) ?? store.state.rows.find((r) => r.id === id);
    return labelText().get(id) ?? (row ? nodeLabel(row) : (store.state.selected?.citeKey ?? id));
  };
  /* ---- the View popover ---- */
  const [menuOpen, setMenuOpen] = createSignal(false);
  let viewButton: HTMLButtonElement | undefined;
  let menuEl: HTMLDivElement | undefined;
  const closeMenu = (refocus = true) => {
    setMenuOpen(false);
    if (refocus) viewButton?.focus();
  };
  // A press outside the popover and its button closes it.
  createEffect(() => {
    if (!menuOpen()) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && (menuEl?.contains(target) || viewButton?.contains(target))) return;
      closeMenu(false);
    };
    window.addEventListener('pointerdown', onDown, true);
    onCleanup(() => window.removeEventListener('pointerdown', onDown, true));
  });

  /* ---- the Folders popover ---- */
  const [foldersOpen, setFoldersOpen] = createSignal(false);
  let foldersButton: HTMLButtonElement | undefined;
  let foldersEl: HTMLDivElement | undefined;
  const closeFolders = (refocus = true) => {
    setFoldersOpen(false);
    if (refocus) foldersButton?.focus();
  };
  createEffect(() => {
    if (!foldersOpen()) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && (foldersEl?.contains(target) || foldersButton?.contains(target))) return;
      closeFolders(false);
    };
    window.addEventListener('pointerdown', onDown, true);
    onCleanup(() => window.removeEventListener('pointerdown', onDown, true));
  });
  /** Offered for a project whose items sit in more than one subfolder. */
  const offerFolders = () => !focus() && folderCounts().length > 1;
  const pickFolders = (next: ReadonlySet<string>) => {
    stopViewTween();
    setFolderPick(next);
    setDismissed(null);
    dropCard();
    fit();
  };

  /** Escape lets go of one thing at a time, the hover card with it: the
   * picked missing work or the selected item, then the focus. A node the
   * click left keyboard focus on lets go of it too, ring and all. */
  const onViewKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    dropCard();
    const active = document.activeElement;
    const release = () => {
      if (active instanceof SVGElement && active.classList.contains('graph-node')) active.blur();
    };
    if (ghostPicked() !== null) {
      e.preventDefault();
      setDismissed(null);
      store.selectGhost(null);
      release();
      return;
    }
    // Around a focus its own item is the selection that came with it:
    // Escape goes back to the whole graph instead.
    const selected = store.state.selectedId;
    if (selected !== null && selected !== focus()?.paperId) {
      e.preventDefault();
      setDismissed(null);
      store.select(null);
      release();
      return;
    }
    if (focus()) {
      e.preventDefault();
      store.leaveFocus();
      return;
    }
    // Nothing left to let go of but the focus ring itself.
    if (active instanceof SVGElement && active.classList.contains('graph-node')) {
      e.preventDefault();
      release();
    }
  };

  return (
    <div class="graph-view" onKeyDown={onViewKeyDown}>
      <Show when={focus()}>
        {(f) => (
          <div class="graph-focus-bar">
            <span class="graph-focus-title">
              Around <span class="graph-focus-label">{focusLabel()}</span>
            </span>
            <div class="projects-launch-toggle graph-depth" role="radiogroup" aria-label="Steps">
              <For each={[1, 2] as const}>
                {(depth) => (
                  <button
                    type="button"
                    role="radio"
                    aria-checked={f().depth === depth}
                    classList={{ 'is-active': f().depth === depth }}
                    title={
                      depth === 1
                        ? 'What it cites and what cites it'
                        : 'And what those cite, and what cites them'
                    }
                    onClick={() => store.setFocusDepth(depth)}
                  >
                    {depth === 1 ? '1 step' : '2 steps'}
                  </button>
                )}
              </For>
            </div>
            <button
              type="button"
              class="graph-focus-leave"
              aria-label="Leave focus"
              title="Back to the whole graph (Escape)"
              onClick={() => store.leaveFocus()}
            >
              <IconClose />
            </button>
          </div>
        )}
      </Show>
      {/* Always one line, always there, so the canvas below never moves
          as notes come and go. The full text is in the tooltip. */}
      <div class="graph-notes" title={plainMath(notes().join('\n'))}>
        <span class="graph-note">
          <MathText text={error() ? '' : notes().join('; ')} />
        </span>
        <Show when={store.state.missing.on && ghosts().length > 0}>
          <button
            type="button"
            class="paper-verdict-link graph-note-link"
            onClick={() => store.showMissingList(true)}
          >
            List missing ({ghosts().length})
          </button>
        </Show>
        <Show when={store.state.citedWith.on && withGhosts().length > 0}>
          <button
            type="button"
            class="paper-verdict-link graph-note-link"
            onClick={() => store.openCitedWith()}
          >
            List cited with ({withGhosts().length})
          </button>
        </Show>
      </div>
      <Show when={error()}>
        {(text) => (
          <div class="graph-error" role="alert">
            <span>{text()}</span>
            <button type="button" class="secondary-btn" onClick={() => void load()}>
              Retry
            </button>
          </div>
        )}
      </Show>
      <div
        ref={canvas}
        class="graph-canvas"
        classList={{
          'is-loading': loading(),
          'is-empty': !loading() && drawnNodes().length === 0,
          // A find spotlights its matches in place of the selection's dimming.
          'has-focus': focusId() !== null && !finding(),
          'is-finding': finding(),
          'has-ghosts': ghosts().length > 0 || withGhosts().length > 0,
          'is-dense': edges().length > DENSE_EDGES,
          'is-panning': panning(),
          'is-dragging': dragging() !== null,
        }}
      >
        <Show when={loading() && !graph()}>
          <svg class="graph-skeleton" viewBox="0 0 200 120" aria-busy="true" aria-label="Loading">
            <line x1="40" y1="70" x2="100" y2="50" />
            <line x1="40" y1="70" x2="160" y2="80" />
            <line x1="100" y1="50" x2="160" y2="80" />
            <circle cx="40" cy="70" r="7" />
            <circle cx="100" cy="50" r="5" />
            <circle cx="160" cy="80" r="5" />
          </svg>
        </Show>
        <Show when={graph() && drawnNodes().length > 0}>
          <svg
            ref={svg}
            class="graph-svg"
            role="group"
            aria-label="Citation graph"
            width={size().width}
            height={size().height}
            onPointerDown={onBackgroundPointerDown}
            onDblClick={(e) => {
              if (isBackground(e.target)) fit();
            }}
            onWheel={onWheel}
          >
            <defs>
              <marker
                id={outArrow}
                class="graph-arrow is-out"
                viewBox="0 0 10 10"
                refX={(-10 * ARROW_GAP) / ARROW}
                refY="5"
                markerWidth={ARROW}
                markerHeight={ARROW}
                markerUnits="userSpaceOnUse"
                orient="auto"
              >
                <path d="M0 0L10 5L0 10z" />
              </marker>
              <marker
                id={inArrow}
                class="graph-arrow is-in"
                viewBox="0 0 10 10"
                refX={(-10 * ARROW_GAP) / ARROW}
                refY="5"
                markerWidth={ARROW}
                markerHeight={ARROW}
                markerUnits="userSpaceOnUse"
                orient="auto"
              >
                <path d="M0 0L10 5L0 10z" />
              </marker>
            </defs>
            <rect class="graph-backdrop" width="100%" height="100%" />
            <g transform={`translate(${view().x} ${view().y})`}>
              <g class="graph-edges">
                <For each={restEdges()}>
                  {(edge) => (
                    <path
                      class="graph-edge"
                      classList={{ 'is-faded': edgeFaded(edge), 'is-stub': isStub(edge) }}
                      d={edgePath(edge, false)}
                      data-from={edge.from}
                      data-to={edge.to}
                    />
                  )}
                </For>
                <For each={restGhostEdges()}>
                  {(edge) => (
                    <path
                      class="graph-edge is-ghost"
                      classList={{ 'is-faded': edgeFaded(edge) }}
                      d={edgePath(edge, false)}
                      data-from={edge.from}
                      data-to={edge.to}
                    />
                  )}
                </For>
                <For each={restSuggestedEdges()}>
                  {(edge) => (
                    <path
                      class="graph-edge is-ghost is-suggested"
                      classList={{ 'is-faded': edgeFaded(edge) }}
                      d={edgePath(edge, false)}
                      data-from={edge.from}
                      data-to={edge.to}
                    />
                  )}
                </For>
                <For each={restWithEdges()}>
                  {(edge) => (
                    <path
                      class="graph-edge is-ghost is-with"
                      classList={{ 'is-faded': edgeFaded(edge) }}
                      d={edgePath(edge, false)}
                      data-from={edge.from}
                      data-to={edge.to}
                    />
                  )}
                </For>
              </g>
              <g class="graph-focus-edges">
                <For each={focusEdges()}>
                  {(lit) => (
                    <path
                      class="graph-edge-lit"
                      classList={{ 'is-out': lit.out, 'is-in': !lit.out }}
                      d={edgePath(lit.edge, true)}
                      marker-end={`url(#${lit.out ? outArrow : inArrow})`}
                      data-from={lit.edge.from}
                      data-to={lit.edge.to}
                    />
                  )}
                </For>
              </g>
              <g class="graph-nodes">
                <For each={drawnNodes()}>
                  {(node) => {
                    const r = () => dotRadius(node.id);
                    const at = () => screen().get(node.id) ?? { x: 0, y: 0 };
                    return (
                      <g
                        class="graph-node"
                        classList={{
                          'is-satellite': isSatellite(node.id) && !isProminent(node.id),
                          'is-fanned': isFanned(node.id),
                          'is-selected': isSelected(node.id) && ghostPicked() === null,
                          'is-centre': isCentre(node.id),
                          'is-missing': node.missing,
                          'is-shared': node.projectIds.length > 1,
                          'is-hover': isHot(node.id),
                          'is-neighbour': neighbourFlag[node.id] === true,
                          'is-label-on': labelOn[node.id] === true,
                          'is-dragged': isDragged(node.id),
                          'is-match': findFlag[node.id] === 'match',
                          'is-faded': findFlag[node.id] === 'faded',
                          'is-stepped': isStepped(node.id),
                        }}
                        role="button"
                        tabindex={0}
                        aria-label={ariaLabel(node)}
                        aria-pressed={isSelected(node.id) && ghostPicked() === null}
                        aria-describedby={hasCard(node.id) ? cardDomId : undefined}
                        data-id={node.id}
                        transform={`translate(${at().x} ${at().y})`}
                        onPointerDown={(e) => onNodePointerDown(node, e)}
                        onPointerEnter={() => onNodeEnter(node)}
                        onPointerLeave={() => onNodeLeave(node)}
                        onFocus={() => onNodeFocus(node)}
                        onBlur={() => onNodeLeave(node)}
                        onClick={() => onNodeClick(node)}
                        onDblClick={() => onNodeDblClick(node)}
                        onKeyDown={(e) => onNodeKeyDown(node, e)}
                      >
                        <circle class="graph-node-hit" r={Math.max(r() + 8, HIT_RADIUS)} />
                        <circle class="graph-node-halo" r={r() + 4} />
                        <Show when={node.projectIds.length > 1}>
                          <circle class="graph-node-ring" r={r() + 2.5} />
                        </Show>
                        <circle class="graph-node-dot" r={r()} />
                        <text class="graph-node-label" {...labelAttrs(node.id, r())} dy="0.35em">
                          {labelText().get(node.id) ?? nodeLabel(node)}
                        </text>
                      </g>
                    );
                  }}
                </For>
                <For each={ghosts()}>
                  {(work) => {
                    const id = ghostId(work.key);
                    const at = () => screen().get(id) ?? { x: 0, y: 0 };
                    return (
                      <g
                        class="graph-node is-ghost"
                        classList={{
                          'is-selected': isGhostPicked(id),
                          'is-hover': isHot(id),
                          'is-neighbour': neighbourFlag[id] === true,
                          'is-label-on': labelOn[id] === true,
                          'is-dragged': isDragged(id),
                          'is-match': findFlag[id] === 'match',
                          'is-faded': findFlag[id] === 'faded',
                          'is-stepped': isStepped(id),
                        }}
                        role="button"
                        tabindex={0}
                        aria-label={`Missing: ${referenceText(work)}, cited by ${work.citedBy.length}`}
                        aria-pressed={isGhostPicked(id)}
                        aria-describedby={hasCard(id) ? cardDomId : undefined}
                        data-id={id}
                        data-ghost={work.key}
                        transform={`translate(${at().x} ${at().y})`}
                        onPointerDown={(e) => onNodePointerDown({ id }, e)}
                        onPointerEnter={() => onNodeEnter({ id })}
                        onPointerLeave={() => onNodeLeave({ id })}
                        onFocus={() => onNodeFocus({ id })}
                        onBlur={() => onNodeLeave({ id })}
                        onClick={() => onNodeClick({ id })}
                        onKeyDown={(e) => onNodeKeyDown({ id }, e)}
                      >
                        <circle class="graph-node-hit" r={HIT_RADIUS} />
                        <circle class="graph-node-halo" r={GHOST_RADIUS + 4} />
                        <circle class="graph-node-dot" r={GHOST_RADIUS} />
                        <text
                          class="graph-node-label"
                          {...labelAttrs(id, GHOST_RADIUS)}
                          dy="0.35em"
                        >
                          {ghostLabel(work)}
                        </text>
                      </g>
                    );
                  }}
                </For>
                <For each={withGhosts()}>
                  {(work) => {
                    const id = withGhostId(work.key);
                    const at = () => screen().get(id) ?? { x: 0, y: 0 };
                    return (
                      <g
                        class="graph-node is-ghost is-with"
                        classList={{
                          'is-selected': isGhostPicked(id),
                          'is-hover': isHot(id),
                          'is-neighbour': neighbourFlag[id] === true,
                          'is-label-on': labelOn[id] === true,
                          'is-dragged': isDragged(id),
                          'is-match': findFlag[id] === 'match',
                          'is-faded': findFlag[id] === 'faded',
                          'is-stepped': isStepped(id),
                        }}
                        role="button"
                        tabindex={0}
                        aria-label={`Cited with ${work.members.length} of these: ${citedWithText(work)}`}
                        aria-pressed={isGhostPicked(id)}
                        data-id={id}
                        data-with={work.key}
                        transform={`translate(${at().x} ${at().y})`}
                        onPointerDown={(e) => onNodePointerDown({ id }, e)}
                        onPointerEnter={() => onNodeEnter({ id })}
                        onPointerLeave={() => onNodeLeave({ id })}
                        onFocus={() => onNodeFocus({ id })}
                        onBlur={() => onNodeLeave({ id })}
                        onClick={() => onNodeClick({ id })}
                        onKeyDown={(e) => onNodeKeyDown({ id }, e)}
                      >
                        <circle class="graph-node-hit" r={HIT_RADIUS} />
                        <circle class="graph-node-halo" r={GHOST_RADIUS + 4} />
                        <circle class="graph-node-dot" r={GHOST_RADIUS} />
                        <text
                          class="graph-node-label"
                          {...labelAttrs(id, GHOST_RADIUS)}
                          dy="0.35em"
                        >
                          {citedWithLabel(work)}
                        </text>
                      </g>
                    );
                  }}
                </For>
                <For each={suggested()}>
                  {(s) => {
                    const id = s.row.id;
                    const at = () => screen().get(id) ?? { x: 0, y: 0 };
                    return (
                      <g
                        class="graph-node is-suggested"
                        classList={{
                          'is-selected': isSelected(id) && ghostPicked() === null,
                          'is-hover': isHot(id),
                          'is-neighbour': neighbourFlag[id] === true,
                          'is-label-on': labelOn[id] === true,
                          'is-dragged': isDragged(id),
                          'is-match': findFlag[id] === 'match',
                          'is-faded': findFlag[id] === 'faded',
                          'is-stepped': isStepped(id),
                        }}
                        role="button"
                        tabindex={0}
                        aria-label={`Suggested: ${s.row.title}, ${s.reason}`}
                        aria-pressed={isSelected(id) && ghostPicked() === null}
                        aria-describedby={hasCard(id) ? cardDomId : undefined}
                        data-id={id}
                        data-suggested={id}
                        transform={`translate(${at().x} ${at().y})`}
                        onPointerDown={(e) => onNodePointerDown(s.row, e)}
                        onPointerEnter={() => onNodeEnter(s.row)}
                        onPointerLeave={() => onNodeLeave(s.row)}
                        onFocus={() => onNodeFocus(s.row)}
                        onBlur={() => onNodeLeave(s.row)}
                        onClick={() => onNodeClick(s.row)}
                        onDblClick={() => onNodeDblClick(s.row)}
                        onKeyDown={(e) => onNodeKeyDown(s.row, e)}
                      >
                        <circle class="graph-node-hit" r={HIT_RADIUS} />
                        <circle class="graph-node-halo" r={RADIUS_MIN + 4} />
                        <circle class="graph-node-dot" r={RADIUS_MIN} />
                        <text class="graph-node-label" {...labelAttrs(id, RADIUS_MIN)} dy="0.35em">
                          {nodeLabel(s.row)}
                        </text>
                      </g>
                    );
                  }}
                </For>
              </g>
            </g>
          </svg>
          <Show when={focusId()}>
            <div class="graph-legend" aria-hidden="true">
              <span class="graph-legend-row">
                <svg width="30" height="10" viewBox="0 0 30 10">
                  <circle class="graph-legend-dot" cx="4" cy="5" r="3" />
                  <path class="graph-legend-out" d="M9 5H24" />
                  <path class="graph-legend-head is-out" d="M23 2L29 5L23 8z" />
                </svg>
                cites
              </span>
              <span class="graph-legend-row">
                <svg width="30" height="10" viewBox="0 0 30 10">
                  <circle class="graph-legend-dot" cx="4" cy="5" r="3" />
                  <path class="graph-legend-in" d="M14 5H29" />
                  <path class="graph-legend-head is-in" d="M15 2L9 5L15 8z" />
                </svg>
                cited by
              </span>
            </div>
          </Show>
          <div class="graph-controls" role="toolbar" aria-label="Graph view">
            <button
              type="button"
              class="graph-control"
              aria-label="Zoom in"
              title="Zoom in"
              onClick={() => zoomBy(ZOOM_STEP)}
            >
              <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                <path d="M6 2v8M2 6h8" />
              </svg>
            </button>
            <button
              type="button"
              class="graph-control"
              aria-label="Zoom out"
              title="Zoom out"
              onClick={() => zoomBy(1 / ZOOM_STEP)}
            >
              <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                <path d="M2 6h8" />
              </svg>
            </button>
            <button
              type="button"
              class="graph-control is-text"
              aria-label="Fit to view"
              title="Fit everything in view (or double-click the background)"
              onClick={fit}
            >
              Fit
            </button>
            <button
              type="button"
              class="graph-control is-text"
              title="Put dragged items back where the layout places them"
              disabled={!hasMoved()}
              onClick={resetLayout}
            >
              Reset layout
            </button>
            <Show when={offerFolders()}>
              <button
                ref={foldersButton}
                type="button"
                class="graph-control is-text"
                classList={{ 'is-on': foldersOpen() || folderPick().size > 0 }}
                aria-haspopup="dialog"
                aria-expanded={foldersOpen()}
                title="Draw only the items in some of the project's folders"
                onClick={() => {
                  setMenuOpen(false);
                  setFoldersOpen(!foldersOpen());
                }}
              >
                Folders
              </button>
            </Show>
            <button
              ref={viewButton}
              type="button"
              class="graph-control is-text"
              classList={{ 'is-on': menuOpen() }}
              aria-haspopup="dialog"
              aria-expanded={menuOpen()}
              title="What the graph shows"
              onClick={() => {
                setFoldersOpen(false);
                setMenuOpen(!menuOpen());
              }}
            >
              View
            </button>
          </div>
          <Show when={foldersOpen() && offerFolders()}>
            <FolderMenu
              ref={(el) => (foldersEl = el)}
              folders={folderCounts()}
              picked={folderPick()}
              onPick={pickFolders}
              onClose={closeFolders}
            />
          </Show>
          <Show when={menuOpen()}>
            <ViewMenu
              ref={(el) => (menuEl = el)}
              inProject={projectId() !== null}
              onClose={closeMenu}
            />
          </Show>
          <Show when={cardBox()}>
            {(box) => (
              <>
                <Show when={box().row}>
                  {(row) => (
                    <GraphHoverCard
                      ref={(el) => (cardEl = el)}
                      id={cardDomId}
                      row={row()}
                      label={labelText().get(row().id) ?? nodeLabel(row())}
                      paper={papers().get(row().id)}
                      cites={degrees().out.get(row().id) ?? 0}
                      citedBy={degrees().into.get(row().id) ?? 0}
                      suggested={suggestedOf().get(row().id)?.reason}
                      left={box().left}
                      top={box().top}
                      width={box().width}
                      side={box().side}
                    />
                  )}
                </Show>
                <Show when={box().ghost}>
                  {(work) => (
                    <GhostHoverCard
                      ref={(el) => (cardEl = el)}
                      id={cardDomId}
                      work={work()}
                      citers={work().citedBy.map((id) => labelText().get(id) ?? id)}
                      left={box().left}
                      top={box().top}
                      width={box().width}
                      side={box().side}
                    />
                  )}
                </Show>
              </>
            )}
          </Show>
        </Show>
        <Show when={graph() && !error() && isolatedCount() > 0}>
          <button
            type="button"
            class="graph-chip"
            title="Show every item in the list"
            onClick={() => store.setView('list')}
          >
            {plural(isolatedCount(), 'item')} with no citations here
          </button>
        </Show>
        <Show when={!loading() && !error() && allNodes().length === 0}>
          <div class="paper-empty">
            <p class="library-hint">No items</p>
          </div>
        </Show>
      </div>
    </div>
  );
}
