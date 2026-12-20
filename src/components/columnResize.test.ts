// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, expect, it, vi } from 'vitest';
import { startColumnResize } from './columnResize';

afterEach(() => {
  window.dispatchEvent(new PointerEvent('pointerup'));
  document.body.replaceChildren();
});

function divider(onMove: (x: number) => void): HTMLElement {
  const handle = document.createElement('div');
  handle.addEventListener('pointerdown', (e) => startColumnResize(e, onMove));
  document.body.append(handle);
  return handle;
}

it('keeps the divider lit for the whole drag and lets go after it', () => {
  const onMove = vi.fn();
  const handle = divider(onMove);
  handle.dispatchEvent(new PointerEvent('pointerdown', { button: 0, cancelable: true }));
  expect(handle.classList.contains('is-dragging')).toBe(true);
  expect(document.body.classList.contains('is-resizing-sidebar')).toBe(true);

  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 240 }));
  expect(onMove).toHaveBeenCalledWith(240);

  window.dispatchEvent(new PointerEvent('pointerup'));
  expect(handle.classList.contains('is-dragging')).toBe(false);
  expect(document.body.classList.contains('is-resizing-sidebar')).toBe(false);
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 300 }));
  expect(onMove).toHaveBeenCalledTimes(1);
});

it('ignores the other mouse buttons', () => {
  const handle = divider(vi.fn());
  handle.dispatchEvent(new PointerEvent('pointerdown', { button: 2 }));
  expect(handle.classList.contains('is-dragging')).toBe(false);
});

it('stops text being selected anywhere during a drag, the PDF text layer included', () => {
  const css = readFileSync(join(process.cwd(), 'src', 'styles', 'global.css'), 'utf8');
  const all = /body\.is-resizing-sidebar \* \{([^}]*)\}/.exec(css)![1]!;
  expect(all).toContain('-webkit-user-select: none !important');
  expect(all).toContain(' user-select: none !important');
});
