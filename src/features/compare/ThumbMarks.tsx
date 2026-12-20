/** The changes on a page's thumbnail, and how many there are. */
import { createMemo, For, Show } from 'solid-js';
import type { TabRecord } from '../../stores/tabsStore';
import { changesOf, changesOnly, currentChange } from './compareStore';
import { boxToCss, countLabel, marksOn, toneOf } from './geometry';
import { goToChange, showOnPage } from './reveal';

export default function ThumbMarks(props: { tab: TabRecord; page: number; width: number }) {
  const geom = () => props.tab.zoom.pagesGeom()[props.page];
  const marks = createMemo(() => {
    const g = geom();
    const src = props.tab.documentStore.state.pages[props.page]?.srcIndex;
    if (!g || src === null || src === undefined) return [];
    const zoom = props.width / (g.rotation % 180 === 0 ? g.widthPt : g.heightPt);
    return changesOf(props.tab).flatMap((c) => {
      const m = marksOn(c.change, src, g.widthPt, g.widthPt * 0.84);
      const bars = m.bars.map((b) => boxToCss(b, g, zoom));
      if (bars.length === 0) return [];
      return [
        { id: c.id, tone: toneOf(c.change), bars, tints: m.tints.map((t) => boxToCss(t, g, zoom)) },
      ];
    });
  });
  const go = (id: number) =>
    changesOnly(props.tab) ? showOnPage(props.tab, id) : goToChange(props.tab, id);
  return (
    <For each={marks()}>
      {(mark) => (
        <>
          <For each={mark.tints}>
            {(r) => (
              <span
                class="cmp-tint"
                data-tone={mark.tone}
                classList={{ 'is-current': currentChange(props.tab) === mark.id }}
                style={{
                  left: `${r.x}px`,
                  top: `${r.y}px`,
                  width: `${r.w}px`,
                  height: `${r.h}px`,
                }}
              />
            )}
          </For>
          <For each={mark.bars}>
            {(r) => (
              <button
                type="button"
                class="cmp-bar"
                data-tone={mark.tone}
                classList={{ 'is-current': currentChange(props.tab) === mark.id }}
                style={{ left: `${r.x}px`, top: `${r.y}px`, height: `${Math.max(3, r.h)}px` }}
                tabIndex={-1}
                aria-hidden="true"
                onClick={() => go(mark.id)}
              />
            )}
          </For>
        </>
      )}
    </For>
  );
}

export function ThumbCount(props: { tab: TabRecord; page: number }) {
  const n = () => changesOf(props.tab).filter((c) => c.page === props.page).length;
  return (
    <Show when={n() > 0}>
      <span class="thumb-num">{countLabel(n())}</span>
    </Show>
  );
}
