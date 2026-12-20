/** Changes only: one sheet, the old lines of each change above the new ones
 * and everything unchanged left out. A click goes to it on the full page. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
  type JSX,
} from 'solid-js';
import type { TabRecord } from '../../stores/tabsStore';
import type { TopBox } from '../../types/engine';
import {
  changesOf,
  currentChange,
  nothingToShow,
  oldPageSize,
  oldVersion,
  renumberedNote,
} from './compareStore';
import { describeChange, stripsOf, toneOf, type PlacedChange, type Strip } from './geometry';
import PageStrip from './PageStrip';
import { showOnPage } from './reveal';

const MAX_WIDTH = 820;
const MARGIN = 24;

export default function ChangesSheet(props: { tab: TabRecord }) {
  let scroller!: HTMLDivElement;
  const [room, setRoom] = createSignal<number | null>(null);
  // Where a change is depends on the width, so not before that is known. Ahead
  // of the measuring, to run again after it, when the sheet has that width.
  const measured = createMemo(() => room() !== null);
  createEffect(
    on([() => currentChange(props.tab), () => changesOf(props.tab), measured], ([id, , ready]) => {
      if (id === null || !ready) return;
      const row = scroller.querySelector(`[data-change="${id}"]`);
      row?.scrollIntoView?.({ block: 'center' });
    })
  );
  onMount(() => {
    const measure = () => setRoom(scroller.clientWidth || MAX_WIDTH);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(scroller);
    // The page under it is out of reach; the keys that scroll are for this.
    scroller.focus({ preventScroll: true });
    onCleanup(() => ro.disconnect());
  });
  const doc = () => props.tab.documentStore.state;
  const widest = createMemo(() => Math.max(1, ...doc().pages.map((p) => p.widthPt)));
  const zoom = () =>
    Math.min(MAX_WIDTH, Math.max(120, (room() ?? MAX_WIDTH) - 2 * MARGIN)) / widest();
  const deviceScale = () => zoom() * props.tab.viewport.state.dpr;

  /** The whole page across, so a change in a column stays in its place. */
  const across = (strip: Strip, width: number): Strip => {
    const whole = strip.at[2] - strip.at[0] > 0.7 * width;
    const at: TopBox = [0, strip.at[1], width, strip.at[3]];
    return whole ? { ...strip, at } : strip;
  };
  /** What stands there now: for a removal, the line it stood at. */
  const newStrips = (c: PlacedChange) =>
    stripsOf(
      c.change.newLines.length > 0
        ? c.change.newLines
        : [{ page: c.change.page, at: c.change.at, words: [] }]
    );
  const newSize = (src: number): [number, number] => {
    const p = doc().pages.find((page) => page.srcIndex === src);
    return p ? [p.widthPt, p.heightPt] : [612, 792];
  };

  return (
    <div
      class="cmp-sheet-scroll"
      ref={scroller}
      tabIndex={0}
      role="region"
      aria-label="Changes only"
    >
      <div class="cmp-sheet" style={{ width: `${widest() * zoom()}px` }}>
        <Show when={nothingToShow(props.tab)}>
          {(why) => <p class="cmp-sheet-note">{why()}</p>}
        </Show>
        <For each={changesOf(props.tab)}>
          {(c, i) => (
            <>
              <Show when={i() === 0 || changesOf(props.tab)[i() - 1]?.page !== c.page}>
                <div class="cmp-sheet-page">Page {c.page + 1}</div>
              </Show>
              <button
                type="button"
                class="cmp-hunk"
                classList={{ 'is-current': currentChange(props.tab) === c.id }}
                data-change={c.id}
                title="Show on the page"
                aria-label={`Page ${c.page + 1}. ${
                  c.change.figure
                    ? describeChange(c.change)
                    : `${c.change.oldText ? `Old: ${c.change.oldText}. ` : ''}${
                        c.change.newText ? `New: ${c.change.newText}` : 'Removed'
                      }`
                }`}
                onClick={() => showOnPage(props.tab, c.id)}
              >
                <Show
                  when={
                    c.change.kind !== 'moved' &&
                    c.change.oldLines.length > 0 &&
                    oldVersion(props.tab)
                  }
                >
                  {(old) => (
                    <div class="cmp-hunk-old">
                      <span class="cmp-tag">Old</span>
                      <For each={stripsOf(c.change.oldLines)}>
                        {(strip) => {
                          const size = () => oldPageSize(old(), strip.page);
                          return (
                            <Row strip={across(strip, size()[0])} zoom={zoom()}>
                              {(s) => (
                                <PageStrip
                                  docId={old().docId}
                                  generation={old().generation}
                                  page={s.page}
                                  size={size()}
                                  at={s.at}
                                  words={s.words}
                                  tone="gone"
                                  zoom={zoom()}
                                  deviceScale={deviceScale()}
                                  lazy
                                />
                              )}
                            </Row>
                          );
                        }}
                      </For>
                    </div>
                  )}
                </Show>
                <For each={newStrips(c)}>
                  {(strip) => (
                    <Row strip={across(strip, newSize(strip.page)[0])} zoom={zoom()}>
                      {(s) => (
                        <PageStrip
                          docId={doc().docId}
                          generation={doc().generation}
                          page={s.page}
                          size={newSize(s.page)}
                          at={s.at}
                          words={s.words}
                          tone={toneOf(c.change)}
                          zoom={zoom()}
                          deviceScale={deviceScale()}
                          lazy
                        />
                      )}
                    </Row>
                  )}
                </For>
              </button>
            </>
          )}
        </For>
        <Show when={renumberedNote(props.tab)}>
          {(note) => <p class="cmp-sheet-note">{note()}</p>}
        </Show>
      </div>
    </div>
  );
}

/** A strip set in from the left as far as it is on its page. */
function Row(props: { strip: Strip; zoom: number; children: (strip: Strip) => JSX.Element }) {
  return (
    <div style={{ 'padding-left': `${props.strip.at[0] * props.zoom}px` }}>
      {props.children(props.strip)}
    </div>
  );
}
