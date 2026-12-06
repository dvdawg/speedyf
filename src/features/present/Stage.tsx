/** A slide filling a black screen, letterboxed: what the audience sees, on
 * the projector or on the only display. */
import { Show, type JSX } from 'solid-js';
import SlideImage from './SlideImage';
import { fitBox } from './layout';
import { slideAspect, type Blank, type SlideRef } from './frame';

interface Props {
  slide: SlideRef | null;
  blank: Blank;
  width: number;
  height: number;
  /** Drawn over the slide, in its coordinates (links). */
  overlay?: (box: { w: number; h: number }) => JSX.Element;
}

export default function Stage(props: Props) {
  const box = () => fitBox(props.width, props.height, slideAspect(props.slide));
  return (
    <div class="present-stage">
      <div
        class="present-stage-slide"
        style={{
          left: `${box().x}px`,
          top: `${box().y}px`,
          width: `${box().w}px`,
          height: `${box().h}px`,
        }}
      >
        <SlideImage slide={props.slide} width={box().w} height={box().h} />
        {props.overlay?.({ w: box().w, h: box().h })}
      </div>
      <Show when={props.blank}>
        {(kind) => <div class="present-blank" classList={{ 'is-white': kind() === 'white' }} />}
      </Show>
    </div>
  );
}
