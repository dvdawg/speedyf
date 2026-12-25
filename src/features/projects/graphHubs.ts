/** The citation graph of a large set, drawn around its most cited items.
 *
 * Past HUB_FROM linked items a force layout of everything is a hairball:
 * hundreds of crossing edges and labels with no room. Instead the most
 * cited items (the hubs) are laid out on their own, set apart by how
 * many citation steps lie between them, and every other item sits as a
 * small dot beside the hub nearest to it in the citation network. A hub's
 * dots fan out into a labelled ring when it, or one of its dots, is
 * selected. Items in a part of the graph no hub reaches are laid out as
 * they always were, beside the rest.
 *
 * Pure: the view asks, and draws. Nothing here is random, so the same
 * graph comes out the same way every time. */
import type { GraphEdge } from '../../types/engine';
import { layoutGraph, type LayoutNode, type Point } from './graphLayout';

/** Linked items from which the hub drawing replaces the force layout. */
export const HUB_FROM = 60;
const HUBS_MIN = 12;
const HUBS_MAX = 40;

/** How many hubs a set of `linked` items gets: about twice its square
 * root, within bounds. */
export function hubCount(linked: number): number {
  return Math.max(HUBS_MIN, Math.min(HUBS_MAX, Math.round(2 * Math.sqrt(linked))));
}

export interface HubPlan {
  /** Most cited first. */
  hubs: string[];
  /** Every item that is neither a hub nor free, to its hub. */
  anchor: Map<string, string>;
  /** Each hub's items, most cited first, by order in `ids` on ties. */
  members: Map<string, string[]>;
  /** Items in parts of the graph no hub reaches, unlinked ones too, in
   * `ids` order. */
  free: string[];
}

/** Picks the hubs among `ids` (the most cited, by order in `ids` on ties,
 * never an uncited one)
 * and gives every other item reachable from one to the nearest; at equal
 * distance, to the more cited hub. */
export function planHubs(
  ids: readonly string[],
  edges: readonly GraphEdge[],
  into: ReadonlyMap<string, number>,
  count?: number
): HubPlan {
  const index = new Map(ids.map((id, i) => [id, i] as const));
  const adjacent = new Map<string, string[]>(ids.map((id) => [id, []]));
  for (const e of edges) {
    if (e.from === e.to || !index.has(e.from) || !index.has(e.to)) continue;
    adjacent.get(e.from)!.push(e.to);
    adjacent.get(e.to)!.push(e.from);
  }
  const cited = (id: string) => into.get(id) ?? 0;
  const byRank = (a: string, b: string) => cited(b) - cited(a) || index.get(a)! - index.get(b)!;
  const linked = ids.filter((id) => adjacent.get(id)!.length > 0);
  // Only a cited item can be one: a hub is what others build on.
  const hubs = linked
    .filter((id) => cited(id) > 0)
    .sort(byRank)
    .slice(0, count ?? hubCount(linked.length));
  // One breadth-first search from every hub at once, hubs in rank order:
  // whoever reaches an item first, level by level, keeps it.
  const owner = new Map<string, string>(hubs.map((h) => [h, h]));
  let frontier = [...hubs];
  while (frontier.length > 0) {
    const next: string[] = [];
    for (const id of frontier) {
      for (const other of adjacent.get(id)!) {
        if (owner.has(other)) continue;
        owner.set(other, owner.get(id)!);
        next.push(other);
      }
    }
    frontier = next;
  }
  const anchor = new Map<string, string>();
  const members = new Map<string, string[]>(hubs.map((h) => [h, []]));
  const hubSet = new Set(hubs);
  for (const id of ids) {
    const hub = owner.get(id);
    if (hub === undefined || hubSet.has(id)) continue;
    anchor.set(id, hub);
    members.get(hub)!.push(id);
  }
  for (const list of members.values()) list.sort(byRank);
  // Unlinked items, when shown, go with the free: laid out as ever.
  const free = ids.filter((id) => !owner.has(id));
  return { hubs, anchor, members, free };
}

/** A hub's dots at rest, in layout units: a sunflower round it, the most
 * cited nearest, turned to face away from the drawing's middle. */
export function satelliteOffset(rank: number, hubRadius: number, away: number): Point {
  const angle = away + rank * GOLDEN_ANGLE;
  const r = hubRadius + DOT_CLEAR + DOT_STEP * Math.sqrt(rank + 1);
  return { x: Math.cos(angle) * r, y: Math.sin(angle) * r };
}

/** How far a hub's dots reach from its centre. */
export function cloudRadius(count: number, hubRadius: number): number {
  return count === 0 ? hubRadius : hubRadius + DOT_CLEAR + DOT_STEP * Math.sqrt(count);
}

/** A hub's dots fanned out, in screen pixels: one ring, or two
 * staggered rings when there are many, starting away from the middle. */
export function fanOffset(rank: number, count: number, away: number): Point {
  const two = count > FAN_TWO_RINGS;
  const r = Math.max(FAN_MIN, Math.min(FAN_MAX, FAN_BASE + count * (two ? 3.4 : 5.6)));
  const ring = two && rank % 2 === 1 ? FAN_INNER : 1;
  const angle = away + (2 * Math.PI * rank) / count;
  return { x: Math.cos(angle) * r * ring, y: Math.sin(angle) * r * ring };
}

const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5));
const DOT_CLEAR = 7;
const DOT_STEP = 4.4;
const FAN_TWO_RINGS = 20;
const FAN_MIN = 64;
const FAN_MAX = 150;
const FAN_BASE = 36;
const FAN_INNER = 0.66;

/** Layout units per citation step between hubs. */
const STEP = 70;
/** Steps further than this count as this: far is far. */
const FAR = 6;
const STRESS_ROUNDS = 80;
const CLEAR_SWEEPS = 120;
const HUB_GAP = 14;
const PART_GAP = 48;

export interface HubLayout {
  /** Every hub's and free item's centre, in layout units from 0. */
  points: Map<string, Point>;
  width: number;
  height: number;
}

/** Places the hubs by stress: as far apart as the citation steps between
 * them, each kept clear of the others' dots (`reach`, by hub), and lays
 * the free items (`freeNodes`, in `plan.free` order) out on their own
 * to the right. */
export function layoutHubs(
  plan: HubPlan,
  ids: readonly string[],
  edges: readonly GraphEdge[],
  reach: ReadonlyMap<string, number>,
  freeNodes: readonly LayoutNode[]
): HubLayout {
  const hubs = plan.hubs;
  const n = hubs.length;
  const adjacent = new Map<string, string[]>(ids.map((id) => [id, []]));
  for (const e of edges) {
    if (e.from === e.to || !adjacent.has(e.from) || !adjacent.has(e.to)) continue;
    adjacent.get(e.from)!.push(e.to);
    adjacent.get(e.to)!.push(e.from);
  }
  // Steps from each hub to every other, through any item.
  const steps = hubs.map((h) => {
    const seen = new Map<string, number>([[h, 0]]);
    let frontier = [h];
    for (let d = 1; frontier.length > 0 && d <= FAR; d++) {
      const next: string[] = [];
      for (const id of frontier) {
        for (const other of adjacent.get(id)!) {
          if (seen.has(other)) continue;
          seen.set(other, d);
          next.push(other);
        }
      }
      frontier = next;
    }
    return hubs.map((o) => Math.min(FAR, seen.get(o) ?? FAR));
  });
  // Start on a circle in rank order, then stress descent with a falling
  // step: each pair nudged toward its distance, near pairs weighted most.
  const xs = new Float64Array(n);
  const ys = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    const a = i * GOLDEN_ANGLE;
    const r = STEP * Math.sqrt(i + 0.5);
    xs[i] = Math.cos(a) * r;
    ys[i] = Math.sin(a) * r;
  }
  for (let round = 0; round < STRESS_ROUNDS; round++) {
    const eta = Math.max(0.02, 1 - round / (STRESS_ROUNDS * 0.8));
    for (let i = 0; i < n; i++) {
      for (let j = i + 1; j < n; j++) {
        const d = steps[i]![j]! * STEP;
        const dx = xs[i]! - xs[j]!;
        const dy = ys[i]! - ys[j]!;
        const len = Math.hypot(dx, dy) || 1e-3;
        const w = 1 / (steps[i]![j]! * steps[i]![j]!);
        const mu = Math.min(1, w * eta);
        const move = ((len - d) / 2) * mu;
        const ux = dx / len;
        const uy = dy / len;
        xs[i] = xs[i]! - ux * move;
        ys[i] = ys[i]! - uy * move;
        xs[j] = xs[j]! + ux * move;
        ys[j] = ys[j]! + uy * move;
      }
    }
  }
  // Then clear: no hub's dots on another's.
  const radii = hubs.map((h) => reach.get(h) ?? 0);
  for (let sweep = 0; sweep < CLEAR_SWEEPS; sweep++) {
    let moved = false;
    for (let i = 0; i < n; i++) {
      for (let j = i + 1; j < n; j++) {
        const need = radii[i]! + radii[j]! + HUB_GAP;
        const dx = xs[j]! - xs[i]!;
        const dy = ys[j]! - ys[i]!;
        const len = Math.hypot(dx, dy);
        if (len >= need) continue;
        const ux = len > 1e-6 ? dx / len : 1;
        const uy = len > 1e-6 ? dy / len : 0;
        const push = (need - len) / 2;
        xs[i] = xs[i]! - ux * push;
        ys[i] = ys[i]! - uy * push;
        xs[j] = xs[j]! + ux * push;
        ys[j] = ys[j]! + uy * push;
        moved = true;
      }
    }
    if (!moved) break;
  }
  const points = new Map<string, Point>();
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (let i = 0; i < n; i++) {
    minX = Math.min(minX, xs[i]! - radii[i]!);
    minY = Math.min(minY, ys[i]! - radii[i]!);
    maxX = Math.max(maxX, xs[i]! + radii[i]!);
    maxY = Math.max(maxY, ys[i]! + radii[i]!);
  }
  if (n === 0) {
    minX = minY = maxX = maxY = 0;
  }
  for (let i = 0; i < n; i++) points.set(hubs[i]!, { x: xs[i]! - minX, y: ys[i]! - minY });
  let width = maxX - minX;
  let height = maxY - minY;
  if (plan.free.length > 0) {
    const free = layoutGraph([...freeNodes], edges as GraphEdge[]);
    const left = n === 0 ? 0 : width + PART_GAP;
    plan.free.forEach((id, i) => {
      const p = free.points[i]!;
      points.set(id, { x: left + p.x, y: p.y });
    });
    width = left + free.width;
    height = Math.max(height, free.height);
  }
  return { points, width, height };
}
