import { describe, expect, it } from 'vitest';
import { buildDeck } from './deck';
import { noteForSlide, parsePdfpc, serializePdfpc, withSlideNote } from './pdfpc';

describe('parsePdfpc', () => {
  it('starts empty and writable without a file', () => {
    const f = parsePdfpc(null);
    expect(f.notes.size).toBe(0);
    expect(f.writable).toBe(true);
  });

  it('reads notes by page index and skips the malformed', () => {
    const f = parsePdfpc(
      JSON.stringify({
        pdfpcFormat: 2,
        duration: 20,
        pages: [
          { idx: 0, label: '1', overlay: 0, note: 'Hello' },
          { idx: 2, note: '  ' },
          { idx: -1, note: 'bad' },
          { idx: 1.5, note: 'bad' },
          { idx: 3, note: 7 },
          null,
          { idx: 4, note: 'Four' },
        ],
      })
    );
    expect([...f.notes.entries()]).toEqual([
      [0, 'Hello'],
      [4, 'Four'],
    ]);
    expect(f.doc.duration).toBe(20);
  });

  it('never overwrites a file it cannot read', () => {
    expect(parsePdfpc('[file]\nold text format').writable).toBe(false);
    expect(parsePdfpc('[1, 2]').writable).toBe(false);
  });
});

describe('notes by slide', () => {
  const deck = buildDeck(6, { slideStarts: [0, 1, 4] });

  it('shows each note of a built slide once', () => {
    const notes = new Map([
      [1, 'A'],
      [2, 'B'],
      [3, 'A'],
    ]);
    expect(noteForSlide(notes, deck.slides[1])).toBe('A\n\nB');
    expect(noteForSlide(notes, deck.slides[2])).toBe('');
    expect(noteForSlide(notes, undefined)).toBe('');
  });

  it('replaces the note of a slide on its first page', () => {
    const notes = new Map([
      [2, 'old'],
      [5, 'keep'],
    ]);
    const next = withSlideNote(notes, deck.slides[1]!, 'new');
    expect([...next.entries()]).toEqual([
      [5, 'keep'],
      [1, 'new'],
    ]);
    expect(withSlideNote(next, deck.slides[1]!, '  ').has(1)).toBe(false);
  });

  it('writes back the other keys and pdfpc fields', () => {
    const file = parsePdfpc(JSON.stringify({ pdfpcFormat: 2, duration: 20, pages: [] }));
    const out = JSON.parse(
      serializePdfpc(file, new Map([[2, 'Note']]), deck, (p) => (p === 2 ? '2' : null))
    );
    expect(out.duration).toBe(20);
    expect(out.pages).toEqual([{ idx: 2, label: '2', overlay: 1, note: 'Note' }]);
  });
});
