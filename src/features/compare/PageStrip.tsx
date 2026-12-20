/** Lines cut from a page of either version, at the page's own size, with the
 * words that differ marked. */
import { createEffect, createMemo, createSignal, For, on, Show } from 'solid-js';
import { RENDER_RETRIES, renderUrl, retryUrl } from '../../lib/rendering/renderSource';
import { pagesInverted } from '../../stores/settings';
import type { TopBox } from '../../types/engine';
import { cropOf, type MarkTone } from './geometry';

interface Props {
  docId: number;
  generation: number;
  page: number;
  size: readonly [number, number];
  at: TopBox;
  words: readonly TopBox[];
  tone: MarkTone;
  zoom: number;
  deviceScale: number;
  /** Not asked for until it is near the window. */
  lazy?: boolean;
}

export default function PageStrip(props: Props) {
  const crop = createMemo(() => cropOf(props.at, props.size, props.deviceScale));
  const url = createMemo(() => {
    const c = crop();
    return c
      ? renderUrl({
          docId: props.docId,
          srcIndex: props.page,
          rotation: 0,
          scaleMilli: c.scaleMilli,
          generation: props.generation,
          kind: 'tile',
          tile: c.tile,
          invert: pagesInverted(),
        })
      : null;
  });
  const [attempt, setAttempt] = createSignal(0);
  createEffect(on(url, () => setAttempt(0)));
  const place = (x: number, y: number, w: number, h: number) => ({
    left: `${(x - props.at[0]) * props.zoom}px`,
    top: `${(y - props.at[1]) * props.zoom}px`,
    width: `${w * props.zoom}px`,
    height: `${h * props.zoom}px`,
  });

  return (
    <div
      class="cmp-strip"
      style={{
        width: `${(props.at[2] - props.at[0]) * props.zoom}px`,
        height: `${(props.at[3] - props.at[1]) * props.zoom}px`,
      }}
    >
      <Show when={url()}>
        {(src) => (
          <img
            class="page-tile"
            // Before the address, which is asked for as soon as it is set.
            loading={props.lazy ? 'lazy' : undefined}
            src={retryUrl(src(), attempt())}
            alt=""
            draggable={false}
            onError={() => setAttempt((n) => Math.min(RENDER_RETRIES, n + 1))}
            style={place(crop()!.place.x, crop()!.place.y, crop()!.place.w, crop()!.place.h)}
          />
        )}
      </Show>
      <For each={props.words}>
        {([x0, y0, x1, y1]) => (
          <span class="cmp-tint" data-tone={props.tone} style={place(x0, y0, x1 - x0, y1 - y0)} />
        )}
      </For>
    </div>
  );
}
