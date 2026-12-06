/** One slide, drawn to fill its box exactly.
 *
 * Double-buffered: a new slide's raster loads behind the one showing and
 * replaces it only once decoded, so moving between slides never flashes an
 * empty frame. Rasters requested ahead with `preloadSlide` are already
 * decoded and swap in at once.
 */
import { createEffect, createSignal, on, onCleanup, Show } from 'solid-js';
import { RENDER_RETRIES, retryUrl } from '../../lib/rendering/renderSource';
import { slideUrl, type SlideRef } from './frame';

interface Props {
  slide: SlideRef | null;
  /** CSS size of the box; the slide fills it, so the caller keeps the aspect. */
  width: number;
  height: number;
  class?: string;
}

export function devicePixelRatio(): number {
  return typeof window === 'undefined' ? 1 : window.devicePixelRatio || 1;
}

export default function SlideImage(props: Props) {
  const [shown, setShown] = createSignal<string | null>(null);
  const url = () => (props.slide ? slideUrl(props.slide, props.width, devicePixelRatio()) : null);

  createEffect(
    on(url, (next) => {
      if (!next) {
        setShown(null);
        return;
      }
      let cancelled = false;
      onCleanup(() => {
        cancelled = true;
      });
      const attempt = (n: number) => {
        const img = new Image();
        img.decoding = 'async';
        img.src = retryUrl(next, n);
        img
          .decode()
          .then(() => {
            if (!cancelled) setShown(img.src);
          })
          .catch(() => {
            if (cancelled) return;
            if (n < RENDER_RETRIES) setTimeout(() => !cancelled && attempt(n + 1), 120);
          });
      };
      attempt(0);
    })
  );

  return (
    <div
      class={`slide-image ${props.class ?? ''}`}
      style={{ width: `${props.width}px`, height: `${props.height}px` }}
    >
      <Show when={shown()}>{(src) => <img src={src()} alt="" draggable={false} />}</Show>
    </div>
  );
}
