/** Where a toolbar button's own drop-down menu goes.
 *
 * The toolbar row clips whatever hangs out of it (OverflowRow folds what does
 * not fit), so such a menu is portalled to the body and placed by hand: under
 * the button, kept inside the window. */
export function anchorBelow(button: Element, menuWidth: number): { top: number; left: number } {
  const r = button.getBoundingClientRect();
  const left = Math.max(8, Math.min(r.left, window.innerWidth - menuWidth - 8));
  return { top: r.bottom + 4, left };
}
