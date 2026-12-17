import { describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/transport/engine', () => ({
  engine: { getOcrStatus: vi.fn(async () => ({ done: 3, total: 4, pages: [0, 2] })) },
}));

const {
  applyOcrProgress,
  forgetOcr,
  hasRecognizedText,
  ocrCounts,
  ocrProgressLabel,
  pageOcrVersion,
  refreshOcrStatus,
  scannedSearchNote,
  searchableCopyName,
} = await import('./ocrStore');

describe('ocrStore', () => {
  it('bumps a page version each time its text arrives', () => {
    expect(pageOcrVersion(7, 2)).toBe(0);
    applyOcrProgress({ docId: 7, done: 1, total: 3, page: 2, recognized: 1 });
    expect(pageOcrVersion(7, 2)).toBe(1);
    // A count-only step leaves every page as it was.
    applyOcrProgress({ docId: 7, done: 1, total: 4, page: null, recognized: 1 });
    expect(pageOcrVersion(7, 2)).toBe(1);
    applyOcrProgress({ docId: 7, done: 2, total: 4, page: 2, recognized: 1 });
    expect(pageOcrVersion(7, 2)).toBe(2);
    expect(pageOcrVersion(7, 0)).toBe(0);
    expect(ocrCounts(7)).toEqual({ done: 2, total: 4, recognized: 1 });
    expect(hasRecognizedText(7)).toBe(true);
    forgetOcr(7);
    expect(hasRecognizedText(7)).toBe(false);
    expect(pageOcrVersion(7, 2)).toBe(0);
  });

  it('takes a status the engine reports', async () => {
    await refreshOcrStatus(9);
    expect(ocrCounts(9)).toEqual({ done: 3, total: 4, recognized: 2 });
  });

  it('says how far recognizing has got, then nothing', () => {
    expect(ocrProgressLabel({ done: 4, total: 30 }, true)).toBe(
      'Recognizing text... 4 of 30 pages'
    );
    expect(ocrProgressLabel({ done: 0, total: 1 }, true)).toBe('Recognizing text... 0 of 1 page');
    expect(ocrProgressLabel({ done: 30, total: 30 }, true)).toBeNull();
    expect(ocrProgressLabel({ done: 0, total: 0 }, true)).toBeNull();
    expect(ocrProgressLabel({ done: 4, total: 30 }, false)).toBeNull();
  });

  it('notes recognized text, or why a scan finds nothing', () => {
    expect(scannedSearchNote({ recognized: 2 }, false, true, true)).toBe(
      'Text on these pages was recognized; it may contain errors.'
    );
    expect(scannedSearchNote({ recognized: 2 }, true, true, true)).toMatch(/recognized/);
    expect(scannedSearchNote({ recognized: 0 }, false, true, true)).toBeNull();
    expect(scannedSearchNote({ recognized: 0 }, true, true, true)).toBeNull();
    expect(scannedSearchNote({ recognized: 0 }, true, false, true)).toMatch(/macOS only/);
    expect(scannedSearchNote({ recognized: 0 }, true, true, false)).toMatch(/Settings/);
  });

  it('suggests a searchable copy beside the original', () => {
    expect(searchableCopyName('/papers/babai88.pdf')).toBe('/papers/babai88 (searchable).pdf');
    expect(searchableCopyName('/papers/SCAN.PDF')).toBe('/papers/SCAN (searchable).pdf');
    expect(searchableCopyName('notes')).toBe('notes (searchable).pdf');
  });
});
