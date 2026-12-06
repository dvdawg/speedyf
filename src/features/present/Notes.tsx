/** The notes for the slide showing: what the PDF carries (Beamer's
 * `\note`, through the slide provider), then your own, typed here and kept
 * beside the PDF. Fills the rest of the presenter's column. */
import { Show } from 'solid-js';
import { slideAt } from './deck';
import { deck, presentingTab, providedNotes } from './presentStore';
import { notesWritable, setTypedNote, typedNote } from './notesStore';

export default function Notes(props: { page: number }) {
  const slide = () => slideAt(deck(), props.page);
  const provided = () => providedNotes(props.page);
  const mine = () => typedNote(deck(), slide());
  const srcOf = (page: number) =>
    presentingTab()?.documentStore.state.pages[page]?.srcIndex ?? null;
  return (
    <div class="presenter-notes">
      <Show when={provided()}>
        {(text) => (
          <>
            <div class="presenter-notes-pdf">{text()}</div>
            <hr />
          </>
        )}
      </Show>
      <div class="presenter-notes-mine" classList={{ 'is-empty': mine() === '' }}>
        <textarea
          value={mine()}
          placeholder="Add a note"
          spellcheck={false}
          aria-label="Your notes for this slide"
          title={notesWritable() ? undefined : 'These notes are not saved for this document'}
          onInput={(e) => setTypedNote(deck(), slide(), e.currentTarget.value, srcOf)}
        />
      </div>
    </div>
  );
}
