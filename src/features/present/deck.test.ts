import { describe, expect, it } from 'vitest';
import {
  advance,
  buildDeck,
  counter,
  endPageOf,
  isBackup,
  pageForSlideNumber,
  retreat,
  sectionAt,
  slideAt,
} from './deck';

describe('buildDeck', () => {
  it('makes every page a slide when nothing is known', () => {
    const deck = buildDeck(4);
    expect(deck.slides).toEqual([
      { first: 0, last: 0 },
      { first: 1, last: 1 },
      { first: 2, last: 2 },
      { first: 3, last: 3 },
    ]);
    expect(deck.end).toBe(3);
    expect(deck.sections).toEqual([]);
  });

  it('groups builds into slides', () => {
    const deck = buildDeck(6, { slideStarts: [0, 1, 4] });
    expect(deck.slides).toEqual([
      { first: 0, last: 0 },
      { first: 1, last: 3 },
      { first: 4, last: 5 },
    ]);
    expect(slideAt(deck, 2)).toBe(1);
    expect(slideAt(deck, 5)).toBe(2);
  });

  it('ignores starts out of range and always starts at page 0', () => {
    const deck = buildDeck(3, { slideStarts: [2, -1, 9, 1.5] });
    expect(deck.slides).toEqual([
      { first: 0, last: 1 },
      { first: 2, last: 2 },
    ]);
  });

  it('marks the end of the talk', () => {
    const deck = buildDeck(10, { endPage: 6 });
    expect(deck.end).toBe(6);
    expect(isBackup(deck, 6)).toBe(false);
    expect(isBackup(deck, 7)).toBe(true);
    expect(endPageOf(deck)).toBe(6);
  });

  it('treats an end on the last page as no backups', () => {
    expect(buildDeck(5, { endPage: 4 }).end).toBe(4);
    expect(buildDeck(5, { endPage: null }).end).toBe(4);
  });

  it('maps sections to slides, the later of two on one slide winning', () => {
    const deck = buildDeck(8, {
      slideStarts: [0, 2, 5],
      sections: [
        { title: 'Results', page: 5 },
        { title: 'Intro', page: 0 },
        { title: 'Method', page: 3 },
        { title: '  ', page: 1 },
        { title: 'Methods', page: 2 },
      ],
    });
    expect(deck.sections).toEqual([
      { title: 'Intro', slide: 0 },
      { title: 'Method', slide: 1 },
      { title: 'Results', slide: 2 },
    ]);
    expect(sectionAt(deck, 1)?.title).toBe('Method');
  });

  it('has no section before the first one', () => {
    const deck = buildDeck(4, { sections: [{ title: 'Two', page: 2 }] });
    expect(sectionAt(deck, 1)).toBeNull();
    expect(sectionAt(deck, 3)?.title).toBe('Two');
  });

  it('copes with an empty document', () => {
    const deck = buildDeck(0);
    expect(deck.slides).toEqual([]);
    expect(advance(deck, 0, false)).toEqual({ page: 0, held: false });
  });
});

describe('navigation', () => {
  it('holds once at the end of the talk, then goes on', () => {
    const deck = buildDeck(5, { endPage: 2 });
    expect(advance(deck, 1, false)).toEqual({ page: 2, held: false });
    expect(advance(deck, 2, false)).toEqual({ page: 2, held: true });
    expect(advance(deck, 2, true)).toEqual({ page: 3, held: false });
  });

  it('does not hold without backups', () => {
    const deck = buildDeck(3);
    expect(advance(deck, 1, false)).toEqual({ page: 2, held: false });
    expect(advance(deck, 2, false)).toEqual({ page: 2, held: false });
  });

  it('steps through builds page by page', () => {
    const deck = buildDeck(4, { slideStarts: [0, 1] });
    expect(advance(deck, 1, false).page).toBe(2);
    expect(retreat(2)).toBe(1);
    expect(retreat(0)).toBe(0);
  });

  it('goes to a typed slide number', () => {
    const deck = buildDeck(6, { slideStarts: [0, 2, 4] });
    expect(pageForSlideNumber(deck, 2)).toBe(2);
    expect(pageForSlideNumber(deck, 4)).toBeNull();
    expect(pageForSlideNumber(deck, 0)).toBeNull();
  });

  it('counts against the talk, then the whole deck', () => {
    const deck = buildDeck(10, { endPage: 4 });
    expect(counter(deck, 2)).toEqual({ n: 3, of: 5 });
    expect(counter(deck, 7)).toEqual({ n: 8, of: 10 });
  });
});
