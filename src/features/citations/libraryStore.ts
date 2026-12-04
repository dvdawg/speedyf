/** The library: which folders are in it, how far indexing has got, and
 * searching across all of it.
 *
 * Genuinely global — independent of any open document or tab, unlike the
 * per-tab hover session in linkStore.ts. */
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { createStore } from 'solid-js/store';
import { engine, isEngineError } from '../../lib/transport/engine';
import type { LibraryHit, LibraryStatus } from '../../types/engine';
import { settings, updateSettings } from '../../stores/settings';
import { flashStatus } from '../../stores/statusMessage';

const defaultLibraryStatus: LibraryStatus = {
  roots: settings.libraryRoots,
  indexed: 0,
  total: 0,
  scanning: false,
  textIndexed: 0,
  textTotal: 0,
  missing: [],
};

const [state, setState] = createStore<{
  library: LibraryStatus;
  libraryError: string | null;
  query: string;
  /** The project a search is limited to; `null` searches everything. Kept
   * for the session, like the query. */
  scope: string | null;
  results: LibraryHit[];
  searching: boolean;
  truncated: boolean;
}>({
  library: defaultLibraryStatus,
  libraryError: null,
  query: '',
  scope: null,
  results: [],
  searching: false,
  truncated: false,
});

/** A removal this soon after the last one is the same double click. */
export const REMOVE_GUARD_MS = 600;
let lastRemoval = -Infinity;
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

let libraryStatusSeq = 0;
let searchSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;

/** Cache-invalidation hooks external-citation hover caches subscribe to
 * (each tab's HoverMachine invalidates its own `external:` cache entries
 * whenever the library status materially changes). */
const changeListeners = new Set<() => void>();
/** A folder change the user asked for is under way: a root that comes or
 * goes meanwhile is theirs, not a move the engine followed. */
let changing = 0;
let watchingChanges = false;

const sameRoots = (a: readonly string[], b: readonly string[]) =>
  a.length === b.length && a.every((root, index) => root === b[index]);

export const libraryStore = {
  state,

  onChange(listener: () => void): () => void {
    changeListeners.add(listener);
    return () => changeListeners.delete(listener);
  },

  async initializeLibrary(): Promise<void> {
    try {
      const current = await engine.libraryStatus();
      // Settings are the record of what the user chose; the engine forgets if
      // its index was discarded, so re-assert anything it is missing.
      // A folder the engine knows is missing is its to report, not to add.
      const absent = settings.libraryRoots.filter(
        (root) => !current.roots.includes(root) && !current.missing.includes(root)
      );
      for (const root of absent) await engine.changeLibraryRoot(root, true);
      await libraryStore.refreshLibraryStatus();
      // The engine follows a moved folder on its own; the list follows it.
      if (!watchingChanges) {
        watchingChanges = true;
        void engine.onLibraryChanged(() => void libraryStore.refreshLibraryStatus());
      }
    } catch (error) {
      setState('libraryError', isEngineError(error) ? error.message : String(error));
    }
  },

  async refreshLibraryStatus(): Promise<LibraryStatus> {
    const seq = ++libraryStatusSeq;
    try {
      const next = await engine.libraryStatus();
      if (seq !== libraryStatusSeq) return state.library;
      const before = state.library;
      const changed =
        !sameRoots(next.roots, before.roots) ||
        !sameRoots(next.missing, before.missing) ||
        next.indexed !== state.library.indexed ||
        next.scanning !== state.library.scanning ||
        next.textIndexed !== state.library.textIndexed;
      setState('library', next);
      setState('libraryError', null);
      // A folder that went and one that came, unasked: the engine found
      // where it moved. Said once, quietly.
      if (changing === 0) {
        const went = [...before.roots, ...before.missing].filter(
          (root) => !next.roots.includes(root) && !next.missing.includes(root)
        );
        const came = next.roots.filter((root) => !before.roots.includes(root));
        if (went.length === 1 && came.length === 1) {
          flashStatus(`${folderName(went[0]!)} moved; the library follows it to ${came[0]}`);
        }
      }
      if (!sameRoots(next.roots, settings.libraryRoots)) {
        updateSettings({ libraryRoots: next.roots });
      }
      if (changed) for (const listener of changeListeners) listener();
      return next;
    } catch (error) {
      if (seq === libraryStatusSeq) {
        setState('libraryError', isEngineError(error) ? error.message : String(error));
      }
      return state.library;
    }
  },

  async addLibraryFolder(): Promise<void> {
    const selected = await openDialog({ directory: true, multiple: false });
    if (typeof selected !== 'string') return;
    await libraryStore.changeFolder(selected, true);
  },

  /** One click, no sheet, but said with Undo beside it: a removed folder's
   * items go missing, and their reference lists leave the graph. A second
   * removal hard on the heels of the first is a double click landing on
   * the row that slid up under the pointer, and is ignored. */
  async removeLibraryFolder(path: string): Promise<void> {
    const now = Date.now();
    if (now - lastRemoval < REMOVE_GUARD_MS) return;
    lastRemoval = now;
    if (!(await libraryStore.changeFolder(path, false))) return;
    flashStatus(`Removed ${folderName(path)} from the library`, {
      action: { label: 'Undo', run: () => void libraryStore.changeFolder(path, true) },
    });
  },

  /** A missing folder: the user points at where it is now, and its items'
   * files follow it there. */
  async locateLibraryFolder(path: string): Promise<void> {
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: `Where is ${folderName(path)} now?`,
    });
    if (typeof selected !== 'string') return;
    changing += 1;
    try {
      await engine.relocateLibraryRoot(path, selected);
      for (const listener of changeListeners) listener();
      const next = await libraryStore.refreshLibraryStatus();
      updateSettings({ libraryRoots: next.roots });
    } catch (error) {
      setState('libraryError', isEngineError(error) ? error.message : String(error));
    } finally {
      changing -= 1;
    }
  },

  /** Whether the engine took the change. */
  async changeFolder(path: string, add: boolean): Promise<boolean> {
    changing += 1;
    try {
      await engine.changeLibraryRoot(path, add);
      for (const listener of changeListeners) listener();
      const next = await libraryStore.refreshLibraryStatus();
      updateSettings({ libraryRoots: next.roots });
      // Results from a folder that just left would otherwise linger.
      if (state.query.trim()) void libraryStore.runSearch(state.query);
      return true;
    } catch (error) {
      setState('libraryError', isEngineError(error) ? error.message : String(error));
      return false;
    } finally {
      changing -= 1;
    }
  },

  /** Debounced so typing does not launch a scan per keystroke. */
  setQuery(query: string): void {
    setState('query', query);
    clearTimeout(searchTimer);
    if (!query.trim()) {
      searchSeq += 1;
      setState({ results: [], searching: false, truncated: false });
      return;
    }
    setState('searching', true);
    searchTimer = setTimeout(() => void libraryStore.runSearch(query), 250);
  },

  /** Limit searching to one project's papers, or `null` for everything. A
   * search in progress is run again, at once, in the new scope. */
  setScope(projectId: string | null): void {
    if (projectId === state.scope) return;
    setState('scope', projectId);
    if (!state.query.trim()) return;
    clearTimeout(searchTimer);
    setState('searching', true);
    void libraryStore.runSearch(state.query);
  },

  async runSearch(query: string): Promise<void> {
    const seq = ++searchSeq;
    try {
      const result = await engine.librarySearch(query, false, state.scope);
      // A slower earlier query must not overwrite a faster later one.
      if (seq !== searchSeq) return;
      setState({
        results: result.documents,
        truncated: result.truncated,
        searching: false,
      });
    } catch (error) {
      if (seq !== searchSeq) return;
      setState({ results: [], searching: false, truncated: false });
      setState('libraryError', isEngineError(error) ? error.message : String(error));
    }
  },
};
