import { describe, expect, it } from 'vitest';
import {
  fitZoom,
  layoutPages,
  pageIndexAt,
  pageIndexAtPoint,
  rowsOf,
  rowTopOf,
  spreadRows,
  stepPage,
  visibleRange,
} from './layout';
import { anchorScroll } from './coords';
import type { Rotation } from '../../types/model';

const P = (w: number, h: number, rotation: Rotation = 0) => ({ widthPt: w, heightPt: h, rotation });

const opts = { gap: 16, padding: 16, containerW: 1000 };
const spread = { ...opts, mode: 'two' as const, gutter: 16 };

describe('spreadRows', () => {
  it('pairs pages from the first in Two Pages', () => {
    expect(spreadRows(5, 'two')).toEqual([
      [0, 1],
      [2, 3],
      [4, 4],
    ]);
  });

  it('sets the cover alone before the pairs', () => {
    expect(spreadRows(4, 'two-cover')).toEqual([
      [0, 0],
      [1, 2],
      [3, 3],
    ]);
    expect(spreadRows(1, 'two-cover')).toEqual([[0, 0]]);
  });

  it('is one row per page in single mode, and empty for no pages', () => {
    expect(spreadRows(2, 'single')).toEqual([
      [0, 0],
      [1, 1],
    ]);
    expect(spreadRows(0, 'two')).toEqual([]);
  });
});

describe('layoutPages in spreads', () => {
  it('sets each pair side by side about a centred spine', () => {
    const l = layoutPages([P(400, 600), P(400, 600), P(400, 600)], 1, spread);
    // spine at 500: the left page ends 8px before it, the right starts 8px after
    expect(l.lefts).toEqual([92, 508, 92]);
    expect(l.tops).toEqual([16, 16, 632]);
    expect(rowsOf(l).map((r) => [r.first, r.last])).toEqual([
      [0, 1],
      [2, 2],
    ]);
    expect(l.rowOf).toEqual([0, 0, 1]);
    expect(l.totalH).toBe(16 + 600 + 16 + 600 + 16);
  });

  it('puts the cover on the right of the spine', () => {
    const l = layoutPages([P(400, 600), P(400, 600), P(400, 600)], 1, {
      ...spread,
      mode: 'two-cover',
    });
    expect(l.lefts[0]).toBe(508);
    expect(l.lefts[1]).toBe(92);
    expect(l.lefts[2]).toBe(508);
    expect(l.tops[1]).toBe(l.tops[2]);
  });

  it('centres pages of different heights on the row centre', () => {
    const l = layoutPages([P(400, 600), P(400, 400)], 1, spread);
    expect(rowsOf(l)[0]!.height).toBe(600);
    expect(l.tops[0]).toBe(16);
    expect(l.tops[1]).toBe(116);
  });

  it('keeps one spine for rows of different widths', () => {
    const l = layoutPages([P(300, 600), P(500, 600), P(400, 600), P(400, 600)], 1, spread);
    expect(l.lefts[0]! + l.widths[0]!).toBe(l.lefts[2]! + l.widths[2]!);
    expect(l.lefts[1]).toBe(l.lefts[3]);
  });

  it('grows the content past a narrow view instead of crossing the padding', () => {
    const l = layoutPages([P(400, 600), P(400, 600)], 2, spread);
    expect(l.lefts[0]).toBe(16);
    expect(l.lefts[1]).toBe(16 + 800 + 16);
    expect(l.totalW).toBe(16 + 800 + 16 + 800 + 16);
  });

  it('lays rotated pages out by their displayed size', () => {
    const l = layoutPages([P(600, 400, 90), P(400, 600)], 1, spread);
    expect(l.widths).toEqual([400, 400]);
    expect(l.heights).toEqual([600, 600]);
  });

  it('mounts both pages of a spread in view', () => {
    const l = layoutPages([P(400, 600), P(400, 400), P(400, 600), P(400, 600)], 1, spread);
    expect(visibleRange(l, 0, 300, 0)).toEqual([0, 1]);
    expect(visibleRange(l, 700, 100, 0)).toEqual([2, 3]);
  });

  it('falls back to one row per page for a layout with no rows', () => {
    const bare = {
      tops: [0, 110],
      heights: [100, 100],
      lefts: [],
      widths: [],
      totalH: 210,
      totalW: 1,
    };
    expect(visibleRange(bare, 105, 10, 0)).toEqual([1, 1]);
    expect(pageIndexAt(bare, 50)).toBe(0);
  });
});

describe('page from scroll in spreads', () => {
  const l = layoutPages([P(400, 600), P(400, 600), P(400, 600), P(400, 600)], 1, spread);

  it('tracks the left page of the spread', () => {
    expect(pageIndexAt(l, 100)).toBe(0);
    expect(pageIndexAt(l, 700)).toBe(2);
    expect(pageIndexAt(l, 620)).toBe(2);
  });

  it('finds the page under a point by side', () => {
    expect(pageIndexAtPoint(l, 200, 100)).toBe(0);
    expect(pageIndexAtPoint(l, 700, 100)).toBe(1);
    expect(pageIndexAtPoint(l, 499, 700)).toBe(2);
    expect(pageIndexAtPoint(l, 501, 700)).toBe(3);
  });

  it('gives the row top of either page', () => {
    expect(rowTopOf(l, 1)).toBe(16);
    expect(rowTopOf(l, 3)).toBe(632);
    expect(rowTopOf(l, 9)).toBeUndefined();
  });
});

describe('anchored zoom in spreads', () => {
  it('keeps the point under the cursor on the right page', () => {
    const pages = [P(400, 600), P(400, 400)];
    const before = layoutPages(pages, 1, spread);
    const after = layoutPages(pages, 2, spread);
    // a point a quarter of the way into the right page, halfway down it
    const anchor = { x: 608, y: 316 };
    const next = anchorScroll(before, after, { top: 0, left: 0 }, anchor);
    const x = next.left + anchor.x;
    const y = next.top + anchor.y;
    expect((x - after.lefts[1]!) / after.widths[1]!).toBeCloseTo(0.25);
    expect((y - after.tops[1]!) / after.heights[1]!).toBeCloseTo(0.5);
  });
});

describe('stepPage', () => {
  it('steps one page in single mode', () => {
    expect(stepPage(5, 'single', 2, 1)).toBe(3);
    expect(stepPage(5, 'single', 0, -1)).toBe(0);
  });

  it('steps by spread', () => {
    expect(stepPage(6, 'two', 0, 1)).toBe(2);
    expect(stepPage(6, 'two', 3, -1)).toBe(0);
    expect(stepPage(6, 'two', 4, 1)).toBe(4);
  });

  it('steps from the cover into the first pair', () => {
    expect(stepPage(6, 'two-cover', 0, 1)).toBe(1);
    expect(stepPage(6, 'two-cover', 2, 1)).toBe(3);
    expect(stepPage(6, 'two-cover', 2, -1)).toBe(0);
  });

  it('clamps a stale page index', () => {
    expect(stepPage(4, 'two', 9, -1)).toBe(0);
    expect(stepPage(0, 'two', 0, 1)).toBe(0);
  });
});

describe('fitZoom', () => {
  const view = { w: 1000, h: 800, margin: 24 };

  it('matches the single-page fits', () => {
    expect(fitZoom([P(600, 800)], 0, 'fit-width', view)).toBeCloseTo(952 / 600);
    expect(fitZoom([P(600, 800)], 0, 'fit-page', view)).toBeCloseTo(752 / 800);
    expect(fitZoom([], 0, 'fit-page', view)).toBeNull();
  });

  it('fits the spread and the gutter across the width', () => {
    const pages = [P(400, 600), P(500, 600)];
    expect(fitZoom(pages, 1, 'fit-width', view, 'two', 16)).toBeCloseTo((952 - 16) / 900);
  });

  it('fits the taller page of the spread by height', () => {
    const pages = [P(300, 400), P(300, 800)];
    expect(fitZoom(pages, 0, 'fit-page', view, 'two', 16)).toBeCloseTo(752 / 800);
  });

  it('leaves room for the empty half beside a cover', () => {
    const pages = [P(400, 600), P(400, 600), P(400, 600)];
    expect(fitZoom(pages, 0, 'fit-width', view, 'two-cover', 16)).toBeCloseTo((952 - 16) / 800);
  });

  it('lands a fitted spread inside the view', () => {
    const pages = [P(400, 600), P(400, 600)];
    const z = fitZoom(pages, 0, 'fit-width', view, 'two', 16)!;
    const l = layoutPages(pages, z, { ...spread, padding: 24 });
    expect(l.lefts[0]).toBeCloseTo(24);
    expect(l.lefts[1]! + l.widths[1]!).toBeCloseTo(1000 - 24);
    expect(l.totalW).toBeCloseTo(1000);
  });
});
