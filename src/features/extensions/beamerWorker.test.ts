/** The built-in Beamer extension: how it reads a deck for presenting.
 *
 * Fixtures are real Beamer decks compiled with pdflatex (a 4:3 and a 16:9
 * talk, each built plainly and with `show notes on second screen`, and a
 * short deck ending in references), read into the shape the extension API
 * gives: page sizes and labels, the top-level outline, text lines with boxes.
 * The worker's own `readDeck` is reached the way the other built-in worker
 * tests reach theirs. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const SOURCE = readFileSync(
  join(__dirname, '../../../extensions/dev.speedyf.beamer/worker.js'),
  'utf8'
);

interface Page {
  width: number;
  height: number;
  label: string | null;
}
interface Deck {
  pages: Page[];
  outline: { title: string; page: number | null; children: unknown[] }[];
  runs: { text: string; box: { x: number; y: number; w: number; h: number } }[][];
}
interface Read {
  slideStarts?: number[];
  endPage?: number | null;
  slideRegion?: { x: number; y: number; w: number; h: number };
  notes?: { page: number; text: string }[];
}

const beamer = new Function('self', `${SOURCE}\nreturn { readDeck };`)({}) as {
  readDeck(input: {
    pages: Page[];
    outline: Deck['outline'];
    runs: Deck['runs'] | null;
    notesSide: string;
    findBackups: boolean;
  }): Read;
};

const DECKS = JSON.parse(
  readFileSync(join(__dirname, 'fixtures/beamerDecks.json'), 'utf8')
) as Record<string, Deck>;

const read = (name: string, over: { notesSide?: string; findBackups?: boolean } = {}) => {
  const d = DECKS[name]!;
  return beamer.readDeck({
    pages: d.pages,
    outline: d.outline,
    runs: d.runs,
    notesSide: over.notesSide ?? 'auto',
    findBackups: over.findBackups ?? true,
  });
};

describe('beamer: steps', () => {
  it('counts a frame built with \\pause and \\only as one slide', () => {
    // Title, Motivation (3 steps), Prior Work, Main Result (2 steps), ...
    expect(read('plain').slideStarts).toEqual([0, 1, 4, 5, 7, 8, 9, 10, 11]);
  });

  it('keeps apart frames that only share a title', () => {
    expect(read('t2plain').slideStarts).toEqual([0, 1, 2, 3, 5, 6]);
    expect(read('t2notes').slideStarts).toEqual([0, 1, 2, 3, 5, 6]);
  });

  it('groups steps on notes pages, whose labels Beamer scrambles', () => {
    expect(read('notes').slideStarts?.slice(0, 3)).toEqual([0, 1, 4]);
  });

  it('leaves a deck without labels one page per slide', () => {
    const d = DECKS.t3!;
    const unlabelled = beamer.readDeck({
      pages: d.pages.map((p) => ({ ...p, label: null })),
      outline: [],
      runs: d.runs,
      notesSide: 'auto',
      findBackups: true,
    });
    expect(unlabelled.slideStarts).toEqual([0, 1, 2, 3, 4, 5]);
  });
});

describe('beamer: the end of the talk', () => {
  it('ends before references and the appendix outline entry', () => {
    // Page 9 is "Thank you"; 10 is References; 11 on the appendix.
    expect(read('plain').endPage).toBe(8);
    expect(read('notes').endPage).toBe(8);
  });

  it('finds an appendix by frame numbers starting again', () => {
    expect(read('t2plain').endPage).toBe(5);
  });

  it('ends before trailing references with no appendix', () => {
    expect(read('t3').endPage).toBe(3);
  });

  it('can be told not to look', () => {
    expect(read('plain', { findBackups: false }).endPage).toBeUndefined();
  });
});

describe('beamer: notes on a second screen', () => {
  it('shows only the slide half and reads the note without its header', () => {
    const r = read('notes');
    expect(r.slideRegion).toEqual({ x: 0, y: 0, w: 0.5, h: 1 });
    expect(r.notes?.find((n) => n.page === 0)?.text).toBe('Welcome everyone.');
    expect(r.notes?.find((n) => n.page === 2)?.text).toBe(
      'Build this slowly. Pause after the second point.'
    );
    expect(r.notes?.some((n) => n.page === 8)).toBe(false);
  });

  it('keeps list items on their own lines and joins wrapped lines', () => {
    const text = read('t2notes').notes?.find((n) => n.page === 3)?.text ?? '';
    const lines = text.split('\n');
    expect(lines[0]).toMatch(/Start with one\.$/);
    expect(lines[1]).toMatch(/Then two\.$/);
    expect(lines[2]).toMatch(/^A second paragraph .* wrapped lines stay together\.$/);
  });

  it('reads no notes from a plain deck, or when told there are none', () => {
    expect(read('plain').notes).toBeUndefined();
    expect(read('notes', { notesSide: 'none' }).slideRegion).toBeUndefined();
  });
});

describe('beamer: not a deck', () => {
  it('leaves a portrait document alone', () => {
    const pages = Array.from({ length: 4 }, () => ({ width: 612, height: 792, label: '1' }));
    const r = beamer.readDeck({
      pages,
      outline: [{ title: 'Appendix', page: 2, children: [] }],
      runs: pages.map(() => []),
      notesSide: 'auto',
      findBackups: true,
    });
    expect(r).toEqual({});
  });
});
