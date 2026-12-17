/** A failed update's sheet: what went wrong, the failed step's last lines,
 * and the whole log to read or copy. The one modal part of Install Update;
 * everything else is the popover over the status bar (UpdatePopover.tsx). */
import { createEffect, createSignal, Show } from 'solid-js';
import Sheet from '../../components/Sheet';
import { flashStatus } from '../../stores/statusMessage';
import { closeUpdatePanel, updateState } from './updateStore';
import './update.css';

export default function UpdateFailure() {
  const [showLog, setShowLog] = createSignal(false);
  /** A failure's message: its sentence, then the failed step's last lines. */
  const failure = () => {
    const phase = updateState.status?.phase;
    if (phase?.kind !== 'failed') return { text: '', tail: '' };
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

  return (
    <Sheet label="Update failed" class="update-panel" onCancel={() => closeUpdatePanel()}>
      <h2>Update failed</h2>
      <p class="update-error" role="alert">
        {failure().text}
      </p>
      <Show when={failure().tail && !showLog()}>
        <pre class="update-log update-tail">{failure().tail}</pre>
      </Show>
      <Show when={showLog()}>
        <pre class="update-log" ref={logBox}>
          {updateState.log.join('\n')}
        </pre>
      </Show>
      <div class="modal-actions">
        <Show when={updateState.log.length > 0}>
          <button
            type="button"
            class="secondary-btn update-log-toggle"
            onClick={() => setShowLog((v) => !v)}
          >
            {showLog() ? 'Hide Log' : 'Show Log'}
          </button>
          <button type="button" class="secondary-btn" onClick={copyLog}>
            Copy Log
          </button>
        </Show>
        <button type="button" class="primary-btn" onClick={() => closeUpdatePanel()}>
          Close
        </button>
      </div>
    </Sheet>
  );
}
