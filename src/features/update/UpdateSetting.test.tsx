// @vitest-environment happy-dom
/**
 * The Updates row on the Settings page: the same action as the menu item, in
 * the window itself. Its button follows the job (Install, In Progress,
 * Restart) and is off, with the reason beside it, where this copy can't
 * update. The Rust side is stood in for: this is about what the row shows
 * and what pressing it asks for.
 */
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { UpdateStatus } from '../../lib/transport/update';

let current: UpdateStatus;
const start = vi.fn(async () => current);
const setAuto = vi.fn(async (_enabled: boolean) => {});
vi.mock('../../lib/transport/update', () => ({
  updateApi: {
    snapshot: async () => ({ status: current, log: [] }),
    start: () => start(),
    cancel: vi.fn(async () => {}),
    dismiss: vi.fn(async () => {}),
    restart: vi.fn(async () => {}),
    takeResult: async () => null,
    setAuto: (enabled: boolean) => setAuto(enabled),
    onChanged: async () => () => {},
    onLog: async () => () => {},
    onResult: async () => () => {},
  },
}));

const { default: UpdateSetting } = await import('./UpdateSetting');
const { initUpdates, updateState, closeUpdatePanel } = await import('./updateStore');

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

/** Puts `next` in the store the way a window learns it: a snapshot. */
async function given(next: UpdateStatus) {
  current = next;
  await initUpdates();
}

beforeEach(() => {
  start.mockClear();
  setAuto.mockClear();
});
afterEach(() => {
  cleanup();
  closeUpdatePanel();
});

describe('the Updates row', () => {
  it('installs an update from the Settings page', async () => {
    await given(status({}));
    render(() => <UpdateSetting />);
    const button = screen.getByRole('button', { name: 'Check for Updates...' });
    expect((button as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(button);
    expect(start).toHaveBeenCalledOnce();
    expect(updateState.panelOpen).toBe(true);
  });

  it('is off, with the reason, where this copy cannot update', async () => {
    const why = 'This is a development build. Pull and rebuild it the usual way.';
    await given(status({ supported: false, unsupportedReason: why }));
    render(() => <UpdateSetting />);
    const button = screen.getByRole('button', { name: 'Check for Updates...' });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(why)).toBeTruthy();
  });

  it('shows a failed job on request, without starting another', async () => {
    await given(status({ phase: { kind: 'failed', step: 'build', message: 'Building failed.' } }));
    render(() => <UpdateSetting />);
    fireEvent.click(screen.getByRole('button', { name: 'Details...' }));
    expect(start).not.toHaveBeenCalled();
    expect(updateState.panelOpen).toBe(true);
  });

  it('offers the restart once a build is ready, without starting another', async () => {
    await given(status({ phase: { kind: 'ready', commit: 'abc1234' } }));
    render(() => <UpdateSetting />);
    fireEvent.click(screen.getByRole('button', { name: 'Restart to Update...' }));
    expect(start).not.toHaveBeenCalled();
    expect(updateState.panelOpen).toBe(true);
  });

  it('keeps its button quiet until there is something to act on', async () => {
    await given(status({}));
    render(() => <UpdateSetting />);
    expect(screen.getByRole('button', { name: 'Check for Updates...' }).className).toBe(
      'secondary-btn'
    );
    cleanup();
    await given(status({ phase: { kind: 'available', newCommits: 2 } }));
    render(() => <UpdateSetting />);
    expect(screen.getByRole('button', { name: 'Check for Updates...' }).className).toBe(
      'primary-btn'
    );
    expect(
      screen.getByText('2 new commits on GitHub. Check for Updates pulls and builds them.')
    ).toBeTruthy();
  });

  it('turns the automatic check on and off, and starts off', async () => {
    await given(status({}));
    expect(setAuto).toHaveBeenLastCalledWith(false);
    render(() => <UpdateSetting />);
    const box = screen.getByRole('checkbox', {
      name: /Check for updates automatically/,
    }) as HTMLInputElement;
    expect(box.checked).toBe(false);
    fireEvent.input(box, { target: { checked: true } });
    expect(setAuto).toHaveBeenLastCalledWith(true);
    fireEvent.input(box, { target: { checked: false } });
    expect(setAuto).toHaveBeenLastCalledWith(false);
  });

  it('has no automatic check where this copy cannot update', async () => {
    await given(status({ supported: false, unsupportedReason: 'No.' }));
    render(() => <UpdateSetting />);
    expect(screen.queryByRole('checkbox')).toBeNull();
  });
});
