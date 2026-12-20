/** Tiny in-app modal orchestration (password prompt, unsaved-changes guard,
 * note editing). Native dialogs handle file pick/save; these cover flows the
 * dialog plugin has no primitive for. */
import { createStore } from 'solid-js/store';

export type UnsavedChoice = 'save' | 'discard' | 'cancel';

export interface ExternalLinkChoice {
  open: boolean;
  /** stop asking about this host in future */
  remember: boolean;
}

interface ModalState {
  kind: null | 'password' | 'text' | 'unsaved' | 'error' | 'confirm' | 'external-link';
  message: string;
  /** A text prompt's heading, field label and starting value. */
  title?: string | undefined;
  fieldLabel?: string | undefined;
  value?: string | undefined;
  confirmLabel?: string | undefined;
  /** An unsaved prompt's way out without the changes. */
  discardLabel?: string | undefined;
  /** The confirmed action cannot be taken back: it is drawn destructive and
   * Cancel, not it, answers Return. */
  destructive?: boolean | undefined;
  /** explicitly optional-or-undefined: clearing the modal writes undefined
   * back, which exactOptionalPropertyTypes otherwise rejects */
  link?: { href: string; host: string | null } | undefined;
}

const [modal, setModal] = createStore<ModalState>({ kind: null, message: '' });
export { modal };

/** One sheet shows at a time. Anything asked for while one is up waits its
 * turn rather than replacing it: a replaced prompt would leave its caller
 * awaiting an answer that never comes (a tab stuck "Opening..." forever). */
interface Entry {
  state: ModalState;
  answer: (value: never) => void;
}

const EMPTY: ModalState = {
  kind: null,
  message: '',
  confirmLabel: undefined,
  discardLabel: undefined,
  destructive: undefined,
  link: undefined,
  title: undefined,
  fieldLabel: undefined,
  value: undefined,
};

let current: Entry | null = null;
const waiting: Entry[] = [];

function show<T>(state: ModalState): Promise<T> {
  return new Promise<T>((resolve) => {
    const entry: Entry = { state, answer: resolve as (value: never) => void };
    if (current) {
      waiting.push(entry);
      return;
    }
    current = entry;
    setModal({ ...EMPTY, ...state });
  });
}

/** Answers the sheet on screen, if it is of `kind`, and brings up the next. */
function answer<T>(kind: ModalState['kind'], value: T): void {
  if (!current || current.state.kind !== kind) return;
  const done = current;
  current = waiting.shift() ?? null;
  setModal(current ? { ...EMPTY, ...current.state } : EMPTY);
  (done.answer as (value: T) => void)(value);
}

export function askPassword(message: string): Promise<string | null> {
  return show({ kind: 'password', message });
}

export function resolvePassword(value: string | null) {
  answer('password', value);
}

/** One line of text, such as a page range; null when cancelled. */
export function askText(
  message: string,
  options: { title: string; fieldLabel: string; value?: string; confirmLabel?: string }
): Promise<string | null> {
  return show({
    kind: 'text',
    message,
    title: options.title,
    fieldLabel: options.fieldLabel,
    value: options.value ?? '',
    confirmLabel: options.confirmLabel ?? 'OK',
  });
}

export function resolveText(value: string | null) {
  answer('text', value);
}

export function askUnsaved(
  message: string,
  labels: { save?: string; discard?: string } = {}
): Promise<UnsavedChoice> {
  return show({
    kind: 'unsaved',
    message,
    confirmLabel: labels.save,
    discardLabel: labels.discard,
  });
}

export function resolveUnsaved(choice: UnsavedChoice) {
  answer('unsaved', choice);
}

export interface ConfirmOptions {
  /** See ModalState.destructive. */
  destructive?: boolean;
}

export function askConfirm(
  message: string,
  confirmLabel = 'Confirm',
  options: ConfirmOptions = {}
): Promise<boolean> {
  return show({
    kind: 'confirm',
    message,
    confirmLabel,
    destructive: options.destructive === true,
  });
}

export function resolveConfirm(value: boolean) {
  answer('confirm', value);
}

/** Ask before following a document's link out of the app. The document chose
 * this destination, so the user gets to see it named before anything opens. */
export function askExternalLink(link: {
  href: string;
  host: string | null;
}): Promise<ExternalLinkChoice> {
  return show({ kind: 'external-link', message: '', link });
}

export function resolveExternalLink(choice: ExternalLinkChoice) {
  answer('external-link', choice);
}

/** Shows an error notice, after whatever sheet is already up. */
export function showError(message: string) {
  // The same notice twice in a row says nothing new.
  const last = waiting.at(-1) ?? current;
  if (last?.state.kind === 'error' && last.state.message === message) return;
  void show<void>({ kind: 'error', message });
}

export function dismissError() {
  answer('error', undefined);
}
