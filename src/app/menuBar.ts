/** The macOS menu bar, as data built from the command registry.
 *
 * Every item that does something in SpeedyF is a reference to a command in
 * `commands.ts`: its title, its key, whether it is enabled and whether it is
 * checked are all read from that one entry, so the menu bar and the command
 * palette cannot disagree. What is here is only where each command sits.
 * The rest are the operating system's own items (Services, Hide, Cut, Copy,
 * Paste, Minimize...), which act on whatever has focus.
 *
 * Pure: `appMenu.ts` turns this into native menus and keeps them current. */
import { commandById, type Command, type CommandCtx } from './commands';

/** The operating system's own menu items. */
export type NativeItem =
  | 'Services'
  | 'Hide'
  | 'HideOthers'
  | 'ShowAll'
  | 'Undo'
  | 'Redo'
  | 'Cut'
  | 'Copy'
  | 'Paste'
  | 'SelectAll'
  | 'Minimize'
  | 'Maximize'
  | 'Fullscreen'
  | 'BringAllToFront'
  | 'CloseWindow';

export type MenuNode =
  | {
      kind: 'command';
      id: string;
      /** Commands tried before `id` when it is chosen; the item is enabled
       * when any of them is. Find reaches the Projects graph's find first,
       * as Cmd+F does. */
      before?: readonly string[];
      /** `before` applies only on the Home and Projects screens, where no
       * document tab shows: the library's Undo is not the document's. */
      beforeAtHome?: boolean;
      /** Undo and Redo act on a focused text field before the document. */
      textEditing?: 'undo' | 'redo';
    }
  | { kind: 'separator' }
  | { kind: 'native'; item: NativeItem }
  | { kind: 'about' }
  | { kind: 'quit' }
  | { kind: 'recent' }
  | { kind: 'submenu'; text: string; items: readonly MenuNode[]; role?: 'window' | 'help' };

const cmd = (id: string, extra?: Partial<Extract<MenuNode, { kind: 'command' }>>): MenuNode => ({
  kind: 'command',
  id,
  ...extra,
});
/** A label as the native menu must be given it. The menu library reads `&`
 * as a Windows access-key marker and drops it on every platform, which made
 * "Fill & Sign" read "Fill  Sign"; a doubled `&&` is its literal ampersand. */
export const nativeLabel = (text: string): string => text.replace(/&/g, '&&');

const sep: MenuNode = { kind: 'separator' };
const native = (item: NativeItem): MenuNode => ({ kind: 'native', item });
const submenu = (text: string, items: readonly MenuNode[], role?: 'window' | 'help'): MenuNode => ({
  kind: 'submenu',
  text,
  items,
  ...(role ? { role } : {}),
});

const APP_MENU: MenuNode = submenu('SpeedyF', [
  { kind: 'about' },
  cmd('app.installUpdate'),
  sep,
  cmd('app.settings'),
  sep,
  native('Services'),
  sep,
  native('Hide'),
  native('HideOthers'),
  native('ShowAll'),
  sep,
  { kind: 'quit' },
]);

const DOCUMENT_MENUS: readonly MenuNode[] = [
  submenu('File', [
    cmd('file.newWindow'),
    cmd('file.open'),
    cmd('library.quickOpen'),
    { kind: 'recent' },
    sep,
    cmd('file.closeTab'),
    cmd('file.closeWindow'),
    cmd('file.closeOtherTabs'),
    cmd('file.closeTabsToTheRight'),
    cmd('file.reopenClosedTab'),
    sep,
    cmd('file.save'),
    cmd('file.saveAs'),
    cmd('file.saveRecognizedText'),
    sep,
    cmd('compare.with'),
    cmd('compare.last'),
    sep,
    cmd('forms.importData'),
    cmd('forms.exportData'),
    cmd('markup.export'),
    cmd('markup.copyText'),
    cmd('file.copyAnnotationsMarkdown'),
    cmd('notepad.exportMarkdown'),
    cmd('notepad.copyLatex'),
    sep,
    cmd('file.print'),
  ]),
  submenu('Edit', [
    cmd('edit.undo', { before: ['library.undo'], beforeAtHome: true, textEditing: 'undo' }),
    cmd('edit.redo', { before: ['library.redo'], beforeAtHome: true, textEditing: 'redo' }),
    sep,
    native('Cut'),
    native('Copy'),
    native('Paste'),
    native('SelectAll'),
    cmd('edit.deleteSelection'),
    sep,
    cmd('search.findInDocument', { before: ['library.findInGraph'] }),
    cmd('search.library'),
    sep,
    cmd('library.copyCiteKey'),
    cmd('library.copyCiteSelection'),
    cmd('library.copyBibtex'),
  ]),
  submenu('View', [
    cmd('view.zoomIn'),
    cmd('view.zoomOut'),
    cmd('view.actualSize'),
    cmd('view.fitPage'),
    cmd('view.fitWidth'),
    cmd('view.rotateView'),
    submenu('Page Layout', [
      cmd('view.layoutSingle'),
      cmd('view.layoutTwo'),
      cmd('view.layoutTwoCover'),
    ]),
    sep,
    cmd('view.toggleSidebar'),
    submenu('Sidebar', [
      cmd('panel.pages'),
      cmd('panel.outline'),
      cmd('panel.formal'),
      cmd('panel.figures'),
      cmd('panel.notes'),
      cmd('library.showPaperPanel'),
      sep,
      cmd('signatures.showPanel'),
      cmd('panel.formFields'),
    ]),
    cmd('view.toggleReaderPane'),
    sep,
    submenu('Theme', [
      cmd('settings.themeLight'),
      cmd('settings.themeDark'),
      cmd('settings.themeSystem'),
    ]),
    cmd('settings.toggleSleepyf'),
    cmd('settings.toggleInvertPages'),
    cmd('settings.toggleHighlightFields'),
    cmd('settings.toggleLowMemory'),
    sep,
    cmd('view.commandPalette'),
    sep,
    cmd('view.present'),
    native('Fullscreen'),
  ]),
  submenu('Go', [
    cmd('nav.back'),
    cmd('nav.forward'),
    sep,
    cmd('nav.nextPage'),
    cmd('nav.previousPage'),
    sep,
    cmd('file.goHome'),
    cmd('library.goToProjects'),
    cmd('library.switchLaunchScreen'),
  ]),
  submenu('Tools', [
    cmd('tools.select'),
    cmd('tools.highlight'),
    cmd('tools.ink'),
    cmd('tools.rect'),
    cmd('tools.textbox'),
    cmd('tools.note'),
    cmd('tools.bubble'),
    sep,
    cmd('markup.toggle'),
    cmd('markup.comment'),
    cmd('markup.typo'),
    cmd('markup.region'),
    sep,
    cmd('tools.forgetContributedText'),
  ]),
  submenu('Document', [
    cmd('page.rotateRight'),
    cmd('page.rotateLeft'),
    cmd('page.duplicate'),
    cmd('page.addBlank'),
    cmd('page.insertFromFile'),
    cmd('page.extract'),
    cmd('page.delete'),
    sep,
    cmd('page.toggleEditMode'),
    cmd('page.addImage'),
    sep,
    submenu('Forms', [
      cmd('forms.prepare'),
      cmd('forms.autodetect'),
      cmd('forms.flatten'),
      cmd('forms.reset'),
    ]),
    submenu('Fill & Sign', [
      cmd('sign.fill'),
      cmd('sign.fillCheck'),
      cmd('sign.fillCross'),
      cmd('sign.fillDot'),
      cmd('sign.fillLine'),
      cmd('sign.fillCircle'),
      cmd('sign.fillDate'),
      sep,
      cmd('sign.place'),
      cmd('sign.placeInitials'),
      cmd('sign.addSignature'),
      cmd('sign.addInitials'),
      cmd('sign.menu'),
      cmd('sign.flatten'),
      sep,
      cmd('sign.certificate'),
    ]),
    submenu('Redact', [
      cmd('redact.tool'),
      cmd('redact.selection'),
      cmd('redact.find'),
      cmd('redact.apply'),
      cmd('redact.cancelApply'),
      sep,
      cmd('protect.removeHidden'),
    ]),
    sep,
    cmd('file.protect'),
  ]),
  submenu('Library', [
    cmd('library.showAllItems'),
    cmd('library.showNotFiled'),
    cmd('library.showOtherPdfs'),
    cmd('library.showNewItems'),
    cmd('library.showLibraryHealth'),
    sep,
    cmd('library.lookup'),
    sep,
    cmd('library.newProject'),
    cmd('library.renameProject'),
    cmd('library.deleteProject'),
    cmd('library.importProjectBundle'),
    cmd('library.exportProjectBib'),
    cmd('library.exportProjectBundle'),
    cmd('library.syncProjectBib'),
    cmd('library.stopSyncingProjectBib'),
    sep,
    cmd('library.lookUpAll'),
    cmd('library.lookUpProject'),
    cmd('library.lookUpByTitle'),
    cmd('library.searchProjectFullText'),
    sep,
    cmd('library.mergeSelected'),
    cmd('library.splitItem'),
    cmd('library.markAsItem'),
    cmd('library.markNotItem'),
    cmd('library.addToSuggestedProject'),
    sep,
    cmd('library.toggleGraphView'),
    cmd('library.fitGraph'),
    cmd('library.findInGraph'),
    cmd('library.resetGraphLayout'),
    cmd('library.showItemInGraph'),
    cmd('library.leaveGraphFocus'),
  ]),
  submenu(
    'Window',
    [
      native('Minimize'),
      native('Maximize'),
      sep,
      cmd('nav.nextTab'),
      cmd('nav.previousTab'),
      cmd('file.detachTab'),
      sep,
      native('BringAllToFront'),
    ],
    'window'
  ),
  submenu('Help', [cmd('view.keyboardShortcuts')], 'help'),
];

/** The whole menu bar. Every window is a document window: Settings is a
 * page of Home (HomeScreen.tsx), not a window with menus of its own. */
export function menuBar(): MenuNode[] {
  return [APP_MENU, ...DOCUMENT_MENUS];
}

/** Every command id the menu bar references, in order. */
export function menuCommandIds(nodes: readonly MenuNode[]): string[] {
  const ids: string[] = [];
  for (const node of nodes) {
    if (node.kind === 'command') ids.push(node.id);
    else if (node.kind === 'submenu') ids.push(...menuCommandIds(node.items));
  }
  return ids;
}

/** A command chord in the registry's neutral form (`mod+shift+s`) as a menu
 * accelerator (`CmdOrCtrl+Shift+S`). Only chords with a modifier: a menu
 * that took Backspace or PageDown for itself would take them from every text
 * field too. */
export function toAccelerator(spec: string): string | null {
  const parts = spec.toLowerCase().split('+');
  const key = parts.pop();
  if (!key || parts.length === 0) return null;
  const modifiers: Record<string, string> = {
    mod: 'CmdOrCtrl',
    ctrl: 'Ctrl',
    shift: 'Shift',
    alt: 'Alt',
  };
  const mods = parts.map((part) => modifiers[part]);
  if (mods.some((m) => m === undefined)) return null;
  const named: Record<string, string> = {
    plus: '=',
    minus: '-',
    tab: 'Tab',
    backspace: 'Backspace',
    delete: 'Delete',
    escape: 'Escape',
    enter: 'Enter',
    space: 'Space',
    pageup: 'PageUp',
    pagedown: 'PageDown',
    arrowleft: 'Left',
    arrowright: 'Right',
    arrowup: 'Up',
    arrowdown: 'Down',
  };
  const keyName = named[key] ?? (/^[a-z0-9]$/.test(key) ? key.toUpperCase() : key);
  if (!/^([A-Z0-9]|[[\],./;'`\\=-]|[A-Z][a-zA-Z]+)$/.test(keyName)) return null;
  return [...mods, keyName].join('+');
}

/** What a command item shows right now. */
export interface ItemState {
  text: string;
  enabled: boolean;
  /** Absent for a command that is not a toggle or a choice. */
  checked?: boolean;
  accelerator: string | null;
}

/** The commands a node runs, in the order they are tried. */
export function commandChain(
  node: Extract<MenuNode, { kind: 'command' }>,
  ctx: CommandCtx
): Command[] {
  const before = node.beforeAtHome && ctx.tab !== null ? [] : (node.before ?? []);
  return [...before, node.id]
    .map((id) => commandById(id))
    .filter((c): c is Command => c !== undefined);
}

/** A palette title as it reads inside a submenu. The palette needs the area
 * ("Redact: Apply Redactions..."); inside the Redact menu that prefix only
 * repeats the menu's own name. */
export function menuText(title: string, submenuText?: string): string {
  if (!submenuText) return title;
  const prefix = `${submenuText}: `;
  return title.startsWith(prefix) ? title.slice(prefix.length) : title;
}

/** A command item's state, read from the registry. `typing` is whether a
 * text field has focus, where Undo and Redo always have something to do.
 * `submenuText` is the name of the submenu the item sits in. */
export function itemState(
  node: Extract<MenuNode, { kind: 'command' }>,
  ctx: CommandCtx,
  typing = false,
  submenuText?: string
): ItemState | null {
  const command = commandById(node.id);
  if (!command) return null;
  const enabled =
    (typing && node.textEditing !== undefined) ||
    commandChain(node, ctx).some((c) => c.enabled(ctx));
  const state: ItemState = {
    text: menuText(command.title, submenuText),
    enabled,
    accelerator: command.shortcut ? toAccelerator(command.shortcut) : null,
  };
  if (command.checked) state.checked = command.checked(ctx);
  return state;
}

/** The first command of a node's chain that can run now. */
export function commandToRun(
  node: Extract<MenuNode, { kind: 'command' }>,
  ctx: CommandCtx
): Command | null {
  return commandChain(node, ctx).find((c) => c.enabled(ctx)) ?? null;
}
