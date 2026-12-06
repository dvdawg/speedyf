/** What the projector window is told, and how a slide becomes a raster URL.
 *
 * The projector window has no document of its own. The presenter's window
 * sends it everything it needs to show a page - which document, which source
 * page, at what rotation and size - and the engine, shared by every window,
 * renders it. The projector computes the scale itself, since only it knows
 * its own size and pixel density.
 */
import type { Rotation } from '../../types/model';
import { renderUrl } from '../../lib/rendering/renderSource';

export interface SlideRef {
  docId: number;
  generation: number;
  /** Source page; null for a page added in this session, drawn blank. */
  src: number | null;
  rotation: Rotation;
  /** Unrotated crop-box size in points. */
  widthPt: number;
  heightPt: number;
  /** The part of the (displayed) page that is the slide, as fractions, when
   * the rest carries notes; null for the whole page. */
  clip?: { x: number; y: number; w: number; h: number } | null;
}

/** Displayed page size in points, before any clip. */
function displayedPt(ref: SlideRef): { w: number; h: number } {
  const turned = ref.rotation === 90 || ref.rotation === 270;
  return turned ? { w: ref.heightPt, h: ref.widthPt } : { w: ref.widthPt, h: ref.heightPt };
}

export type Blank = 'black' | 'white' | null;

export interface AudienceFrame {
  slide: SlideRef | null;
  /** Pages likely to be shown next, rendered ahead so a change is instant. */
  preload: SlideRef[];
  blank: Blank;
}

export const FRAME_EVENT = 'present:frame';
export const READY_EVENT = 'present:ready';
export const AUDIENCE_GONE_EVENT = 'present:audience-gone';
export const AUDIENCE_LABEL = 'present-audience';

/** Displayed (rotated) aspect ratio, width over height. */
export function slideAspect(ref: SlideRef | null): number {
  if (!ref || ref.widthPt <= 0 || ref.heightPt <= 0) return 16 / 9;
  const { w, h } = displayedPt(ref);
  const clip = ref.clip ?? { w: 1, h: 1 };
  return (w * clip.w) / (h * clip.h);
}

/** The engine's ceiling on a render scale (`parse_render_query`). */
const MAX_SCALE_MILLI = 12_000;
/** A 4K projector's worth of pixels, with room to spare; one PDFium job. */
const MAX_PIXELS = 10_000_000;

/** Render scale for showing `ref` `cssWidth` CSS pixels wide. */
export function slideScaleMilli(ref: SlideRef, cssWidth: number, dpr: number): number {
  const clip = ref.clip ?? { x: 0, y: 0, w: 1, h: 1 };
  const page = displayedPt(ref);
  const wPt = page.w * clip.w;
  const hPt = page.h * clip.h;
  if (wPt <= 0 || hPt <= 0) return 1000;
  let scale = (cssWidth * Math.max(1, dpr)) / wPt;
  const pixels = wPt * scale * (hPt * scale);
  if (pixels > MAX_PIXELS) scale *= Math.sqrt(MAX_PIXELS / pixels);
  // Quantized to 1/16 so a window a pixel wider reuses the cached raster.
  const milli = Math.round((scale * 1000) / 62.5) * 62.5;
  return Math.max(250, Math.min(MAX_SCALE_MILLI, Math.round(milli)));
}

/** The engine's largest tile side (`parse_render_query`). */
const MAX_TILE = 4096;

export function slideUrl(ref: SlideRef, cssWidth: number, dpr: number): string | null {
  if (ref.src === null) return null;
  const scaleMilli = slideScaleMilli(ref, cssWidth, dpr);
  const base = {
    docId: ref.docId,
    srcIndex: ref.src,
    rotation: ref.rotation,
    scaleMilli,
    generation: ref.generation,
  };
  const clip = ref.clip;
  if (!clip) return renderUrl({ ...base, kind: 'page' });
  // Only the slide's part of the page: a tile of the page raster.
  const page = displayedPt(ref);
  const devW = Math.max(1, Math.round((page.w * scaleMilli) / 1000));
  const devH = Math.max(1, Math.round((page.h * scaleMilli) / 1000));
  const tile = {
    x: Math.round(clip.x * devW),
    y: Math.round(clip.y * devH),
    w: Math.min(MAX_TILE, Math.max(1, Math.round(clip.w * devW))),
    h: Math.min(MAX_TILE, Math.max(1, Math.round(clip.h * devH))),
  };
  return renderUrl({ ...base, kind: 'tile', tile });
}

/** Rasters kept decoded in memory, so the slide after this one is on screen
 * the moment it is asked for. A handful: the next two, the one before, and
 * what is showing. */
const warm = new Map<string, HTMLImageElement>();
const WARM_LIMIT = 10;

export function preloadSlide(url: string | null): void {
  if (!url || typeof Image === 'undefined') return;
  const existing = warm.get(url);
  if (existing) {
    warm.delete(url);
    warm.set(url, existing);
    return;
  }
  const img = new Image();
  img.decoding = 'async';
  img.src = url;
  void img.decode().catch(() => warm.delete(url));
  warm.set(url, img);
  while (warm.size > WARM_LIMIT) {
    const oldest = warm.keys().next().value as string | undefined;
    if (oldest === undefined) break;
    warm.delete(oldest);
  }
}
