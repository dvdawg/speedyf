/** The end of a project's list: the items outside it that the citation
 * graph ties to its members, folded under one quiet "Suggested" line.
 *
 * Never files anything by itself. Each row says why in a few words ("cites
 * 3 members, shares 5 references"), with Add and a dismiss that keeps
 * (itemSuggestionDismissals.ts). Nothing shows when nothing is suggested,
 * and the fold starts closed: a list that is the project's own stays the
 * project's own until the user looks. The fold is remembered for the
 * session, across projects. */
import { createSignal, For, Show } from 'solid-js';
import { IconChevronDown, IconChevronRight, IconClose } from '../../components/icons';
import MathText from '../../components/MathText';
import { dismissItemSuggestion } from './itemSuggestionDismissals';
import { openPaper } from './openPaper';
import { projectsStore } from './projectsStore';

const [open, setOpen] = createSignal(false);

/** Fold the section; for tests. */
export function resetSuggestedFold(): void {
  setOpen(false);
}

export default function SuggestedItems() {
  const store = projectsStore;
  const projectId = () => (store.state.scope.kind === 'project' ? store.state.scope.id : null);
  const items = () => store.visibleSuggestions();

  return (
    <Show when={projectId() && items().length > 0}>
      <div class="paper-suggested" role="group" aria-label="Suggested items">
        <button
          type="button"
          class="paper-group-head paper-suggested-head"
          aria-expanded={open()}
          title="Items outside this project that cite, or are cited by, or share references with its members"
          onClick={() => setOpen(!open())}
        >
          <Show when={open()} fallback={<IconChevronRight />}>
            <IconChevronDown />
          </Show>
          <span class="paper-group-name">Suggested</span>
          <span class="paper-group-count">{items().length}</span>
        </button>
        <Show when={open()}>
          <For each={items()}>
            {(item) => (
              <div
                class="paper-row is-suggested"
                classList={{ 'is-selected': store.state.selectedId === item.row.id }}
                onClick={() => store.select(item.row.id)}
                onDblClick={() => void openPaper(item.row.id)}
              >
                <span class="paper-row-main">
                  <MathText class="paper-row-title" text={item.row.title} />
                  <span class="paper-row-meta">{item.reason}</span>
                </span>
                <button
                  type="button"
                  class="paper-mini-btn"
                  aria-label={`Add ${item.row.title} to this project`}
                  onClick={(e) => {
                    e.stopPropagation();
                    void store.addSuggested(item.row.id);
                  }}
                >
                  Add
                </button>
                <button
                  type="button"
                  class="paper-suggested-dismiss"
                  aria-label={`Not for this project: ${item.row.title}`}
                  title="Not for this project"
                  onClick={(e) => {
                    e.stopPropagation();
                    const id = projectId();
                    if (id) dismissItemSuggestion(id, item.row.id);
                  }}
                >
                  <IconClose />
                </button>
              </div>
            )}
          </For>
        </Show>
      </div>
    </Show>
  );
}
