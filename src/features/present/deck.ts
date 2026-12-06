/** A document seen as a talk: its pages grouped into slides, where the talk
 * ends, and the sections it is in.
 *
 * Pure. Core builds the plainest deck there is - one slide per page, the
 * outline's top level as sections, no end before the last page - and a slide
 * provider (an extension that knows a format, such as Beamer) can refine any
 * of it. Every reader below copes with the plain deck, so a PDF nobody knows
 * anything about presents correctly, just without the extras.
 */

export interface Slide {
  /** First and last page of the slide, inclusive, as display page indices.
   * More than one page is a slide built up in steps (Beamer overlays). */
  first: number;
  last: number;
}

export interface Section {
  title: string;
  /** The slide the section starts on. */
  slide: number;
}

export interface Deck {
  pageCount: number;
  slides: Slide[];
  /** Index of the talk's last slide. Slides after it are backup: references,
   * an appendix. Equal to the last slide when the deck has none. */
  end: number;
  /** In slide order. */
  sections: Section[];
}

export interface DeckHints {
  /** Pages on which a new slide starts; page 0 always does. Absent means
   * every page is a slide of its own. */
  slideStarts?: readonly number[];
  /** The talk's last page; null or absent when the whole document is the
   * talk. */
  endPage?: number | null;
  /** Section starts, by page. */
  sections?: readonly { title: string; page: number }[];
}

export function buildDeck(pageCount: number, hints: DeckHints = {}): Deck {
  const count = Math.max(0, Math.floor(pageCount));
  const starts = new Set<number>([0]);
  if (hints.slideStarts) {
    for (const p of hints.slideStarts) {
      if (Number.isInteger(p) && p > 0 && p < count) starts.add(p);
    }
  } else {
    for (let p = 1; p < count; p++) starts.add(p);
  }
  const ordered = [...starts].filter((p) => p < count).sort((a, b) => a - b);
  const slides: Slide[] = ordered.map((first, i) => ({
    first,
    last: (ordered[i + 1] ?? count) - 1,
  }));
  const base: Deck = {
    pageCount: count,
    slides,
    end: Math.max(0, slides.length - 1),
    sections: [],
  };

  const endPage = hints.endPage;
  if (typeof endPage === 'number' && endPage >= 0 && endPage < count - 1) {
    base.end = slideAt(base, endPage);
  }
  const sections: Section[] = [];
  const given = [...(hints.sections ?? [])].sort((a, b) => a.page - b.page);
  for (const s of given) {
    const title = s.title.trim();
    if (!title || !Number.isInteger(s.page) || s.page < 0 || s.page >= count) continue;
    const slide = slideAt(base, s.page);
    // Two sections on one slide: the later one names it.
    const last = sections[sections.length - 1];
    if (last && last.slide === slide) last.title = title;
    else sections.push({ title, slide });
  }
  base.sections = sections;
  return base;
}

/** The slide `page` belongs to. */
export function slideAt(deck: Deck, page: number): number {
  const { slides } = deck;
  let lo = 0;
  let hi = slides.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (slides[mid]!.first <= page) lo = mid;
    else hi = mid - 1;
  }
  return Math.max(0, lo);
}

/** The section `slide` is in, or null before the first one. */
export function sectionAt(deck: Deck, slide: number): Section | null {
  let found: Section | null = null;
  for (const s of deck.sections) {
    if (s.slide <= slide) found = s;
    else break;
  }
  return found;
}

export function isBackup(deck: Deck, slide: number): boolean {
  return slide > deck.end;
}

/** The last page of the talk itself. */
export function endPageOf(deck: Deck): number {
  return deck.slides[deck.end]?.last ?? Math.max(0, deck.pageCount - 1);
}

/** Where Next goes from `page`. On the talk's last page it holds once:
 * `held` comes back true and the page stays, so a stray click at the end
 * never shows the audience a backup slide. Pressed again, it goes on. */
export function advance(deck: Deck, page: number, held: boolean): { page: number; held: boolean } {
  const last = deck.pageCount - 1;
  if (page >= last) return { page: Math.max(0, last), held: false };
  if (page === endPageOf(deck) && deck.end < deck.slides.length - 1 && !held) {
    return { page, held: true };
  }
  return { page: page + 1, held: false };
}

export function retreat(page: number): number {
  return Math.max(0, page - 1);
}

/** The page a slide number (1-based, as typed) goes to. */
export function pageForSlideNumber(deck: Deck, n: number): number | null {
  const slide = deck.slides[n - 1];
  return slide ? slide.first : null;
}

/** What the counter says: within the talk "n / end"; beyond it the number
 * runs on against the whole deck. */
export function counter(deck: Deck, slide: number): { n: number; of: number } {
  return isBackup(deck, slide)
    ? { n: slide + 1, of: deck.slides.length }
    : { n: slide + 1, of: deck.end + 1 };
}
