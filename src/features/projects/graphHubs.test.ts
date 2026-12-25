import { describe, expect, it } from 'vitest';
import {
  cloudRadius,
  fanOffset,
  hubCount,
  layoutHubs,
  planHubs,
  satelliteOffset,
} from './graphHubs';

const e = (from: string, to: string) => ({ from, to });

/** Two stars: h1 cited by a1..a5, h2 cited by b1..b3, joined by a1 -> h2;
 * and a pair x -> y no star reaches. */
function stars() {
  const ids = ['h1', 'h2', 'a1', 'a2', 'a3', 'a4', 'a5', 'b1', 'b2', 'b3', 'x', 'y', 'lone'];
  const edges = [
    ...['a1', 'a2', 'a3', 'a4', 'a5'].map((a) => e(a, 'h1')),
    ...['b1', 'b2', 'b3'].map((b) => e(b, 'h2')),
    e('a1', 'h2'),
    e('x', 'y'),
  ];
  const into = new Map<string, number>();
  for (const edge of edges) into.set(edge.to, (into.get(edge.to) ?? 0) + 1);
  return { ids, edges, into };
}

describe('hubs', () => {
  it('grow with the square root of the linked items, within bounds', () => {
    expect(hubCount(10)).toBe(12);
    expect(hubCount(196)).toBe(28);
    expect(hubCount(2000)).toBe(40);
  });

  it('give every item the nearest hub, the more cited on a tie', () => {
    const { ids, edges, into } = stars();
    const plan = planHubs(ids, edges, into, 2);
    expect(plan.hubs.slice(0, 2)).toEqual(['h1', 'h2']);
    // a1 touches both; h1 is cited more, so it keeps a1.
    const hubOf = (id: string) => (plan.hubs.includes(id) ? id : plan.anchor.get(id));
    expect(hubOf('a1')).toBe('h1');
    expect(hubOf('b2')).toBe('h2');
    // An item with no edge is laid out on its own, with the free.
    expect(plan.anchor.has('lone')).toBe(false);
    expect(plan.free).toEqual(['x', 'y', 'lone']);
  });

  it('pick only as many hubs as asked, the rest are dots or free', () => {
    const ids = Array.from({ length: 200 }, (_, i) => `p${i}`);
    // A chain p0 <- p1 <- ... : each cited once, p0 by p1 and p199.
    const edges = ids.slice(1).map((id, i) => e(id, ids[i]!));
    edges.push(e('p199', 'p0'));
    const into = new Map<string, number>();
    for (const edge of edges) into.set(edge.to, (into.get(edge.to) ?? 0) + 1);
    const plan = planHubs(ids, edges, into);
    expect(plan.hubs).toHaveLength(hubCount(200));
    expect(plan.hubs[0]).toBe('p0');
    expect(plan.anchor.size + plan.hubs.length + plan.free.length).toBe(200);
    // Members come most cited first, and every member's hub lists it.
    for (const [id, hub] of plan.anchor) expect(plan.members.get(hub)).toContain(id);
  });

  it('lay out without overlap, the free parts to the right', () => {
    const { ids, edges, into } = stars();
    const plan = planHubs(ids, edges, into, 2);
    const reach = new Map(plan.hubs.map((h) => [h, cloudRadius(plan.members.get(h)!.length, 5)]));
    const free = plan.free.map((id) => ({ id }));
    const out = layoutHubs(plan, ids, edges, reach, free);
    const hubs = plan.hubs.map((h) => out.points.get(h)!);
    for (let i = 0; i < hubs.length; i++) {
      for (let j = i + 1; j < hubs.length; j++) {
        const d = Math.hypot(hubs[i]!.x - hubs[j]!.x, hubs[i]!.y - hubs[j]!.y);
        expect(d).toBeGreaterThanOrEqual(reach.get(plan.hubs[i]!)! + reach.get(plan.hubs[j]!)!);
      }
    }
    const rightmostHub = Math.max(...hubs.map((p) => p.x));
    for (const id of plan.free) expect(out.points.get(id)!.x).toBeGreaterThan(rightmostHub);
    // The same graph, the same drawing.
    const again = layoutHubs(plan, ids, edges, reach, free);
    expect([...again.points]).toEqual([...out.points]);
  });

  it('keep dots clear of the hub, and fans on one or two rings', () => {
    for (let rank = 0; rank < 30; rank++) {
      const o = satelliteOffset(rank, 6, 0);
      expect(Math.hypot(o.x, o.y)).toBeGreaterThan(6);
      expect(Math.hypot(o.x, o.y)).toBeLessThanOrEqual(cloudRadius(30, 6) + 1e-9);
    }
    const one = [0, 1, 2].map((r) => Math.hypot(fanOffset(r, 8, 0).x, fanOffset(r, 8, 0).y));
    expect(new Set(one.map((d) => d.toFixed(3))).size).toBe(1);
    const two = [0, 1].map((r) => Math.hypot(fanOffset(r, 30, 0).x, fanOffset(r, 30, 0).y));
    expect(two[1]!).toBeLessThan(two[0]!);
  });
});
