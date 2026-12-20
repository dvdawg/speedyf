/** Typed transport to Install Update (`src-tauri/src/update/`): one app-wide
 * job that pulls this app's checkout, rebuilds it, and installs the build
 * after a restart. Every window follows it through `update:changed` and
 * `update:log`. */
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type UpdateStep = 'check' | 'pull' | 'packages' | 'build' | 'stage';

export type UpdatePhase =
  | { kind: 'idle' }
  /** The automatic check found commits on GitHub; nothing is pulled yet. */
  | { kind: 'available'; newCommits: number }
  | { kind: 'running'; step: UpdateStep }
  | { kind: 'upToDate' }
  | { kind: 'ready'; commit: string }
  /** `step` is null when it stopped before the first step (a refusal). */
  | { kind: 'failed'; step: UpdateStep | null; message: string }
  | { kind: 'cancelled' };

/** The stages an update's time is counted in: the steps, with the build
 * split into the interface (Vite), the Rust compile and the bundle. */
export type UpdateStage = 'check' | 'pull' | 'packages' | 'interface' | 'rust' | 'bundle' | 'copy';

/** Seconds per stage. */
export type StageSecs = Partial<Record<UpdateStage, number>>;

export interface UpdateCommit {
  /** Short hash. */
  hash: string;
  subject: string;
}

export interface UpdateStatus {
  supported: boolean;
  unsupportedReason: string | null;
  phase: UpdatePhase;
  /** Commits GitHub had that the checkout didn't, once checked. */
  newCommits: number | null;
  pulled: boolean;
  /** What those commits are, newest first, at most 50. */
  commits: UpdateCommit[];
  /** The stage under way while a job runs. */
  stage: UpdateStage | null;
  /** When that stage began, in ms since the epoch. */
  stageStartedAt: number | null;
  /** What this job's finished stages took. */
  stageSecs: StageSecs;
  /** Crates the Rust compile has built so far, and the one it is on. */
  crates: number;
  currentCrate: string | null;
  /** What the last finished update took per stage, and the crates it
   * compiled: this one's estimate. Empty until one has finished. */
  lastStageSecs: StageSecs;
  lastCrates: number | null;
  /** How long the last finished build took on this machine, in seconds. */
  lastBuildSecs: number | null;
}

export interface UpdateSnapshot {
  status: UpdateStatus;
  log: string[];
}

export interface InstallResult {
  outcome: 'installed' | 'rolledBack' | 'failed';
  commit: string;
  message: string;
}

export const updateApi = {
  snapshot: (): Promise<UpdateSnapshot> => invoke('update_status'),
  /** Starts an update, or answers with the one running or ready. */
  start: (): Promise<UpdateStatus> => invoke('update_start'),
  cancel: (): Promise<void> => invoke('update_cancel'),
  /** Clears a finished job (up to date, failed, cancelled). */
  dismiss: (): Promise<void> => invoke('update_dismiss'),
  /** Quits through every unsaved-changes prompt and installs on the way out. */
  restart: (): Promise<void> => invoke('update_restart'),
  /** How the last install went, once. */
  takeResult: (): Promise<InstallResult | null> => invoke('update_take_result'),
  /** Turns the automatic check (a quiet fetch every few hours) on or off. */
  setAuto: (enabled: boolean): Promise<void> => invoke('update_set_auto', { enabled }),
  onChanged: (cb: (status: UpdateStatus) => void): Promise<UnlistenFn> =>
    listen<UpdateStatus>('update:changed', (e) => cb(e.payload)),
  onLog: (cb: (lines: string[]) => void): Promise<UnlistenFn> =>
    listen<{ lines: string[] }>('update:log', (e) => cb(e.payload.lines)),
  /** The installer has said how the install that opened this launch went:
   * `takeResult` has it now. */
  onResult: (cb: () => void): Promise<UnlistenFn> => listen('update:result', () => cb()),
};
