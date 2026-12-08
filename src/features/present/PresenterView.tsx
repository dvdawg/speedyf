/** The presenter's view: the slide showing, the next one, notes, and where
 * the talk stands - position, section, time. Sized from the slide's shape
 * (layout.ts), so any deck fills the screen without a gap. */
import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from 'solid-js';
import SlideImage, { devicePixelRatio } from './SlideImage';
import LinkLayer from './LinkLayer';
import Notes from './Notes';
import { fitBox, presenterLayout, type Box } from './layout';
import { preloadSlide, slideAspect, slideUrl } from './frame';
import { counter, endPageOf, isBackup, sectionAt, slideAt } from './deck';
import {
  deck,
  elapsedSeconds,
  goBackFromLink,
  goTo,
  present,
  presentNow,
  resetTimer,
  setGrid,
  setTalkLength,
  slideRef,
  stopPresenting,
  upcoming,
  swapDisplays,
  toggleTimer,
} from './presentStore';
import {
  IconClose,
  IconPause,
  IconPlay,
  IconRefresh,
  IconReturn,
  IconSwap,
} from '../../components/icons';

export function clockText(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${pad(m)}:${pad(s % 60)}`;
}

function wallClock(at: number): string {
  return new Date(at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

const STRIP_CELLS = 7;
const STRIP_GAP = 10;

export default function PresenterView(props: { width: number; height: number }) {
  const current = () => slideRef(present.page);
  const layout = () => presenterLayout(props.width, props.height, slideAspect(current()));
  const slide = () => slideAt(deck(), present.page);

  // The pages that come next, decoded at the current slide's size, so Next
  // swaps them in at once.
  createEffect(
    on(
      () => [present.page, layout().current] as const,
      ([page, box]) => {
        for (const p of upcoming(page)) {
          const ref = slideRef(p);
          if (ref) {
            const w = fitBox(box.w, box.h, slideAspect(ref)).w;
            preloadSlide(slideUrl(ref, w, devicePixelRatio()));
          }
        }
      }
    )
  );

  return (
    <div class="presenter">
      <CurrentSlide box={layout().current} />
      <Column box={layout().column} />
      <Status box={layout().status} slide={slide()} />
    </div>
  );
}

function CurrentSlide(props: { box: Box }) {
  const ref = () => slideRef(present.page);
  const fit = () => fitBox(props.box.w, props.box.h, slideAspect(ref()));
  return (
    <div
      class="presenter-current"
      style={{
        left: `${props.box.x + fit().x}px`,
        top: `${props.box.y + fit().y}px`,
        width: `${fit().w}px`,
        height: `${fit().h}px`,
      }}
    >
      <SlideImage slide={ref()} width={fit().w} height={fit().h} class="presenter-slide" />
      <Show when={ref()}>{(r) => <LinkLayer slide={r()} width={fit().w} />}</Show>
      <Show when={present.blank}>
        {(kind) => (
          <>
            <div class="presenter-blanked" classList={{ 'is-white': kind() === 'white' }} />
            <div class="presenter-notice">
              <i classList={{ 'is-white': kind() === 'white' }} />
              {present.audience !== null ? 'Projector' : 'Screen'} is {kind()}. Press{' '}
              {kind() === 'white' ? 'W' : 'B'} to show the slide.
            </div>
          </>
        )}
      </Show>
    </div>
  );
}

function Column(props: { box: Box }) {
  const nextPage = () => present.page + 1;
  const atEnd = () => {
    const d = deck();
    return present.page === endPageOf(d) && d.end < d.slides.length - 1;
  };
  const backupCount = () => deck().slides.length - 1 - deck().end;
  const nextRef = () => (atEnd() ? null : slideRef(nextPage()));
  const nextH = () =>
    Math.round(props.box.w / slideAspect(slideRef(nextPage()) ?? slideRef(present.page)));
  const fit = () => fitBox(props.box.w, nextH(), slideAspect(nextRef()));
  return (
    <div
      class="presenter-column"
      style={{
        left: `${props.box.x}px`,
        top: `${props.box.y}px`,
        width: `${props.box.w}px`,
        height: `${props.box.h}px`,
      }}
    >
      <div class="presenter-next" style={{ height: `${nextH()}px` }}>
        <Show
          when={nextRef()}
          fallback={
            <div class="presenter-endcard">
              <Show when={atEnd()} fallback={<b>End of slides</b>}>
                <b>End of talk</b>
                <span>
                  {present.held
                    ? 'Press Next again to continue'
                    : `${backupCount()} more ${backupCount() === 1 ? 'slide follows' : 'slides follow'}`}
                </span>
              </Show>
            </div>
          }
        >
          {(r) => (
            <div class="presenter-next-slide" style={{ left: `${fit().x}px`, top: `${fit().y}px` }}>
              <SlideImage slide={r()} width={fit().w} height={fit().h} class="presenter-slide" />
            </div>
          )}
        </Show>
      </div>
      <div class="presenter-label">Next</div>
      <Notes page={present.page} />
    </div>
  );
}

/** Height of everything in the status block below the strip, before it is
 * first measured: the progress line, counter and timer, and buttons. */
const STATUS_CHROME = 150;

function Status(props: { box: Box; slide: number }) {
  const d = () => deck();
  /** The strip gets what the rest of the block leaves it: a wide screen
   * would otherwise make its thumbnails tall enough to push the timer and
   * buttons off the bottom. */
  const [chrome, setChrome] = createSignal(STATUS_CHROME);
  let block: HTMLDivElement | undefined;
  onMount(() => {
    if (!block) return;
    const parts = ['.presenter-track', '.presenter-mid', '.presenter-actions']
      .map((sel) => block!.querySelector<HTMLElement>(sel))
      .filter((el): el is HTMLElement => el !== null);
    const measure = () => {
      let total = 0;
      for (const el of parts) {
        total += el.offsetHeight;
        if (el.classList.contains('presenter-track')) {
          const style = getComputedStyle(el);
          total += parseFloat(style.marginTop) + parseFloat(style.marginBottom);
        }
      }
      if (total > 0) setChrome(Math.ceil(total));
    };
    measure();
    const observer = new ResizeObserver(measure);
    for (const el of parts) observer.observe(el);
    onCleanup(() => observer.disconnect());
  });
  const section = () => sectionAt(d(), props.slide)?.title ?? '';
  const count = () => counter(d(), props.slide);
  const over = () => present.targetMin !== null && elapsedSeconds() > present.targetMin * 60;
  return (
    <div
      ref={block}
      class="presenter-status"
      style={{
        left: `${props.box.x}px`,
        top: `${props.box.y}px`,
        width: `${props.box.w}px`,
        height: `${props.box.h}px`,
      }}
    >
      <Strip width={props.box.w} maxHeight={props.box.h - chrome()} slide={props.slide} />
      <Track slide={props.slide} />
      <div class="presenter-mid">
        <div class="presenter-where">
          <span class="presenter-section">{section()}</span>
          <Show
            when={present.typed}
            fallback={
              <button
                type="button"
                class="presenter-count"
                onClick={() => setGrid(true)}
                title="All slides (G)"
              >
                {count().n} <span>/ {count().of}</span>
              </button>
            }
          >
            <span class="presenter-count is-typing">
              Go to {present.typed}
              <span>Return</span>
            </span>
          </Show>
        </div>
        <div class="presenter-when">
          <div class="presenter-time" classList={{ 'is-over': over() }}>
            <b>{clockText(elapsedSeconds())}</b> <TalkLength />
          </div>
          <div class="presenter-clock">{wallClock(presentNow())}</div>
        </div>
      </div>
      <div class="presenter-actions">
        <Show when={present.back.length > 0}>
          <button type="button" class="icon-btn" onClick={goBackFromLink} title="Back (Cmd+[)">
            <IconReturn />
            Back to {slideAt(d(), present.back[present.back.length - 1] ?? 0) + 1}
          </button>
          <span class="presenter-sep" />
        </Show>
        <button
          type="button"
          class="icon-btn"
          classList={{ 'is-active': present.pausedAt !== null }}
          onClick={toggleTimer}
          title="Pause timer (P)"
        >
          <Show when={present.pausedAt !== null} fallback={<IconPause />}>
            <IconPlay />
          </Show>
          {present.pausedAt !== null ? 'Resume' : 'Pause'}
        </button>
        <button type="button" class="icon-btn" onClick={resetTimer} title="Reset timer">
          <IconRefresh />
          Reset
        </button>
        <span class="presenter-sep" />
        <button
          type="button"
          class="icon-btn"
          onClick={() => void swapDisplays()}
          title={present.audience !== null ? 'Swap displays (X)' : 'Show the slides (X)'}
        >
          <IconSwap />
          {present.audience !== null ? 'Swap displays' : 'Show slides'}
        </button>
        <button
          type="button"
          class="icon-btn"
          onClick={() => void stopPresenting()}
          title="End (Esc)"
        >
          <IconClose />
          End
        </button>
      </div>
    </div>
  );
}

/** "/ 15:00" after the timer; click to set the talk's length, in minutes. */
function TalkLength() {
  const [editing, setEditing] = createSignal(false);
  let input: HTMLInputElement | undefined;
  let cancelled = false;
  const commit = () => {
    if (cancelled) {
      cancelled = false;
      setEditing(false);
      return;
    }
    const raw = input?.value.trim() ?? '';
    setTalkLength(raw === '' ? null : Number(raw));
    setEditing(false);
  };
  return (
    <Show
      when={editing()}
      fallback={
        <button
          type="button"
          class="presenter-length"
          classList={{ 'is-unset': present.targetMin === null }}
          onClick={() => {
            setEditing(true);
            queueMicrotask(() => input?.select());
          }}
          title="Set the talk's length"
        >
          {present.targetMin !== null ? `/ ${clockText(present.targetMin * 60)}` : 'Set length'}
        </button>
      }
    >
      <span class="presenter-length-edit">
        /
        <input
          ref={input}
          type="text"
          inputmode="numeric"
          maxlength="3"
          value={present.targetMin ?? ''}
          placeholder="15"
          aria-label="Talk length in minutes"
          onInput={(e) => {
            const digits = e.currentTarget.value.replace(/\D/g, '');
            if (digits !== e.currentTarget.value) e.currentTarget.value = digits;
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur();
            else if (e.key === 'Escape') {
              cancelled = true;
              e.currentTarget.blur();
            }
            e.stopPropagation();
          }}
          onBlur={commit}
        />
        <span>min</span>
      </span>
    </Show>
  );
}

/** The slides around this one; click to go. A hairline marks the talk's end. */
/** The line of slide numbers under the strip's thumbnails. */
const STRIP_LABEL = 20;
/** Thumbnails smaller than this are not worth showing at all. */
const STRIP_MIN = 24;

function Strip(props: { width: number; maxHeight: number; slide: number }) {
  const cellW = () => (props.width - (STRIP_CELLS - 1) * STRIP_GAP) / STRIP_CELLS;
  const aspect = () => slideAspect(slideRef(present.page));
  const cellH = () =>
    Math.max(
      STRIP_MIN,
      Math.min(Math.round(cellW() / aspect()), Math.floor(props.maxHeight - STRIP_LABEL))
    );
  const cells = () => {
    const first = props.slide - Math.floor(STRIP_CELLS / 2);
    return Array.from({ length: STRIP_CELLS }, (_, i) => first + i);
  };
  return (
    <div class="presenter-strip" style={{ height: `${cellH() + STRIP_LABEL}px` }}>
      <For each={cells()}>
        {(s) => {
          const info = () => deck().slides[s];
          const page = () => (s === props.slide ? present.page : (info()?.last ?? -1));
          const ref = () => (info() ? slideRef(page()) : null);
          const fit = () => fitBox(cellW(), cellH(), slideAspect(ref()));
          return (
            <>
              <Show
                when={
                  s === deck().end + 1 &&
                  s < deck().slides.length &&
                  s > props.slide - Math.floor(STRIP_CELLS / 2)
                }
              >
                <span class="presenter-strip-end" title="End of talk" />
              </Show>
              <Show when={ref()} fallback={<span class="presenter-strip-cell is-empty" />}>
                {(r) => (
                  <button
                    type="button"
                    class="presenter-strip-cell"
                    classList={{
                      'is-current': s === props.slide,
                      'is-backup': isBackup(deck(), s),
                    }}
                    onClick={() => goTo(info()!.first)}
                    title={`Slide ${s + 1}`}
                  >
                    <span class="presenter-strip-thumb" style={{ height: `${cellH()}px` }}>
                      <span
                        class="presenter-strip-fit"
                        style={{ left: `${fit().x}px`, top: `${fit().y}px` }}
                      >
                        <SlideImage
                          slide={r()}
                          width={fit().w}
                          height={fit().h}
                          class="presenter-slide"
                        />
                      </span>
                    </span>
                    <span class="presenter-strip-n">{s + 1}</span>
                  </button>
                )}
              </Show>
            </>
          );
        }}
      </For>
    </div>
  );
}

/** One tick per slide; the backups, after a gap, fainter. */
function Track(props: { slide: number }) {
  const ticks = () => deck().slides.map((_, i) => i);
  return (
    <div class="presenter-track" aria-hidden="true">
      <For each={ticks()}>
        {(i) => (
          <>
            <Show when={i === deck().end + 1}>
              <i class="is-gap" />
            </Show>
            <i
              classList={{
                'is-done': i < props.slide,
                'is-current': i === props.slide,
                'is-backup': isBackup(deck(), i),
              }}
            />
          </>
        )}
      </For>
    </div>
  );
}
