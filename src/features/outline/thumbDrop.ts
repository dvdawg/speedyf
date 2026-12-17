/** Where a page dragged in the thumbnail list would land. */
import type { Layout } from '../../lib/coordinates/layout';

/** The insertion index for a pointer `contentY` pixels down the list's
 * content: before the first slot whose middle is below the pointer, or
 * after the last (the page count) when the pointer is past them all. Pure;
 * a binary search, since it runs on every pointer move over long documents. */
export function thumbDropIndex(layout: Pick<Layout, 'tops' | 'heights'>, contentY: number): number {
  const { tops, heights } = layout;
  let lo = 0;
  let hi = tops.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (contentY < tops[mid]! + heights[mid]! / 2) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

/** Whether moving page `from` to insertion index `to` would change nothing:
 * dropped just before or just after itself. */
export function isNoopMove(from: number, to: number): boolean {
  return to === from || to === from + 1;
}
