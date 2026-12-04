/**
 * The library search's scope: everything by default, or one project, kept
 * for the session and sent to the engine with every query — and down to the
 * Tauri command as `projectId`, null for everything.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (command: string) =>
    command === 'library_status'
      ? {
          roots: [],
          indexed: 0,
          total: 0,
          scanning: false,
          textIndexed: 0,
          textTotal: 0,
          missing: [],
        }
      : { documents: [], truncated: false }
  ),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

const { invoke } = await import('@tauri-apps/api/core');
const { engine } = await import('../../lib/transport/engine');
const { libraryStore } = await import('./libraryStore');

afterEach(() => {
  libraryStore.setQuery('');
  libraryStore.setScope(null);
  vi.clearAllMocks();
});

describe('library search scope', () => {
  it('searches everything until a project is chosen, then that project', async () => {
    expect(libraryStore.state.scope).toBeNull();
    await libraryStore.runSearch('entropy');
    expect(invoke).toHaveBeenLastCalledWith('library_search', {
      query: 'entropy',
      caseSensitive: false,
      projectId: null,
    });

    libraryStore.setScope('p1');
    expect(libraryStore.state.scope).toBe('p1');
    await libraryStore.runSearch('entropy');
    expect(invoke).toHaveBeenLastCalledWith('library_search', {
      query: 'entropy',
      caseSensitive: false,
      projectId: 'p1',
    });
  });

  it('runs a search in progress again, at once, in the new scope', async () => {
    const search = vi.spyOn(engine, 'librarySearch');
    libraryStore.setQuery('entropy');
    libraryStore.setScope('p2');
    expect(search).toHaveBeenCalledWith('entropy', false, 'p2');
    search.mockRestore();
  });

  it('with no query, changing scope searches nothing', () => {
    libraryStore.setScope('p2');
    expect(invoke).not.toHaveBeenCalled();
  });

  it('the extension API stays unscoped', async () => {
    await engine.librarySearch('entropy', false);
    expect(invoke).toHaveBeenLastCalledWith('library_search', {
      query: 'entropy',
      caseSensitive: false,
      projectId: null,
    });
  });
});

describe('removing a library folder', () => {
  it('says so with Undo, which puts the folder back', async () => {
    vi.useFakeTimers({ now: 10_000 });
    const { statusMessage } = await import('../../stores/statusMessage');
    await libraryStore.removeLibraryFolder('/Users/x/Downloads');
    expect(invoke).toHaveBeenCalledWith('change_library_root', {
      path: '/Users/x/Downloads',
      add: false,
    });
    expect(libraryStore.state.libraryError).toBeNull();
    expect(statusMessage()?.text).toBe('Removed Downloads from the library');
    statusMessage()?.action?.run();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith('change_library_root', {
        path: '/Users/x/Downloads',
        add: true,
      })
    );
    vi.useRealTimers();
  });

  it('ignores a second removal from the same double click', async () => {
    vi.useFakeTimers({ now: 100_000 });
    await libraryStore.removeLibraryFolder('/a');
    vi.setSystemTime(100_000 + 200);
    await libraryStore.removeLibraryFolder('/b');
    const removals = vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === 'change_library_root');
    expect(removals).toEqual([['change_library_root', { path: '/a', add: false }]]);
    vi.setSystemTime(100_000 + 2_000);
    await libraryStore.removeLibraryFolder('/b');
    expect(invoke).toHaveBeenCalledWith('change_library_root', { path: '/b', add: false });
    vi.useRealTimers();
  });
});
