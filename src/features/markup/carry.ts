/** A comment's anchor on its way to another version of the document: as the
 * engine takes it, what comes back, and whether enough of a review was found
 * for the two to be the same document. Pure. */
import { quadRect } from './geometry';
import type { PlacedAnchor, TopBox } from '../../types/engine';
import type { Anchor, MarkupComment, Quad, Rect } from './types';

/** An equation's quote is its name, not words to look for. */
const NAMED = /^Equation( \([^)]*\))?$/;

const edges = (r: Rect): TopBox => [r.x, r.y, r.x + r.w, r.y + r.h];

export function toEngineAnchor(anchor: Anchor): PlacedAnchor {
  return {
    page: anchor.page,
    quads: anchor.rect ? [] : (anchor.quads ?? []).map((q) => edges(quadRect(q))),
    rect: anchor.rect ? edges(anchor.rect) : null,
    quote: NAMED.test(anchor.quote) ? '' : anchor.quote,
    place: anchor.place ? { ...anchor.place } : null,
  };
}

const quadOf = ([x0, y0, x1, y1]: TopBox): Quad => ({
  x1: x0,
  y1,
  x2: x1,
  y2: y1,
  x3: x0,
  y3: y0,
  x4: x1,
  y4: y0,
});

/** Moves a comment to its new place, or marks it as having none. The anchor
 * stays the same object: readings still under way are kept by it. Its quote
 * stays too, the words the comment was written about. */
export function applyPlace(
  comment: Pick<MarkupComment, 'anchor' | 'unplaced'>,
  place: PlacedAnchor | null
): void {
  if (!place || (!place.rect && place.quads.length === 0)) {
    comment.unplaced = true;
    return;
  }
  const { anchor } = comment;
  anchor.page = place.page;
  if (place.rect) {
    const [x0, y0, x1, y1] = place.rect;
    anchor.rect = { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
  } else {
    anchor.quads = place.quads.map(quadOf);
  }
  if (place.place) anchor.place = place.place;
  delete comment.unplaced;
}

/** At least half of the comments on words were found (of all comments, when
 * none is on words). Nothing to go by is not enough. */
export function enoughFound(
  comments: readonly MarkupComment[],
  places: readonly (PlacedAnchor | null)[]
): boolean {
  const of = (some: (c: MarkupComment) => boolean) => {
    const at = comments.flatMap((c, i) => (some(c) ? [i] : []));
    return { all: at.length, found: at.filter((i) => places[i]).length };
  };
  const words = of((c) => !c.anchor.rect && !c.unplaced);
  const { all, found } = words.all > 0 ? words : of(() => true);
  return all > 0 && found * 2 >= all;
}
