/** What Install Update says where: the menu item, the status bar, the
 * panel's steps, and the word after a restart. Pure, so it is tested
 * without a window. */
import type { InstallResult, UpdateStatus, UpdateStep } from '../../lib/transport/update';

const ORDER: readonly UpdateStep[] = ['check', 'pull', 'packages', 'build', 'stage'];

export type StepState = 'done' | 'current' | 'failed';

export interface StepRow {
  step: UpdateStep;
  label: string;
  state: StepState;
  /** The step under way: how long it has run, and for the build, what is
   * left by the last build's time. Counted from `now`. */
  timing?: string;
}

/** 0:07, 3:12, 1:02:03. */
export function clock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** "about 12 minutes", "under a minute". */
function minutes(secs: number): string {
  const m = Math.round(secs / 60);
  if (m < 1) return 'under a minute';
  return m === 1 ? 'about 1 minute' : `about ${m} minutes`;
}

/** What the last build took, for before one starts; null until one has
 * finished on this machine. */
export function buildEstimate(status: UpdateStatus | null): string | null {
  const secs = status?.lastBuildSecs;
  return secs ? `The last build took ${minutes(secs)}.` : null;
}

function timing(step: UpdateStep, status: UpdateStatus, now: number): string | undefined {
  if (status.stepStartedAt === null) return undefined;
  const elapsed = (now - status.stepStartedAt) / 1000;
  const spent = clock(elapsed);
  const last = status.lastBuildSecs;
  if (step !== 'build' || !last) return spent;
  const left = last - elapsed;
  return left >= 30 ? `${spent}, ${minutes(left)} left` : `${spent}, almost done`;
}

export function menuTitle(status: UpdateStatus | null): string {
  switch (status?.phase.kind) {
    case 'running':
      return 'Update in Progress...';
    case 'ready':
      return 'Restart to Update...';
    default:
      return 'Install Update...';
  }
}

/** Said where this copy can't update and the app gave no reason (outside a
 * webview, before the first answer). */
export const CANT_UPDATE = "This copy of SpeedyF can't install updates.";

/** The Updates row on the Settings page: why this copy can't update, or what
 * Install Update does and where the job stands. */
export function settingText(status: UpdateStatus | null): string {
  if (!status?.supported) return status?.unsupportedReason ?? CANT_UPDATE;
  switch (status.phase.kind) {
    case 'running':
      return 'SpeedyF is pulling and rebuilding itself. You can keep working.';
    case 'ready':
      return 'The new build is ready. It installs when SpeedyF restarts.';
    case 'upToDate':
      return 'SpeedyF is up to date.';
    case 'available':
      return `${capital(commits(status.phase.newCommits))} on GitHub. Install Update pulls and builds them.`;
    case 'failed':
      return 'The last update failed. Details says why; Install Update tries again.';
    default:
      return 'Pull the newest SpeedyF from GitHub, rebuild it, and restart into it. You can keep working while it builds.';
  }
}

/** The status bar's line, while there is something to deal with. */
export function statusBarLabel(status: UpdateStatus | null): string | null {
  switch (status?.phase.kind) {
    case 'available':
      return 'Update available';
    case 'running':
      return 'Updating SpeedyF...';
    case 'ready':
      return 'Update ready - restart to install';
    case 'failed':
      return 'Update failed';
    default:
      return null;
  }
}

function commits(n: number): string {
  if (n === 0) return 'no new commits';
  return n === 1 ? '1 new commit' : `${n} new commits`;
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** Said once, in the status bar, when the automatic check finds something. */
export function availableNotice(newCommits: number): string {
  return `A SpeedyF update is available: ${commits(newCommits)} on GitHub.`;
}

function label(step: UpdateStep, state: StepState, newCommits: number | null): string {
  const done = state === 'done';
  switch (step) {
    case 'check':
      return done && newCommits !== null
        ? `Checked GitHub - ${commits(newCommits)}`
        : 'Checking GitHub';
    case 'pull':
      return done ? 'Pulled' : 'Pulling';
    case 'packages':
      return done ? 'Installed packages' : 'Installing packages';
    case 'build':
      return done ? 'Built' : 'Building';
    case 'stage':
      return done ? 'Ready to install' : 'Getting the update ready';
  }
}

/** The steps reached so far, the last one running or failed (or all done
 * once the build is ready). Pull appears only when there was one. */
export function stepRows(status: UpdateStatus, now = Date.now()): StepRow[] {
  const { phase } = status;
  let last: UpdateStep;
  let lastState: StepState;
  if (phase.kind === 'running') {
    last = phase.step;
    lastState = 'current';
  } else if (phase.kind === 'failed' && phase.step) {
    last = phase.step;
    lastState = 'failed';
  } else if (phase.kind === 'ready') {
    last = 'stage';
    lastState = 'done';
  } else {
    return [];
  }
  const reached = ORDER.slice(0, ORDER.indexOf(last) + 1).filter(
    (step) => step !== 'pull' || status.pulled || step === last
  );
  return reached.map((step) => {
    const state = step === last ? lastState : 'done';
    const row: StepRow = { step, label: label(step, state, status.newCommits), state };
    if (state === 'current') {
      const t = timing(step, status, now);
      if (t) row.timing = t;
    }
    return row;
  });
}

/** What the reopened app says about the install that brought it here. */
export function resultNotice(result: InstallResult): { kind: 'status' | 'error'; text: string } {
  if (result.outcome === 'installed') {
    return { kind: 'status', text: `SpeedyF is updated to ${result.commit.slice(0, 7)}.` };
  }
  return { kind: 'error', text: result.message };
}
