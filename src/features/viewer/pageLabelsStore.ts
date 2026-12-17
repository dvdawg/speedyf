/** Each open document's printed page labels, fetched once per document from
 * the engine and kept for as long as the window runs (a few strings a page).
 * See lib/pageLabels.ts for how they are shown and matched. */
import { createStore } from 'solid-js/store';
import { engine } from '../../lib/transport/engine';
import { labelsForPages } from '../../lib/pageLabels';
import type { DocState } from '../document/documentStore';

const [byDoc, setByDoc] = createStore<Record<number, (string | null)[]>>({});
const requested = new Set<number>();

function ensure(docId: number): void {
  if (requested.has(docId)) return;
  requested.add(docId);
  const store = (labels: (string | null)[]) => setByDoc(docId, Array.isArray(labels) ? labels : []);
  try {
    void engine
      .getPageLabels(docId)
      .then(store)
      .catch(() => store([]));
  } catch {
    store([]);
  }
}

/** The labels of the document's pages as they now stand, one per page, null
 * where a page has none. Reactive; empty labels until the fetch lands. */
export function pageLabelsOf(doc: Pick<DocState, 'docId' | 'loaded' | 'pages'>): (string | null)[] {
  if (!doc.loaded) return [];
  ensure(doc.docId);
  const source = byDoc[doc.docId];
  if (!source || source.length === 0) return doc.pages.map(() => null);
  return labelsForPages(source, doc.pages);
}
