// @vitest-environment happy-dom
import { fireEvent } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { isNoopMove, thumbDropIndex } from './thumbDrop';
import { beginPointerDrag } from '../projects/pointerDrag';

// Three 100px slots with 10px gaps.
const layout = { tops: [0, 110, 220], heights: [100, 100, 100] };

it('inserts before the slot whose upper half the pointer is in', () => {
  expect(thumbDropIndex(layout, 10)).toBe(0);
  expect(thumbDropIndex(layout, 60)).toBe(1);
  expect(thumbDropIndex(layout, 105)).toBe(1);
  expect(thumbDropIndex(layout, 200)).toBe(2);
});

it('reaches the slot after the last page', () => {
  expect(thumbDropIndex(layout, 280)).toBe(3);
  expect(thumbDropIndex(layout, 5000)).toBe(3);
  expect(thumbDropIndex({ tops: [], heights: [] }, 0)).toBe(0);
});

it('knows a drop beside the page itself changes nothing', () => {
  expect(isNoopMove(1, 1)).toBe(true);
  expect(isNoopMove(1, 2)).toBe(true);
  expect(isNoopMove(1, 0)).toBe(false);
  expect(isNoopMove(1, 3)).toBe(false);
});

afterEach(async () => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  document.body.innerHTML = '';
});

it('starts a drag from a button source when told which controls to leave', () => {
  document.body.innerHTML = `
    <div class="slot"><button class="thumb-btn">1</button><span class="thumb-ops"><button class="op">x</button></span></div>`;
  const slot = document.querySelector('.slot') as HTMLElement;
  const onDrop = vi.fn();
  slot.addEventListener('pointerdown', (e) =>
    beginPointerDrag(e, {
      label: 'Page 1',
      ignore: '.thumb-ops',
      targetAt: () => 3,
      onHover: () => {},
      onDrop,
    })
  );
  const op = document.querySelector('.op')!;
  fireEvent.pointerDown(op, { clientX: 5, clientY: 5, button: 0 });
  fireEvent.pointerMove(op, { clientX: 50, clientY: 50 });
  expect(document.querySelector('.drag-ghost')).toBeNull();
  fireEvent.pointerUp(op, { clientX: 50, clientY: 50 });

  const thumb = document.querySelector('.thumb-btn')!;
  fireEvent.pointerDown(thumb, { clientX: 5, clientY: 5, button: 0 });
  fireEvent.pointerMove(thumb, { clientX: 5, clientY: 50 });
  expect(document.querySelector('.drag-ghost')).not.toBeNull();
  fireEvent.pointerUp(thumb, { clientX: 5, clientY: 50 });
  expect(onDrop).toHaveBeenCalledWith(3);
});
