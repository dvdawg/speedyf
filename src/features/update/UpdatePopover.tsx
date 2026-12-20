/** The popover over the status bar's update item: what an update brings
 * before it is installed and once it is built, and while it builds, the
 * time left, a bar of its stages and what it is doing now. */
import { createEffect, createSignal, For, Match, Show, Switch } from 'solid-js';
import {
  cancelUpdate,
  closeUpdatePanel,
  restartToUpdate,
  startUpdate,
  updateState,
} from './updateStore';
import { flashStatus } from '../../stores/statusMessage';
import {
  availableLine,
  buildDetail,
  builtIn,
  commitCount,
  commitList,
  doneAround,
  failureOf,
  leftText,
  readyLine,
  runningLong,
  secondsLeft,
  segmentLabels,
  segments,
} from './updateText';
import type { UpdateStatus } from '../../lib/transport/update';

function CommitList(props: { status: UpdateStatus }) {
  const list = () => commitList(props.status);
  return (
    <Show when={list().shown.length > 0}>
      <ul class="update-commits">
        <For each={list().shown}>
          {(c) => (
            <li>
              <code>{c.hash}</code>
              <span title={c.subject}>{c.subject}</span>
            </li>
          )}
        </For>
        <Show when={list().more > 0}>
          <li class="update-commits-more">and {list().more} more</li>
        </Show>
      </ul>
    </Show>
  );
}

/** The build's stages as one bar, each sized by what it took last time,
 * with their names under it. */
function StageBar(props: { status: UpdateStatus; now: number }) {
  const segs = () => segments(props.status, props.now);
  const labels = () => segmentLabels(segs(), props.status.stage);
  return (
    <>
      <div class="update-seg" aria-hidden="true">
        <For each={segs()}>
          {(s) => (
            <i
              data-state={s.state}
              style={{ 'flex-grow': s.share, '--fill': `${Math.round(s.fill * 100)}%` }}
            />
          )}
        </For>
      </div>
      <div class="update-seg-labels" aria-hidden="true">
        <For each={labels()}>
          {(l) => (
            <span
              classList={{ 'is-current': l.current, 'is-end': l.alignEnd }}
              style={{ 'flex-grow': l.share, 'padding-left': `${l.inset}px` }}
            >
              {l.text}
            </span>
          )}
        </For>
      </div>
    </>
  );
}

export default function UpdatePopover(props: { now: number }) {
  const status = () => updateState.status;
  const kind = () => status()?.phase.kind ?? 'idle';
  const [showLog, setShowLog] = createSignal(false);
  const left = () => {
    const s = status();
    return s ? secondsLeft(s, props.now) : null;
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

  const logLink = () => (
    <Show when={updateState.log.length > 0} fallback={<span />}>
      <button type="button" class="update-link" onClick={() => setShowLog((v) => !v)}>
        {showLog() ? 'Hide log' : 'Show log'}
      </button>
    </Show>
  );

  return (
    <div class="update-pop" role="dialog" aria-label="Update">
      <Switch>
        <Match when={kind() === 'available' && status()}>
          {(s) => (
            <>
              <div class="update-pop-head">
                <span>Update available</span>
                <Show when={s().newCommits}>{(n) => <small>{commitCount(n())}</small>}</Show>
              </div>
              <p class="update-pop-line">{availableLine(s())}</p>
              <CommitList status={s()} />
              <div class="update-pop-actions">
                <span />
                <span class="update-pop-buttons">
                  <button type="button" class="update-quiet-btn" onClick={() => closeUpdatePanel()}>
                    Later
                  </button>
                  <button type="button" class="primary-btn" onClick={() => startUpdate()}>
                    Install
                  </button>
                </span>
              </div>
            </>
          )}
        </Match>
        <Match when={kind() === 'running' && status()}>
          {(s) => (
            <>
              <div class="update-pop-head">
                <span class="update-pop-big">
                  {left() === null ? 'Updating' : leftText(left()!)}
                </span>
                <Show
                  when={left() !== null}
                  fallback={
                    <Show when={runningLong(s(), props.now)}>
                      <small>longer than last time</small>
                    </Show>
                  }
                >
                  <small>{doneAround(props.now, left()!)}</small>
                </Show>
              </div>
              <StageBar status={s()} now={props.now} />
              <hr class="update-pop-rule" />
              <dl class="update-pop-detail">
                <Show when={buildDetail(s()).compiled}>
                  {(compiled) => (
                    <>
                      <dt>Compiled</dt>
                      <dd>{compiled()}</dd>
                    </>
                  )}
                </Show>
                <Show when={buildDetail(s()).now}>
                  {(now) => (
                    <>
                      <dt>Now</dt>
                      <dd classList={{ 'is-mono': now().mono }} title={now().text}>
                        {now().text}
                      </dd>
                    </>
                  )}
                </Show>
              </dl>
              <Show when={showLog()}>
                <pre class="update-log" ref={logBox}>
                  {updateState.log.join('\n')}
                </pre>
              </Show>
              <div class="update-pop-actions">
                {logLink()}
                <button type="button" class="update-quiet-btn" onClick={() => cancelUpdate()}>
                  Cancel
                </button>
              </div>
            </>
          )}
        </Match>
        <Match when={kind() === 'ready' && status()}>
          {(s) => (
            <>
              <div class="update-pop-head">
                <span>Update ready</span>
                <Show when={builtIn(s())}>{(text) => <small>{text()}</small>}</Show>
              </div>
              <p class="update-pop-line">{readyLine(s())}</p>
              <CommitList status={s()} />
              <Show when={showLog()}>
                <pre class="update-log" ref={logBox}>
                  {updateState.log.join('\n')}
                </pre>
              </Show>
              <div class="update-pop-actions">
                {logLink()}
                <span class="update-pop-buttons">
                  <button type="button" class="update-quiet-btn" onClick={() => closeUpdatePanel()}>
                    Later
                  </button>
                  <button type="button" class="primary-btn" onClick={() => restartToUpdate()}>
                    Restart
                  </button>
                </span>
              </div>
            </>
          )}
        </Match>
        <Match when={kind() === 'failed'}>
          <div class="update-pop-head">
            <span>
              {failureOf(status()).refused ? "Couldn't start the update" : 'Update failed'}
            </span>
          </div>
          <p class="update-pop-line" role="alert">
            {failureOf(status()).text}
          </p>
          <Show when={failureOf(status()).tail.length > 0 && !showLog()}>
            <div class="update-tail">
              <For each={failureOf(status()).tail}>
                {(line) => (
                  <div classList={{ 'is-error': /^error\b/i.test(line.trim()) }}>{line}</div>
                )}
              </For>
            </div>
          </Show>
          <Show when={showLog()}>
            <pre class="update-log" ref={logBox}>
              {updateState.log.join('\n')}
            </pre>
          </Show>
          <div class="update-pop-actions">
            <Show when={updateState.log.length > 0} fallback={<span />}>
              <span class="update-pop-buttons">
                <button type="button" class="update-link" onClick={() => setShowLog((v) => !v)}>
                  {showLog() ? 'Hide log' : 'Show full log'}
                </button>
                <Show when={showLog()}>
                  <button type="button" class="update-link" onClick={copyLog}>
                    Copy log
                  </button>
                </Show>
              </span>
            </Show>
            <span class="update-pop-buttons">
              <button type="button" class="update-quiet-btn" onClick={() => closeUpdatePanel()}>
                Close
              </button>
              <button type="button" class="secondary-btn" onClick={() => startUpdate()}>
                Try Again
              </button>
            </span>
          </div>
        </Match>
        <Match when={true}>
          <div class="update-pop-head">
            <span>
              {kind() === 'upToDate'
                ? 'SpeedyF is up to date'
                : kind() === 'cancelled'
                  ? 'Update cancelled'
                  : 'Updating SpeedyF'}
            </span>
          </div>
          <p class="update-pop-line">
            {kind() === 'upToDate'
              ? 'There is nothing new on GitHub, and this copy was built from the latest code.'
              : kind() === 'cancelled'
                ? 'Nothing was installed. Anything already pulled stays pulled.'
                : 'Starting...'}
          </p>
          <Show when={kind() === 'upToDate' || kind() === 'cancelled'}>
            <div class="update-pop-actions">
              <span />
              <button type="button" class="primary-btn" onClick={() => closeUpdatePanel()}>
                OK
              </button>
            </div>
          </Show>
        </Match>
      </Switch>
    </div>
  );
}
