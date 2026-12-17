/** Install Update in the status bar: an item while there is something to
 * deal with (a ring and the time left while it builds, the accent dot when
 * it waits on you), and the popover above it. The popover is not modal:
 * clicking away or Escape closes it and the job carries on. A failed job
 * opens the sheet instead (UpdateFailure.tsx), since it has a log to read. */
import { createEffect, createSignal, onCleanup, Show } from 'solid-js';
import UpdatePopover from './UpdatePopover';
import { closeUpdatePanel, openUpdatePanel, toggleUpdatePanel, updateState } from './updateStore';
import { statusItem } from './updateText';
import './update.css';

export default function UpdateItem() {
  const kind = () => updateState.status?.phase.kind;
  // The clock the time left counts down by, ticking only while a job runs.
  const [now, setNow] = createSignal(Date.now());
  createEffect(() => {
    if (kind() !== 'running') return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    onCleanup(() => clearInterval(timer));
  });
  const item = () => statusItem(updateState.status, now(), updateState.panelOpen);
  const popoverOpen = () => updateState.panelOpen && kind() !== 'failed';

  let wrap: HTMLDivElement | undefined;
  createEffect(() => {
    if (!popoverOpen()) return;
    const outside = (e: PointerEvent) => {
      if (wrap && e.target instanceof Node && !wrap.contains(e.target)) closeUpdatePanel();
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeUpdatePanel();
    };
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('keydown', escape);
    onCleanup(() => {
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('keydown', escape);
    });
  });

  return (
    <Show when={item()}>
      {(it) => (
        <div class="sb-update-wrap" ref={wrap}>
          <button
            type="button"
            class="sb-update"
            classList={{ 'sb-warn': it().warn }}
            aria-haspopup="dialog"
            aria-expanded={updateState.panelOpen}
            title={kind() === 'failed' ? 'Show what went wrong' : 'Show the update'}
            onClick={() => (kind() === 'failed' ? openUpdatePanel() : toggleUpdatePanel())}
          >
            <Show when={it().mark === 'spinner'}>
              <span class="update-ring" aria-hidden="true" />
            </Show>
            <Show when={it().mark === 'dot'}>
              <span class="update-dot" aria-hidden="true" />
            </Show>
            {it().label}
          </button>
          <Show when={popoverOpen()}>
            <UpdatePopover now={now()} />
          </Show>
        </div>
      )}
    </Show>
  );
}
