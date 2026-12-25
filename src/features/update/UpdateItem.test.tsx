// @vitest-environment happy-dom
/**
 * The status bar's update item and its popover: what each moment shows, and
 * that the popover is not modal (a click away or Escape closes it, the job
 * carries on). The Rust side is stood in for.
 */
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { UpdateStatus } from '../../lib/transport/update';

let current: UpdateStatus;
const start = vi.fn(async () => current);
const cancel = vi.fn(async () => {});
const dismiss = vi.fn(async () => {});
vi.mock('../../lib/transport/update', () => ({
  updateApi: {
    snapshot: async () => ({ status: current, log: ['$ pnpm tauri build'] }),
    start: () => start(),
    cancel: () => cancel(),
    dismiss: () => dismiss(),
    restart: vi.fn(async () => {}),
    takeResult: async () => null,
    setAuto: vi.fn(async () => {}),
    onChanged: async () => () => {},
    onLog: async () => () => {},
    onResult: async () => () => {},
  },
}));

const { default: UpdateItem } = await import('./UpdateItem');
const { initUpdates, updateState, closeUpdatePanel, checkForUpdates } =
  await import('./updateStore');

function status(over: Partial<UpdateStatus>): UpdateStatus {
  return {
    supported: true,
    unsupportedReason: null,
    phase: { kind: 'idle' },
    newCommits: null,
    pulled: false,
    commits: [],
    stage: null,
    stageStartedAt: null,
    stageSecs: {},
    crates: 0,
    currentCrate: null,
    lastStageSecs: {},
    lastCrates: null,
    lastBuildSecs: null,
    ...over,
  };
}

const commits = (n: number) =>
  Array.from({ length: n }, (_, i) => ({ hash: `abc${i}`, subject: `change ${i}` }));

async function given(next: UpdateStatus) {
  current = next;
  await initUpdates();
}

beforeEach(() => {
  start.mockClear();
  cancel.mockClear();
  dismiss.mockClear();
});
afterEach(() => {
  cleanup();
  closeUpdatePanel();
});

describe('the update item', () => {
  it('is not there while there is nothing to deal with', async () => {
    await given(status({}));
    render(() => <UpdateItem />);
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('opens and closes the popover on a click, listing the commits', async () => {
    await given(
      status({ phase: { kind: 'available', newCommits: 9 }, newCommits: 9, commits: commits(9) })
    );
    render(() => <UpdateItem />);
    const item = screen.getByRole('button', { name: 'Update available' });
    fireEvent.click(item);
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(screen.getByText('9 commits')).toBeTruthy();
    expect(screen.getByText('change 5')).toBeTruthy();
    expect(screen.queryByText('change 6')).toBeNull();
    expect(screen.getByText('and 3 more')).toBeTruthy();
    fireEvent.click(item);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('closes on a click away or Escape, and leaves the job alone', async () => {
    await given(
      status({
        phase: { kind: 'running', step: 'build' },
        stage: 'rust',
        stageStartedAt: Date.now(),
        crates: 312,
        currentCrate: 'pdfium-render v0.8.27',
      })
    );
    render(() => <UpdateItem />);
    fireEvent.click(screen.getByRole('button', { name: /^Updating - / }));
    expect(screen.getByText('312 crates')).toBeTruthy();
    expect(screen.getByText('pdfium-render v0.8.27')).toBeTruthy();
    expect(screen.getByText('Compiling Rust')).toBeTruthy();
    fireEvent.pointerDown(document.body);
    expect(updateState.panelOpen).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: /^Updating - / }));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(updateState.panelOpen).toBe(false);
    expect(cancel).not.toHaveBeenCalled();
    expect(dismiss).not.toHaveBeenCalled();
  });

  it('checks and builds from the menu, even when a check found an update', async () => {
    await given(status({ phase: { kind: 'available', newCommits: 2 }, newCommits: 2 }));
    render(() => <UpdateItem />);
    checkForUpdates();
    expect(start).toHaveBeenCalledOnce();
  });

  it('builds what the popover offers', async () => {
    await given(status({ phase: { kind: 'available', newCommits: 2 }, newCommits: 2 }));
    render(() => <UpdateItem />);
    fireEvent.click(screen.getByRole('button', { name: 'Update available' }));
    fireEvent.click(screen.getByRole('button', { name: 'Install' }));
    expect(start).toHaveBeenCalledOnce();
  });

  it('fills its ring with the build', async () => {
    await given(
      status({
        phase: { kind: 'running', step: 'build' },
        stage: 'rust',
        stageStartedAt: Date.now(),
      })
    );
    const { container } = render(() => <UpdateItem />);
    const fill = container.querySelector('.update-progress-fill');
    expect(fill?.getAttribute('stroke-dasharray')).toMatch(/^\d+ 100$/);
    expect(container.querySelector('.update-ring')).toBeNull();
  });

  it('offers the restart with what it brings and what the build took', async () => {
    await given(
      status({ phase: { kind: 'ready', commit: 'abc' }, commits: commits(2), lastBuildSecs: 768 })
    );
    render(() => <UpdateItem />);
    fireEvent.click(screen.getByRole('button', { name: 'Restart to update' }));
    expect(screen.getByText('built in 12:48')).toBeTruthy();
    expect(screen.getByText('change 1')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Restart' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Show log' }));
    expect(screen.getByText('$ pnpm tauri build')).toBeTruthy();
  });

  it('tells a build failure in the popover, with its last lines', async () => {
    await given(
      status({
        phase: {
          kind: 'failed',
          step: 'build',
          message: 'Building failed.\n\n   Compiling speedyf\nerror[E0063]: missing field\n',
        },
      })
    );
    render(() => <UpdateItem />);
    fireEvent.click(screen.getByRole('button', { name: 'Update failed' }));
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(screen.getByText('Building failed.')).toBeTruthy();
    expect(screen.getByText('error[E0063]: missing field').className).toContain('is-error');
    expect(screen.getByRole('button', { name: 'Try Again' })).toBeTruthy();
  });

  it('tells a refusal as one that never started', async () => {
    await given(
      status({ phase: { kind: 'failed', step: null, message: 'Commit or discard them.' } })
    );
    render(() => <UpdateItem />);
    fireEvent.click(screen.getByRole('button', { name: "Update didn't start" }));
    expect(screen.getByText("Couldn't start the update")).toBeTruthy();
  });
});
