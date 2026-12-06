/** Notes typed while presenting or rehearsing, kept in the `.pdfpc` beside
 * the PDF. Loaded when a presentation starts; written a moment after typing
 * stops, and once more when it ends. */
import { createSignal } from 'solid-js';
import { invoke } from '@tauri-apps/api/core';
import { engine } from '../../lib/transport/engine';
import { flashStatus } from '../../stores/statusMessage';
import {
  emptyNotes,
  noteForSlide,
  parsePdfpc,
  serializePdfpc,
  withSlideNote,
  type NotesFile,
} from './pdfpc';
import type { Deck } from './deck';

interface Loaded {
  path: string;
  docId: number;
  file: NotesFile;
  /** Source page labels, for the file's `label` fields. */
  labels: (string | null)[];
}

const [loaded, setLoaded] = createSignal<Loaded | null>(null);
const [notes, setNotes] = createSignal<ReadonlyMap<number, string>>(new Map());

let saveTimer: ReturnType<typeof setTimeout> | undefined;
let pending: (() => Promise<void>) | null = null;

export async function loadNotes(path: string | null, docId: number): Promise<void> {
  clearTimeout(saveTimer);
  pending = null;
  if (!path) {
    setLoaded(null);
    setNotes(new Map());
    return;
  }
  const [text, labels] = await Promise.all([
    invoke<string | null>('present_notes_read', { path }).catch(() => null),
    engine.getPageLabels(docId).catch(() => [] as (string | null)[]),
  ]);
  const file = text === null ? emptyNotes() : parsePdfpc(text);
  setLoaded({ path, docId, file, labels });
  setNotes(file.notes);
}

/** The typed note for a slide. */
export function typedNote(deck: Deck, slide: number): string {
  return noteForSlide(notes(), deck.slides[slide]);
}

/** Whether typed notes are kept on disk: not when the document has no file,
 * or a notes file exists in a form this does not rewrite (pdfpc's old text
 * format). */
export function notesWritable(): boolean {
  const l = loaded();
  return l !== null && l.file.writable;
}

export function setTypedNote(
  deck: Deck,
  slide: number,
  text: string,
  pageLabelSrc: (page: number) => number | null
): void {
  const info = deck.slides[slide];
  const l = loaded();
  if (!info || !l) return;
  const next = withSlideNote(notes(), info, text);
  setNotes(next);
  if (!l.file.writable) return;
  pending = async () => {
    const contents = serializePdfpc(l.file, next, deck, (page) => {
      const src = pageLabelSrc(page);
      return src === null ? null : (l.labels[src] ?? null);
    });
    try {
      await invoke('present_notes_write', { path: l.path, contents });
    } catch (err) {
      flashStatus(`Could not save notes: ${String(err)}`);
    }
  };
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => void flushNotes(), 600);
}

/** Writes any notes not yet written. */
export async function flushNotes(): Promise<void> {
  clearTimeout(saveTimer);
  const job = pending;
  pending = null;
  if (job) await job();
}
