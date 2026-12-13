import { describe, expect, it } from 'vitest';
import type { UpdatePhase, UpdateStatus } from '../../lib/transport/update';
import {
  availableNotice,
  menuTitle,
  resultNotice,
  settingText,
  statusBarLabel,
  stepRows,
} from './updateText';

function status(phase: UpdatePhase, extra: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    supported: true,
    unsupportedReason: null,
    phase,
    newCommits: null,
    pulled: false,
    ...extra,
  };
}

describe('the update menu item', () => {
  it('reads Install Update until something is under way', () => {
    expect(menuTitle(null)).toBe('Install Update...');
    expect(menuTitle(status({ kind: 'idle' }))).toBe('Install Update...');
    expect(menuTitle(status({ kind: 'upToDate' }))).toBe('Install Update...');
    expect(menuTitle(status({ kind: 'failed', step: 'build', message: 'x' }))).toBe(
      'Install Update...'
    );
  });

  it('follows a running job and a ready build', () => {
    expect(menuTitle(status({ kind: 'running', step: 'build' }))).toBe('Update in Progress...');
    expect(menuTitle(status({ kind: 'ready', commit: 'abc' }))).toBe('Restart to Update...');
  });
});

describe('the Updates row in Settings', () => {
  it('says why this copy cannot update', () => {
    const why = 'This is a development build. Pull and rebuild it the usual way.';
    expect(
      settingText(status({ kind: 'idle' }, { supported: false, unsupportedReason: why }))
    ).toBe(why);
    expect(settingText(null)).toBe("This copy of SpeedyF can't install updates.");
  });

  it('says what Install Update does, and where a job stands', () => {
    expect(settingText(status({ kind: 'idle' }))).toBe(
      'Pull the newest SpeedyF from GitHub, rebuild it, and restart into it. You can keep working while it builds.'
    );
    expect(settingText(status({ kind: 'cancelled' }))).toBe(settingText(status({ kind: 'idle' })));
    expect(settingText(status({ kind: 'running', step: 'build' }))).toBe(
      'SpeedyF is pulling and rebuilding itself. You can keep working.'
    );
    expect(settingText(status({ kind: 'ready', commit: 'abc' }))).toBe(
      'The new build is ready. It installs when SpeedyF restarts.'
    );
    expect(settingText(status({ kind: 'upToDate' }))).toBe('SpeedyF is up to date.');
    expect(settingText(status({ kind: 'failed', step: 'build', message: 'x' }))).toBe(
      'The last update failed. Details says why; Install Update tries again.'
    );
  });
});

describe('the status bar', () => {
  it('says something only while there is something to deal with', () => {
    expect(statusBarLabel(null)).toBeNull();
    expect(statusBarLabel(status({ kind: 'idle' }))).toBeNull();
    expect(statusBarLabel(status({ kind: 'upToDate' }))).toBeNull();
    expect(statusBarLabel(status({ kind: 'cancelled' }))).toBeNull();
    expect(statusBarLabel(status({ kind: 'running', step: 'check' }))).toBe('Updating SpeedyF...');
    expect(statusBarLabel(status({ kind: 'ready', commit: 'abc' }))).toBe(
      'Update ready - restart to install'
    );
    expect(statusBarLabel(status({ kind: 'failed', step: null, message: 'x' }))).toBe(
      'Update failed'
    );
  });
});

describe('the panel steps', () => {
  it('marks what is done and what runs now', () => {
    const rows = stepRows(
      status({ kind: 'running', step: 'build' }, { newCommits: 3, pulled: true })
    );
    expect(rows.map((r) => r.label)).toEqual([
      'Checked GitHub - 3 new commits',
      'Pulled',
      'Installed packages',
      'Building (usually about 13 minutes)',
    ]);
    expect(rows.map((r) => r.state)).toEqual(['done', 'done', 'done', 'current']);
  });

  it('leaves out Pull when there was nothing to pull', () => {
    const rows = stepRows(status({ kind: 'running', step: 'packages' }, { newCommits: 0 }));
    expect(rows.map((r) => r.label)).toEqual([
      'Checked GitHub - no new commits',
      'Installing packages',
    ]);
  });

  it('counts one commit in the singular', () => {
    const rows = stepRows(status({ kind: 'running', step: 'pull' }, { newCommits: 1 }));
    expect(rows[0]?.label).toBe('Checked GitHub - 1 new commit');
    expect(rows[1]).toEqual({ step: 'pull', label: 'Pulling', state: 'current' });
  });

  it('shows checking before the count is known', () => {
    const rows = stepRows(status({ kind: 'running', step: 'check' }));
    expect(rows).toEqual([{ step: 'check', label: 'Checking GitHub', state: 'current' }]);
  });

  it('marks the step that failed', () => {
    const rows = stepRows(
      status({ kind: 'failed', step: 'build', message: 'boom' }, { newCommits: 2, pulled: true })
    );
    expect(rows.at(-1)).toEqual({ step: 'build', label: 'Building', state: 'failed' });
    expect(rows.slice(0, -1).every((r) => r.state === 'done')).toBe(true);
  });

  it('lists every step done once the build is ready', () => {
    const rows = stepRows(
      status({ kind: 'ready', commit: 'abc' }, { newCommits: 2, pulled: true })
    );
    expect(rows.map((r) => r.label)).toEqual([
      'Checked GitHub - 2 new commits',
      'Pulled',
      'Installed packages',
      'Built',
      'Ready to install',
    ]);
    expect(rows.every((r) => r.state === 'done')).toBe(true);
  });

  it('has no steps for a refusal before the first one', () => {
    expect(stepRows(status({ kind: 'failed', step: null, message: 'dirty' }))).toEqual([]);
  });
});

describe('the word after a restart', () => {
  it('names the commit it installed', () => {
    expect(resultNotice({ outcome: 'installed', commit: 'abc1234def', message: 'ok' })).toEqual({
      kind: 'status',
      text: 'SpeedyF is updated to abc1234.',
    });
  });

  it('reports a rollback or failure as an error', () => {
    const message = "The new build didn't start, so SpeedyF put the previous version back.";
    expect(resultNotice({ outcome: 'rolledBack', commit: 'abc', message })).toEqual({
      kind: 'error',
      text: message,
    });
    expect(resultNotice({ outcome: 'failed', commit: 'abc', message: 'no' })).toEqual({
      kind: 'error',
      text: 'no',
    });
  });
});

describe('an update the automatic check found', () => {
  const found = (n: number) => status({ kind: 'available', newCommits: n });

  it('keeps the menu item on Install Update', () => {
    expect(menuTitle(found(3))).toBe('Install Update...');
  });

  it('shows in the status bar and on the Settings row', () => {
    expect(statusBarLabel(found(3))).toBe('Update available');
    expect(settingText(found(1))).toBe(
      '1 new commit on GitHub. Install Update pulls and builds them.'
    );
  });

  it('is said once as a notice', () => {
    expect(availableNotice(4)).toBe('A SpeedyF update is available: 4 new commits on GitHub.');
  });

  it('draws no steps before anything runs', () => {
    expect(stepRows(found(2))).toEqual([]);
  });
});
