/** Which thumbnails are selected, per tab: a click selects one page,
 * Shift-click a range from the last click, Cmd/Ctrl-click adds or removes
 * one, Cmd/Ctrl+A in the sidebar takes them all. Page operations act on the
 * selection when it holds more than one page, else on the page in question.
 *
 * Kept by page id, so it follows pages through reorders, and a page that is
 * deleted simply drops out of it. View state, not document state: it is not
 * undone, saved, or carried to another window. */
import { createSignal, type Accessor, type Setter } from 'solid-js';
import type { PageId } from '../../types/model';

export interface PageSelection {
  ids: ReadonlySet<PageId>;
  /** The page a Shift-click ranges from. */
  anchor: PageId | null;
}

export const NO_SELECTION: PageSelection = { ids: new Set(), anchor: null };

export interface ClickMods {
  /** Shift: a range from the anchor. */
  range: boolean;
  /** Cmd (macOS) or Ctrl: add or remove one page. */
  toggle: boolean;
}

/** The selection after a click on the page at `index` of `pageIds`. Pure. */
export function clickSelection(
  sel: PageSelection,
  pageIds: readonly PageId[],
  index: number,
  mods: ClickMods
): PageSelection {
  const id = pageIds[index];
  if (id === undefined) return sel;
  if (mods.range) {
    const anchorAt = sel.anchor === null ? -1 : pageIds.indexOf(sel.anchor);
    const from = anchorAt < 0 ? index : anchorAt;
    const [a, b] = from <= index ? [from, index] : [index, from];
    const range = pageIds.slice(a, b + 1);
    // Cmd+Shift adds the range to what is there; Shift alone replaces it.
    const ids = new Set(mods.toggle ? [...sel.ids, ...range] : range);
    return { ids, anchor: pageIds[from] ?? id };
  }
  if (mods.toggle) {
    const ids = new Set(sel.ids);
    if (ids.has(id)) ids.delete(id);
    else ids.add(id);
    return { ids, anchor: id };
  }
  return { ids: new Set([id]), anchor: id };
}

export function selectAllPages(pageIds: readonly PageId[]): PageSelection {
  return { ids: new Set(pageIds), anchor: pageIds[0] ?? null };
}

/** The selected pages that still exist, in document order. */
export function selectedIndices(sel: PageSelection, pageIds: readonly PageId[]): number[] {
  const out: number[] = [];
  pageIds.forEach((id, i) => {
    if (sel.ids.has(id)) out.push(i);
  });
  return out;
}

/** The pages an operation on page `index` acts on: the whole selection when
 * `index` is part of a selection of several, else that page alone. */
export function targetsFor(
  sel: PageSelection,
  pageIds: readonly PageId[],
  index: number
): PageId[] {
  const id = pageIds[index];
  if (id === undefined) return [];
  const picked = selectedIndices(sel, pageIds);
  if (picked.length > 1 && sel.ids.has(id)) return picked.map((i) => pageIds[i]!);
  return [id];
}

/** Whether the selection is worth drawing: in edit mode always, while
 * reading only once several pages are picked - a single click there is
 * navigation, and the current-page outline already says where you are. */
export function showsSelection(sel: PageSelection, editMode: boolean): boolean {
  return editMode ? sel.ids.size > 0 : sel.ids.size > 1;
}

const byTab = new WeakMap<object, [Accessor<PageSelection>, Setter<PageSelection>]>();

/** The selection of one tab (any object standing for it). */
export function pageSelectionOf(tab: object): [Accessor<PageSelection>, Setter<PageSelection>] {
  let entry = byTab.get(tab);
  if (!entry) {
    const [get, set] = createSignal<PageSelection>(NO_SELECTION);
    entry = [get, set];
    byTab.set(tab, entry);
  }
  return entry;
}
