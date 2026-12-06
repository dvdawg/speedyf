/** Covers the document window while it presents: the presenter's view or the
 * slides, and the slide grid over either. Below modals, so a link's "open in
 * browser?" question still shows. */
import { createSignal, onCleanup, onMount, Show } from 'solid-js';
import PresenterView from './PresenterView';
import SlidesView from './SlidesView';
import SlideGrid from './SlideGrid';
import { present } from './presentStore';

export default function PresentOverlay() {
  return (
    <Show when={present.active}>
      <Overlay />
    </Show>
  );
}

function Overlay() {
  const [size, setSize] = createSignal({ w: window.innerWidth, h: window.innerHeight });
  onMount(() => {
    const onResize = () => setSize({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener('resize', onResize);
    onCleanup(() => window.removeEventListener('resize', onResize));
  });
  return (
    <div class="present-root" classList={{ 'is-slides': present.view === 'slides' }}>
      <Show
        when={present.view === 'presenter'}
        fallback={<SlidesView width={size().w} height={size().h} />}
      >
        <PresenterView width={size().w} height={size().h} />
      </Show>
      <Show when={present.grid}>
        <SlideGrid />
      </Show>
    </div>
  );
}
