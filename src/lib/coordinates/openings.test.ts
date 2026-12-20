import { describe, expect, it } from 'vitest';
import { layoutPages, pageIndexAt, visibleRange } from './layout';
import { anchorScroll } from './coords';
import {
  grownBy,
  pieceClip,
  pieceUnder,
  restAt,
  shiftAt,
  squeezed,
  stillClip,
  stretched,
  type Opening,
} from './openings';

const opening = (o: Partial<Opening>): Opening => ({
  id: 'a',
  page: 0,
  pageId: 'p0',
  at: 300,
  x0: 0,
  x1: 612,
  whole: true,
  size: 40,
  open: 1,
  ...o,
});
const geoms = [0, 1, 2].map(() => ({ widthPt: 612, heightPt: 792, rotation: 0 as const }));
const options = { gap: 16, padding: 24, containerW: 800 };

it('moves what is under the cut, and nothing above it or on other pages', () => {
  const open = [opening({})];
  expect(shiftAt(open, 0, 100, 299)).toBe(0);
  expect(shiftAt(open, 0, 100, 300)).toBe(40);
  expect(shiftAt(open, 1, 100, 500)).toBe(0);
  expect(stretched(open, 0, 200)).toBe(200);
  expect(stretched(open, 0, 310)).toBe(350);
  expect(squeezed(open, 0, 350)).toBe(310);
  expect(squeezed(open, 0, 320)).toBe(300);
  expect(squeezed(open, 0, 100)).toBe(100);
});

it('keeps a cut inside its column', () => {
  const open = [opening({ x0: 0, x1: 303, whole: false })];
  expect(shiftAt(open, 0, 100, 400)).toBe(40);
  expect(shiftAt(open, 0, 400, 400)).toBe(0);
  expect(stretched(open, 0, 400)).toBe(400);
  expect(stillClip(open, 0, 612, 792, 1)).toBe(
    'polygon(0 0, 0 792px, 0px 792px, 0px 300px, 303px 300px, 303px 792px, 612px 792px, 612px 0)'
  );
  const piece = pieceUnder(open, 'a')!;
  expect(restAt(open, 0, 100, 440)).toBe(400);
  expect(restAt(open, 0, 100, 320)).toBe(300);
  expect(restAt(open, 0, 400, 440)).toBe(440);
  expect(pieceClip(piece, 612, 792, 2)).toBe('inset(600px 618px 0px 0px)');
});

it('splits a page opened twice into what each cut moved', () => {
  const open = [opening({ open: 0.5 }), opening({ id: 'b', at: 500, size: 10 })];
  expect(grownBy(open, 0)).toBe(30);
  expect(pieceUnder(open, 'a')).toMatchObject({ from: 300, to: 500, shift: 20 });
  expect(pieceUnder(open, 'b')).toMatchObject({ from: 500, to: Infinity, shift: 30 });
  // Two columns grow side by side, so the page grows by the taller.
  const columns = [
    opening({ x1: 303, whole: false }),
    opening({ id: 'b', x0: 303, whole: false, size: 60 }),
  ];
  expect(grownBy(columns, 0)).toBe(60);
});

describe('the layout', () => {
  it('is the same as ever with nothing open', () => {
    expect(layoutPages(geoms, 1, options)).not.toHaveProperty('grown');
    expect(stillClip([], 0, 612, 792, 1)).toBeUndefined();
    expect(stillClip([opening({ open: 0 })], 0, 612, 792, 1)).toBeUndefined();
  });

  it('makes room after an opened page without changing its height', () => {
    const plain = layoutPages(geoms, 1, options);
    const open = layoutPages(geoms, 1, { ...options, grown: new Map([[0, 40]]) });
    expect(open.heights).toEqual(plain.heights);
    expect(open.tops[1]).toBe(plain.tops[1]! + 40);
    expect(open.totalH).toBe(plain.totalH + 40);
    const foot = open.tops[0]! + 792 + 30;
    expect(pageIndexAt(open, foot)).toBe(0);
    expect(pageIndexAt(plain, foot)).toBe(1);
    expect(visibleRange(open, foot, 5, 0)[0]).toBe(0);
  });

  it('zooms an opened page about the pointer', () => {
    const at = (zoom: number) =>
      layoutPages(geoms, zoom, { ...options, grown: new Map([[0, 40 * zoom]]) });
    const before = { top: at(1).tops[0]! + 700, left: 0 };
    const after = anchorScroll(at(1), at(2), before, { x: 400, y: 0 });
    expect(after.top).toBeCloseTo(at(2).tops[0]! + 1400);
  });

  it('grows the row of a spread, and moves neither of its pages', () => {
    const mode = 'two' as const;
    // The second page is shorter, so it sits in the middle of the row.
    const pages = [geoms[0]!, { ...geoms[1]!, heightPt: 592 }, geoms[2]!];
    const at = (zoom: number, grown?: [number, number]) =>
      layoutPages(pages, zoom, {
        ...options,
        containerW: 1400,
        mode,
        grown: grown && new Map([[grown[0], grown[1] * zoom]]),
      });
    const plain = at(1);
    const left = at(1, [0, 40]);
    expect(left.tops.slice(0, 2)).toEqual(plain.tops.slice(0, 2));
    expect(left.lefts).toEqual(plain.lefts);
    expect(left.tops[2]).toBe(plain.tops[2]! + 40);
    expect(left.totalH).toBe(plain.totalH + 40);
    // There are 100 free under the short page: the row grows by the rest.
    expect(at(1, [1, 60]).tops).toEqual(plain.tops);
    expect(at(1, [1, 130]).tops[2]).toBe(plain.tops[2]! + 30);
    expect(at(1, [1, 130]).tops[1]).toBe(plain.tops[1]);

    const foot = left.tops[0]! + 792 + 30;
    expect(pageIndexAt(left, foot)).toBe(0);
    expect(visibleRange(left, foot, 5, 0)).toEqual([0, 1]);

    const before = { top: left.tops[0]! + 700, left: 0 };
    const after = anchorScroll(left, at(2, [0, 40]), before, { x: 400, y: 0 });
    expect(after.top).toBeCloseTo(at(2).tops[0]! + 1400);
  });
});
