/** Inline 16px stroke icons (no icon-font dependency, theme-aware via currentColor). */
import type { JSX } from 'solid-js';

const base = (d: JSX.Element) => (
  <svg
    width="16"
    height="16"
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    {d}
  </svg>
);

export const IconOpen = () =>
  base(
    <path d="M1.5 4.5a1 1 0 0 1 1-1h3l1.5 2h6.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-8z" />
  );
export const IconHome = () =>
  base(
    <>
      <path d="M2 7.5 8 2l6 5.5" />
      <path d="M3.5 6.5V13.5a.5.5 0 0 0 .5.5h3v-4h2v4h3a.5.5 0 0 0 .5-.5V6.5" />
    </>
  );
export const IconSave = () =>
  base(
    <>
      <path d="M2.5 2.5h9l2 2v9h-11v-11z" />
      <path d="M5 2.5v3.5h5V2.5" />
      <rect x="5" y="9" width="6" height="4.5" />
    </>
  );
export const IconSaveAs = () =>
  base(
    <>
      <path d="M2.5 2.5h9l2 2v9h-11v-11z" />
      <path d="M5.5 10.5l5-5 1.5 1.5-5 5-2 .5.5-2z" />
    </>
  );
export const IconUndo = () =>
  base(
    <>
      <path d="M2.5 6.5h7a4 4 0 0 1 0 8h-2" />
      <path d="M5.5 3.5l-3 3 3 3" />
    </>
  );
export const IconRedo = () =>
  base(
    <>
      <path d="M13.5 6.5h-7a4 4 0 0 0 0 8h2" />
      <path d="M10.5 3.5l3 3-3 3" />
    </>
  );
export const IconBack = () =>
  base(
    <>
      <path d="M3 8h10.5" />
      <path d="M6.5 4.5L3 8l3.5 3.5" />
    </>
  );
export const IconForward = () =>
  base(
    <>
      <path d="M13 8H2.5" />
      <path d="M9.5 4.5L13 8l-3.5 3.5" />
    </>
  );
export const IconPrev = () =>
  base(
    <path
      d="M8 3.5l-4.5 4.5L8 12.5M12 3.5L7.5 8l4.5 4.5"
      transform="translate(-1.5 0) scale(0.9) translate(1.5 1)"
    />
  );
export const IconChevronUp = () => base(<path d="M3.5 10l4.5-4.5L12.5 10" />);
export const IconChevronDown = () => base(<path d="M3.5 6l4.5 4.5L12.5 6" />);
export const IconZoomIn = () =>
  base(
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5L14 14M5 7h4M7 5v4" />
    </>
  );
export const IconZoomOut = () =>
  base(
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5L14 14M5 7h4" />
    </>
  );
export const IconFitPage = () =>
  base(
    <>
      <rect x="2.5" y="1.5" width="11" height="13" rx="1" />
      <path d="M5.5 5.5h5v5h-5z" />
    </>
  );
export const IconFitWidth = () =>
  base(
    <>
      <rect x="1.5" y="3.5" width="13" height="9" rx="1" />
      <path d="M4 8h8M4 8l1.5-1.5M4 8l1.5 1.5M12 8l-1.5-1.5M12 8l-1.5 1.5" />
    </>
  );
export const IconRotate = () =>
  base(
    <>
      <path d="M13.5 8a5.5 5.5 0 1 1-2-4.2" />
      <path d="M13.5 1.5v3h-3" />
    </>
  );
/** Two arcs rather than one, so it does not read as IconRotate at 16px — the
 * two live side by side in a sidebar and a single arc is the same glyph. */
export const IconRefresh = () =>
  base(
    <>
      <path d="M3.7 5.5A5 5 0 0 1 12.3 5.5" />
      <path d="M9.6 6L12.3 5.5L12.8 2.8" />
      <path d="M12.3 10.5A5 5 0 0 1 3.7 10.5" />
      <path d="M6.4 10L3.7 10.5L3.2 13.2" />
    </>
  );
export const IconSearch = () =>
  base(
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5L14 14" />
    </>
  );
export const IconSidebar = () =>
  base(
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="1" />
      <path d="M5.5 2.5v11" />
    </>
  );
export const IconPages = () =>
  base(
    <>
      <rect x="3" y="2" width="8" height="10.5" rx="0.8" />
      <path d="M5.2 5h3.6M5.2 7.3h3.6M5.2 9.6h2.4" />
    </>
  );
export const IconList = () =>
  base(
    <>
      <circle cx="2.6" cy="4" r="0.9" fill="currentColor" stroke="none" />
      <circle cx="2.6" cy="8" r="0.9" fill="currentColor" stroke="none" />
      <circle cx="2.6" cy="12" r="0.9" fill="currentColor" stroke="none" />
      <path d="M5.5 4h8M5.5 8h8M5.5 12h8" />
    </>
  );
export const IconQed = () =>
  base(
    <>
      <path d="M2.5 3.5h11M2.5 6.5h8.5M2.5 9.5h6" />
      <rect x="10.5" y="10.5" width="3" height="3" rx="0.3" fill="currentColor" />
    </>
  );
/** A printer: paper going in above, sheet coming out below. */
export const IconPrint = () =>
  base(
    <>
      <path d="M4.5 6V2.5h7V6" />
      <rect x="2" y="6" width="12" height="5" rx="1" />
      <path d="M4.5 9.5h7v4h-7z" />
    </>
  );
/** A padlock: password protection. */
export const IconLock = () =>
  base(
    <>
      <rect x="3" y="7" width="10" height="7" rx="1" />
      <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
    </>
  );
/** A framed picture: the artwork a caption belongs to. */
export const IconFigure = () =>
  base(
    <>
      <rect x="2" y="3" width="12" height="10" rx="1" />
      <path d="M2.4 10.6l3.1-3 2.4 2.3 2.3-2.6 3.4 3.7" />
      <circle cx="5.6" cy="6.1" r="1" />
    </>
  );
export const IconSettings = () =>
  base(
    <>
      <circle cx="8" cy="8" r="2.1" />
      <path d="M8 1.5l1 1.6a5.6 5.6 0 0 1 1.5.6l1.8-.4.9 1.6-1.2 1.4c.1.5.1 1 0 1.5l1.2 1.4-.9 1.6-1.8-.4a5.6 5.6 0 0 1-1.5.6l-1 1.6h-1.8l-1-1.6a5.6 5.6 0 0 1-1.5-.6l-1.8.4-.9-1.6 1.2-1.4a5.6 5.6 0 0 1 0-1.5L1.2 4.9l.9-1.6 1.8.4a5.6 5.6 0 0 1 1.5-.6l1-1.6z" />
    </>
  );
export const IconExtension = () =>
  base(
    <path d="M6.3 2.2a1.4 1.4 0 0 1 2.8 0v.9h2.3a.6.6 0 0 1 .6.6v2.3h.9a1.4 1.4 0 0 1 0 2.8h-.9v2.9a.6.6 0 0 1-.6.6H8.8v-1.2a1.4 1.4 0 0 0-2.8 0v1.2H3.1a.6.6 0 0 1-.6-.6V3.7a.6.6 0 0 1 .6-.6h3.2v-.9z" />
  );
export const IconSelect = () => base(<path d="M4 2l8 6-3.5.8L10 13l-2 1-1.5-4L4 12V2z" />);
export const IconHighlight = () =>
  base(
    <>
      <path d="M3 10.5l6-6 2.5 2.5-6 6H3v-2.5z" />
      <path d="M9.5 4l2.5 2.5" />
      <path d="M2 14.5h12" />
    </>
  );
export const IconInk = () => base(<path d="M2 13.5c2-4 3.5-6 5-6s1 3 2.5 3 2-2.5 4.5-5" />);
export const IconRect = () => base(<rect x="2.5" y="4.5" width="11" height="7" rx="0.5" />);
export const IconTextBox = () =>
  base(
    <>
      <rect x="1.5" y="3.5" width="13" height="9" rx="1" />
      <path d="M5 6.5h6M8 6.5v4" />
    </>
  );
export const IconNote = () =>
  base(
    <>
      <path d="M2.5 2.5h11v8h-5l-3 3v-3h-3v-8z" />
      <path d="M5 5.5h6M5 7.75h4" />
    </>
  );
/** A bubble part-shaded: an outline ring with a filled core, which is what
 * the tool does to a drawn bubble rather than what a checkbox looks like. */
export const IconBubble = () =>
  base(
    <>
      <circle cx="8" cy="8" r="5.5" />
      <circle cx="8" cy="8" r="2.75" fill="currentColor" stroke="none" />
    </>
  );
export const IconEdit = () =>
  base(
    <>
      <path d="M9.5 3.5l3 3-7 7H2.5v-3l7-7z" />
      <path d="M8 5l3 3" />
    </>
  );
export const IconImage = () =>
  base(
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="1" />
      <circle cx="5.5" cy="6" r="1.2" />
      <path d="M2.5 12l3.5-3.5 2.5 2.5 3-3 2 2" />
    </>
  );
export const IconForm = () =>
  base(
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="1" />
      <path d="M4 5.5h5M4 8h8M4 10.5h6" />
    </>
  );
export const IconPlus = () => base(<path d="M8 3v10M3 8h10" />);
/** Lines of text with a pen at them: Markup's review mode. */
export const IconMarkup = () =>
  base(
    <>
      <path d="M2.5 4h6M2.5 7h4M2.5 10h2.5" />
      <path d="M12 3.5l1.5 1.5-5.5 5.5-2 .5.5-2 5.5-5.5z" />
      <path d="M2.5 13h11" />
    </>
  );
/** A dashed box: a comment on a region of the page. */
export const IconRegion = () =>
  base(<rect x="2.5" y="3.5" width="11" height="9" rx="1" stroke-dasharray="2 1.75" />);
export const IconTrash = () =>
  base(
    <>
      <path d="M2.5 4.5h11" />
      <path d="M5.5 4.5v-2h5v2" />
      <path d="M4 4.5l.7 9h6.6l.7-9" />
    </>
  );
export const IconDuplicate = () =>
  base(
    <>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1" />
      <path d="M10.5 5.5v-3h-8v8h3" />
    </>
  );
export const IconClose = () => base(<path d="M3.5 3.5l9 9M12.5 3.5l-9 9" />);
export const IconCheck = () => base(<path d="M3 8.5l3.2 3.2L13 4.5" />);
export const IconChevronRight = () => base(<path d="M6 3.5l4.5 4.5L6 12.5" />);
export const IconChevronLeft = () => base(<path d="M10 3.5L5.5 8l4.5 4.5" />);
/** Three dots: the per-row menu on the Projects screen. */
export const IconMore = () =>
  base(
    <>
      <circle cx="3.5" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="12.5" cy="8" r="1" fill="currentColor" stroke="none" />
    </>
  );
export const IconNewWindow = () =>
  base(
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
      <path d="M1.5 5.5h13M8 7.5v4M6 9.5h4" />
    </>
  );
export const IconDetachTab = () =>
  base(
    <>
      <path d="M6.5 2.5h-4a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1v-4M9 1.5h5.5V7M7 9l7.5-7.5" />
    </>
  );
/** An arrow into a tray: bring something in (a project bundle). */
export const IconImport = () =>
  base(
    <>
      <path d="M8 2v8M5 7l3 3 3-3M2.5 10.5v2a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-2" />
    </>
  );
/** Two chevrons pointing on: the toolbar's overflow, as AppKit draws it. */
export const IconOverflow = () =>
  base(
    <>
      <path d="M4 4.5 7.5 8 4 11.5" />
      <path d="M8.5 4.5 12 8l-3.5 3.5" />
    </>
  );
/** Presenting: a screen on a stand. */
export const IconPresent = () =>
  base(
    <>
      <rect x="1.5" y="2.5" width="13" height="8.5" rx="1" />
      <path d="M8 11v2.5M5.5 13.5h5" />
    </>
  );
export const IconPause = () => base(<path d="M5.5 3.5v9M10.5 3.5v9" />);
export const IconPlay = () => base(<path d="M5 3.2v9.6L12.5 8z" />);
/** Two arrows passing: swap which display shows what. */
export const IconSwap = () =>
  base(
    <>
      <path d="M2.5 5.5h10M10 3l2.5 2.5L10 8" />
      <path d="M13.5 10.5h-10M6 8l-2.5 2.5L6 13" />
    </>
  );
/** A curved arrow back: return from a followed link. */
export const IconReturn = () => base(<path d="M6 4.5 3 7.5l3 3M3 7.5h6.5a3.5 3.5 0 0 1 0 7H8" />);
