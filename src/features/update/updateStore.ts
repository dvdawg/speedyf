/** This window's view of the app-wide update job (`update.ts`): its status
 * and output, followed through events, and whether this window shows the
 * panel. Every window keeps one; the job itself lives in Rust. */
import { createStore } from 'solid-js/store';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { updateApi, type UpdateStatus } from '../../lib/transport/update';
import { showError } from '../../stores/modalStore';
import { settings } from '../../stores/settings';
import { flashStatus } from '../../stores/statusMessage';
import { availableNotice, resultNotice } from './updateText';

/** As many lines as the job keeps. */
const LOG_LINES = 4000;

interface UpdateState {
  status: UpdateStatus | null;
  log: string[];
  panelOpen: boolean;
}

const [updateState, setUpdateState] = createStore<UpdateState>({
  status: null,
  log: [],
  panelOpen: false,
});

export { updateState };

function keep(log: string[]): string[] {
  return log.length > LOG_LINES ? log.slice(log.length - LOG_LINES) : log;
}

/** Says how the install that reopened the app went, if there is word of it
 * and no window has said it yet. */
async function reportResult(): Promise<void> {
  const result = await updateApi.takeResult();
  if (!result) return;
  const notice = resultNotice(result);
  if (notice.kind === 'status') flashStatus(notice.text, { ms: 8_000 });
  else showError(notice.text);
}

/** A new status. When the automatic check has just found an update, the
 * status bar says so for a while; the "Update available" entry stays. */
function receive(status: UpdateStatus): void {
  const before = updateState.status?.phase;
  setUpdateState('status', status);
  const { phase } = status;
  if (
    phase.kind === 'available' &&
    (before?.kind !== 'available' || before.newCommits !== phase.newCommits)
  ) {
    flashStatus(availableNotice(phase.newCommits), { ms: 8_000 });
  }
}

/** The Settings page's "Check for updates automatically": the check runs in
 * Rust, for every window at once. Off unless the user turned it on. */
export function setAutoCheck(enabled: boolean): void {
  void updateApi.setAuto(enabled).catch(() => undefined);
}

/** Follows the job from now on, and says how the install that reopened the
 * app went: now, if the installer has already written it, or when it does
 * (it writes it only after this build's first window has painted).
 * Resolves to a function that stops following. Quiet outside a webview. */
export async function initUpdates(): Promise<() => void> {
  const stops: UnlistenFn[] = [];
  // Kept one by one: if one listener fails to register, the others that did
  // must still be stoppable.
  const follow = (registering: Promise<UnlistenFn>) =>
    registering.then((stop) => void stops.push(stop));
  try {
    const registered = await Promise.allSettled([
      follow(updateApi.onChanged(receive)),
      follow(updateApi.onLog((lines) => setUpdateState('log', (log) => keep([...log, ...lines])))),
      follow(updateApi.onResult(() => void reportResult().catch(() => undefined))),
    ]);
    const failed = registered.find((r) => r.status === 'rejected');
    if (failed) throw failed.reason;
    const snapshot = await updateApi.snapshot();
    setUpdateState({ status: snapshot.status, log: snapshot.log });
    setAutoCheck(settings.autoCheckUpdates);
    await reportResult();
  } catch {
    // No Rust to ask (the unit tests): nothing to follow.
  }
  return () => stops.forEach((stop) => stop());
}

/** The menu command: show the popover, and start an update unless one is
 * running or built already, or the automatic check found one (then the
 * popover lists it and its Install starts it). */
export function installUpdate(): void {
  setUpdateState('panelOpen', true);
  const kind = updateState.status?.phase.kind;
  if (kind === 'running' || kind === 'ready' || kind === 'available') return;
  startUpdate();
}

/** Starts an update, whatever the check found. */
export function startUpdate(): void {
  setUpdateState('panelOpen', true);
  setUpdateState('log', []);
  updateApi
    .start()
    .then((status) => setUpdateState('status', status))
    .catch((err: unknown) => {
      setUpdateState('panelOpen', false);
      showError(`Couldn't start the update: ${String(err)}`);
    });
}

/** Shows the update: the popover over the status bar item, or for a failed
 * job the sheet with its error and log. */
export function openUpdatePanel(): void {
  setUpdateState('panelOpen', true);
}

/** The status bar item's click: the popover opens and closes on it. */
export function toggleUpdatePanel(): void {
  if (updateState.panelOpen) closeUpdatePanel();
  else openUpdatePanel();
}

/** Whether the failure sheet is up. Only a failure is modal: the popover
 * leaves the window working, the keyboard included. */
export function updateSheetOpen(): boolean {
  return updateState.panelOpen && updateState.status?.phase.kind === 'failed';
}

/** Hide, Later, Close, OK. A finished job (up to date, failed, cancelled)
 * has been seen now, so it stops showing in the status bar. */
export function closeUpdatePanel(): void {
  setUpdateState('panelOpen', false);
  const kind = updateState.status?.phase.kind;
  if (kind === 'failed' || kind === 'upToDate' || kind === 'cancelled') {
    void updateApi.dismiss().catch(() => undefined);
  }
}

export function cancelUpdate(): void {
  void updateApi.cancel().catch(() => undefined);
}

/** Quits through every unsaved-changes prompt; the build installs as the
 * app exits and the new one opens. */
export function restartToUpdate(): void {
  setUpdateState('panelOpen', false);
  updateApi.restart().catch((err: unknown) => showError(String(err)));
}
