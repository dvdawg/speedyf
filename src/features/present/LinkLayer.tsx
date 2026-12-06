/** A slide's links, clickable while presenting: a link to another page goes
 * there (Back returns), a web link asks first as everywhere else. */
import { createResource, For } from 'solid-js';
import { engine } from '../../lib/transport/engine';
import { pdfRectToCssRect } from '../../lib/coordinates/coords';
import { followExternalLink } from '../../lib/links/followExternalLink';
import type { PageLinks } from '../../types/engine';
import type { SlideRef } from './frame';
import { followToPage, presentingTab } from './presentStore';

const cache = new Map<string, Promise<PageLinks>>();
function linksFor(ref: SlideRef): Promise<PageLinks> {
  if (ref.src === null) return Promise.resolve({ src: -1, links: [] });
  const key = `${ref.docId}:${ref.generation}:${ref.src}`;
  let pending = cache.get(key);
  if (!pending) {
    pending = engine
      .getPageLinks(ref.docId, ref.src)
      .catch(() => ({ src: ref.src ?? -1, links: [] }));
    cache.set(key, pending);
    if (cache.size > 64) cache.delete(cache.keys().next().value as string);
  }
  return pending;
}

interface Props {
  slide: SlideRef;
  /** CSS width of the drawn slide. */
  width: number;
}

export default function LinkLayer(props: Props) {
  const [links] = createResource(() => props.slide, linksFor);
  const clip = () => props.slide.clip ?? { x: 0, y: 0, w: 1, h: 1 };
  const pageCss = () => {
    const turned = props.slide.rotation === 90 || props.slide.rotation === 270;
    return turned
      ? { w: props.slide.heightPt, h: props.slide.widthPt }
      : { w: props.slide.widthPt, h: props.slide.heightPt };
  };
  /** CSS pixels per point: the slide's part of the page fills `width`. */
  const zoom = () => {
    const w = pageCss().w * clip().w;
    return w > 0 ? props.width / w : 1;
  };
  /** Links on the slide's part of the page, in its coordinates. */
  const visible = () => {
    const z = zoom();
    const ox = clip().x * pageCss().w * z;
    const oy = clip().y * pageCss().h * z;
    const w = pageCss().w * clip().w * z;
    const h = pageCss().h * clip().h * z;
    return (links()?.links ?? [])
      .map((link) => {
        const [x, y, lw, lh] = link.rect;
        const r = pdfRectToCssRect({ x, y, w: lw, h: lh }, props.slide, z);
        return { link, rect: { x: r.x - ox, y: r.y - oy, w: r.w, h: r.h } };
      })
      .filter(({ rect }) => rect.x + rect.w > 0 && rect.y + rect.h > 0 && rect.x < w && rect.y < h);
  };
  const follow = (target: PageLinks['links'][number]['target']) => {
    if (target.kind === 'internal') {
      const pages = presentingTab()?.documentStore.state.pages ?? [];
      const index = pages.findIndex((p) => p.srcIndex === target.page);
      if (index >= 0) followToPage(index);
    } else if (target.kind === 'uri') {
      void followExternalLink(target.uri);
    }
  };
  return (
    <div class="present-links">
      <For each={visible()}>
        {({ link, rect: r }) => {
          const rect = () => r;
          return (
            <button
              type="button"
              class="present-link"
              tabIndex={-1}
              style={{
                left: `${rect().x}px`,
                top: `${rect().y}px`,
                width: `${Math.max(4, rect().w)}px`,
                height: `${Math.max(4, rect().h)}px`,
              }}
              aria-label={link.target.kind === 'uri' ? link.target.uri : 'Go to linked slide'}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                follow(link.target);
              }}
            />
          );
        }}
      </For>
    </div>
  );
}
