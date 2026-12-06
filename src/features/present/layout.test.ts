import { describe, expect, it } from 'vitest';
import { COLUMN_MIN, fitBox, MARGIN, presenterLayout, STATUS_MIN } from './layout';

describe('presenterLayout', () => {
  it('limits a 16:9 slide on a 16:10 screen by width', () => {
    const l = presenterLayout(1440, 900, 16 / 9);
    expect(l.column.w).toBe(COLUMN_MIN);
    expect(l.current.x + l.current.w + 28).toBe(l.column.x);
    expect(l.status.h).toBeGreaterThanOrEqual(STATUS_MIN);
    expect(l.status.y + l.status.h).toBe(900 - MARGIN);
  });

  it('gives a 4:3 slide the height and the column the rest', () => {
    const l = presenterLayout(1440, 900, 4 / 3);
    expect(l.status.h - STATUS_MIN).toBeLessThanOrEqual(2);
    expect(l.column.w).toBeGreaterThan(COLUMN_MIN);
    expect(Math.abs(l.current.w / l.current.h - 4 / 3)).toBeLessThan(0.01);
  });

  it('keeps the column on a narrow window', () => {
    const l = presenterLayout(900, 700, 16 / 9);
    expect(l.column.w).toBeGreaterThanOrEqual(200);
    expect(l.current.w).toBeGreaterThan(0);
  });

  it('falls back to 16:9 for a nonsense aspect', () => {
    const l = presenterLayout(1440, 900, Number.NaN);
    expect(Math.abs(l.current.w / l.current.h - 16 / 9)).toBeLessThan(0.01);
  });
});

describe('fitBox', () => {
  it('letterboxes a wide slide on a taller screen', () => {
    expect(fitBox(1440, 900, 16 / 9)).toEqual({ x: 0, y: 45, w: 1440, h: 810 });
  });

  it('pillarboxes a 4:3 slide on a wide screen', () => {
    const b = fitBox(1920, 1080, 4 / 3);
    expect(b.h).toBe(1080);
    expect(b.x).toBe(240);
  });
});
