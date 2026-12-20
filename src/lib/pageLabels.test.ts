import { describe, expect, it } from 'vitest';
import {
  hasDistinctLabels,
  labelsForPages,
  pageDisplayLabel,
  resolvePageInput,
} from './pageLabels';

/** A book: twelve pages of roman front matter, then the body from 1. */
const book = [
  ...['i', 'ii', 'iii', 'iv', 'v', 'vi', 'vii', 'viii', 'ix', 'x', 'xi', 'xii'],
  ...Array.from({ length: 20 }, (_, i) => String(i + 1)),
];

describe('labelsForPages', () => {
  it('follows each page to its source label', () => {
    const pages = [{ srcIndex: 2 }, { srcIndex: 0 }, { srcIndex: null }];
    expect(labelsForPages(['a', 'b', 'c'], pages)).toEqual(['c', 'a', null]);
  });

  it('leaves a source past the list without a label', () => {
    expect(labelsForPages(['a'], [{ srcIndex: 4 }])).toEqual([null]);
  });
});

describe('hasDistinctLabels', () => {
  it('ignores labels that only repeat the page number', () => {
    expect(hasDistinctLabels(['1', '2', '3'])).toBe(false);
    expect(hasDistinctLabels([null, null])).toBe(false);
    expect(hasDistinctLabels([])).toBe(false);
  });

  it('sees front matter and offsets', () => {
    expect(hasDistinctLabels(book)).toBe(true);
    expect(hasDistinctLabels(['2', '3'])).toBe(true);
  });
});

describe('pageDisplayLabel', () => {
  it('shows the label, or the number where a page has none', () => {
    expect(pageDisplayLabel(book, 11)).toBe('xii');
    expect(pageDisplayLabel(['i', null, '1'], 1)).toBe('2');
  });

  it('shows the physical number in an unlabelled document', () => {
    expect(pageDisplayLabel([], 4)).toBe('5');
    expect(pageDisplayLabel(['1', '2'], 1)).toBe('2');
  });
});

describe('resolvePageInput', () => {
  it('goes to the page a label names', () => {
    expect(resolvePageInput('xii', book, book.length)).toBe(11);
    expect(resolvePageInput('  iv ', book, book.length)).toBe(3);
  });

  it('matches roman numerals whatever their case', () => {
    expect(resolvePageInput('XII', book, book.length)).toBe(11);
    expect(resolvePageInput('Iv', book, book.length)).toBe(3);
  });

  it('matches other labels exactly', () => {
    const appendix = ['1', '2', 'A-1', 'A-2'];
    expect(resolvePageInput('A-2', appendix, 4)).toBe(3);
    expect(resolvePageInput('a-2', appendix, 4)).toBeNull();
  });

  it('lets a numeric label win over the physical page of that number', () => {
    // "12" is printed on the 24th page; the 12th page of the file is "xii".
    expect(resolvePageInput('12', book, book.length)).toBe(23);
  });

  it('reads a number no label carries as a physical page', () => {
    // the body only runs to 20, so 25 is the 25th page of the file
    expect(resolvePageInput('25', book, book.length)).toBe(24);
    expect(resolvePageInput('99', book, book.length)).toBeNull();
  });

  it('takes #N as the physical page, always', () => {
    expect(resolvePageInput('#12', book, book.length)).toBe(11);
    expect(resolvePageInput('# 3', book, book.length)).toBe(2);
    expect(resolvePageInput('#0', book, book.length)).toBeNull();
    expect(resolvePageInput('#xii', book, book.length)).toBeNull();
  });

  it('picks the first page of a repeated label', () => {
    expect(resolvePageInput('1', ['i', '1', '2', '1', '2'], 5)).toBe(1);
  });

  it('falls back to numbers without labels', () => {
    expect(resolvePageInput('3', [], 10)).toBe(2);
    expect(resolvePageInput('iii', [], 10)).toBeNull();
    expect(resolvePageInput('', book, book.length)).toBeNull();
  });
});
