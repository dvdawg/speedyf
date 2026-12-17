/** What Install Update says where: the menu item, the status bar item, the
 * popover (its commit list, the build's stages and time left), and the
 * word after a restart. Pure, so it is tested without a window. */
import type {
  InstallResult,
  UpdateCommit,
  UpdateStage,
  UpdateStatus,
} from '../../lib/transport/update';

/** 0:07, 3:12, 1:02:03. */
export function clock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** "about 12 minutes", never less than one. */
function minutes(secs: number): string {
  const m = Math.max(1, Math.round(secs / 60));
  return m === 1 ? 'about 1 minute' : `about ${m} minutes`;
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
      return `${capital(newCommits(status.phase.newCommits))} on GitHub. Install Update pulls and builds them.`;
    case 'failed':
      return 'The last update failed. Details says why; Install Update tries again.';
    default:
      return 'Pull the newest SpeedyF from GitHub, rebuild it, and restart into it. You can keep working while it builds.';
  }
}

function newCommits(n: number): string {
  if (n === 0) return 'no new commits';
  return n === 1 ? '1 new commit' : `${n} new commits`;
}

/** "1 commit", "3 commits". */
export function commitCount(n: number): string {
  return n === 1 ? '1 commit' : `${n} commits`;
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** Said once, in the status bar, when the automatic check finds something. */
export function availableNotice(count: number): string {
  return `A SpeedyF update is available: ${newCommits(count)} on GitHub.`;
}

// ---------- estimates ----------

const ORDER: readonly UpdateStage[] = [
  'check',
  'pull',
  'packages',
  'interface',
  'rust',
  'bundle',
  'copy',
];
const BUILD: readonly UpdateStage[] = ['interface', 'rust', 'bundle'];

/** A first update's guesses, before this machine has timed one. */
export const GUESS_SECS: Readonly<Record<UpdateStage, number>> = {
  check: 5,
  pull: 5,
  packages: 25,
  interface: 30,
  rust: 600,
  bundle: 60,
  copy: 5,
};

/** Seconds of the guess the pace starts from, so the first stages of a run
 * nudge the estimate rather than swing it. */
const PACE_PRIOR = 60;

/** What each stage should take: the last finished update's times; for a
 * build timed only as a whole, the guesses scaled to its total; else the
 * guesses. */
export function stageEstimates(status: UpdateStatus): Record<UpdateStage, number> {
  const est = { ...GUESS_SECS };
  const last = status.lastStageSecs ?? {};
  const build = status.lastBuildSecs;
  if (build && BUILD.every((s) => last[s] === undefined)) {
    const guessed = BUILD.reduce((sum, s) => sum + GUESS_SECS[s], 0);
    for (const s of BUILD) est[s] = (GUESS_SECS[s] * build) / guessed;
  }
  for (const s of ORDER) {
    const secs = last[s];
    if (secs !== undefined) est[s] = Math.max(1, secs);
  }
  return est;
}

/** The stages this job goes through. Pull only when there is one: while
 * checking, when the check has not yet said there is nothing to pull. */
function jobStages(status: UpdateStatus): UpdateStage[] {
  const pulling =
    status.pulled ||
    status.stage === 'pull' ||
    (status.stage === 'check' && (status.newCommits ?? 1) > 0);
  return ORDER.filter((s) => s !== 'pull' || pulling);
}

function elapsedSecs(status: UpdateStatus, now: number): number {
  return status.stageStartedAt === null ? 0 : Math.max(0, (now - status.stageStartedAt) / 1000);
}

interface Progress {
  stages: UpdateStage[];
  /** Index of the stage under way in `stages`. */
  at: number;
  est: Record<UpdateStage, number>;
  /** How this run compares to the last so far: 1.2 is 20% slower. */
  pace: number;
  /** How far the stage under way has got, 0 to 0.99. */
  fraction: number;
  elapsed: number;
}

/** Where a running job stands against its estimate; null when none runs. */
function progress(status: UpdateStatus, now: number): Progress | null {
  if (status.phase.kind !== 'running' || !status.stage) return null;
  const stages = jobStages(status);
  const at = stages.indexOf(status.stage);
  if (at < 0) return null;
  const est = stageEstimates(status);
  const stage = status.stage;
  const elapsed = elapsedSecs(status, now);
  const byCrates = stage === 'rust' && status.lastCrates ? status.lastCrates : null;
  // The finished stages, and the one under way once it says something:
  // its crates against the last count, or time beyond its estimate.
  let actual = 0;
  let expected = 0;
  for (const s of stages.slice(0, at)) {
    const secs = status.stageSecs?.[s];
    if (secs === undefined) continue;
    actual += secs;
    expected += est[s];
  }
  const crateShare = byCrates ? Math.min(0.99, status.crates / byCrates) : null;
  actual += elapsed;
  expected += crateShare !== null ? est[stage] * crateShare : Math.min(elapsed, est[stage]);
  const pace = clamp((actual + PACE_PRIOR) / (expected + PACE_PRIOR), 0.5, 2);
  const fraction = crateShare ?? Math.min(0.99, elapsed / (est[stage] * pace));
  return { stages, at, est, pace, fraction, elapsed };
}

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Seconds left of a running job: what is left of the stage under way and
 * the estimates of those after it, all scaled by this run's pace. */
export function secondsLeft(status: UpdateStatus, now: number): number | null {
  const p = progress(status, now);
  if (!p) return null;
  const stage = p.stages[p.at]!;
  const scaled = p.est[stage] * p.pace;
  const current =
    stage === 'rust' && status.lastCrates
      ? scaled * (1 - p.fraction)
      : Math.max(0, scaled - p.elapsed);
  const after = p.stages.slice(p.at + 1).reduce((sum, s) => sum + p.est[s] * p.pace, 0);
  return current + after;
}

/** "6 min left", or near the end "Under a minute left". */
export function leftText(secs: number): string {
  if (secs < 60) return 'Under a minute left';
  return `${Math.round(secs / 60)} min left`;
}

/** "done around 3:42 PM", in the viewer's own time format. */
export function doneAround(now: number, secs: number, locale?: string, timeZone?: string): string {
  const at = new Date(now + secs * 1000);
  const time = new Intl.DateTimeFormat(locale, { hour: 'numeric', minute: '2-digit', timeZone });
  return `done around ${time.format(at)}`;
}

// ---------- the segmented bar ----------

/** The bar's segments: check rides in the first, the copy in the bundle. */
export type BarPart = 'pull' | 'packages' | 'interface' | 'rust' | 'bundle';

export interface Segment {
  part: BarPart;
  /** Its share of the bar, 0 to 1, by the estimates. */
  share: number;
  state: 'done' | 'current' | 'todo';
  /** How much of it is filled, 0 to 1. */
  fill: number;
}

export interface SegmentLabel {
  share: number;
  /** Empty where it would not fit. */
  text: string;
  current: boolean;
  /** Set on a label too long for the room left: it ends at the bar's end. */
  alignEnd: boolean;
  /** Pixels in from its segment's edge, clear of the label before it. */
  inset: number;
}

const TODO_LABEL: Record<BarPart, string> = {
  pull: 'Pull',
  packages: 'Packages',
  interface: 'Interface',
  rust: 'Rust',
  bundle: 'Bundle',
};
const CURRENT_LABEL: Record<UpdateStage, string> = {
  check: 'Checking',
  pull: 'Pulling',
  packages: 'Packages',
  interface: 'Interface',
  rust: 'Compiling Rust',
  bundle: 'Bundling',
  copy: 'Finishing',
};
/** Under the finished segments, taken together. */
const DONE_LABEL = 'Done';

/** The bar's width in the popover, and an average label character, to
 * tell which labels fit (at --fs-xs). */
const BAR_PX = 276;
const CHAR_PX = 6;
const LABEL_GAP_PX = 6;

/** One segment per stage of the bar, sized by the estimates, for a running
 * job; empty otherwise. */
export function segments(status: UpdateStatus, now: number): Segment[] {
  const p = progress(status, now);
  if (!p) return [];
  const groups: { part: BarPart; members: UpdateStage[] }[] = [];
  let carry: UpdateStage[] = [];
  for (const s of p.stages) {
    if (s === 'check') carry.push(s);
    else if (s === 'copy') groups[groups.length - 1]?.members.push(s);
    else {
      groups.push({ part: s, members: [...carry, s] });
      carry = [];
    }
  }
  const total = p.stages.reduce((sum, s) => sum + p.est[s], 0);
  return groups.map(({ part, members }) => {
    let weight = 0;
    let filled = 0;
    let state: Segment['state'] = 'todo';
    for (const m of members) {
      const i = p.stages.indexOf(m);
      weight += p.est[m];
      if (i < p.at) filled += p.est[m];
      else if (i === p.at) {
        filled += p.est[m] * p.fraction;
        state = 'current';
      }
    }
    if (state !== 'current' && members.every((m) => p.stages.indexOf(m) < p.at)) state = 'done';
    return { part, share: weight / total, state, fill: state === 'done' ? 1 : filled / weight };
  });
}

/** The labels under the bar: the finished segments as one, the one under
 * way always, and each one to come where it fits without running into the
 * label before it. */
export function segmentLabels(segs: Segment[], stage: UpdateStage | null): SegmentLabel[] {
  const groups: { share: number; text: string; kind: Segment['state'] }[] = [];
  for (const seg of segs) {
    const last = groups[groups.length - 1];
    if (seg.state === 'done' && last?.kind === 'done') last.share += seg.share;
    else
      groups.push({
        share: seg.share,
        kind: seg.state,
        text:
          seg.state === 'done'
            ? DONE_LABEL
            : seg.state === 'current'
              ? CURRENT_LABEL[stage ?? seg.part]
              : TODO_LABEL[seg.part],
      });
  }
  let start = 0;
  let reach = -LABEL_GAP_PX;
  return groups.map((g, i) => {
    const from = start * BAR_PX;
    const room = g.share * BAR_PX;
    const need = g.text.length * CHAR_PX;
    start += g.share;
    const free = (at: number) => at >= reach + LABEL_GAP_PX;
    if (g.kind === 'current') {
      const alignEnd = from + need > BAR_PX;
      reach = alignEnd ? BAR_PX : from + need;
      return { share: g.share, text: g.text, current: true, alignEnd, inset: 0 };
    }
    // Where the label before it ends, it starts a little in from its edge.
    const inset = Math.max(0, reach + LABEL_GAP_PX - from);
    if (need + inset <= room) {
      reach = from + inset + need;
      return { share: g.share, text: g.text, current: false, alignEnd: false, inset };
    }
    // The last label may end at the bar's end, reaching back over the
    // segment before it, when that room is free.
    if (i === groups.length - 1 && free(BAR_PX - need)) {
      reach = BAR_PX;
      return { share: g.share, text: g.text, current: false, alignEnd: true, inset: 0 };
    }
    return { share: g.share, text: '', current: false, alignEnd: false, inset: 0 };
  });
}

// ---------- the popover's words ----------

/** Under the bar: the crates compiled so far (never a total, which is only
 * a guess), and what is happening now. */
export function buildDetail(status: UpdateStatus): {
  compiled: string | null;
  now: { text: string; mono: boolean } | null;
} {
  const stage = status.stage;
  const compiled =
    // An incremental build recompiles SpeedyF's own crate alone; "1 crate"
    // would say nothing, so the count shows once there is more than one.
    (stage === 'rust' || stage === 'bundle' || stage === 'copy') && status.crates > 1
      ? `${status.crates} crates`
      : null;
  let now: { text: string; mono: boolean } | null = null;
  switch (stage) {
    case 'check':
      now = { text: 'Checking GitHub', mono: false };
      break;
    case 'pull':
      now = {
        text: status.newCommits ? `Pulling ${commitCount(status.newCommits)}` : 'Pulling',
        mono: false,
      };
      break;
    case 'packages':
      now = { text: 'Installing packages', mono: false };
      break;
    case 'interface':
      now = { text: 'Building the interface', mono: false };
      break;
    case 'rust':
      now = status.currentCrate
        ? { text: status.currentCrate, mono: true }
        : { text: 'Starting the Rust compile', mono: false };
      break;
    case 'bundle':
      now = { text: 'Bundling the app', mono: false };
      break;
    case 'copy':
      now = { text: 'Getting the update ready', mono: false };
      break;
  }
  return { compiled, now };
}

/** How many commits the list shows before "and N more". */
export const COMMITS_SHOWN = 6;

/** The commits an update brings, as many as the list shows, and how many
 * more there are (counted against the whole count, not the list). */
export function commitList(status: UpdateStatus): { shown: UpdateCommit[]; more: number } {
  const all = status.commits ?? [];
  const total = Math.max(status.newCommits ?? 0, all.length);
  const shown = all.slice(0, COMMITS_SHOWN);
  return { shown, more: total - shown.length };
}

/** The available popover's line: how long it builds, by this machine's last
 * update or the guesses. */
export function availableLine(status: UpdateStatus): string {
  const est = stageEstimates(status);
  const total = ORDER.reduce((sum, s) => sum + est[s], 0);
  return `Builds in the background, usually ${minutes(total)}.`;
}

/** "built in 12:48", once a build has been timed. */
export function builtIn(status: UpdateStatus): string | null {
  return status.lastBuildSecs ? `built in ${clock(status.lastBuildSecs)}` : null;
}

export function readyLine(status: UpdateStatus): string {
  return (status.commits ?? []).length > 0
    ? 'SpeedyF will quit, ask about anything unsaved, then reopen with:'
    : 'SpeedyF will quit, ask about anything unsaved, then reopen with the new build.';
}

// ---------- the status bar item ----------

export interface StatusItem {
  label: string;
  /** A turning ring while it works; the accent dot when it waits on you. */
  mark: 'spinner' | 'dot' | null;
  warn: boolean;
}

/** The status bar's item, while there is something to deal with, or while
 * the popover is `open` on a job that has just ended. */
export function statusItem(
  status: UpdateStatus | null,
  now: number,
  open = false
): StatusItem | null {
  switch (status?.phase.kind) {
    case 'running': {
      const left = secondsLeft(status, now);
      return {
        label: left === null ? 'Updating' : `Updating - ${leftText(left).toLowerCase()}`,
        mark: 'spinner',
        warn: false,
      };
    }
    case 'available':
      return { label: 'Update available', mark: 'dot', warn: false };
    case 'ready':
      return { label: 'Restart to update', mark: 'dot', warn: false };
    case 'failed':
      return {
        label: failureOf(status).refused ? "Update didn't start" : 'Update failed',
        mark: 'dot',
        warn: true,
      };
    case 'upToDate':
      return open ? { label: 'Up to date', mark: null, warn: false } : null;
    case 'cancelled':
      return open ? { label: 'Update cancelled', mark: null, warn: false } : null;
    case 'idle':
      // Between Install and the job's first word.
      return open ? { label: 'Updating', mark: 'spinner', warn: false } : null;
    default:
      return null;
  }
}

/** What the reopened app says about the install that brought it here. */
export function resultNotice(result: InstallResult): { kind: 'status' | 'error'; text: string } {
  if (result.outcome === 'installed') {
    return { kind: 'status', text: `SpeedyF is updated to ${result.commit.slice(0, 7)}.` };
  }
  return { kind: 'error', text: result.message };
}

/** A failed job, as the popover tells it: its sentence, and the last lines
 * of the failed step's output when there are some. A job that stopped
 * before anything ran (uncommitted changes, no branch to follow) was
 * refused: there is no output to read, only something to fix. */
export function failureOf(status: UpdateStatus | null): {
  refused: boolean;
  text: string;
  tail: string[];
} {
  const phase = status?.phase;
  if (phase?.kind !== 'failed') return { refused: false, text: '', tail: [] };
  const split = phase.message.indexOf('\n\n');
  const text = split < 0 ? phase.message : phase.message.slice(0, split);
  const tail =
    split < 0
      ? []
      : phase.message
          .slice(split + 2)
          .split('\n')
          .map((l) => l.trimEnd())
          .filter((l) => l.trim() !== '')
          .slice(-3);
  return { refused: phase.step === null && tail.length === 0, text, tail };
}
