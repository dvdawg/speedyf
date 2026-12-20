/** Dragging a column's divider, the same way for every one of them.
 *
 * `onMove` gets the pointer's x. The divider keeps `is-dragging` until the
 * drag ends: while it lasts nothing on the page takes the pointer (see
 * body.is-resizing-sidebar), so `:hover` cannot keep it lit. */
export function startColumnResize(e: PointerEvent, onMove: (clientX: number) => void): void {
  if (e.button !== 0) return;
  e.preventDefault();
  const handle = e.currentTarget as HTMLElement;
  const move = (ev: PointerEvent) => onMove(ev.clientX);
  const finish = () => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', finish);
    window.removeEventListener('pointercancel', finish);
    handle.classList.remove('is-dragging');
    document.body.classList.remove('is-resizing-sidebar');
  };
  handle.classList.add('is-dragging');
  document.body.classList.add('is-resizing-sidebar');
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', finish);
  window.addEventListener('pointercancel', finish);
}
