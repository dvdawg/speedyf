/** The slide provider: what an extension knows about a document as a talk.
 *
 * Presenting is core; reading a format is not. When a presentation starts,
 * the first enabled extension declaring `slideProvider` (and holding
 * `document:contributeSlides`) is invoked with `{ document }`, an opaque
 * token, and may answer `slides.contribute { document, ... }` with any of:
 *
 *   - `slideStarts`: pages on which a new slide begins - the rest are builds
 *     of the one before (Beamer overlays);
 *   - `endPage`: the talk's last page; later pages are backup;
 *   - `sections`: `{ title, page }` section starts, replacing the outline's;
 *   - `notes`: `{ page, text }` speaker notes, plain text;
 *   - `slideRegion`: `{ x, y, w, h }`, fractions of the page, the part that
 *     is the slide when the rest of the page carries notes.
 *
 * Everything is checked here, and anything out of range is dropped on its
 * own rather than failing the whole answer: a deck presents with whatever
 * hints survive, and with none it presents one page per slide. Pages are as
 * the reader sees them. Pure apart from `deps`. */
import type { DeckHints } from '../present/deck';

export const CONTRIBUTE_SLIDES = 'document:contributeSlides';

const MAX_NOTE = 6000;
const MAX_TITLE = 200;

export interface SlideRegion {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface SlideHints extends DeckHints {
  /** Notes by page. */
  notes: Record<number, string>;
  slideRegion: SlideRegion | null;
}

export interface SlideProviderChoice {
  extensionId: string;
  version: string;
  command: string;
}

export function slideProviderTag(choice: SlideProviderChoice | null): string | null {
  return choice ? `${choice.extensionId}@${choice.version}` : null;
}

export function chooseSlideProvider(
  extensions: readonly {
    id: string;
    version: string;
    enabled: boolean;
    error: string | null;
    permissions: readonly string[];
    slideProvider: string | null;
  }[]
): SlideProviderChoice | null {
  const found = extensions.find(
    (e) =>
      e.enabled && !e.error && e.slideProvider !== null && e.permissions.includes(CONTRIBUTE_SLIDES)
  );
  return found
    ? { extensionId: found.id, version: found.version, command: found.slideProvider! }
    : null;
}

const isPage = (v: unknown, pageCount: number): v is number =>
  typeof v === 'number' && Number.isInteger(v) && v >= 0 && v < pageCount;

function readRegion(value: unknown): SlideRegion | null {
  if (typeof value !== 'object' || value === null) return null;
  const r = value as Record<string, unknown>;
  const [x, y, w, h] = ['x', 'y', 'w', 'h'].map((k) => r[k]);
  if (![x, y, w, h].every((n) => typeof n === 'number' && Number.isFinite(n))) return null;
  const box = { x: x as number, y: y as number, w: w as number, h: h as number };
  const inside =
    box.x >= 0 &&
    box.y >= 0 &&
    box.w > 0.05 &&
    box.h > 0.05 &&
    box.x + box.w <= 1.0001 &&
    box.y + box.h <= 1.0001;
  return inside ? box : null;
}

/** A provider's answer, checked against the document it is for. */
export function readSlideHints(args: unknown, pageCount: number): SlideHints {
  const a = (typeof args === 'object' && args !== null ? args : {}) as Record<string, unknown>;
  const hints: SlideHints = { notes: {}, slideRegion: readRegion(a.slideRegion) };

  if (Array.isArray(a.slideStarts)) {
    const starts = a.slideStarts.filter((p) => isPage(p, pageCount));
    hints.slideStarts = [...new Set(starts)].sort((x, y) => x - y);
  }
  if (a.endPage === null) hints.endPage = null;
  else if (isPage(a.endPage, pageCount)) hints.endPage = a.endPage;

  if (Array.isArray(a.sections)) {
    const sections: { title: string; page: number }[] = [];
    for (const s of a.sections) {
      if (typeof s !== 'object' || s === null) continue;
      const { title, page } = s as Record<string, unknown>;
      if (typeof title !== 'string' || !title.trim() || !isPage(page, pageCount)) continue;
      sections.push({ title: title.trim().slice(0, MAX_TITLE), page });
    }
    hints.sections = sections;
  }

  if (Array.isArray(a.notes)) {
    for (const n of a.notes) {
      if (typeof n !== 'object' || n === null) continue;
      const { page, text } = n as Record<string, unknown>;
      if (!isPage(page, pageCount) || typeof text !== 'string') continue;
      const clean = text.replace(/\r\n?/g, '\n').trim().slice(0, MAX_NOTE);
      if (clean) hints.notes[page] = clean;
    }
  }
  return hints;
}

export interface SlideDeps {
  invoke(choice: SlideProviderChoice, value: { document: string }): Promise<void>;
  store(docId: number, hints: SlideHints | null): void;
  log(extensionId: string, level: 'warn', message: string): void;
}

/** One question at a time: the document being presented, asked once per
 * presentation and provider. A token is good only while that document is
 * still the one presented. */
export class SlideSession {
  private provider: SlideProviderChoice | null = null;
  private presenting: number | null = null;
  private tokens = new Map<string, number>();
  private seq = 0;

  constructor(private readonly deps: SlideDeps) {}

  setProvider(choice: SlideProviderChoice | null): void {
    if (slideProviderTag(choice) === slideProviderTag(this.provider)) return;
    this.provider = choice;
    this.tokens.clear();
    if (this.presenting !== null) {
      this.deps.store(this.presenting, null);
      this.ask(this.presenting);
    }
  }

  /** The document now presented, or null when the presentation ends. */
  notePresenting(docId: number | null): void {
    if (docId === this.presenting) return;
    this.presenting = docId;
    this.tokens.clear();
    if (docId !== null) this.ask(docId);
  }

  private ask(docId: number): void {
    const provider = this.provider;
    if (!provider) return;
    const document = `slides-${++this.seq}`;
    this.tokens.set(document, docId);
    this.deps.invoke(provider, { document }).catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      this.deps.log(provider.extensionId, 'warn', `Slides: ${message}`);
    });
  }

  contribute(
    extensionId: string,
    args: unknown,
    view: { docId: number; pageCount: number } | null
  ): { stored: boolean } {
    if (!this.provider || this.provider.extensionId !== extensionId) {
      throw new Error('slides.contribute is only for the active slide provider');
    }
    const document = (args as { document?: unknown } | undefined)?.document;
    const docId = typeof document === 'string' ? this.tokens.get(document) : undefined;
    if (docId === undefined || !view || docId !== view.docId || docId !== this.presenting) {
      return { stored: false };
    }
    this.deps.store(docId, readSlideHints(args, view.pageCount));
    return { stored: true };
  }
}
