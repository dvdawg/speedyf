/** The header row while comparing: with what, how it is shown, and the way
 * from one change to the next. */
import { Show } from 'solid-js';
import IconButton from '../../components/IconButton';
import { IconChevronDown, IconChevronUp, IconClose } from '../../components/icons';
import type { TabRecord } from '../../stores/tabsStore';
import {
  changesOf,
  changesOnly,
  comparedWith,
  compareWithFile,
  compareWithPath,
  currentChange,
  heldVersion,
  knownVersion,
  nothingToShow,
  pickedFile,
  renumberedNote,
  setChangesOnly,
  showChanges,
  type OldVersion,
} from './compareStore';
import { closeCompare, goToChange, stepChange } from './reveal';

const untilLabel = (old: OldVersion) => {
  const time = new Date(old.until ?? 0).toLocaleTimeString([], {
    hour: 'numeric',
    minute: '2-digit',
  });
  // Some locales put a narrow no-break space before AM.
  return `version until ${time.replace(/\s/g, ' ')}`;
};

export default function CompareTools(props: { tab: TabRecord }) {
  const list = () => changesOf(props.tab);
  const none = () => list().length === 0;
  const at = () => list().findIndex((c) => c.id === currentChange(props.tab));

  /** An earlier version that was found, unless it is the file on show. */
  const earlier = () => {
    const known = knownVersion(props.tab);
    return known && !known.newer && pickedFile(props.tab)?.name !== known.name ? known : null;
  };

  const choose = (select: HTMLSelectElement) => {
    const value = select.value;
    // The choice shown is the one in force: picking a file may be cancelled.
    select.value = comparedWith(props.tab) ?? 'held';
    if (value === 'pick') void compareWithFile(props.tab);
    else if (value === 'known') {
      const known = earlier();
      if (known) void compareWithPath(props.tab, known.path);
    } else if (value !== comparedWith(props.tab)) {
      void showChanges(props.tab, value === 'file' ? 'file' : 'held');
    }
  };
  const show = (only: boolean) => {
    if (only === changesOnly(props.tab)) return;
    setChangesOnly(props.tab, only);
    const id = currentChange(props.tab);
    if (!only && id !== null) goToChange(props.tab, id, true);
  };

  return (
    <div class="cmp-tools">
      <label>
        <span>Compared with</span>
        <select value={comparedWith(props.tab) ?? 'held'} onChange={(e) => choose(e.currentTarget)}>
          <Show when={heldVersion(props.tab)}>
            {(old) => <option value="held">{untilLabel(old())}</option>}
          </Show>
          <Show when={pickedFile(props.tab)}>
            {(old) => <option value="file">{old().name}</option>}
          </Show>
          <Show when={earlier()}>{(known) => <option value="known">{known().name}</option>}</Show>
          <option value="pick">another PDF...</option>
        </select>
      </label>
      <div class="prepare-segmented" role="group" aria-label="Show">
        <button
          type="button"
          classList={{ 'is-active': !changesOnly(props.tab) }}
          aria-pressed={!changesOnly(props.tab)}
          onClick={() => show(false)}
        >
          Full pages
        </button>
        <button
          type="button"
          classList={{ 'is-active': changesOnly(props.tab) }}
          aria-pressed={changesOnly(props.tab)}
          onClick={() => show(true)}
        >
          Changes only
        </button>
      </div>
      <span class="cmp-count" aria-live="polite" title={renumberedNote(props.tab) ?? undefined}>
        {nothingToShow(props.tab) ??
          (at() < 0 ? `${list().length}` : `${at() + 1} of ${list().length}`)}
      </span>
      <span class="cmp-steps">
        <IconButton
          label="Previous change"
          disabled={none()}
          onClick={() => stepChange(props.tab, -1)}
        >
          <IconChevronUp />
        </IconButton>
        <IconButton label="Next change" disabled={none()} onClick={() => stepChange(props.tab, 1)}>
          <IconChevronDown />
        </IconButton>
        <IconButton label="Stop comparing" onClick={() => closeCompare(props.tab)}>
          <IconClose />
        </IconButton>
      </span>
    </div>
  );
}
