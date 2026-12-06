/** The projector window: the slide the presenter's window says, nothing else.
 * It never takes the keyboard; the cursor stays hidden over it. */
import { createSignal, onCleanup, onMount, untrack } from 'solid-js';
import { emit, listen } from '@tauri-apps/api/event';
import Stage from './Stage';
import { devicePixelRatio } from './SlideImage';
import { fitBox } from './layout';
import {
  FRAME_EVENT,
  preloadSlide,
  READY_EVENT,
  slideAspect,
  slideUrl,
  type AudienceFrame,
} from './frame';

export default function AudienceWindow() {
  const [frame, setFrame] = createSignal<AudienceFrame | null>(null);
  const [size, setSize] = createSignal({ w: window.innerWidth, h: window.innerHeight });

  onMount(() => {
    document.documentElement.classList.add('present-audience-root');
    const onResize = () => setSize({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener('resize', onResize);
    let unlisten: (() => void) | null = null;
    let disposed = false;
    void listen<AudienceFrame>(FRAME_EVENT, (event) => {
      const next = event.payload;
      setFrame(next);
      const { w, h } = untrack(size);
      for (const ref of next.preload) {
        preloadSlide(slideUrl(ref, fitBox(w, h, slideAspect(ref)).w, devicePixelRatio()));
      }
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
        // Ask for the current slide only once listening, or the answer is lost.
        void emit(READY_EVENT).catch(() => undefined);
      })
      .catch(() => undefined);
    onCleanup(() => {
      disposed = true;
      unlisten?.();
      window.removeEventListener('resize', onResize);
    });
  });

  return (
    <Stage
      slide={frame()?.slide ?? null}
      blank={frame()?.blank ?? null}
      width={size().w}
      height={size().h}
    />
  );
}
