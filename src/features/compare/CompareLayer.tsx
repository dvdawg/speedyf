/** The changes over the pages: their marks, and the page opened at one of
 * them with its old lines set in. It lies over the pages rather than in them,
 * so a page that is not being compared is drawn exactly as before. */
import { createEffect, createMemo, createResource, For, onCleanup, Show, untrack } from 'solid-js';
import type { PageGeom } from '../../lib/coordinates/coords';
import { pdfRectToCssRect, type CssRect } from '../../lib/coordinates/coords';
import type { Layout } from '../../lib/coordinates/layout';
import { grownBy, pieceUnder, shiftAt } from '../../lib/coordinates/openings';
import { engine } from '../../lib/transport/engine';
import type { TabRecord } from '../../stores/tabsStore';
import type { TopBox } from '../../types/engine';
import PageView from '../viewer/PageView';
import { changesOf, currentChange, oldPageSize, oldVersion } from './compareStore';
import { hasOld, leafFor, marksOn, textRight, toneOf, type PlacedChange } from './geometry';
import { registerMarks } from './marksOnScreen';
import PageStrip from './PageStrip';
import { closeOpenings, isOpenAt, keptWhole, openingId, toggleChange } from './reveal';

interface Props {
  tab: TabRecord;
  layout: Layout;
  geoms: PageGeom[];
  pages: number[];
  scaleMilli: number;
}

/** Either side of the bar that still counts as on it, in pixels. */
const REACH = 8;

/** The paper under an opened page, as tall as it has become. */
export function CompareBacking(props: { tab: TabRecord; layout: Layout; pages: number[] }) {
  const vp = () => props.tab.viewport.state;
  const opened = createMemo(
    () => props.pages.filter((page) => vp().openings.some((o) => o.page === page)),
    [],
    { equals: (a, b) => a.length === b.length && a.every((v, i) => v === b[i]) }
  );
  return (
    <For each={opened()}>
      {(page) => (
        <div
          class="page"
          aria-hidden="true"
          style={{
            top: `${props.layout.tops[page]}px`,
            left: `${props.layout.lefts[page]}px`,
            width: `${props.layout.widths[page]}px`,
            height: `${props.layout.heights[page]! + grownBy(vp().openings, page) * vp().zoom}px`,
          }}
        />
      )}
    </For>
  );
}

export default function CompareLayer(props: Props) {
  // One per tab, for its life (Viewer).
  // eslint-disable-next-line solid/reactivity
  const tab = props.tab;
  const vp = tab.viewport;
  const doc = tab.documentStore.state;

  // An opened page is for reading. Whatever edits, turns or rearranges pages
  // gets them whole.
  createEffect(() => {
    const { openings } = vp.state;
    if (openings.length === 0) return;
    const geoms = props.geoms;
    const whole =
      keptWhole(tab) !== null ||
      openings.some((o) => doc.pages[o.page]?.id !== o.pageId || geoms[o.page]?.rotation !== 0);
    if (whole) untrack(() => closeOpenings(tab));
  });
  onCleanup(() => vp.setState('openings', []));

  const ids = createMemo(() => vp.state.openings.map((o) => o.id), [], {
    equals: (a, b) => a.length === b.length && a.every((v, i) => v === b[i]),
  });

  return (
    <>
      <For each={ids()}>{(id) => <Opened {...props} id={id} />}</For>
      <For each={props.pages}>
        {(page) => (
          <Show when={props.geoms[page]}>
            <PageChanges {...props} page={page} />
          </Show>
        )}
      </For>
    </>
  );
}

/** One opening: the part of the page it moved, and the old lines above it. */
function Opened(props: Props & { id: string }) {
  const vp = () => props.tab.viewport.state;
  const opening = createMemo(() => vp().openings.find((o) => o.id === props.id));
  const onPage = () => {
    const o = opening();
    return o && props.pages.includes(o.page) && props.geoms[o.page] ? o : undefined;
  };
  const placed = createMemo(() =>
    changesOf(props.tab).find((c) => openingId(props.tab, c.id) === props.id)
  );
  const strips = createMemo(() => {
    const p = placed();
    const geom = p && props.geoms[p.page];
    return p && geom ? (leafFor(p, props.id, '', geom)?.strips ?? []) : [];
  });
  /** Where the gap begins, with anything opened above it in the column. */
  const gapTop = () => {
    const o = opening()!;
    return o.at + (pieceUnder(vp().openings, o.id)?.shift ?? 0) - o.size * o.open;
  };
  return (
    <Show when={onPage()}>
      <div data-opening={props.id} style={{ display: 'contents' }}>
        <PageView
          index={onPage()!.page}
          layout={props.layout}
          geom={props.geoms[onPage()!.page]!}
          scaleMilli={props.scaleMilli}
          movedBy={props.id}
        />
        <div
          class="cmp-old"
          role="img"
          aria-label={`Old version: ${placed()?.change.oldText ?? ''}`}
          style={{
            left: `${props.layout.lefts[onPage()!.page]! + onPage()!.x0 * vp().zoom}px`,
            top: `${props.layout.tops[onPage()!.page]! + gapTop() * vp().zoom}px`,
            width: `${(onPage()!.x1 - onPage()!.x0) * vp().zoom}px`,
            height: `${onPage()!.size * onPage()!.open * vp().zoom}px`,
          }}
        >
          <Show when={oldVersion(props.tab)}>
            {(old) => (
              <div class="cmp-old-lines">
                <For each={strips()}>
                  {(strip) => (
                    <PageStrip
                      docId={old().docId}
                      generation={old().generation}
                      page={strip.page}
                      size={oldPageSize(old(), strip.page)}
                      at={strip.at}
                      words={strip.words}
                      tone="gone"
                      zoom={vp().zoom}
                      deviceScale={vp().zoom * vp().dpr}
                    />
                  )}
                </For>
              </div>
            )}
          </Show>
          <Show when={onPage()!.x0 === 0}>
            <span class="cmp-tag">Old</span>
          </Show>
        </div>
      </div>
    </Show>
  );
}

/** The marks of one page. */
function PageChanges(props: Props & { page: number }) {
  const vp = () => props.tab.viewport.state;
  const doc = () => props.tab.documentStore.state;
  const src = () => doc().pages[props.page]?.srcIndex ?? null;
  const geom = () => props.geoms[props.page]!;

  const here = createMemo(() => {
    const at = src();
    if (at === null) return [];
    return changesOf(props.tab).filter(
      (c) =>
        (c.page === props.page && c.change.newLines.length === 0) ||
        c.change.newLines.some((line) => line.page === at)
    );
  });
  const [text] = createResource(
    () => (here().length > 0 ? ([doc().docId, src()!] as const) : null),
    ([docId, page]) => engine.getTextLayout(docId, page).catch(() => null)
  );

  /** A box of the page, in the pages' scroll space as they are opened. */
  const rectOf = (box: TopBox): CssRect => {
    const { zoom, openings } = vp();
    const g = geom();
    const r = pdfRectToCssRect(
      { x: box[0], y: g.heightPt - box[3], w: box[2] - box[0], h: box[3] - box[1] },
      g,
      zoom
    );
    const moved =
      openings.length > 0 && g.rotation === 0
        ? shiftAt(openings, props.page, (box[0] + box[2]) / 2, (box[1] + box[3]) / 2) * zoom
        : 0;
    return {
      ...r,
      x: r.x + (props.layout.lefts[props.page] ?? 0),
      y: r.y + (props.layout.tops[props.page] ?? 0) + moved,
    };
  };

  const marks = (c: PlacedChange) =>
    marksOn(
      c.change,
      src() ?? -1,
      geom().widthPt,
      textRight(text.latest?.runs ?? [], geom().widthPt)
    );
  const around = (r: CssRect): CssRect => ({
    x: r.x - REACH,
    y: r.y,
    w: r.w + 2 * REACH,
    h: r.h,
  });
  const spotOf = (at: TopBox) => ({ page: props.page, at });
  const areas = createMemo(() =>
    here().map((c) => {
      const m = marks(c);
      return {
        id: c.id,
        rects: [
          ...m.tints.map((box) => ({ ...rectOf(box), spot: spotOf(box) })),
          ...m.bars.map((box) => ({ ...around(rectOf(box)), spot: spotOf(box) })),
          ...(m.line ? [{ ...rectOf(m.line), spot: spotOf(m.line) }] : []),
        ],
      };
    })
  );
  // eslint-disable-next-line solid/reactivity
  onCleanup(registerMarks(props.tab, areas));

  const css = (r: CssRect) => ({
    left: `${r.x}px`,
    top: `${r.y}px`,
    width: `${r.w}px`,
    height: `${r.h}px`,
  });

  return (
    <For each={here()}>
      {(c) => {
        const m = createMemo(() => marks(c));
        const current = () => currentChange(props.tab) === c.id;
        return (
          <>
            <For each={m().tints}>
              {(box) => (
                <span
                  class="cmp-tint"
                  data-tone={toneOf(c.change)}
                  classList={{ 'is-current': current() }}
                  style={css(rectOf(box))}
                />
              )}
            </For>
            <For each={m().bars}>
              {(bar, i) => (
                <button
                  type="button"
                  class="cmp-bar"
                  data-tone={toneOf(c.change)}
                  classList={{ 'is-current': current() }}
                  style={css(rectOf(bar))}
                  tabIndex={i() === 0 && c.page === props.page ? 0 : -1}
                  aria-label={describe(c)}
                  aria-expanded={hasOld(c.change) ? isOpenAt(props.tab, c.id) : undefined}
                  onClick={() => toggleChange(props.tab, c.id, spotOf(bar))}
                />
              )}
            </For>
          </>
        );
      }}
    </For>
  );
}

const VERB = { changed: 'Changed', added: 'Added', removed: 'Removed', moved: 'Moved' } as const;

function describe({ change }: PlacedChange): string {
  const text = change.newText || change.oldText;
  const said = change.broken ? 'Broken reference' : VERB[change.kind];
  return `${said}: ${text.length > 80 ? `${text.slice(0, 80)}...` : text}`;
}
