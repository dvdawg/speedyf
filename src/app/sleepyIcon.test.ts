import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'solid-js';

vi.mock('../lib/transport/desktop', () => ({
  desktop: { setSleepyIcon: vi.fn(() => Promise.resolve()) },
}));

const { desktop } = await import('../lib/transport/desktop');
const { updateSettings } = await import('../stores/settings');
const { followSleepyIcon } = await import('./sleepyIcon');

const calls = () => vi.mocked(desktop.setSleepyIcon).mock.calls.map(([on]) => on);

afterEach(() => {
  updateSettings({ sleepyf: 'off' });
  vi.mocked(desktop.setSleepyIcon).mockClear();
});

/** Mounts the follower as a window's root would; the first run of a root's
 * effects comes once the root is set up. */
const mount = () => createRoot((dispose) => (followSleepyIcon(), dispose));

describe('followSleepyIcon', () => {
  it('leaves the icon alone at a launch with SleepyF off', () => {
    const dispose = mount();
    expect(calls()).toEqual([]);
    dispose();
  });

  it('shows the sleepy icon while SleepyF is on, and the usual one after', () => {
    const dispose = mount();
    updateSettings({ sleepyf: 'on' });
    expect(calls()).toEqual([true]);
    // a change that leaves SleepyF on says nothing new
    updateSettings({ sleepyWarmth: 80 });
    expect(calls()).toEqual([true]);
    updateSettings({ sleepyf: 'off' });
    expect(calls()).toEqual([true, false]);
    dispose();
  });

  it('shows it at once at a launch with SleepyF already on', () => {
    updateSettings({ sleepyf: 'on' });
    const dispose = mount();
    expect(calls()).toEqual([true]);
    dispose();
  });
});
