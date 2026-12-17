/** The keyboard while presenting: arrows, Space and Page Up/Down (what
 * clickers send), blanking, the grid, typed slide numbers. Captured ahead of
 * the app's own shortcuts, which a talk has no use for. */
import { anySheetOpen } from '../../components/sheetsOpen';
import {
  clearTyped,
  commitTyped,
  endOfTalk,
  firstSlide,
  goBackFromLink,
  next,
  present,
  previous,
  setGrid,
  stopPresenting,
  swapDisplays,
  toggleBlank,
  toggleTimer,
  typeDigit,
} from './presentStore';

const isMac = typeof navigator !== 'undefined' && /mac/i.test(navigator.userAgent);

function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.closest('input, textarea, select') !== null)
  );
}

/** What a key does while presenting; false when it is not one of ours. */
export function presentKey(
  e: Pick<KeyboardEvent, 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>
): boolean {
  const mod = isMac ? e.metaKey : e.ctrlKey;
  const k = e.key;
  if ((mod && k === '[') || (e.altKey && !mod && k === 'ArrowLeft')) {
    goBackFromLink();
    return true;
  }
  if (mod || e.altKey) return false;
  switch (k) {
    case 'ArrowRight':
    case 'ArrowDown':
    case 'PageDown':
    case ' ':
    case 'n':
    case 'N':
      if (k === ' ' && e.shiftKey) previous();
      else next();
      return true;
    case 'ArrowLeft':
    case 'ArrowUp':
    case 'PageUp':
    case 'Backspace':
      previous();
      return true;
    case 'Enter':
      if (!commitTyped()) next();
      return true;
    case 'Home':
      firstSlide();
      return true;
    case 'End':
      endOfTalk();
      return true;
    case 'b':
    case 'B':
    case '.':
      toggleBlank('black');
      return true;
    case 'w':
    case 'W':
    case ',':
      toggleBlank('white');
      return true;
    case 'g':
    case 'G':
      setGrid(!present.grid);
      return true;
    case 'p':
    case 'P':
      toggleTimer();
      return true;
    case 'x':
    case 'X':
      void swapDisplays();
      return true;
    case 'Escape':
      if (present.typed) clearTyped();
      else if (present.grid) setGrid(false);
      else void stopPresenting();
      return true;
    default:
      if (/^[0-9]$/.test(k)) {
        typeDigit(k);
        return true;
      }
      return false;
  }
}

/** Installs the handler; it does nothing until a presentation starts. */
export function installPresentKeys(): () => void {
  const handler = (e: KeyboardEvent) => {
    if (!present.active || anySheetOpen()) return;
    if (isTyping(e.target)) {
      if (e.key === 'Escape') {
        (e.target as HTMLElement).blur();
        e.preventDefault();
        e.stopImmediatePropagation();
      }
      return;
    }
    if (presentKey(e)) {
      e.preventDefault();
      e.stopImmediatePropagation();
    } else if (!(isMac ? e.metaKey : e.ctrlKey)) {
      // Nothing else reaches the document underneath.
      e.stopImmediatePropagation();
    }
  };
  window.addEventListener('keydown', handler, true);
  return () => window.removeEventListener('keydown', handler, true);
}
