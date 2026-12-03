/** The items the user said are not for a project, among those the citation
 * graph suggests for it: per project, kept across sessions.
 *
 * Kept, unlike the item side's Not now (suggestionDismissals.ts): that line
 * shows one suggestion while an item is open, so a fresh offer next session
 * is cheap; this list sits under every visit to the project, and an item
 * waved away there would come back each launch, which is nagging. In
 * localStorage, not the library: it is a view choice, and the suggestions
 * stay read-only in the engine. Storage can be missing or broken: every
 * read and write is wrapped, and a broken store forgets, never throws. */
import { createSignal } from 'solid-js';

export const DISMISSED_KEY = 'speedyf-item-suggestions-dismissed-v1';
/** Per project, the most dismissals kept; the oldest go first. */
const KEEP = 200;

type Dismissed = Readonly<Record<string, readonly string[]>>;

function storage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

function read(): Dismissed {
  try {
    const text = storage()?.getItem(DISMISSED_KEY);
    const parsed: unknown = text ? JSON.parse(text) : null;
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {};
    const out: Record<string, string[]> = {};
    for (const [project, ids] of Object.entries(parsed as Record<string, unknown>)) {
      if (Array.isArray(ids)) out[project] = ids.filter((id) => typeof id === 'string');
    }
    return out;
  } catch {
    return {};
  }
}

const [dismissed, setDismissed] = createSignal<Dismissed>(read());

/** Never suggest `paperId` for `projectId` again. */
export function dismissItemSuggestion(projectId: string, paperId: string): void {
  const now = dismissed();
  const list = now[projectId] ?? [];
  if (list.includes(paperId)) return;
  const next = { ...now, [projectId]: [...list, paperId].slice(-KEEP) };
  setDismissed(next);
  try {
    storage()?.setItem(DISMISSED_KEY, JSON.stringify(next));
  } catch {
    // Full or refused: the choice lasts for this session.
  }
}

/** Whether the user said `paperId` is not for `projectId`. */
export function itemSuggestionDismissed(projectId: string, paperId: string): boolean {
  return dismissed()[projectId]?.includes(paperId) ?? false;
}

/** Re-read the stored choices; for tests. */
export function reloadItemDismissals(): void {
  setDismissed(read());
}
