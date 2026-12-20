/** OCR of open scanned documents, as the reader sees it: how far each
 * document has got, and a per-page version that bumps when a page's text
 * arrives, so a mounted page fetches its text layer again (PageView) and an
 * active search runs again over the new text.
 *
 * The engine does the work (macOS Vision, at idle, visible pages first);
 * this only follows its `ocr:progress` events. Keyed by document id, which
 * the engine never reuses, so tabs and windows need no wiring of their own. */
import { createStore, produce } from 'solid-js/store';
import { engine, type OcrProgress, type OcrStatus } from '../../lib/transport/engine';
import { settings } from '../../stores/settings';
import { IS_MAC } from '../../lib/platform';

/** Vision is the only recognizer, and it is macOS's. */
export const OCR_AVAILABLE = IS_MAC;

interface DocOcr {
  done: number;
  total: number;
  /** pages with recognized text */
  recognized: number;
  /** bumped per page each time its recognized text arrives */
  versions: Record<number, number>;
}

const [state, setState] = createStore<Record<number, DocOcr>>({});

function entry(docId: number): DocOcr {
  return state[docId] ?? { done: 0, total: 0, recognized: 0, versions: {} };
}

/** Take one progress event. */
export function applyOcrProgress(p: OcrProgress): void {
  setState(
    produce((all) => {
      const doc =
        all[p.docId] ?? (all[p.docId] = { done: 0, total: 0, recognized: 0, versions: {} });
      doc.done = p.done;
      doc.total = p.total;
      doc.recognized = p.recognized;
      if (p.page !== null) doc.versions[p.page] = (doc.versions[p.page] ?? 0) + 1;
    })
  );
}

/** Take a document's status as the engine reports it (on open, or when a
 * window picks up a tab another one had). */
export function applyOcrStatus(docId: number, status: OcrStatus): void {
  setState(
    produce((all) => {
      const doc = all[docId] ?? (all[docId] = { done: 0, total: 0, recognized: 0, versions: {} });
      doc.done = status.done;
      doc.total = status.total;
      doc.recognized = status.pages.length;
    })
  );
}

export async function refreshOcrStatus(docId: number): Promise<void> {
  try {
    applyOcrStatus(docId, await engine.getOcrStatus(docId));
  } catch {
    /* closed meanwhile, or no engine: nothing to show */
  }
}

/** The version of a page's recognized text: part of its text layer's key. */
export function pageOcrVersion(docId: number, src: number): number {
  return state[docId]?.versions[src] ?? 0;
}

/** Whether any page of the document has recognized text. */
export function hasRecognizedText(docId: number): boolean {
  return entry(docId).recognized > 0;
}

/** A document's counts, for the indicator and the search note. */
export function ocrCounts(docId: number): { done: number; total: number; recognized: number } {
  const { done, total, recognized } = entry(docId);
  return { done, total, recognized };
}

/** The quiet indicator while pages are still being read, else null. */
export function ocrProgressLabel(
  counts: { done: number; total: number },
  enabled: boolean = settings.recognizeText
): string | null {
  // Nothing is ever found to need OCR off macOS, so this stays quiet there.
  if (!enabled || counts.total === 0 || counts.done >= counts.total) return null;
  return `Recognizing text... ${counts.done} of ${counts.total} ${counts.total === 1 ? 'page' : 'pages'}`;
}

/** The search panel's note about scans, or null for none: that some
 * pages' text is recognized (and so may be wrong), or - for a search that
 * found nothing - why a scan's pages may have no text to find. */
export function scannedSearchNote(
  counts: { recognized: number },
  noMatches: boolean,
  available: boolean = OCR_AVAILABLE,
  enabled: boolean = settings.recognizeText
): string | null {
  if (counts.recognized > 0) return 'Text on these pages was recognized; it may contain errors.';
  if (!noMatches) return null;
  if (!available) {
    return 'No matches. If this is a scanned PDF, it has no text to search: recognizing text in scans is available on macOS only.';
  }
  if (!enabled) {
    return 'No matches. If this is a scanned PDF, turn on "Recognize text in scanned PDFs" in Settings to search it.';
  }
  return null;
}

/** The name "Save with Recognized Text" suggests: a copy beside the
 * original, `scan.pdf` -> `scan (searchable).pdf`. */
export function searchableCopyName(path: string): string {
  const stem = path.replace(/\.pdf$/i, '');
  return `${stem} (searchable).pdf`;
}

/** Forget a closed document. */
export function forgetOcr(docId: number): void {
  setState(produce((all) => void delete all[docId]));
}

export { state as ocrState };
