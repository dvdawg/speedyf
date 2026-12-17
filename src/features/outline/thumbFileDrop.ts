/** A PDF dropped from the desktop onto the page thumbnails in edit mode
 * inserts its pages there, at the line a page reorder draws; dropped
 * anywhere else it opens in a tab, as always.
 *
 * The drop arrives as Tauri's native drag-drop event with a path and a
 * window position (App.tsx), not as a DOM event - with native file drop on,
 * the webview hands no drag to the page. So the thumbnail list, while it is
 * mounted in edit mode, registers itself here and answers what insertion
 * index a point is over. */

export interface ThumbFileDropTarget {
  /** The insertion index under a point (CSS pixels), or null outside. */
  indexAt: (x: number, y: number) => number | null;
  /** Draw (or with null, clear) the insertion line. */
  hover: (index: number | null) => void;
  /** Insert the pages of the PDF at `path` before `index`. */
  drop: (index: number, path: string) => void;
}

let target: ThumbFileDropTarget | null = null;

/** Register the mounted thumbnail list; the returned function unregisters. */
export function registerThumbFileDrop(t: ThumbFileDropTarget): () => void {
  target = t;
  return () => {
    if (target !== t) return;
    t.hover(null);
    target = null;
  };
}

/** Where a file held at a point would insert its pages, or null when the
 * point is not over the thumbnails (or they take no drops now). */
export function thumbFileDropAt(x: number, y: number): number | null {
  return target?.indexAt(x, y) ?? null;
}

export function hoverThumbFileDrop(index: number | null): void {
  target?.hover(index);
}

/** Hand a dropped PDF to the thumbnails. False when nothing took it. */
export function dropOnThumbs(index: number, path: string): boolean {
  if (!target) return false;
  target.hover(null);
  target.drop(index, path);
  return true;
}
