/** Everything SpeedyF can be asked to do, as data.
 *
 * One registry, two readers: `shortcuts.ts` binds keys to entries here, and a
 * command palette can search the same list. Before this existed each action
 * was written inline in the key handler, which meant the keyboard was the only
 * way to reach any of them — and that most of the app (every annotation tool,
 * every page operation, every panel) could not be reached that way at all.
 *
 * A command is deliberately *not* a key binding. Which keys reach it, and
 * whether they survive a focused text field, are dispatch concerns that live
 * with the keymap; the same command is reached by two different chords in more
 * than one case.
 */
import { getCurrentWindow } from '@tauri-apps/api/window';
import { newWindow } from '../features/windows/windowController';
import { openSettings } from '../features/home/openSettings';
import { openPalette } from '../features/palette/paletteStore';
import { saveDocument } from '../features/document/controller';
import {
  closeOtherTabs,
  closeTab,
  closeTabsToTheRight,
  cycleTab,
  detachTab,
  goHome,
  openFromDialog,
  reopenClosedTab,
} from '../features/document/tabsController';
import { closedTabCount } from '../features/document/closedTabs';
import { addBlankPageAfter, addImageFromDialog } from '../features/editor/editorActions';
import {
  canDeletePages,
  deletePages,
  duplicatePages,
  extractPages,
  insertPagesFromFile,
  pageTargets,
  rotatePages,
} from '../features/editor/pageActions';
import { copyAnnotationsMarkdown, hasAnnotations } from '../features/annotations/copyAnnotations';
import { readerPanes } from '../features/extensions/extensionStore';
import { shownPane, toggleReaderPane } from '../features/extensions/surfaces';
import { setActiveTool, toolState, type Tool } from '../features/annotations/toolStore';
import { beginPrint } from '../features/print/printStore';
import { openProtect } from '../features/protect/protectStore';
import { allows, COMMAND_RIGHTS, deniedReason } from '../features/protect/permissions';
import {
  effectiveTheme,
  settings,
  sleepyActive,
  toggleSleepy,
  updateSettings,
} from '../stores/settings';
import { forgetContributedText } from '../features/extensions/extensionStore';
import { formInfo, isFillable } from '../features/forms/formStore';
import { resetForm } from '../features/forms/formNav';
import {
  activePaper,
  activePaperKnown,
  refreshActivePaper,
} from '../features/projects/activePaper';
import { engine } from '../lib/transport/engine';
import { stepPage, type PageLayoutMode } from '../lib/coordinates/layout';
import { openQuickOpen } from '../features/palette/quickOpenStore';
import {
  citeSelection,
  copyCite,
  copyListSelection,
  COPIED_CITE,
} from '../features/projects/citeSelection';
import { flashStatus } from '../stores/statusMessage';
import { PROJECT_COMMANDS } from '../features/projects/projectCommands';
import { NOTE_EXPORT_COMMANDS } from '../features/extensions/noteExportCommands';
import { COMPARE_COMMANDS, pageSheet } from '../features/compare/compareCommands';
import { MARKUP_COMMANDS } from '../features/markup/markupCommands';
import { SIGN_COMMANDS } from '../features/sign/signCommands';
import { PREPARE_COMMANDS } from '../features/prepare/prepareCommands';
import { SIGNATURE_COMMANDS } from '../features/signatures/signatureCommands';
import { REDACT_COMMANDS } from '../features/protect/redact/redactCommands';
import { setUi, ui, type SidebarMode } from '../stores/uiStore';
import { screen, showScreen } from '../stores/screenStore';
import { tabsStore, type TabRecord } from '../stores/tabsStore';
import type { Paper } from '../types/engine';
import { canGoBack, canGoForward, goBack, goForward } from '../features/viewer/navHistory';
import { toggleShortcutSheet } from '../features/shortcuts/shortcutSheetStore';
import { startPresenting } from '../features/present/presentStore';
import { checkForUpdates, updateState } from '../features/update/updateStore';
import { CANT_UPDATE, menuTitle } from '../features/update/updateText';
import { hasRecognizedText } from '../features/ocr/ocrStore';

/** Listed rather than only typed so a test can check every group is used —
 * an empty heading is a palette section nobody can reach. */
export const COMMAND_GROUPS = [
  'File',
  'Edit',
  'Tools',
  'Page',
  'View',
  'Panels',
  'Library',
  'Settings',
  'Search',
  'Navigate',
] as const;

export type CommandGroup = (typeof COMMAND_GROUPS)[number];

/** What a command is allowed to know. Everything else is reachable through the
 * tab, so this stays one field rather than a snapshot that can drift. */
export interface CommandCtx {
  tab: TabRecord | null;
}

export interface Command {
  id: string;
  title: string;
  group: CommandGroup;
  /** Matched by a palette search, never displayed. */
  keywords?: readonly string[];
  /** Platform-neutral spec such as `mod+shift+s`, rendered by
   * `formatShortcut`. Display only — `shortcuts.ts` owns the real binding. */
  shortcut?: string;
  enabled(ctx: CommandCtx): boolean;
  /** For a command that turns something on or picks one of several: whether
   * that is what is in effect now. The menu bar draws it as a checkmark. */
  checked?(ctx: CommandCtx): boolean;
  run(ctx: CommandCtx): void;
  /** Why this is unavailable, when the generic reason would be wrong. */
  disabledReason?: string;
}

export { formatShortcut } from './shortcutLabel';

/** What to tell someone about a command they cannot run right now.
 *
 * Generic by default: forty per-command strings would be forty pieces of copy
 * to keep true, for a state most of them never reach.
 */
export function describeDisabled(command: Command, ctx: CommandCtx): string {
  const right = COMMAND_RIGHTS[command.id];
  const denied = right ? deniedReason(state(ctx)?.protection, right) : null;
  if (denied && loaded(ctx)) return denied;
  if (command.disabledReason) return command.disabledReason;
  if (!ctx.tab || !loaded(ctx)) return 'no document open';
  if (command.group === 'Edit' && state(ctx)?.selected == null) return 'nothing selected';
  return 'unavailable here';
}

const state = (ctx: CommandCtx) => ctx.tab?.documentStore.state ?? null;
const loaded = (ctx: CommandCtx) => state(ctx)?.loaded === true;

/** The page the viewport is currently on, clamped — pages can be deleted out
 * from under a stale index. */
function currentPage(ctx: CommandCtx) {
  const tab = ctx.tab;
  const s = state(ctx);
  if (!tab || !s || s.pages.length === 0) return null;
  return s.pages[Math.min(tab.viewport.state.currentPage, s.pages.length - 1)] ?? null;
}

function tool(id: string, title: string, value: Tool, keywords: string[]): Command {
  return {
    id,
    title,
    group: 'Tools',
    keywords,
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && toolState.active === value,
    run: () => setActiveTool(value),
  };
}

function panel(id: string, title: string, mode: SidebarMode, keywords: string[]): Command {
  return {
    id,
    title,
    group: 'Panels',
    keywords,
    enabled: (ctx) => ctx.tab !== null,
    checked: (ctx) => ctx.tab !== null && ui.sidebarOpen && ui.sidebarMode === mode,
    run: () => setUi({ sidebarOpen: true, sidebarMode: mode }),
  };
}

/** Open the Paper panel, where the cite key and the BibTeX entry are visible
 * with Copy buttons of their own. The fallback for every Library command that
 * could not finish: there is no status-bar API for ad hoc text, and the worst
 * outcome of a copy is a silent one. */
function showPaperPanel(): void {
  setUi({ sidebarOpen: true, sidebarMode: 'paper' });
}

const hasIdentifier = (paper: Paper | null) =>
  paper !== null && (paper.doi !== null || paper.arxiv !== null);

/** What a lookup can be run for: a record the scan (or the user) takes for a
 * paper, with something to send. A manual in the library has neither. */
const lookupable = (paper: Paper | null) => hasIdentifier(paper) && paper!.isPaper;

/** The active document's paper record: the cached one when the Paper panel
 * has fetched it, otherwise a round trip. Null when the file is outside the
 * library or the engine could not say. */
async function paperForActiveTab(): Promise<Paper | null> {
  if (activePaperKnown()) return activePaper();
  try {
    return await refreshActivePaper();
  } catch {
    return null;
  }
}

/** Copy something derived from the active paper.
 *
 * A clipboard write only succeeds inside the user gesture that asked for it,
 * and WebKit's window for that is shorter than a round trip to the engine
 * (EXTENSIONS.md, "Clipboard timing"). So the common path is synchronous: the
 * Paper panel keeps the record cached and the key is written at once. When
 * nothing is cached — the panel has never been shown for this document — or
 * when the text itself needs the engine, as BibTeX does, the write lands after
 * an await and may be refused. That case, and a file with no record at all,
 * both end in the Paper panel, where the same text can be copied by hand.
 */
async function copyFromPaper(
  text: (paper: Paper) => string | Promise<string>,
  said: string
): Promise<void> {
  const paper = await paperForActiveTab();
  if (!paper) {
    showPaperPanel();
    return;
  }
  let value: string;
  try {
    value = await text(paper);
  } catch {
    showPaperPanel();
    return;
  }
  try {
    await navigator.clipboard.writeText(value);
  } catch {
    showPaperPanel();
    return;
  }
  // Nothing on screen changes for a copy by key or palette: say it.
  flashStatus(said);
}

/** \cite{} for the Projects list's selection when the list is showing
 * and has one, else for the open document's item. The selection's keys are
 * in memory, so that write lands inside the key press; the open item's goes
 * through `paperForActiveTab` as Copy Cite Key does. Keys are pinned after
 * the write (citeSelection.ts). */
async function copyCiteSelection(ctx: CommandCtx): Promise<void> {
  if (ctx.tab === null && copyListSelection()) return;
  const paper = await paperForActiveTab();
  if (!paper || !(await copyCite([paper]))) showPaperPanel();
  else flashStatus(COPIED_CITE);
}

async function lookUpActivePaper(): Promise<void> {
  const paper = await paperForActiveTab();
  if (!paper || !lookupable(paper)) {
    showPaperPanel();
    return;
  }
  try {
    // The result arrives as a change event; nothing to show here.
    await engine.libraryLookup(paper.id, 'id');
  } catch {
    showPaperPanel();
  }
}

/** Page commands act on the pages selected in the sidebar when there are
 * several, else on the current page (see pageActions.ts). */
function rotate(id: string, title: string, delta: 90 | 270): Command {
  return {
    id,
    title,
    group: 'Page',
    keywords: ['turn', 'orient'],
    enabled: (ctx) => loaded(ctx) && currentPage(ctx) !== null,
    run: (ctx) => {
      if (ctx.tab) rotatePages(ctx.tab, pageTargets(ctx.tab), delta);
    },
  };
}

/** View > Page Layout: one command per layout, so each is a checkable menu
 * item and a palette row of its own. */
const PAGE_LAYOUTS: readonly {
  id: string;
  mode: PageLayoutMode;
  title: string;
  keywords: string[];
}[] = [
  { id: 'view.layoutSingle', mode: 'single', title: 'Single Page', keywords: ['one page'] },
  { id: 'view.layoutTwo', mode: 'two', title: 'Two Pages', keywords: ['facing', 'two-up'] },
  {
    id: 'view.layoutTwoCover',
    mode: 'two-cover',
    title: 'Two Pages with Cover',
    keywords: ['facing', 'book', 'cover page'],
  },
];

const ALL_COMMANDS: readonly Command[] = [
  {
    id: 'file.newWindow',
    title: 'New Window',
    group: 'File',
    shortcut: 'mod+n',
    keywords: ['window', 'new'],
    enabled: () => true,
    run: () => void newWindow(),
  },
  {
    id: 'file.closeWindow',
    title: 'Close Window',
    group: 'File',
    shortcut: 'mod+shift+w',
    keywords: ['window', 'close'],
    enabled: () => true,
    // Through the window's own close guard, which asks about unsaved tabs.
    run: () => void getCurrentWindow().close(),
  },
  {
    id: 'file.detachTab',
    title: 'Move Tab to New Window',
    group: 'File',
    keywords: ['detach', 'tear off', 'window'],
    enabled: (ctx) => loaded(ctx) && !ctx.tab?.opening && !state(ctx)?.saving,
    run: (ctx) => {
      if (ctx.tab) void detachTab(ctx.tab.id);
    },
  },
  // ---- File ----------------------------------------------------------
  {
    id: 'file.open',
    title: 'Open PDF...',
    group: 'File',
    shortcut: 'mod+o',
    enabled: () => true,
    run: () => void openFromDialog(),
  },
  {
    id: 'file.save',
    title: 'Save',
    group: 'File',
    shortcut: 'mod+s',
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) void saveDocument(ctx.tab, false);
    },
  },
  {
    id: 'file.saveAs',
    title: 'Save As...',
    group: 'File',
    shortcut: 'mod+shift+s',
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) void saveDocument(ctx.tab, true);
    },
  },
  {
    id: 'file.saveRecognizedText',
    title: 'Save with Recognized Text...',
    group: 'File',
    keywords: ['ocr', 'searchable', 'scan', 'scanned', 'text layer', 'invisible text'],
    enabled: (ctx) =>
      loaded(ctx) && !state(ctx)?.saving && hasRecognizedText(state(ctx)?.docId ?? -1),
    disabledReason: 'no page of this document had its text recognized',
    run: (ctx) => {
      if (ctx.tab) void saveDocument(ctx.tab, true, { recognizedText: true });
    },
  },
  {
    id: 'file.protect',
    title: 'Protect...',
    group: 'File',
    keywords: ['password', 'encrypt', 'permissions', 'security', 'lock', 'unlock'],
    enabled: (ctx) => loaded(ctx) && !state(ctx)?.saving,
    run: (ctx) => {
      if (ctx.tab) openProtect(ctx.tab);
    },
  },
  {
    id: 'file.copyAnnotationsMarkdown',
    title: 'Copy Annotations as Markdown',
    group: 'File',
    keywords: ['export', 'markdown', 'md', 'notes', 'highlights', 'clipboard'],
    enabled: (ctx) => hasAnnotations(ctx.tab),
    disabledReason: 'the document has no annotations',
    run: (ctx) => {
      if (ctx.tab) void copyAnnotationsMarkdown(ctx.tab);
    },
  },
  {
    id: 'file.print',
    title: 'Print...',
    group: 'File',
    shortcut: 'mod+p',
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) void beginPrint(ctx.tab);
    },
  },
  {
    id: 'file.closeTab',
    title: 'Close Tab',
    group: 'File',
    shortcut: 'mod+w',
    enabled: (ctx) => ctx.tab !== null,
    run: (ctx) => {
      if (ctx.tab) void closeTab(ctx.tab.id);
    },
  },
  {
    id: 'file.reopenClosedTab',
    title: 'Reopen Closed Tab',
    group: 'File',
    keywords: ['undo close', 'restore', 'closed'],
    shortcut: 'mod+shift+t',
    enabled: () => closedTabCount() > 0,
    disabledReason: 'no tab has been closed',
    run: () => void reopenClosedTab(),
  },
  {
    id: 'file.closeOtherTabs',
    title: 'Close Other Tabs',
    group: 'File',
    keywords: ['tidy', 'clean up', 'rest'],
    enabled: (ctx) => ctx.tab !== null && tabsStore.state.tabs.length > 1,
    disabledReason: 'there are no other tabs',
    run: (ctx) => {
      if (ctx.tab) void closeOtherTabs(ctx.tab.id);
    },
  },
  {
    id: 'file.closeTabsToTheRight',
    title: 'Close Tabs to the Right',
    group: 'File',
    keywords: ['tidy', 'clean up', 'after'],
    enabled: (ctx) => {
      if (!ctx.tab) return false;
      const index = tabsStore.state.tabs.findIndex((t) => t.id === ctx.tab!.id);
      return index >= 0 && index < tabsStore.state.tabs.length - 1;
    },
    disabledReason: 'this is the last tab',
    run: (ctx) => {
      if (ctx.tab) void closeTabsToTheRight(ctx.tab.id);
    },
  },
  {
    id: 'file.goHome',
    title: 'Go to Home Screen',
    group: 'File',
    keywords: ['start', 'library', 'recents'],
    enabled: () => true,
    run: () => {
      showScreen('home');
      goHome();
    },
  },

  // ---- Edit ----------------------------------------------------------
  {
    id: 'edit.undo',
    title: 'Undo',
    group: 'Edit',
    shortcut: 'mod+z',
    enabled: loaded,
    run: (ctx) => ctx.tab?.documentStore.undo(),
  },
  {
    id: 'edit.redo',
    title: 'Redo',
    group: 'Edit',
    shortcut: 'mod+shift+z',
    enabled: loaded,
    run: (ctx) => ctx.tab?.documentStore.redo(),
  },
  {
    id: 'edit.deleteSelection',
    title: 'Delete Selected Annotation',
    group: 'Edit',
    shortcut: 'backspace',
    enabled: (ctx) => state(ctx)?.selected != null,
    run: (ctx) => {
      const selected = state(ctx)?.selected;
      if (selected) {
        ctx.tab?.documentStore.apply({
          type: 'deleteAnnot',
          pageId: selected.pageId,
          id: selected.annotId,
        });
      }
    },
  },

  // ---- Tools ---------------------------------------------------------
  tool('tools.select', 'Select Tool', 'select', ['pointer', 'arrow']),
  tool('tools.highlight', 'Highlight Tool', 'highlight', ['marker', 'annotate']),
  tool('tools.ink', 'Ink Tool', 'ink', ['pen', 'draw', 'freehand']),
  tool('tools.rect', 'Rectangle Tool', 'rect', ['box', 'square', 'shape']),
  tool('tools.textbox', 'Text Box Tool', 'textbox', ['type', 'label']),
  tool('tools.note', 'Sticky Note Tool', 'note', ['comment', 'sticky', 'note']),
  tool('tools.bubble', 'Shade Bubbles', 'bubble', [
    'checkbox',
    'radio',
    'quiz',
    'multiple choice',
    'fill in',
  ]),

  // ---- Page ----------------------------------------------------------
  rotate('page.rotateRight', 'Rotate Page Right', 90),
  rotate('page.rotateLeft', 'Rotate Page Left', 270),
  {
    id: 'page.duplicate',
    title: 'Duplicate Page',
    group: 'Page',
    keywords: ['copy'],
    enabled: (ctx) => loaded(ctx) && currentPage(ctx) !== null,
    run: (ctx) => {
      if (ctx.tab) duplicatePages(ctx.tab, pageTargets(ctx.tab));
    },
  },
  {
    id: 'page.delete',
    title: 'Delete Pages',
    group: 'Page',
    keywords: ['remove', 'page'],
    // The last page cannot go: a document with no pages is not a document.
    enabled: (ctx) => loaded(ctx) && !!ctx.tab && canDeletePages(ctx.tab, pageTargets(ctx.tab)),
    disabledReason: 'a document needs at least one page',
    run: (ctx) => {
      if (ctx.tab) deletePages(ctx.tab, pageTargets(ctx.tab));
    },
  },
  {
    id: 'page.insertFromFile',
    title: 'Insert Pages from File...',
    group: 'Page',
    keywords: ['insert', 'combine', 'merge', 'append', 'add', 'pdf', 'pages'],
    enabled: loaded,
    run: (ctx) => {
      const tab = ctx.tab;
      if (!tab) return;
      // After the last selected page, else after the current one.
      const targets = pageTargets(tab).map((id) => tab.documentStore.pageIndexById(id));
      void insertPagesFromFile(tab, Math.max(-1, ...targets) + 1);
    },
  },
  {
    id: 'page.extract',
    title: 'Extract Pages...',
    group: 'Page',
    keywords: ['extract', 'split', 'save', 'pages', 'export', 'range'],
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) void extractPages(ctx.tab);
    },
  },
  {
    id: 'page.addBlank',
    title: 'Insert Blank Page',
    group: 'Page',
    keywords: ['new', 'empty', 'add'],
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) addBlankPageAfter(ctx.tab.documentStore, ctx.tab.viewport.state.currentPage);
    },
  },
  {
    id: 'page.toggleEditMode',
    title: 'Toggle Edit Mode',
    group: 'Page',
    keywords: ['edit', 'reorder', 'arrange', 'organize', 'pages', 'image'],
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.editMode === true,
    run: (ctx) => ctx.tab?.viewport.setState('editMode', !ctx.tab.viewport.state.editMode),
  },
  {
    id: 'page.addImage',
    title: 'Add Image to Page...',
    group: 'Page',
    keywords: ['picture', 'photo', 'png', 'jpeg', 'insert', 'stamp'],
    enabled: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.editMode === true,
    disabledReason: 'turn on Edit Mode first',
    run: (ctx) => {
      if (ctx.tab) void addImageFromDialog(ctx.tab.documentStore, ctx.tab.viewport);
    },
  },

  // ---- View ----------------------------------------------------------
  {
    id: 'view.zoomIn',
    title: 'Zoom In',
    group: 'View',
    shortcut: 'mod+plus',
    enabled: loaded,
    run: (ctx) => ctx.tab?.zoom.zoomStep(1),
  },
  {
    id: 'view.zoomOut',
    title: 'Zoom Out',
    group: 'View',
    shortcut: 'mod+minus',
    enabled: loaded,
    run: (ctx) => ctx.tab?.zoom.zoomStep(-1),
  },
  {
    id: 'view.fitPage',
    title: 'Fit Page',
    group: 'View',
    shortcut: 'mod+0',
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.fitMode === 'fit-page',
    run: (ctx) => ctx.tab?.zoom.applyFit('fit-page'),
  },
  {
    id: 'view.fitWidth',
    title: 'Fit Width',
    group: 'View',
    shortcut: 'mod+shift+9',
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.fitMode === 'fit-width',
    run: (ctx) => ctx.tab?.zoom.applyFit('fit-width'),
  },
  {
    id: 'view.actualSize',
    title: 'Actual Size (100%)',
    group: 'View',
    shortcut: 'mod+shift+0',
    keywords: ['reset', 'zoom'],
    enabled: loaded,
    run: (ctx) => ctx.tab?.zoom.setZoomAnchored(1),
  },
  {
    id: 'view.rotateView',
    title: 'Rotate View',
    group: 'View',
    keywords: ['turn', 'orient', 'landscape', '90'],
    enabled: loaded,
    // The view only: the file's pages are rotated from the Document menu.
    run: (ctx) => {
      if (!ctx.tab) return;
      ctx.tab.viewport.rotateView();
      ctx.tab.zoom.refreshFit();
    },
  },
  ...PAGE_LAYOUTS.map(({ id, mode, title, keywords }): Command => ({
    id,
    title,
    group: 'View',
    keywords: ['page layout', 'spread', ...keywords],
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.pageLayout === mode,
    run: (ctx) => ctx.tab?.zoom.setPageLayout(mode),
  })),
  {
    id: 'view.toggleSidebar',
    title: 'Toggle Sidebar',
    group: 'View',
    keywords: ['hide', 'show', 'panel'],
    enabled: (ctx) => ctx.tab !== null,
    checked: (ctx) => ctx.tab !== null && ui.sidebarOpen,
    run: () => setUi('sidebarOpen', !ui.sidebarOpen),
  },
  {
    id: 'view.toggleReaderPane',
    // Named for the drawer an extension offers here: Notepad, as shipped.
    get title() {
      return `Toggle ${readerPanes()[0]?.title ?? 'Notepad'} Drawer`;
    },
    group: 'View',
    keywords: ['notepad', 'notes', 'drawer', 'pane', 'extension'],
    enabled: (ctx) => loaded(ctx) && readerPanes().length > 0,
    disabledReason: 'needs an item in a project, with the Notepad extension on',
    checked: (ctx) => loaded(ctx) && shownPane() !== null,
    run: () => void toggleReaderPane(),
  },
  {
    id: 'view.present',
    title: 'Start Presenting',
    group: 'View',
    shortcut: 'mod+alt+p',
    keywords: ['present', 'slideshow', 'slides', 'talk', 'projector', 'presenter view'],
    enabled: (ctx) => loaded(ctx) && (state(ctx)?.pages.length ?? 0) > 0,
    run: (ctx) => {
      if (ctx.tab) void startPresenting(ctx.tab);
    },
  },
  {
    id: 'view.keyboardShortcuts',
    title: 'Keyboard Shortcuts',
    group: 'View',
    shortcut: 'mod+/',
    keywords: ['keys', 'keybindings', 'hotkeys', 'help', 'cheat sheet'],
    enabled: () => true,
    run: () => toggleShortcutSheet(),
  },
  {
    id: 'view.commandPalette',
    title: 'Command Palette',
    group: 'View',
    shortcut: 'mod+shift+p',
    keywords: ['commands', 'actions', 'search'],
    enabled: () => true,
    run: () => openPalette(),
  },

  // ---- Panels --------------------------------------------------------
  panel('panel.pages', 'Pages', 'pages', ['thumbnails', 'sidebar']),
  panel('panel.outline', 'Table of Contents', 'outline', ['toc', 'outline', 'sections']),
  panel('panel.formal', 'Theorems & Definitions', 'formal', [
    'lemma',
    'proof',
    'environments',
    'formal',
  ]),
  panel('panel.figures', 'Figures & Tables', 'figures', ['captions', 'plots']),
  // Markdown export lives on this panel's own button, so the command that
  // reaches it is the panel itself rather than a duplicate of its logic.
  panel('panel.notes', 'Annotations', 'notes', ['notes', 'export', 'markdown', 'comments']),
  {
    id: 'panel.formFields',
    title: 'Form Fields',
    group: 'Panels',
    keywords: ['form', 'fields', 'fill', 'list'],
    enabled: loaded,
    checked: (ctx) => loaded(ctx) && ctx.tab?.viewport.state.formPanelOpen === true,
    run: (ctx) => {
      const vp = ctx.tab?.viewport;
      if (!vp) return;
      const open = !vp.state.formPanelOpen;
      vp.setState('formPanelOpen', open);
      // One side panel at a time, as the Digital Signatures command does.
      if (open) vp.setState('signaturesPanelOpen', false);
    },
  },

  // ---- Library -------------------------------------------------------
  {
    id: 'library.quickOpen',
    title: 'Open Item...',
    group: 'Library',
    shortcut: 'mod+shift+o',
    keywords: ['quick', 'open', 'switch', 'find', 'paper', 'cite key', 'author', 'title', 'go to'],
    enabled: () => true,
    run: openQuickOpen,
  },
  {
    id: 'library.copyCiteKey',
    title: 'Copy Cite Key',
    group: 'Library',
    shortcut: 'mod+shift+c',
    keywords: ['citation', 'bibtex', 'key', 'clipboard', 'latex'],
    enabled: loaded,
    run: () => void copyFromPaper((paper) => paper.citeKey, 'Copied cite key'),
  },
  {
    id: 'library.copyCiteSelection',
    title: 'Copy \\cite for Selection',
    group: 'Library',
    shortcut: 'mod+alt+c',
    keywords: ['citation', 'cite', 'key', 'keys', 'clipboard', 'latex', 'selected', 'items'],
    enabled: (ctx) => (ctx.tab === null && citeSelection().length > 0) || loaded(ctx),
    disabledReason: 'needs items selected on the Projects screen, or an open document',
    run: (ctx) => void copyCiteSelection(ctx),
  },
  {
    id: 'library.copyBibtex',
    title: 'Copy BibTeX',
    group: 'Library',
    keywords: ['citation', 'entry', 'clipboard', 'latex', 'reference'],
    enabled: loaded,
    run: () => void copyFromPaper((paper) => engine.libraryBibtex([paper.id]), 'Copied BibTeX'),
  },
  {
    id: 'library.showPaperPanel',
    title: 'Library',
    group: 'Library',
    shortcut: 'mod+shift+l',
    keywords: ['library', 'projects', 'cite key', 'bibtex', 'sidebar', 'metadata'],
    enabled: (ctx) => ctx.tab !== null,
    run: showPaperPanel,
  },
  {
    id: 'library.lookup',
    title: 'Look Up Metadata',
    group: 'Library',
    keywords: ['crossref', 'arxiv', 'doi', 'online', 'fetch', 'authors', 'year'],
    // Optimistic while the record is unknown: refusing would hide the command
    // from everyone who has not opened the Paper panel yet, and the run ends
    // in that panel anyway when the file turns out to be no paper or to have
    // no identifier.
    enabled: (ctx) =>
      settings.onlineLookup && loaded(ctx) && (!activePaperKnown() || lookupable(activePaper())),
    disabledReason: 'needs an open item with a DOI or arXiv id, and online lookup on in Settings',
    run: () => void lookUpActivePaper(),
  },
  {
    id: 'library.goToProjects',
    title: 'Go to Projects',
    group: 'Library',
    keywords: ['launch', 'screen', 'papers', 'library', 'bib'],
    enabled: () => true,
    run: () => {
      showScreen('projects');
      goHome();
    },
  },
  {
    id: 'library.switchLaunchScreen',
    title: 'Switch Between Home and Projects',
    group: 'Library',
    keywords: ['home', 'projects', 'toggle', 'start', 'recents', 'launch screen'],
    enabled: () => true,
    // Moves this window only; the Launch screen preference is set in Settings.
    run: () => {
      showScreen(screen() === 'projects' ? 'home' : 'projects');
      goHome();
    },
  },
  // The Projects screen, projects and items: projectCommands.ts.
  ...PROJECT_COMMANDS,
  // A project's notepad, exported: noteExportCommands.ts.
  ...NOTE_EXPORT_COMMANDS,
  // Reviewing a paper with the Markup extension: markupCommands.ts.
  ...COMPARE_COMMANDS,
  ...MARKUP_COMMANDS,
  // Visual signatures: signCommands.ts.
  ...SIGN_COMMANDS,
  ...PREPARE_COMMANDS,
  ...SIGNATURE_COMMANDS,
  // Redaction and removing hidden information: redactCommands.ts.
  ...REDACT_COMMANDS,

  // ---- Settings ------------------------------------------------------
  {
    id: 'app.settings',
    title: 'Settings...',
    group: 'Settings',
    shortcut: 'mod+,',
    keywords: ['preferences', 'options', 'configure'],
    enabled: () => true,
    run: () => openSettings(),
  },
  {
    id: 'app.installUpdate',
    // Check for Updates..., Update in Progress... or Restart to Update...: the
    // menu bar reads this inside an effect, so it follows the job.
    get title() {
      return menuTitle(updateState.status);
    },
    group: 'Settings',
    keywords: ['update', 'upgrade', 'pull', 'rebuild', 'git'],
    enabled: () => updateState.status?.supported ?? false,
    get disabledReason() {
      return updateState.status?.unsupportedReason ?? CANT_UPDATE;
    },
    run: () => checkForUpdates(),
  },
  {
    id: 'settings.themeLight',
    title: 'Theme: Light',
    group: 'Settings',
    keywords: ['appearance'],
    enabled: () => settings.theme !== 'light',
    checked: () => settings.theme === 'light',
    disabledReason: 'already active',
    run: () => updateSettings({ theme: 'light' }),
  },
  {
    id: 'settings.themeDark',
    title: 'Theme: Dark',
    group: 'Settings',
    keywords: ['appearance', 'night'],
    enabled: () => settings.theme !== 'dark',
    checked: () => settings.theme === 'dark',
    disabledReason: 'already active',
    run: () => updateSettings({ theme: 'dark' }),
  },
  {
    id: 'settings.themeSystem',
    title: 'Theme: System',
    group: 'Settings',
    keywords: ['appearance', 'auto'],
    enabled: () => settings.theme !== 'system',
    checked: () => settings.theme === 'system',
    disabledReason: 'already active',
    run: () => updateSettings({ theme: 'system' }),
  },
  {
    id: 'tools.forgetContributedText',
    title: 'Forget Text Contributed by Extensions',
    group: 'Tools',
    keywords: ['ocr', 'sidecar', 'recognised', 'discard'],
    enabled: loaded,
    run: (ctx) => {
      const path = state(ctx)?.path;
      if (path) void forgetContributedText(path);
    },
  },
  {
    id: 'settings.toggleInvertPages',
    title: 'Toggle Inverted Page Colors',
    group: 'Settings',
    keywords: ['dark', 'night', 'invert', 'appearance', 'contrast'],
    // The preference only takes effect under the dark theme (pagesInverted).
    enabled: () => effectiveTheme() === 'dark',
    disabledReason: 'only applies in the dark theme',
    checked: () => settings.invertPages,
    run: () => updateSettings({ invertPages: !settings.invertPages }),
  },
  {
    id: 'settings.toggleHighlightFields',
    title: 'Toggle Highlight Form Fields',
    group: 'Settings',
    keywords: ['form', 'fields', 'tint', 'required', 'fill'],
    enabled: () => true,
    checked: () => settings.highlightFields,
    run: () => updateSettings({ highlightFields: !settings.highlightFields }),
  },
  {
    id: 'forms.reset',
    title: 'Forms: Reset Form',
    group: 'Edit',
    keywords: ['form', 'fields', 'clear', 'defaults'],
    enabled: loaded,
    run: (ctx) => {
      const tab = ctx.tab;
      const s = state(ctx);
      if (!tab || !s?.loaded) return;
      void formInfo(s.docId).then((info) => {
        if (info.fields.some(isFillable)) resetForm(tab, info.fields, info);
      });
    },
  },
  {
    id: 'settings.toggleSleepyf',
    title: 'Toggle SleepyF',
    group: 'Settings',
    keywords: ['dark', 'night', 'sleep', 'dim', 'brightness', 'warm', 'appearance'],
    enabled: () => true,
    checked: () => sleepyActive(),
    run: toggleSleepy,
  },
  {
    id: 'settings.toggleLowMemory',
    title: 'Toggle Low-Memory Mode',
    group: 'Settings',
    keywords: ['cache', 'performance', 'ram'],
    enabled: () => true,
    checked: () => settings.lowMemory,
    run: () => updateSettings({ lowMemory: !settings.lowMemory }),
  },

  // ---- Search --------------------------------------------------------
  {
    id: 'search.findInDocument',
    title: 'Find in Document...',
    group: 'Search',
    shortcut: 'mod+f',
    keywords: ['search'],
    enabled: loaded,
    run: (ctx) => ctx.tab?.viewport.setState('searchOpen', true),
  },
  {
    id: 'search.library',
    title: 'Search Library...',
    group: 'Search',
    // The library lives on the home screen; this is the route to it rather
    // than a second copy of that panel.
    keywords: ['find', 'papers', 'everything'],
    enabled: () => true,
    run: () => {
      showScreen('home');
      goHome();
    },
  },

  // ---- Navigate ------------------------------------------------------
  {
    id: 'nav.nextPage',
    title: 'Next Page',
    group: 'Navigate',
    shortcut: 'pagedown',
    enabled: loaded,
    run: (ctx) => {
      const tab = ctx.tab;
      const s = state(ctx);
      if (!tab || !s || pageSheet(tab, 1)) return;
      const vp = tab.viewport.state;
      tab.viewport.requestScrollToPage(stepPage(s.pages.length, vp.pageLayout, vp.currentPage, 1));
    },
  },
  {
    id: 'nav.previousPage',
    title: 'Previous Page',
    group: 'Navigate',
    shortcut: 'pageup',
    enabled: loaded,
    run: (ctx) => {
      const tab = ctx.tab;
      const s = state(ctx);
      if (!tab || !s || pageSheet(tab, -1)) return;
      const vp = tab.viewport.state;
      tab.viewport.requestScrollToPage(stepPage(s.pages.length, vp.pageLayout, vp.currentPage, -1));
    },
  },
  {
    id: 'nav.nextTab',
    title: 'Next Tab',
    group: 'Navigate',
    shortcut: 'ctrl+tab',
    enabled: () => true,
    run: () => cycleTab(1),
  },
  {
    id: 'nav.previousTab',
    title: 'Previous Tab',
    group: 'Navigate',
    shortcut: 'ctrl+shift+tab',
    enabled: () => true,
    run: () => cycleTab(-1),
  },
  // Back/Forward through reading positions left by followed links, outline
  // and search jumps, and documents opened from a citation:
  // features/viewer/navHistory.ts. Alt+Left/Right also reach these on
  // Windows and Linux (shortcuts.ts).
  {
    id: 'nav.back',
    title: 'Go Back',
    group: 'Navigate',
    shortcut: 'mod+[',
    keywords: ['back', 'previous view', 'return', 'history', 'link'],
    enabled: (ctx) => canGoBack(ctx.tab),
    disabledReason: 'there is nowhere to go back to',
    run: (ctx) => void goBack(ctx.tab),
  },
  {
    id: 'nav.forward',
    title: 'Go Forward',
    group: 'Navigate',
    shortcut: 'mod+]',
    keywords: ['forward', 'next view', 'history', 'link'],
    enabled: (ctx) => canGoForward(ctx.tab),
    disabledReason: 'there is nowhere to go forward to',
    run: (ctx) => void goForward(ctx.tab),
  },
];

/** A protected document's permissions, honoured: a command that needs a
 * right the session does not hold is disabled, and says why. */
function withPermission(command: Command): Command {
  const right = COMMAND_RIGHTS[command.id];
  if (!right) return command;
  return {
    ...command,
    enabled: (ctx) => command.enabled(ctx) && allows(state(ctx)?.protection, right),
  };
}

export const COMMANDS: readonly Command[] = ALL_COMMANDS.map(withPermission);

const BY_ID = new Map(COMMANDS.map((command) => [command.id, command]));

export function commandById(id: string): Command | undefined {
  return BY_ID.get(id);
}

/** Run a command by id, honouring its own `enabled` check.
 *
 * Returns whether it ran, so a caller that must swallow the key regardless
 * (⌘P, which the webview would otherwise answer with its own print dialog)
 * can tell the two cases apart.
 */
export function runCommand(id: string, ctx: CommandCtx): boolean {
  const command = BY_ID.get(id);
  if (!command || !command.enabled(ctx)) return false;
  command.run(ctx);
  return true;
}
