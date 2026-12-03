/** The paper record behind the active tab, cached for the Library commands.
 *
 * A command's clipboard write has to happen inside the user gesture that ran
 * it, and WebKit's window for that is shorter than a round trip to the engine
 * (see "Clipboard timing" in EXTENSIONS.md). So the lookup is done ahead of
 * time: the Paper panel asks the engine for the record when a document is
 * shown and whenever the library changes, and leaves the answer here for
 * `Copy Cite Key` and `Copy BibTeX` to read synchronously. Nothing in this
 * module is reactive on purpose — it is a side table for commands, not a
 * store a view should render from.
 *
 * Keyed by path rather than by tab: the panel lives inside a tab's subtree and
 * only knows its own document, while a command only knows which tab is in
 * front. The path is what both agree on.
 *
 * The one concession to reactivity is a version count, bumped on every
 * write: the command palette's rows depend on the record, and a palette
 * opened before the answer arrived has to redraw when it does. */
import { createSignal } from 'solid-js';
import { engine } from '../../lib/transport/engine';
import { activeTab } from '../../stores/tabsStore';
import type { Paper } from '../../types/engine';

/** `null` means the engine said the file is outside the library; a path that
 * is absent has simply not been asked about yet. */
const papers = new Map<string, Paper | null>();
const [version, setVersion] = createSignal(0);
const bump = () => setVersion((v) => v + 1);
let refreshSeq = 0;

function activePath(): string | null {
  const doc = activeTab()?.documentStore.state;
  return doc?.loaded && doc.path ? doc.path : null;
}

/** The active document's paper, if the panel has already fetched it. Returns
 * null both when the file is outside the library and when nothing is known
 * yet; `activePaperKnown` tells those apart. */
export function activePaper(): Paper | null {
  version();
  const path = activePath();
  return path ? (papers.get(path) ?? null) : null;
}

/** Whether `activePaper()`'s null is an answer rather than an absence. */
export function activePaperKnown(): boolean {
  version();
  const path = activePath();
  return path !== null && papers.has(path);
}

/** Called by the Paper panel with each answer it gets. */
export function rememberPaper(path: string, paper: Paper | null): void {
  papers.set(path, paper);
  bump();
}

/** Every cached record may be stale after `library:changed` - a membership
 * toggled, a lookup that rewrote the cite key. The active document's
 * answer is kept and asked for again at once, so the palette's rows built
 * on it do not drop out while the library churns (a scan sends a change
 * every few seconds, and the Paper panel that used to refill the table may
 * be closed). The rest go, to be asked for when shown. */
export function forgetPapers(): void {
  const path = activePath();
  let dropped = false;
  for (const key of [...papers.keys()]) {
    if (key === path) continue;
    papers.delete(key);
    dropped = true;
  }
  if (dropped) bump();
  if (path && papers.has(path)) void refreshActivePaper();
}

/** The slow path, for a command that runs before the panel has ever been
 * shown: fetch the record now. The write that follows may land outside the
 * gesture window, and the caller decides what to do about that. */
export async function refreshActivePaper(): Promise<Paper | null> {
  const path = activePath();
  if (!path) return null;
  const mine = ++refreshSeq;
  const paper = await engine.libraryPaperForPath(path);
  // Only worth keeping if the user is still on the same document, and no
  // later ask has been sent: answers can land out of order.
  if (activePath() === path && mine === refreshSeq) rememberPaper(path, paper);
  return paper;
}
