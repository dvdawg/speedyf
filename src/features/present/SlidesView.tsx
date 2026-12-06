/** The slides themselves, full screen in this window: with one display, or
 * when the presenter switches to them. A click moves on; controls show
 * while the mouse moves and fade after two seconds, taking the cursor with
 * them. */
import { createEffect, createSignal, on, onCleanup, Show } from 'solid-js';
import Stage from './Stage';
import LinkLayer from './LinkLayer';
import { devicePixelRatio } from './SlideImage';
import { fitBox } from './layout';
import { preloadSlide, slideAspect, slideUrl } from './frame';
import { counter, slideAt } from './deck';
import {
  deck,
  elapsedSeconds,
  next,
  present,
  previous,
  setGrid,
  slideRef,
  stopPresenting,
  swapDisplays,
  upcoming,
} from './presentStore';
import { clockText } from './PresenterView';
import { IconChevronLeft, IconChevronRight, IconClose, IconPresent } from '../../components/icons';

const IDLE_MS = 2000;

export default function SlidesView(props: { width: number; height: number }) {
  const [idle, setIdle] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const wake = () => {
    setIdle(false);
    clearTimeout(timer);
    timer = setTimeout(() => setIdle(true), IDLE_MS);
  };
  wake();
  onCleanup(() => clearTimeout(timer));

  // The pages that come next, decoded at this screen's size before they are
  // asked for.
  createEffect(
    on(
      () => [present.page, props.width, props.height] as const,
      ([page, w, h]) => {
        for (const p of upcoming(page)) {
          const ref = slideRef(p);
          if (ref)
            preloadSlide(slideUrl(ref, fitBox(w, h, slideAspect(ref)).w, devicePixelRatio()));
        }
      }
    )
  );

  const count = () => counter(deck(), slideAt(deck(), present.page));

  return (
    <div
      class="present-slides"
      classList={{ 'is-idle': idle() }}
      onPointerMove={wake}
      onPointerDown={(e) => {
        if (e.button !== 0 || (e.target as HTMLElement).closest('.present-hud')) return;
        next();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        previous();
      }}
    >
      <Stage
        slide={slideRef(present.page)}
        blank={present.blank}
        width={props.width}
        height={props.height}
        overlay={(box) => (
          <Show when={slideRef(present.page)}>
            {(r) => <LinkLayer slide={r()} width={box.w} />}
          </Show>
        )}
      />
      <div class="present-hud" classList={{ 'is-hidden': idle() }}>
        <button type="button" class="icon-btn" onClick={previous} aria-label="Previous slide">
          <IconChevronLeft />
        </button>
        <button
          type="button"
          class="icon-btn present-hud-count"
          onClick={() => setGrid(true)}
          title="All slides (G)"
        >
          {present.typed ? `Go to ${present.typed}` : `${count().n} / ${count().of}`}
        </button>
        <button type="button" class="icon-btn" onClick={next} aria-label="Next slide">
          <IconChevronRight />
        </button>
        <span class="present-hud-sep" />
        <span class="present-hud-time">{clockText(elapsedSeconds())}</span>
        <span class="present-hud-sep" />
        <button
          type="button"
          class="icon-btn"
          onClick={() => void swapDisplays()}
          title="Presenter view (X)"
        >
          <IconPresent />
          Presenter view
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
