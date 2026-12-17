/** "Copy Annotations as Markdown": the Annotations panel's Copy all, from the
 * palette and the File menu.
 *
 * A highlight's quote is the text under it, which needs the page's text
 * layout from the engine. The panel keeps those as it shows; here they are
 * fetched first, and the clipboard write that follows may land outside the
 * gesture WebKit allows it in (EXTENSIONS.md, "Clipboard timing"). When it
 * is refused, the panel opens, where Copy all writes at once. */
import { engine } from '../../lib/transport/engine';
import { smartCopyText } from '../../lib/text/smartCopy';
import { flashStatus } from '../../stores/statusMessage';
import { setUi } from '../../stores/uiStore';
import type { TabRecord } from '../../stores/tabsStore';
import type { Annotation } from '../../types/model';
import { annotationsToMarkdown, type ExportEntry } from './annotationExport';
import { runsUnderQuads } from './annotationText';

/** Every annotation of the document with its page, in reading order. */
function rows(tab: TabRecord): { annot: Annotation; page: number; srcPage: number }[] {
  const doc = tab.documentStore.state;
  const out: { annot: Annotation; page: number; srcPage: number }[] = [];
  doc.pages.forEach((page, index) => {
    for (const annot of doc.annotations[page.id] ?? []) {
      out.push({ annot, page: index + 1, srcPage: page.srcIndex ?? index });
    }
  });
  return out;
}

export function hasAnnotations(tab: TabRecord | null): boolean {
  const doc = tab?.documentStore.state;
  if (!doc?.loaded) return false;
  return doc.pages.some((page) => (doc.annotations[page.id]?.length ?? 0) > 0);
}

/** The document's annotations as Markdown, highlights quoted. */
export async function annotationsMarkdown(tab: TabRecord): Promise<string> {
  const doc = tab.documentStore.state;
  const all = rows(tab);
  const quotes = new Map<string, string>();
  const pages = new Set(all.filter((r) => r.annot.kind === 'highlight').map((r) => r.srcPage));
  for (const srcPage of pages) {
    let layout;
    try {
      layout = await engine.getTextLayout(doc.docId, srcPage);
    } catch {
      continue; // that page's highlights go out by kind instead of words
    }
    for (const row of all) {
      if (row.srcPage !== srcPage || row.annot.kind !== 'highlight') continue;
      const runs = runsUnderQuads(row.annot.quads ?? [], layout.runs);
      if (runs.length === 0) continue;
      quotes.set(
        row.annot.id,
        smartCopyText(runs.map((run, order) => ({ ...run, page: srcPage, order })))
      );
    }
  }
  const entries: ExportEntry[] = all.map((row) => {
    const quoted = quotes.get(row.annot.id);
    return { annot: row.annot, page: row.page, ...(quoted ? { quoted } : {}) };
  });
  return annotationsToMarkdown(doc.name, entries);
}

export async function copyAnnotationsMarkdown(tab: TabRecord): Promise<void> {
  try {
    await navigator.clipboard.writeText(await annotationsMarkdown(tab));
  } catch {
    setUi({ sidebarOpen: true, sidebarMode: 'notes' });
    return;
  }
  flashStatus('Copied annotations as Markdown');
}
