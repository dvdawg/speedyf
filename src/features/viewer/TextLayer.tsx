/** Transparent text-selection layer: one positioned span per extracted run,
 * horizontally scaled to match the rendered glyph widths (pdf.js technique).
 * Runs arrive in unrotated PDF page space; the parent container handles
 * rotation, so this layer only flips y.
 *
 * The spans carry the DOM selection, but neither choose it nor show it: a
 * press is hit-tested against the page's lines (`textSelection`), and the
 * selection is painted here as one band per line, under the spans, with
 * the browser's own per-span highlight switched off. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Index,
  onCleanup,
  onMount,
  untrack,
} from 'solid-js';
import type { TextRunDto } from '../../types/engine';
import type { Rotation } from '../../types/model';
import type { EquationBlock } from '../extensions/EquationLayer';
import { registerCopyRun, setSpanDisplay, setSpanMargin } from '../../lib/text/copySelection';
import { buildTextModel, selectionRects } from '../../lib/text/textHit';
import { toolState } from '../annotations/toolStore';
import {
  pressTextLayer,
  registerTextLayer,
  selectedPieces,
  type LayerEntry,
  type OpenedPage,
} from './textSelection';

export { selectParagraphAt } from './textSelection';

const measureCache = new Map<string, number>();
let measureCtx: CanvasRenderingContext2D | null = null;

function measureAt100px(text: string): number {
  let w = measureCache.get(text);
  if (w !== undefined) return w;
  if (!measureCtx) {
    measureCtx = document.createElement('canvas').getContext('2d');
    if (!measureCtx) return text.length * 50;
  }
  measureCtx.font = '100px Helvetica, Arial, sans-serif';
  w = measureCtx.measureText(text).width;
  if (measureCache.size > 8000) measureCache.clear();
  measureCache.set(text, w);
  return w;
}

interface Props {
  runs: TextRunDto[];
  pageWidthPt: number;
  pageHeightPt: number;
  /** total displayed rotation, which the parent applies */
  rotation: Rotation;
  zoom: number;
  /** position in the document, so a selection spanning pages can be ordered */
  page: number;
  /** the page's display equations, boxes from its top-left */
  equations?: readonly EquationBlock[];
  /** The page is opened at a line. Its text stays in this one layer, in
   * order, with the spans where their lines have gone: what has moved is cut
   * out of this part of the page, so `MovedText` takes the presses there. */
  opened?: OpenedPage | undefined;
  /** told of this layer while it is mounted */
  onEntry?: ((entry: LayerEntry | null) => void) | undefined;
}

type Band = readonly [number, number, number, number];

/** The selection, where the page's own lines are. */
function SelectionBands(props: { bands: readonly Band[]; pageHeightPt: number; zoom: number }) {
  return (
    <div class="text-selection" aria-hidden="true">
      <Index each={props.bands}>
        {(rect) => (
          <div
            style={{
              left: `${rect()[0] * props.zoom}px`,
              top: `${(props.pageHeightPt - rect()[1] - rect()[3]) * props.zoom}px`,
              width: `${rect()[2] * props.zoom}px`,
              height: `${rect()[3] * props.zoom}px`,
            }}
          />
        )}
      </Index>
    </div>
  );
}

const press = (entry: LayerEntry | undefined, e: MouseEvent) => {
  if (entry && toolState.active === 'select') pressTextLayer(entry, e);
};

/** The text of a page over a part of it that has moved. The text itself is
 * in the page's own layer (`of`), which this paints and presses for. */
export function MovedText(props: { of: LayerEntry; pageHeightPt: number; zoom: number }) {
  return (
    <>
      <SelectionBands
        bands={props.of.painted()}
        pageHeightPt={props.pageHeightPt}
        zoom={props.zoom}
      />
      <div class="text-layer" onMouseDown={(e) => press(props.of, e)} />
    </>
  );
}

const measureChar = (text: string) => measureAt100px(text);

export default function TextLayer(props: Props) {
  let layer!: HTMLDivElement;
  const model = createMemo(() =>
    buildTextModel(
      props.runs,
      measureChar,
      (props.equations ?? []).map(({ bbox: [x, y, w, h], number }) => ({
        x,
        y: props.pageHeightPt - y - h,
        w,
        h,
        number,
      }))
    )
  );
  const [painted, setPainted] = createSignal<[number, number, number, number][]>([]);

  const repaint = () => {
    const pieces = selectedPieces(document.getSelection(), layer);
    if (pieces.length === 0 && painted().length === 0) return;
    setPainted(selectionRects(model(), pieces));
  };

  // What a selection's geometry reads: a span of a display equation stands
  // for the whole display. And a selection already there is repainted when
  // the equations arrive.
  createEffect(() => {
    const m = model();
    const spans = layer.children;
    for (let i = 0; i < spans.length; i += 1) {
      const display = m.displays[m.displayOfRun[i] ?? -1];
      setSpanDisplay(spans[i]!, display ?? null);
      setSpanMargin(spans[i]!, m.margin[i] === true);
    }
    untrack(repaint);
  });

  let entry: LayerEntry | undefined;
  onMount(() => {
    entry = {
      layer,
      page: props.page,
      model,
      geom: () => ({
        widthPt: props.pageWidthPt,
        heightPt: props.pageHeightPt,
        rotation: props.rotation,
      }),
      zoom: () => props.zoom,
      opened: () => props.opened,
      painted,
    };
    const unregister = registerTextLayer(entry);
    props.onEntry?.(entry);
    document.addEventListener('selectionchange', repaint);
    repaint();
    onCleanup(() => {
      unregister();
      props.onEntry?.(null);
      document.removeEventListener('selectionchange', repaint);
    });
  });

  return (
    <>
      <SelectionBands bands={painted()} pageHeightPt={props.pageHeightPt} zoom={props.zoom} />
      <div ref={layer} class="text-layer" onMouseDown={(e) => press(entry, e)}>
        <For each={props.runs}>
          {(run, index) => {
            const fontPx = () => Math.max(1, run.h * props.zoom * 0.88);
            const scaleX = () => {
              const natural = (measureAt100px(run.text) * fontPx()) / 100;
              return natural > 0 ? (run.w * props.zoom) / natural : 1;
            };
            const top = () => {
              const y = props.pageHeightPt - run.y - run.h;
              return y + (props.opened?.shift(run.x + run.w / 2, y + run.h / 2) ?? 0);
            };
            return (
              <span
                ref={(el) => registerCopyRun(el, { ...run, page: props.page, order: index() })}
                style={{
                  left: `${run.x * props.zoom}px`,
                  top: `${top() * props.zoom}px`,
                  'font-size': `${fontPx()}px`,
                  'line-height': `${run.h * props.zoom}px`,
                  transform: `scaleX(${scaleX()})`,
                }}
              >
                {run.text}
              </span>
            );
          }}
        </For>
      </div>
    </>
  );
}
