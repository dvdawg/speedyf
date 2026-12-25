import { describe, expect, it } from 'vitest';
import type { StageSecs, UpdatePhase, UpdateStatus } from '../../lib/transport/update';
import {
  availableLine,
  availableNotice,
  buildDetail,
  builtIn,
  clock,
  commitCount,
  commitList,
  doneAround,
  GUESS_SECS,
  leftText,
  menuTitle,
  readyLine,
  resultNotice,
  secondsLeft,
  runningLong,
  segmentLabels,
  segments,
  settingText,
  stageEstimates,
  overallProgress,
  statusItem,
} from './updateText';

function status(phase: UpdatePhase, extra: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    supported: true,
    unsupportedReason: null,
    phase,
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
    ...extra,
  };
}

const t0 = 1_000_000;
/** The last update on this machine, stage by stage. */
const LAST: StageSecs = {
  check: 5,
  pull: 5,
  packages: 20,
  interface: 40,
  rust: 500,
  bundle: 60,
  copy: 5,
};
/** A pulled update in its Rust compile, `secs` into it. */
function compiling(secs: number, extra: Partial<UpdateStatus> = {}): UpdateStatus {
  return status(
    { kind: 'running', step: 'build' },
    {
      newCommits: 3,
      pulled: true,
      stage: 'rust',
      stageStartedAt: t0 - secs * 1000,
      stageSecs: { check: 5, pull: 5, packages: 20, interface: 40 },
      crates: 250,
      currentCrate: 'pdfium-render v0.8.27',
      lastStageSecs: LAST,
      lastCrates: 500,
      lastBuildSecs: 600,
      ...extra,
    }
  );
}

describe('the update menu item', () => {
  it('reads Check for Updates until something is under way', () => {
    expect(menuTitle(null)).toBe('Check for Updates...');
    expect(menuTitle(status({ kind: 'idle' }))).toBe('Check for Updates...');
    expect(menuTitle(status({ kind: 'upToDate' }))).toBe('Check for Updates...');
    expect(menuTitle(status({ kind: 'failed', step: 'build', message: 'x' }))).toBe(
      'Check for Updates...'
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

  it('says what Check for Updates does, and where a job stands', () => {
    expect(settingText(status({ kind: 'idle' }))).toBe(
      'Look for a newer SpeedyF on GitHub, build it in the background, and restart into it when it is ready. You can keep working while it builds.'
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
      'The last update failed. Details says why; Check for Updates tries again.'
    );
  });
});

describe('the status bar item', () => {
  it('shows only while there is something to deal with', () => {
    expect(statusItem(null, t0)).toBeNull();
    expect(statusItem(status({ kind: 'idle' }), t0)).toBeNull();
    expect(statusItem(status({ kind: 'upToDate' }), t0)).toBeNull();
    expect(statusItem(status({ kind: 'cancelled' }), t0)).toBeNull();
  });

  it('turns while it works, with the time left', () => {
    const item = statusItem(compiling(250), t0);
    expect(item).toMatchObject({ label: 'Updating - 5 min left', mark: 'spinner', warn: false });
    // 70 s of finished stages and 250 of the compile, of 635 in all
    expect(item?.progress).toBeCloseTo(320 / 635, 3);
    expect(statusItem(status({ kind: 'running', step: 'check' }), t0)?.label).toBe('Updating');
  });

  it('fills its ring from start to finish, never quite full while it runs', () => {
    const at = (secs: number) => overallProgress(compiling(secs), t0)!;
    expect(at(0)).toBeCloseTo(70 / 635, 3);
    expect(at(400)).toBeGreaterThan(at(100));
    // past what the compile took last time, it holds short of the end
    expect(at(5000)).toBeLessThan(1);
    expect(overallProgress(status({ kind: 'ready', commit: 'abc' }), t0)).toBeNull();
    expect(statusItem(status({ kind: 'idle' }), t0, true)?.progress).toBeNull();
  });

  it('dots what waits on you, and warns of a failure', () => {
    expect(statusItem(status({ kind: 'available', newCommits: 2 }), t0)).toEqual({
      label: 'Update available',
      mark: 'dot',
      progress: null,
      warn: false,
    });
    expect(statusItem(status({ kind: 'ready', commit: 'abc' }), t0)?.label).toBe(
      'Restart to update'
    );
    expect(statusItem(status({ kind: 'failed', step: null, message: 'x' }), t0)).toEqual({
      label: "Update didn't start",
      mark: 'dot',
      progress: null,
      warn: true,
    });
    expect(
      statusItem(status({ kind: 'failed', step: 'build', message: 'x\n\nerror' }), t0)?.label
    ).toBe('Update failed');
  });

  it('stays under an open popover while a job that just ended is read', () => {
    expect(statusItem(status({ kind: 'upToDate' }), t0, true)?.label).toBe('Up to date');
    expect(statusItem(status({ kind: 'cancelled' }), t0, true)?.label).toBe('Update cancelled');
    expect(statusItem(status({ kind: 'idle' }), t0, true)?.mark).toBe('spinner');
  });
});

describe('estimates', () => {
  it("start from the guesses, scaled to the last build's total when that is all there is", () => {
    expect(stageEstimates(status({ kind: 'idle' }))).toEqual(GUESS_SECS);
    const est = stageEstimates(status({ kind: 'idle' }, { lastBuildSecs: 1380 }));
    expect([est.interface, est.rust, est.bundle]).toEqual([60, 1200, 120]);
    expect(est.packages).toBe(GUESS_SECS.packages);
  });

  it("take each stage's last time once there is one", () => {
    const est = stageEstimates(
      status({ kind: 'idle' }, { lastStageSecs: { rust: 480 }, lastBuildSecs: 9999 })
    );
    expect(est.rust).toBe(480);
    // A per-stage record wins over the whole build's time.
    expect(est.interface).toBe(GUESS_SECS.interface);
  });

  it('say how long an update usually builds', () => {
    expect(availableLine(status({ kind: 'available', newCommits: 1 }))).toBe(
      'Builds in the background, usually about 12 minutes.'
    );
    expect(
      availableLine(status({ kind: 'available', newCommits: 1 }, { lastStageSecs: LAST }))
    ).toBe('Builds in the background, usually about 11 minutes.');
  });
});

describe('time left', () => {
  it('is nothing while no job runs', () => {
    expect(secondsLeft(status({ kind: 'ready', commit: 'abc' }), t0)).toBeNull();
  });

  it('counts the Rust compile by time against the last run, not by crates', () => {
    // 250s into a compile that took 500s last time, then the bundle.
    expect(secondsLeft(compiling(250), t0)).toBeCloseTo(250 + 65);
    expect(leftText(secondsLeft(compiling(250), t0)!)).toBe('5 min left');
  });

  it('does not finish an incremental compile on its one crate', () => {
    // The whole compile is SpeedyF's own crate: 1 of 1 crates is not done.
    const incremental = compiling(10, {
      crates: 1,
      lastCrates: 1,
      lastStageSecs: { ...LAST, rust: 114 },
    });
    expect(secondsLeft(incremental, t0)).toBeCloseTo(104 + 65);
    const rust = segments(incremental, t0).find((s) => s.part === 'rust')!;
    expect(rust.fill).toBeCloseTo(10 / 114);
  });

  it('gives no number once a stage runs past its last time', () => {
    const stuck = status(
      { kind: 'running', step: 'packages' },
      {
        pulled: true,
        stage: 'packages',
        stageStartedAt: t0 - 100_000,
        stageSecs: { check: 5, pull: 5 },
        lastStageSecs: LAST,
      }
    );
    expect(secondsLeft(stuck, t0)).toBeNull();
    expect(runningLong(stuck, t0)).toBe(true);
    expect(runningLong(compiling(250), t0)).toBe(false);
  });

  it('expects a full compile when far more crates rebuild than last time', () => {
    const rebuild = compiling(10, {
      crates: 40,
      lastCrates: 1,
      lastStageSecs: { ...LAST, rust: 114 },
    });
    // The guessed full compile, not the last incremental 114s.
    expect(secondsLeft(rebuild, t0)).toBeCloseTo(600 - 10 + 65);
  });

  it('reads under a minute near the end', () => {
    const bundling = compiling(30, {
      stage: 'bundle',
      stageSecs: { check: 5, pull: 5, packages: 20, interface: 40, rust: 500 },
    });
    expect(secondsLeft(bundling, t0)).toBeCloseTo(35);
    expect(leftText(35)).toBe('Under a minute left');
    expect(leftText(60)).toBe('1 min left');
  });

  it('says when it should be done, in local time', () => {
    const at = Date.UTC(2026, 11, 16, 15, 36);
    expect(doneAround(at, 360, 'en-US', 'UTC')).toBe('done around 3:42 PM');
    expect(doneAround(at, 360, 'en-GB', 'UTC')).toBe('done around 15:42');
  });
});

describe('the segmented bar', () => {
  it('sizes one segment per stage by the last run, and fills by progress', () => {
    const segs = segments(compiling(250), t0);
    expect(segs.map((s) => s.part)).toEqual(['pull', 'packages', 'interface', 'rust', 'bundle']);
    expect(segs.map((s) => s.state)).toEqual(['done', 'done', 'done', 'current', 'todo']);
    // Check rides in the pull segment, the copy in the bundle's.
    expect(segs.map((s) => Math.round(s.share * 635))).toEqual([10, 20, 40, 500, 65]);
    expect(segs[3]!.fill).toBeCloseTo(0.5);
    expect(segs[4]!.fill).toBe(0);
  });

  it('has no pull segment when there was nothing to pull', () => {
    const segs = segments(
      status(
        { kind: 'running', step: 'packages' },
        { newCommits: 0, stage: 'packages', stageStartedAt: t0 }
      ),
      t0
    );
    expect(segs.map((s) => s.part)).toEqual(['packages', 'interface', 'rust', 'bundle']);
    expect(segs[0]!.state).toBe('current');
  });

  it('keeps the pull segment while checking, until the check says there is none', () => {
    const checking = (newCommits: number | null) =>
      segments(
        status(
          { kind: 'running', step: 'check' },
          { newCommits, stage: 'check', stageStartedAt: t0 }
        ),
        t0
      ).map((s) => s.part)[0];
    expect(checking(null)).toBe('pull');
    expect(checking(0)).toBe('packages');
  });

  it('is empty when nothing runs', () => {
    expect(segments(status({ kind: 'available', newCommits: 2 }), t0)).toEqual([]);
  });

  it('labels the finished stages as one, the current one, and what fits after', () => {
    const labels = segmentLabels(segments(compiling(250), t0), 'rust');
    expect(labels.map((l) => l.text)).toEqual(['Done', 'Compiling Rust', 'Bundle']);
    expect(labels.map((l) => l.current)).toEqual([false, true, false]);
    // Bundle is narrower than its word: it ends at the bar's end.
    expect(labels[2]!.alignEnd).toBe(true);
    expect(labels.reduce((sum, l) => sum + l.share, 0)).toBeCloseTo(1);
  });

  it('leaves out labels with no room for them', () => {
    const early = status(
      { kind: 'running', step: 'packages' },
      { newCommits: 0, stage: 'packages', stageStartedAt: t0, lastStageSecs: LAST }
    );
    const labels = segmentLabels(segments(early, t0), 'packages');
    // Packages runs on into Interface's room; Rust and Bundle fit.
    expect(labels.map((l) => l.text)).toEqual(['Packages', '', 'Rust', 'Bundle']);
    // Rust starts in from its edge, clear of "Packages".
    expect(labels[2]!.inset).toBeGreaterThan(0);
  });
});

describe('the build detail', () => {
  it('counts crates with no total, and names the one compiling', () => {
    expect(buildDetail(compiling(250))).toEqual({
      compiled: '250 crates',
      now: { text: 'pdfium-render v0.8.27', mono: true },
    });
  });

  it('says what happens before and after the compile', () => {
    const at = (stage: UpdateStatus['stage'], extra: Partial<UpdateStatus> = {}) =>
      buildDetail(status({ kind: 'running', step: 'build' }, { stage, ...extra }));
    expect(at('packages')).toEqual({
      compiled: null,
      now: { text: 'Installing packages', mono: false },
    });
    expect(at('pull', { newCommits: 3 }).now?.text).toBe('Pulling 3 commits');
    expect(at('bundle', { crates: 1 })).toEqual({
      compiled: null,
      now: { text: 'Bundling the app', mono: false },
    });
    expect(at('bundle', { crates: 2 }).compiled).toBe('2 crates');
  });
});

describe('the commit list', () => {
  const commits = (n: number) =>
    Array.from({ length: n }, (_, i) => ({ hash: `abc${i}`, subject: `change ${i}` }));

  it('shows up to six, then how many more', () => {
    const few = commitList(status({ kind: 'available', newCommits: 3 }, { commits: commits(3) }));
    expect(few.shown).toHaveLength(3);
    expect(few.more).toBe(0);
    // Counted against the whole count, past the 50 the list keeps.
    const many = commitList(
      status({ kind: 'available', newCommits: 80 }, { newCommits: 80, commits: commits(50) })
    );
    expect(many.shown.map((c) => c.hash)).toEqual(commits(6).map((c) => c.hash));
    expect(many.more).toBe(74);
  });

  it('counts commits', () => {
    expect(commitCount(1)).toBe('1 commit');
    expect(commitCount(3)).toBe('3 commits');
  });

  it('says what the restart brings', () => {
    expect(readyLine(status({ kind: 'ready', commit: 'a' }, { commits: commits(2) }))).toBe(
      'SpeedyF will quit, ask about anything unsaved, then reopen with:'
    );
    expect(readyLine(status({ kind: 'ready', commit: 'a' }))).toBe(
      'SpeedyF will quit, ask about anything unsaved, then reopen with the new build.'
    );
  });

  it('says what the build took', () => {
    expect(builtIn(status({ kind: 'ready', commit: 'a' }, { lastBuildSecs: 768 }))).toBe(
      'built in 12:48'
    );
    expect(builtIn(status({ kind: 'ready', commit: 'a' }))).toBeNull();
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

  it('keeps the menu item on Check for Updates', () => {
    expect(menuTitle(found(3))).toBe('Check for Updates...');
  });

  it('shows on the Settings row', () => {
    expect(settingText(found(1))).toBe(
      '1 new commit on GitHub. Check for Updates pulls and builds them.'
    );
  });

  it('is said once as a notice', () => {
    expect(availableNotice(4)).toBe('A SpeedyF update is available: 4 new commits on GitHub.');
  });
});

describe('clock', () => {
  it('writes minutes and seconds, and hours past one', () => {
    expect(clock(7)).toBe('0:07');
    expect(clock(192)).toBe('3:12');
    expect(clock(3723)).toBe('1:02:03');
  });
});
