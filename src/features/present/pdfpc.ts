/** Speaker notes in pdfpc's file format, the `.pdfpc` beside a talk's PDF.
 *
 * pdfpc keys a note by page index (`idx`); a slide built up over several
 * pages shows the note of any of its pages. Rewriting keeps every other key
 * the file has (its duration, its end slide, other tools' fields), so editing
 * notes here never loses what pdfpc or another presenter wrote. Only the JSON
 * format (pdfpc 4.5 and later) is read; an older text file is left alone.
 * Pure. */
import type { Deck, Slide } from './deck';

export interface NotesFile {
  /** The file as parsed, for its other keys. */
  doc: Record<string, unknown>;
  /** Notes by page index. */
  notes: Map<number, string>;
  /** False when a file exists that this cannot read: it is never overwritten. */
  writable: boolean;
}

export function emptyNotes(): NotesFile {
  return { doc: { pdfpcFormat: 2 }, notes: new Map(), writable: true };
}

export function parsePdfpc(text: string | null): NotesFile {
  if (text === null) return emptyNotes();
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return { ...emptyNotes(), writable: false };
  }
  if (typeof doc !== 'object' || doc === null || Array.isArray(doc)) {
    return { ...emptyNotes(), writable: false };
  }
  const record = doc as Record<string, unknown>;
  const notes = new Map<number, string>();
  if (Array.isArray(record.pages)) {
    for (const page of record.pages) {
      if (typeof page !== 'object' || page === null) continue;
      const { idx, note } = page as Record<string, unknown>;
      if (typeof idx !== 'number' || !Number.isInteger(idx) || idx < 0) continue;
      if (typeof note !== 'string' || !note.trim()) continue;
      notes.set(idx, note);
    }
  }
  return { doc: record, notes, writable: true };
}

/** The note shown for a slide: its pages' notes, in order. */
export function noteForSlide(notes: ReadonlyMap<number, string>, slide: Slide | undefined): string {
  if (!slide) return '';
  const parts: string[] = [];
  for (let p = slide.first; p <= slide.last; p++) {
    const n = notes.get(p);
    if (n && !parts.includes(n)) parts.push(n);
  }
  return parts.join('\n\n');
}

/** `notes` with `slide`'s note replaced by `text`, kept on its first page. */
export function withSlideNote(
  notes: ReadonlyMap<number, string>,
  slide: Slide,
  text: string
): Map<number, string> {
  const next = new Map(notes);
  for (let p = slide.first; p <= slide.last; p++) next.delete(p);
  if (text.trim()) next.set(slide.first, text);
  return next;
}

/** The file to write: the original's other keys, these notes. */
export function serializePdfpc(
  file: NotesFile,
  notes: ReadonlyMap<number, string>,
  deck: Deck,
  labelOf: (page: number) => string | null
): string {
  const pages = [...notes.entries()]
    .sort(([a], [b]) => a - b)
    .map(([idx, note]) => {
      const slide = deck.slides.find((s) => idx >= s.first && idx <= s.last);
      return {
        idx,
        label: labelOf(idx) ?? String(idx + 1),
        overlay: slide ? idx - slide.first : 0,
        note,
      };
    });
  const doc: Record<string, unknown> = { pdfpcFormat: 2, ...file.doc, pages };
  return `${JSON.stringify(doc, null, 2)}\n`;
}
