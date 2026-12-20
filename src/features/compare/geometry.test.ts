import { describe, expect, it } from 'vitest';
import type { ChangeLine, DocChange, TopBox } from '../../types/engine';
import {
  acrossOf,
  cropOf,
  describeChange,
  leafFor,
  marksOn,
  placeChanges,
  stripsOf,
  textRight,
} from './geometry';

const line = (page: number, at: TopBox, words: TopBox[] = []): ChangeLine => ({ page, at, words });
const change = (c: Partial<DocChange>): DocChange => ({
  kind: 'changed',
  page: 0,
  at: [0, 100, 612, 110],
  newLines: [line(0, [0, 100, 612, 110], [[80, 100, 120, 110]])],
  oldLines: [line(0, [0, 90, 612, 100]), line(0, [0, 102, 612, 112])],
  newText: 'new',
  oldText: 'old',
  broken: false,
  figure: false,
  ...c,
});
const upright = { widthPt: 612, heightPt: 792, rotation: 0 as const };
const leaf = (c: DocChange, geom: Parameters<typeof leafFor>[3] = upright) =>
  leafFor({ id: 0, change: c, page: 0 }, 'x', 'p', geom);

it('follows pages that were moved, and lets go of deleted ones', () => {
  const found = {
    changes: [change({ page: 0 }), change({ page: 1 }), change({ page: 2 })],
    renumbered: 0,
    noText: [],
  };
  const pages = [{ srcIndex: 2 }, { srcIndex: null }, { srcIndex: 0 }];
  expect(placeChanges(found, pages).map((c) => [c.id, c.page])).toEqual([
    [2, 0],
    [0, 2],
  ]);
});

describe('a figure', () => {
  const figure = (c: Partial<DocChange> = {}) =>
    change({
      at: [72, 200, 540, 420],
      newLines: [line(0, [72, 200, 540, 420])],
      oldLines: [line(0, [72, 190, 540, 400])],
      newText: 'Figure 3',
      oldText: 'Figure 3',
      figure: true,
      ...c,
    });
  it('is told by its name', () => {
    expect(describeChange(figure())).toBe('Figure 3 changed');
    expect(describeChange(figure({ kind: 'added', oldText: '' }))).toBe('Figure 3 added');
    expect(describeChange(change({}))).toBe('Changed: new');
  });
  it('has its bar down the whole of it, and no tint over the picture', () => {
    const m = marksOn(figure(), 0, 612, 540);
    expect(m.tints).toEqual([]);
    expect(m.bars).toEqual([[546, 200, 546, 420]]);
  });
  it('opens the old one, all of it, above the new one', () => {
    const opened = leaf(figure());
    expect(opened?.opening.at).toBe(198.5);
    expect(opened?.opening.size).toBe(213);
  });
});

describe('marks', () => {
  it('puts the bar right of the text', () => {
    const m = marksOn(change({}), 0, 612, 500);
    expect(m.tints).toEqual([[80, 100, 120, 110]]);
    expect(m.bars).toEqual([[506, 100, 506, 110]]);
  });

  it('puts it in the gap between columns, after the one it is for', () => {
    const at: TopBox = [54, 100, 294, 110];
    const m = marksOn(change({ at, newLines: [line(0, at)] }), 0, 612, 560);
    expect(m.bars[0]![0]).toBe(300);
  });

  it('gives a removal its whole line to click, and no tint', () => {
    const m = marksOn(change({ kind: 'removed', newLines: [] }), 0, 612, 500);
    expect(m.tints).toEqual([]);
    expect(m.bars).toHaveLength(1);
    expect(m.line).toEqual([0, 95, 612, 112]);
    expect(marksOn(change({ kind: 'removed', newLines: [] }), 1, 612, 500).bars).toEqual([]);
  });

  it('marks a change that runs over a page break on both pages', () => {
    const c = change({
      newLines: [line(0, [0, 700, 612, 710]), line(1, [0, 70, 612, 80])],
    });
    expect(marksOn(c, 0, 612, 500).bars).toHaveLength(1);
    expect(marksOn(c, 1, 612, 500).bars).toHaveLength(1);
  });
});

it('cuts lines that follow one another as one strip', () => {
  const strips = stripsOf([
    line(0, [0, 90, 612, 100]),
    line(0, [0, 102, 612, 112]),
    line(0, [0, 300, 612, 310]),
    line(1, [0, 70, 612, 80]),
  ]);
  expect(strips.map((s) => [s.page, s.at[1], s.at[3]])).toEqual([
    [0, 88.5, 113.5],
    [0, 298.5, 311.5],
    [1, 68.5, 81.5],
  ]);
});

describe('the opening', () => {
  it('cuts the whole page where there is one column', () => {
    const { opening, strips } = leaf(change({}))!;
    expect(opening).toMatchObject({ at: 98.5, x0: 0, x1: 612, whole: true, size: 25 });
    expect(strips[0]!.at).toEqual([0, 88.5, 612, 113.5]);
  });

  it('stays in its column, and sets an old line from the other column over it', () => {
    const right: TopBox = [318, 100, 558, 110];
    const { opening, strips } = leaf(
      change({
        at: right,
        newLines: [line(0, right)],
        oldLines: [line(0, [54, 600, 294, 610])],
      })
    )!;
    expect(opening).toMatchObject({ x0: 312, x1: 612, whole: false });
    expect(strips[0]!.at).toEqual([48, 598.5, 348, 611.5]);
  });

  it('is not offered for an addition, a move, or a page that is turned', () => {
    expect(leaf(change({ kind: 'added', oldLines: [] }))).toBeNull();
    expect(leaf(change({ kind: 'moved' }))).toBeNull();
    expect(leaf(change({}), { ...upright, rotation: 90 })).toBeNull();
  });
});

describe('a crop', () => {
  it('covers the lines in whole device pixels', () => {
    const c = cropOf([10.2, 20.3, 110.2, 40.3], [612, 792], 2)!;
    expect(c.scaleMilli).toBe(2000);
    expect(c.tile).toEqual({ x: 20, y: 40, w: 201, h: 41 });
    expect(c.place.x).toBeLessThanOrEqual(10.2);
  });

  it('stays on the page and under what the engine renders at once', () => {
    expect(cropOf([-6, 0, 900, 50], [612, 792], 1)!.tile).toMatchObject({ x: 0, w: 612 });
    const huge = cropOf([0, 0, 612, 700], [612, 792], 12)!;
    expect(Math.max(huge.tile.w, huge.tile.h)).toBeLessThanOrEqual(4096);
    expect(cropOf([0, 800, 612, 900], [612, 792], 1)).toBeNull();
  });
});

it('finds where the text ends past a stray overhang', () => {
  const runs = Array.from({ length: 60 }, () => ({ x: 100, w: 400 }));
  expect(textRight([...runs, { x: 590, w: 10 }], 612)).toBe(500);
});

it('shows a line across with its bar, or its words when there is less room', () => {
  const words: TopBox[] = [
    [60, 0, 90, 10],
    [120, 0, 150, 10],
  ];
  const own = line(0, [54, 0, 300, 10], words);
  const c = change({ at: [54, 0, 300, 10], newLines: [own], oldLines: [] });
  expect(acrossOf(c, 612, 300)).toEqual([54, 309]);
  expect(acrossOf(c, 612, 200)).toEqual([60, 150]);
  // Words taken out, of a column that now stands 10 further right.
  const gone = change({ at: [64, 0, 310, 10], newLines: [], oldLines: [own] });
  expect(acrossOf(gone, 612, 200)).toEqual([70, 160]);
});
