/** The marks drawn at the moment, by tab, for finding the one under the
 * pointer. The marks take no clicks themselves, so the text under them can
 * still be selected. */
import type { CssRect } from '../../lib/coordinates/coords';
import type { TabRecord } from '../../stores/tabsStore';
import type { TopBox } from '../../types/engine';

/** A box of a page of the tab, in the page's own points. */
export interface Spot {
  page: number;
  at: TopBox;
}

/** One page's: where each change can be clicked, in the pages' scroll space,
 * and what of the page is there. */
type Areas = () => readonly { id: number; rects: readonly (CssRect & { spot: Spot })[] }[];

const drawn = new Map<string, Set<Areas>>();

export function registerMarks(tab: TabRecord, areas: Areas): () => void {
  const set = drawn.get(tab.id) ?? new Set();
  drawn.set(tab.id, set);
  set.add(areas);
  return () => {
    set.delete(areas);
    if (set.size === 0) drawn.delete(tab.id);
  };
}

/** The change at a point: the smallest area, since a removed line's is as
 * wide as its column and may have a changed word in it. */
export function marksAt(tab: TabRecord, x: number, y: number): { id: number; spot: Spot } | null {
  let best: { id: number; spot: Spot } | null = null;
  let least = Infinity;
  for (const areas of drawn.get(tab.id) ?? []) {
    for (const { id, rects } of areas()) {
      for (const r of rects) {
        const inside = x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;
        if (inside && r.w * r.h < least) {
          least = r.w * r.h;
          best = { id, spot: r.spot };
        }
      }
    }
  }
  return best;
}
