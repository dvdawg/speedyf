/** Install Update's panel: the steps of the app-wide job as they happen, its
 * output on request, and what to do once it ends. Hiding it never stops
 * the job; the status bar keeps saying where it stands. */
import { createEffect, createSignal, For, Match, onCleanup, Show, Switch } from 'solid-js';
import Sheet from '../../components/Sheet';
import { IconCheck, IconClose } from '../../components/icons';
import { flashStatus } from '../../stores/statusMessage';
import {
  cancelUpdate,
  closeUpdatePanel,
  installUpdate,
  restartToUpdate,
  updateState,
} from './updateStore';
import { buildEstimate, settingText, stepRows, type StepRow } from './updateText';
import './update.css';

const HEADINGS = {
  idle: 'Updating SpeedyF',
  available: 'Update available',
  running: 'Updating SpeedyF',
  ready: 'Update ready',
  failed: 'Update failed',
  upToDate: 'SpeedyF is up to date',
  cancelled: 'Update cancelled',
} as const;

function Marker(props: { row: StepRow }) {
  return (
    <span class="update-marker" data-state={props.row.state} aria-hidden="true">
      <Switch fallback={<span class="update-dot" />}>
        <Match when={props.row.state === 'done'}>
          <IconCheck />
        </Match>
        <Match when={props.row.state === 'failed'}>
          <IconClose />
        </Match>
      </Switch>
    </span>
  );
}

export default function UpdatePanel() {
  const [showLog, setShowLog] = createSignal(false);
  const kind = () => updateState.status?.phase.kind ?? 'idle';
  // The clock the running step counts up by, ticking only while one runs.
  const [now, setNow] = createSignal(Date.now());
  createEffect(() => {
    if (kind() !== 'running') return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    onCleanup(() => clearInterval(timer));
  });
  const rows = () => (updateState.status ? stepRows(updateState.status, now()) : []);
  /** A failure's message: its sentence, then the failed step's last lines. */
  const failure = () => {
    const phase = updateState.status?.phase;
    if (phase?.kind !== 'failed') return null;
    const split = phase.message.indexOf('\n\n');
    return split < 0
      ? { text: phase.message, tail: '' }
      : { text: phase.message.slice(0, split), tail: phase.message.slice(split + 2) };
  };

  let logBox: HTMLPreElement | undefined;
  // Follow the newest line while the log is open.
  createEffect(() => {
    const lines = updateState.log.length;
    if (showLog() && logBox && lines >= 0) logBox.scrollTop = logBox.scrollHeight;
  });

  const copyLog = () => {
    navigator.clipboard
      .writeText(updateState.log.join('\n'))
      .then(() => flashStatus('Copied the update log'))
      .catch(() => flashStatus('Could not copy the update log'));
  };

  const logToggle = () => (
    <Show when={updateState.log.length > 0}>
      <button
        type="button"
        class="secondary-btn update-log-toggle"
        onClick={() => setShowLog((v) => !v)}
      >
        {showLog() ? 'Hide Log' : 'Show Log'}
      </button>
    </Show>
  );

  return (
    <Sheet label="Install Update" class="update-panel" onCancel={() => closeUpdatePanel()}>
      <h2>{HEADINGS[kind()]}</h2>

      <Show when={rows().length > 0}>
        <ol class="update-steps">
          <For each={rows()}>
            {(row) => (
              <li data-state={row.state}>
                <Marker row={row} />
                <span>{row.label}</span>
                <Show when={row.timing}>
                  <span class="update-timing">{row.timing}</span>
                </Show>
              </li>
            )}
          </For>
        </ol>
      </Show>

      <Switch>
        <Match when={kind() === 'idle'}>
          <p class="update-hint">Starting...</p>
        </Match>
        <Match when={kind() === 'available'}>
          <p class="update-hint">
            {settingText(updateState.status)} {buildEstimate(updateState.status) ?? ''} You can keep
            working while it builds.
          </p>
        </Match>
        <Match when={kind() === 'running'}>
          <p class="update-hint">
            You can keep working. Hide this and the status bar says when the update is ready.
          </p>
        </Match>
        <Match when={kind() === 'ready'}>
          <p class="update-hint">
            The update is built. SpeedyF will quit, asking about anything unsaved, then install it
            and reopen.
          </p>
        </Match>
        <Match when={failure()}>
          {(f) => (
            <>
              <p class="update-error" role="alert">
                {f().text}
              </p>
              <Show when={f().tail && !showLog()}>
                <pre class="update-log update-tail">{f().tail}</pre>
              </Show>
            </>
          )}
        </Match>
        <Match when={kind() === 'upToDate'}>
          <p class="update-hint">
            There is nothing new on GitHub, and this copy was built from the latest code.
          </p>
        </Match>
        <Match when={kind() === 'cancelled'}>
          <p class="update-hint">Nothing was installed. Anything already pulled stays pulled.</p>
        </Match>
      </Switch>

      <Show when={showLog()}>
        <pre class="update-log" ref={logBox}>
          {updateState.log.join('\n')}
        </pre>
      </Show>

      <div class="modal-actions">
        <Switch>
          <Match when={kind() === 'running' || kind() === 'idle'}>
            {logToggle()}
            <button type="button" class="secondary-btn" onClick={() => cancelUpdate()}>
              Cancel
            </button>
            <button type="button" class="primary-btn" onClick={() => closeUpdatePanel()}>
              Hide
            </button>
          </Match>
          <Match when={kind() === 'available'}>
            <button type="button" class="secondary-btn" onClick={() => closeUpdatePanel()}>
              Later
            </button>
            <button type="button" class="primary-btn" onClick={() => installUpdate()}>
              Install Update
            </button>
          </Match>
          <Match when={kind() === 'ready'}>
            {logToggle()}
            <button type="button" class="secondary-btn" onClick={() => closeUpdatePanel()}>
              Later
            </button>
            <button type="button" class="primary-btn" onClick={() => restartToUpdate()}>
              Restart to Update
            </button>
          </Match>
          <Match when={kind() === 'failed'}>
            {logToggle()}
            <Show when={updateState.log.length > 0}>
              <button type="button" class="secondary-btn" onClick={copyLog}>
                Copy Log
              </button>
            </Show>
            <button type="button" class="primary-btn" onClick={() => closeUpdatePanel()}>
              Close
            </button>
          </Match>
          <Match when={true}>
            <button type="button" class="primary-btn" onClick={() => closeUpdatePanel()}>
              OK
            </button>
          </Match>
        </Switch>
      </div>
    </Sheet>
  );
}
