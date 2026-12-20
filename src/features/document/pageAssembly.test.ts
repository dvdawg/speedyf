import { describe, expect, it } from 'vitest';
import { createDocumentStore } from './documentStore';
import {
  deleteOps,
  duplicateOps,
  extractPlan,
  formatPageRange,
  moveOps,
  parsePageRange,
  rotateOps,
  sourceEntries,
} from './pageOps';
import type { DocMeta } from '../../types/model';

const meta: DocMeta = {
  docId: 1,
  path: '/tmp/main.pdf',
  name: 'main.pdf',
  pageCount: 3,
  sizes: [
    [600, 800, 0, 0, 0],
    [600, 800, 0, 0, 0],
    [600, 800, 0, 0, 0],
  ],
  estimatedSize: [600, 800],
};

const OTHER = { docId: 9, path: '/tmp/other.pdf', name: 'other.pdf', pageCount: 2 };
const otherPages = () =>
  sourceEntries(9, [
    [400, 300, 0, 0, 0],
    [300, 400, 0, 0, 0],
  ]);

function fresh() {
  const released: number[] = [];
  const store = createDocumentStore({ onReleaseSource: (id) => released.push(id) });
  store.initFromMeta(meta);
  return { store, released };
}

const order = (store: ReturnType<typeof createDocumentStore>) =>
  store.state.pages.map((p) => (p.source ? `x${p.source.index}` : `m${p.srcIndex}`));

describe('inserting pages from another PDF', () => {
  it('inserts them as one undoable step, and plans them from their source', () => {
    const { store } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 1, pages: otherPages() });
    expect(order(store)).toEqual(['m0', 'x0', 'x1', 'm1', 'm2']);
    expect(store.state.dirty).toBe(true);

    const plan = store.buildEditPlan();
    expect(plan.pages.map((p) => [p.srcIndex, p.source])).toEqual([
      [0, undefined],
      [0, 9],
      [1, 9],
      [1, undefined],
      [2, undefined],
    ]);
    expect(plan.pages[1]!.widthPt).toBe(400);

    store.undo();
    expect(order(store)).toEqual(['m0', 'm1', 'm2']);
    store.redo();
    expect(order(store)).toEqual(['m0', 'x0', 'x1', 'm1', 'm2']);
  });

  it('rotates, moves, duplicates and deletes inserted pages like any other', () => {
    const { store } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 3, pages: otherPages() });
    const x0 = store.state.pages[3]!.id;
    store.apply({ type: 'rotate', pageId: x0, delta: 90 });
    store.apply({ type: 'reorder', pageId: x0, toIndex: 0 });
    store.apply({ type: 'duplicate', pageId: x0 });
    expect(order(store)).toEqual(['x0', 'x0', 'm0', 'm1', 'm2', 'x1']);
    expect(store.buildEditPlan().pages[1]).toMatchObject({ source: 9, srcIndex: 0, rotation: 90 });
  });

  it('keeps the source open while an undo or redo step still needs it', () => {
    const { store, released } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 0, pages: otherPages() });
    store.undo();
    // Redo would bring the pages back.
    expect(released).toEqual([]);
    expect(store.state.sources['9']).toBeDefined();
    // A new edit drops the redo step: nothing refers to the source now.
    store.apply({ type: 'rotate', pageId: store.state.pages[0]!.id, delta: 90 });
    expect(released).toEqual([9]);
    expect(store.state.sources['9']).toBeUndefined();
  });

  it('keeps the source while a deleted inserted page can be restored', () => {
    const { store, released } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 0, pages: otherPages() });
    store.apply({ type: 'batch', ops: deleteOps(store.state.pages.slice(0, 2).map((p) => p.id)) });
    expect(order(store)).toEqual(['m0', 'm1', 'm2']);
    expect(released).toEqual([]);
    store.undo();
    expect(order(store)).toEqual(['x0', 'x1', 'm0', 'm1', 'm2']);
  });

  it('closes every source when the document is reloaded', () => {
    const { store, released } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 0, pages: otherPages() });
    store.initFromMeta(meta);
    expect(released).toEqual([9]);
    expect(store.state.sources).toEqual({});
  });

  it('releases a source whose insertion was refused', () => {
    const { store, released } = fresh();
    store.setProtectionInfo({
      encrypted: true,
      openPassword: false,
      ownerUnlocked: false,
      revision: 4,
      permissions: {
        print: 'high',
        copy: true,
        edit: false,
        annotate: true,
        fillForms: true,
        assemble: false,
        accessibility: true,
      },
    } as never);
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 0, pages: otherPages() });
    expect(order(store)).toEqual(['m0', 'm1', 'm2']);
    expect(released).toEqual([9]);
  });

  it('carries its sources through a window handoff', () => {
    const { store } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 0, pages: otherPages() });
    const moved = createDocumentStore({ onReleaseSource: () => undefined });
    moved.restore(store.snapshot());
    expect(moved.state.sources['9']).toEqual(OTHER);
    moved.undo();
    expect(order(moved)).toEqual(['m0', 'm1', 'm2']);
  });
});

describe('operations on a page selection', () => {
  it('apply as one undo step', () => {
    const { store } = fresh();
    const ids = store.state.pages.map((p) => p.id);
    store.apply({ type: 'batch', ops: rotateOps([ids[0]!, ids[2]!], 90) });
    expect(store.state.pages.map((p) => p.userRotation)).toEqual([90, 0, 90]);
    expect(store.state.historyDepth).toBe(1);
    store.undo();
    expect(store.state.pages.map((p) => p.userRotation)).toEqual([0, 0, 0]);
    store.redo();
    expect(store.state.pages.map((p) => p.userRotation)).toEqual([90, 0, 90]);
  });

  it('duplicate each page right after itself', () => {
    const { store } = fresh();
    const ids = store.state.pages.map((p) => p.id);
    store.apply({ type: 'batch', ops: duplicateOps([ids[0]!, ids[1]!]) });
    expect(order(store)).toEqual(['m0', 'm0', 'm1', 'm1', 'm2']);
    store.undo();
    expect(order(store)).toEqual(['m0', 'm1', 'm2']);
    store.redo();
    expect(order(store)).toEqual(['m0', 'm0', 'm1', 'm1', 'm2']);
  });

  it('delete together and come back in place', () => {
    const { store } = fresh();
    const ids = store.state.pages.map((p) => p.id);
    store.apply({ type: 'batch', ops: deleteOps([ids[0]!, ids[2]!]) });
    expect(order(store)).toEqual(['m1']);
    store.undo();
    expect(store.state.pages.map((p) => p.id)).toEqual(ids);
  });

  it('move the whole selection, in document order', () => {
    const { store } = fresh();
    const ids = store.state.pages.map((p) => p.id);
    store.apply({ type: 'batch', ops: moveOps(ids, new Set([ids[0]!, ids[1]!]), 3) });
    expect(order(store)).toEqual(['m2', 'm0', 'm1']);
    store.undo();
    expect(store.state.pages.map((p) => p.id)).toEqual(ids);
  });
});

describe('moveOps', () => {
  const apply = (ids: string[], ops: ReturnType<typeof moveOps>) => {
    const out = [...ids];
    for (const op of ops) {
      if (op.type !== 'reorder') throw new Error('not a reorder');
      out.splice(out.indexOf(op.pageId), 1);
      out.splice(op.toIndex, 0, op.pageId);
    }
    return out;
  };
  const ids = ['a', 'b', 'c', 'd', 'e', 'f'];

  it('gathers scattered pages at the drop point', () => {
    expect(apply(ids, moveOps(ids, new Set(['b', 'e']), 0))).toEqual([
      'b',
      'e',
      'a',
      'c',
      'd',
      'f',
    ]);
    expect(apply(ids, moveOps(ids, new Set(['a', 'c']), 4))).toEqual([
      'b',
      'd',
      'a',
      'c',
      'e',
      'f',
    ]);
    expect(apply(ids, moveOps(ids, new Set(['a', 'f']), 6))).toEqual([
      'b',
      'c',
      'd',
      'e',
      'a',
      'f',
    ]);
    expect(apply(ids, moveOps(ids, new Set(['b', 'd', 'f']), 3))).toEqual([
      'a',
      'c',
      'b',
      'd',
      'f',
      'e',
    ]);
  });

  it('is empty when the pages are already there', () => {
    expect(moveOps(ids, new Set(['b', 'c']), 1)).toEqual([]);
    expect(moveOps(ids, new Set(['b', 'c']), 3)).toEqual([]);
    expect(moveOps(ids, new Set(['b', 'c']), 2)).toEqual([]);
    expect(moveOps(ids, new Set(['c']), 2)).toEqual([]);
  });
});

describe('page ranges', () => {
  it('reads numbers and ranges, once each, in order', () => {
    expect(parsePageRange('4-9, 12', 20)).toEqual({ pages: [3, 4, 5, 6, 7, 8, 11] });
    expect(parsePageRange(' 3 1  2-3 ', 5)).toEqual({ pages: [0, 1, 2] });
    expect(parsePageRange(`2${String.fromCharCode(0x2013)}4`, 5)).toEqual({ pages: [1, 2, 3] });
  });

  it('says what is wrong', () => {
    expect(parsePageRange('', 5)).toHaveProperty('error');
    expect(parsePageRange('0', 5)).toEqual({ error: 'Pages run from 1 to 5.' });
    expect(parsePageRange('4-9', 5)).toEqual({ error: 'Pages run from 1 to 5.' });
    expect(parsePageRange('5-3', 5)).toEqual({ error: 'The range 5-3 runs backwards.' });
    expect(parsePageRange('two', 5)).toEqual({ error: '"two" is not a page or a range of pages.' });
    expect(parsePageRange('2', 1)).toEqual({ error: 'This document has only one page.' });
  });

  it('formats indices back into the same form', () => {
    expect(formatPageRange([3, 4, 5, 6, 7, 8, 11])).toBe('4-9, 12');
    expect(formatPageRange([2])).toBe('3');
    expect(formatPageRange([5, 0, 1])).toBe('1-2, 6');
  });
});

describe('extractPlan', () => {
  it('keeps the chosen pages with their edits and moves button states with them', () => {
    const { store } = fresh();
    store.addSource(OTHER);
    store.apply({ type: 'insertPages', index: 3, pages: otherPages() });
    store.apply({ type: 'rotate', pageId: store.state.pages[2]!.id, delta: 180 });
    store.apply({ type: 'setFormButton', page: 2, index: 0, checked: true });
    store.apply({ type: 'setFormButton', page: 0, index: 1, checked: true });
    store.apply({ type: 'setForm', field: 'name', value: 'Ada' });

    const plan = extractPlan(store.buildEditPlan(), [2, 4]);
    expect(plan.pages.map((p) => [p.srcIndex, p.source, p.rotation])).toEqual([
      [2, undefined, 180],
      [1, 9, 0],
    ]);
    // Page 3 of the source is the extract's first page; page 1 is not in it.
    expect(plan.formButtons).toEqual([{ page: 0, index: 0, checked: true }]);
    expect(plan.form).toEqual([['name', 'Ada']]);
    expect(plan.formDesign).toBeUndefined();
  });
});
