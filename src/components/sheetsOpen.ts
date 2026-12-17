/** Whether any sheet is up: the modal store's prompts, or one of the feature
 * dialogs with a store of its own (see Modals.tsx). Keep in step with the
 * sheets Modals.tsx mounts. A sheet owns the keyboard, so app-wide shortcuts
 * must not fire behind it. */
import { modal } from '../stores/modalStore';
import { printState } from '../features/print/printStore';
import { signState } from '../features/sign/signStore';
import { redactState } from '../features/protect/redact/redactStore';
import { sanitizeState } from '../features/protect/sanitize/sanitizeStore';
import { protectTab } from '../features/protect/protectStore';
import { certState } from '../features/sign/certificate/certStore';
import { updateSheetOpen } from '../features/update/updateStore';

export function anySheetOpen(): boolean {
  return (
    modal.kind !== null ||
    updateSheetOpen() ||
    printState.open ||
    signState.dialog !== null ||
    redactState.panelOpen ||
    sanitizeState.open ||
    protectTab() !== null ||
    certState.open
  );
}
