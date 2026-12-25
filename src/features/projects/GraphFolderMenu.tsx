/** The graph's Folders popover, for a project kept in a folder with
 * subfolders: tick the ones to draw, and the graph narrows to their
 * items, laid out afresh. None ticked draws them all. Escape or a press
 * outside closes it; focus starts on its first box. */
import { For, onMount } from 'solid-js';

export default function GraphFolderMenu(props: {
  /** Each subfolder and how many of the graph's items it holds, by name. */
  folders: readonly (readonly [string, number])[];
  picked: ReadonlySet<string>;
  onPick: (next: ReadonlySet<string>) => void;
  onClose: (refocus?: boolean) => void;
  ref?: (el: HTMLDivElement) => void;
}) {
  let el: HTMLDivElement | undefined;
  onMount(() => el?.querySelector<HTMLElement>('input')?.focus());
  const toggle = (name: string, on: boolean) => {
    const next = new Set(props.picked);
    if (on) next.add(name);
    else next.delete(name);
    props.onPick(next);
  };
  return (
    <div
      ref={(node) => {
        el = node;
        props.ref?.(node);
      }}
      class="graph-view-menu graph-folder-menu"
      role="dialog"
      aria-label="Folders"
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.preventDefault();
        e.stopPropagation();
        props.onClose(true);
      }}
    >
      <For each={props.folders}>
        {([name, count]) => (
          <label class="graph-folder-row">
            <input
              type="checkbox"
              checked={props.picked.has(name)}
              onChange={(e) => toggle(name, e.currentTarget.checked)}
            />
            <span class="graph-folder-name">{name}</span>
            <span class="graph-folder-count">{count}</span>
          </label>
        )}
      </For>
      <button
        type="button"
        class="graph-folder-all"
        disabled={props.picked.size === 0}
        onClick={() => props.onPick(new Set())}
      >
        Show all
      </button>
    </div>
  );
}
