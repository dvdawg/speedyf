/** Every slide at once, by section, for jumping anywhere - the backups during
 * questions, mostly. Only in this window: the audience keeps the slide they
 * were looking at. */
import { For, Show } from 'solid-js';
import SlideImage from './SlideImage';
import { fitBox } from './layout';
import { slideAspect } from './frame';
import { slideAt, type Deck } from './deck';
import { deck, goTo, present, setGrid, slideRef } from './presentStore';

interface Group {
  title: string | null;
  slides: number[];
}

/** Slides from `from` to `to`, split where sections start. */
export function groupSlides(d: Deck, from: number, to: number): Group[] {
  const groups: Group[] = [];
  let currentGroup: Group | null = null;
  for (let s = from; s <= to; s++) {
    const starts = d.sections.find((sec) => sec.slide === s);
    if (starts || !currentGroup) {
      currentGroup = { title: starts?.title ?? null, slides: [] };
      groups.push(currentGroup);
    }
    currentGroup.slides.push(s);
  }
  return groups;
}

const TALK_W = 168;
const BACKUP_W = 128;

export default function SlideGrid() {
  const here = () => slideAt(deck(), present.page);
  const talk = () => groupSlides(deck(), 0, deck().end);
  const backups = () => groupSlides(deck(), deck().end + 1, deck().slides.length - 1);
  return (
    <div class="present-grid" role="dialog" aria-label="Go to slide">
      <div class="present-grid-head">
        <b>Go to slide</b>
        <span>Type a number, then Return. Esc closes.</span>
      </div>
      <div class="present-grid-body">
        <Groups groups={talk()} width={TALK_W} here={here()} />
        <Show when={backups().length > 0}>
          <div class="present-grid-rule">End of talk</div>
          <Groups groups={backups()} width={BACKUP_W} here={here()} />
        </Show>
      </div>
    </div>
  );
}

function Groups(props: { groups: Group[]; width: number; here: number }) {
  return (
    <For each={props.groups}>
      {(group) => (
        <section class="present-grid-group">
          <Show when={group.title}>{(t) => <h3>{t()}</h3>}</Show>
          <div class="present-grid-cells">
            <For each={group.slides}>
              {(s) => {
                const info = () => deck().slides[s]!;
                const ref = () => slideRef(info().last);
                const h = () => Math.round(props.width / (16 / 9));
                const fit = () => fitBox(props.width, h(), slideAspect(ref()));
                return (
                  <button
                    type="button"
                    class="present-grid-cell"
                    classList={{ 'is-current': s === props.here }}
                    onClick={() => {
                      goTo(info().first);
                      setGrid(false);
                    }}
                  >
                    <span
                      class="present-grid-thumb"
                      style={{ width: `${props.width}px`, height: `${h()}px` }}
                    >
                      <span
                        class="present-grid-fit"
                        style={{ left: `${fit().x}px`, top: `${fit().y}px` }}
                      >
                        <SlideImage
                          slide={ref()}
                          width={fit().w}
                          height={fit().h}
                          class="presenter-slide"
                        />
                      </span>
                    </span>
                    <span class="present-grid-n">{s + 1}</span>
                  </button>
                );
              }}
            </For>
          </div>
        </section>
      )}
    </For>
  );
}
