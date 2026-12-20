import { describe, expect, it } from 'vitest';
import {
  clickSelection,
  NO_SELECTION,
  selectAllPages,
  selectedIndices,
  showsSelection,
  targetsFor,
  type PageSelection,
} from './pageSelection';

const ids = ['a', 'b', 'c', 'd', 'e'];
const plain = { range: false, toggle: false };
const shift = { range: true, toggle: false };
const cmd = { range: false, toggle: true };
const picked = (sel: PageSelection) => selectedIndices(sel, ids);

describe('thumbnail selection', () => {
  it('selects one page on a click', () => {
    let sel = clickSelection(NO_SELECTION, ids, 1, plain);
    expect(picked(sel)).toEqual([1]);
    sel = clickSelection(sel, ids, 3, plain);
    expect(picked(sel)).toEqual([3]);
  });

  it('selects a range from the last click on Shift-click, either way', () => {
    let sel = clickSelection(NO_SELECTION, ids, 1, plain);
    sel = clickSelection(sel, ids, 3, shift);
    expect(picked(sel)).toEqual([1, 2, 3]);
    // The anchor stays: a second Shift-click re-ranges from it.
    sel = clickSelection(sel, ids, 0, shift);
    expect(picked(sel)).toEqual([0, 1]);
  });

  it('ranges from the clicked page when nothing was clicked before', () => {
    expect(picked(clickSelection(NO_SELECTION, ids, 2, shift))).toEqual([2]);
  });

  it('adds and removes one page on Cmd/Ctrl-click', () => {
    let sel = clickSelection(NO_SELECTION, ids, 0, plain);
    sel = clickSelection(sel, ids, 2, cmd);
    sel = clickSelection(sel, ids, 4, cmd);
    expect(picked(sel)).toEqual([0, 2, 4]);
    sel = clickSelection(sel, ids, 2, cmd);
    expect(picked(sel)).toEqual([0, 4]);
  });

  it('adds a range to the selection on Cmd+Shift-click', () => {
    let sel = clickSelection(NO_SELECTION, ids, 0, plain);
    sel = clickSelection(sel, ids, 2, cmd);
    sel = clickSelection(sel, ids, 4, { range: true, toggle: true });
    expect(picked(sel)).toEqual([0, 2, 3, 4]);
  });

  it('selects every page', () => {
    expect(picked(selectAllPages(ids))).toEqual([0, 1, 2, 3, 4]);
  });

  it('follows pages by id and forgets deleted ones', () => {
    const sel = clickSelection(clickSelection(NO_SELECTION, ids, 1, plain), ids, 3, shift);
    expect(selectedIndices(sel, ['d', 'x', 'b'])).toEqual([0, 2]);
  });

  it('acts on the selection only from a page inside it', () => {
    const sel = clickSelection(clickSelection(NO_SELECTION, ids, 1, plain), ids, 3, shift);
    expect(targetsFor(sel, ids, 2)).toEqual(['b', 'c', 'd']);
    expect(targetsFor(sel, ids, 4)).toEqual(['e']);
    const one = clickSelection(NO_SELECTION, ids, 1, plain);
    expect(targetsFor(one, ids, 1)).toEqual(['b']);
  });

  it('draws a single page only in edit mode', () => {
    const one = clickSelection(NO_SELECTION, ids, 1, plain);
    expect(showsSelection(one, true)).toBe(true);
    expect(showsSelection(one, false)).toBe(false);
    expect(showsSelection(clickSelection(one, ids, 2, cmd), false)).toBe(true);
  });
});
