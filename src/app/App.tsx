import { createEffect, onCleanup, onMount, Show } from 'solid-js';
import { startLiveReload } from '../features/document/liveReload';
import ChangesSheet from '../features/compare/ChangesSheet';
import { changesOnly, startCompare } from '../features/compare/compareStore';
import { startVersionOffers } from '../features/compare/versionOffer';
import { createSignal, For } from 'solid-js';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { invoke } from '@tauri-apps/api/core';
import Toolbar from '../components/Toolbar';
import TabStrip from '../features/tabs/TabStrip';
import Sidebar from '../components/Sidebar';
import StatusBar from '../components/StatusBar';
import Modals from '../components/Modals';
import CommandPalette from '../features/palette/CommandPalette';
import ShortcutSheet from '../features/shortcuts/ShortcutSheet';
import QuickOpen from '../features/palette/QuickOpen';
import Viewer from '../features/viewer/Viewer';
import ContextHeader from '../features/viewer/ContextHeader';
import SearchPanel from '../features/search/SearchPanel';
import FormPanel from '../features/editor/FormPanel';
import PreparePanel from '../features/prepare/PreparePanel';
import { preparing } from '../features/prepare/prepareStore';
import SignaturesPanel from '../features/signatures/SignaturesPanel';
import { engine } from '../lib/transport/engine';
import { ui } from '../stores/uiStore';
import { applyPageAppearance, followSettingsFromOtherWindows, settings } from '../stores/settings';
import { screen } from '../stores/screenStore';
import { installShortcuts } from './shortcuts';
import { followSleepyIcon } from './sleepyIcon';
import { installAppMenu } from './appMenu';
import { initUpdates } from '../features/update/updateStore';
import { installWebviewGuards } from './webviewGuards';
import { installContextMenuGuard } from '../lib/nativeMenu';
import { IS_MAC } from '../lib/platform';
import { desktop } from '../lib/transport/desktop';
import { MAIN_LABEL, windowLabel } from '../lib/transport/windows';
import { loadSession } from '../stores/sessionStore';
import {
  applyBounds,
  fitToScreens,
  revealWhenPainted,
  trackBounds,
  workAreas,
} from '../features/windows/windowState';
import { restoreSidebar, trackSidebar } from '../features/windows/sidebarState';
import { loadExtensions } from '../features/extensions/extensionStore';
import { clearImagePreviews } from '../features/editor/editorActions';
import { clearFormFields } from '../features/forms/formStore';
import PreviewPopover from '../features/citations/PreviewPopover';
import MathPopover from '../features/extensions/MathPopover';
import SelectionActions from '../features/extensions/SelectionActions';
import RegionCaptureLayer from '../features/extensions/RegionCaptureLayer';
import { ProjectQuestion, ReaderPaneDrawer } from '../features/extensions/ReaderPane';
import MarkupDrawer from '../features/markup/MarkupDrawer';
import { trackReader } from '../features/extensions/readerContext';
import HomeScreen from '../features/home/HomeScreen';
import ProjectsScreen from '../features/projects/ProjectsScreen';
import { libraryStore } from '../features/citations/libraryStore';
import { dropOverlayText, dropPointToCss, projectsDropTarget } from '../features/projects/dnd';
import { addDroppedPdfs, isPdf } from '../features/projects/fileDrop';
import {
  dropOnThumbs,
  hoverThumbFileDrop,
  thumbFileDropAt,
} from '../features/outline/thumbFileDrop';
import { activeTab, tabsStore } from '../stores/tabsStore';
import {
  acceptOfferedTab,
  closeAllWithGuard,
  openInNewTabOrFocus,
  initializeWindow,
  prepareWindowClose,
} from '../features/document/tabsController';
import { windowTransferPending } from '../features/windows/windowController';
import { showError } from '../stores/modalStore';
import { TabContext } from './TabContext';
import { installPlatformTitlebar } from '../lib/titlebar';
import PresentOverlay from '../features/present/PresentOverlay';
import { installPresentKeys } from '../features/present/presentKeys';
import { installPresentEvents } from '../features/present/presentStore';
import { applyOcrProgress } from '../features/ocr/ocrStore';

export default function App() {
  /** What the overlay says while a file is held over the window; null when
   * none is. The text depends on what is under the pointer. */
  const [dropOverlay, setDropOverlay] = createSignal<string | null>(null);

  onMount(() => {
    void loadExtensions();
    trackReader();
  });

  // theme: follow system, or forced light/dark. `effectiveTheme` tracks the
  // system preference itself, so this one effect covers both.
  createEffect(() => applyPageAppearance(document.documentElement));
  followSleepyIcon();

  // The window title names the active tab's document. On macOS unsaved
  // changes are the dot in the close button and the file is the proxy icon
  // beside the title; elsewhere the title says both.
  createEffect(() => {
    const doc = activeTab()?.documentStore.state;
    const loaded = doc?.loaded === true;
    const title = !loaded
      ? 'SpeedyF'
      : IS_MAC
        ? doc.name
        : `${doc.dirty ? '* ' : ''}${doc.name} - SpeedyF`;
    // On macOS the title goes with the rest, in one pass that then puts the
    // traffic lights back: each change lays the title bar out again.
    if (IS_MAC) void desktop.setDocumentState(title, loaded && doc.dirty, loaded ? doc.path : null);
    else
      void getCurrentWindow()
        .setTitle(title)
        .catch(() => undefined);
  });

  onMount(() => {
    const cleanupShortcuts = installShortcuts();
    const cleanupPresentKeys = installPresentKeys();
    installPresentEvents();
    const cleanupTitlebar = installPlatformTitlebar();
    const cleanupGuards = installWebviewGuards();
    const cleanupContextMenu = installContextMenuGuard();
    const cleanupSettingsSync = followSettingsFromOtherWindows();
    let disposed = false;

    // Built hidden: the main window first goes back where it was last time,
    // then every window shows itself once it has painted.
    const label = windowLabel();
    const session =
      label === MAIN_LABEL && !new URLSearchParams(window.location.search).has('window')
        ? loadSession()
        : undefined;
    const saved = session?.bounds;
    // Its sidebar too, before the first paint, clamped to the frame it is
    // about to get rather than the default one it has now. Like the frame,
    // the window's own chrome comes back whatever the documents do.
    restoreSidebar(session?.sidebar, saved?.width);
    const stopSidebar = trackSidebar(label);
    let stopTracking: (() => void) | undefined;
    void (async () => {
      if (saved) await applyBounds(fitToScreens(saved, await workAreas()));
      if (disposed) return;
      revealWhenPainted();
      stopTracking = trackBounds(label);
    })();

    // Check for Updates: follow the app-wide job, and say how the last install
    // went if this launch is the one it reopened.
    let stopUpdates: (() => void) | undefined;
    void initUpdates().then((stop) => {
      if (disposed) stop();
      else stopUpdates = stop;
    });

    let stopMenu: (() => void) | undefined;
    void installAppMenu(() => ({ tab: activeTab() }))
      .then((stop) => {
        if (disposed) stop();
        else stopMenu = stop;
      })
      .catch(() => undefined);

    // engine events → the owning tab's own search store, even if it's a
    // background tab (not the currently visible one)
    let unlistenProgress: (() => void) | undefined;
    void engine
      .onSearchProgress((p) => {
        const tab = tabsStore.state.tabs.find((t) => t.documentStore.state.docId === p.docId);
        tab?.searchStore.onIndexProgress(p.indexed, p.total, p.truncated);
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenProgress = unlisten;
      });

    const stopLiveReload = startLiveReload();
    const stopCompare = startCompare();
    const stopVersionOffers = startVersionOffers();
    // A scanned page's text was recognized: its text layer is fetched
    // again (PageView keys on the page's OCR version) and an active search
    // in its tab runs again over the new text.
    let unlistenOcr: (() => void) | undefined;
    void engine
      .onOcrProgress((p) => {
        applyOcrProgress(p);
        if (p.page === null) return;
        const tab = tabsStore.state.tabs.find((t) => t.documentStore.state.docId === p.docId);
        tab?.searchStore.refresh();
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenOcr = unlisten;
      });

    // Files the OS asked us to open (double-click, "Open With", Dock drop):
    // drain anything that arrived before we were ready to listen (cold
    // launch-to-open), then keep listening for the rest of this session.
    let unlistenOpen: (() => void) | undefined;
    // Register first, then drain; native routing delivers to exactly one window.
    // Scoped to this window, not the plain `listen` from the event module:
    // that one subscribes with target Any, which receives events emitted to
    // *every* window - a document handed to one window would be opened by all.
    void getCurrentWindow()
      .listen<string[]>('file-open-requested', (event) => {
        for (const p of event.payload) void openInNewTabOrFocus(p);
      })
      .then(async (unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }
        unlistenOpen = unlisten;
        await initializeWindow();
        const paths = await invoke<string[]>('take_pending_opens');
        for (const p of paths) await openInNewTabOrFocus(p);
      })
      .catch((error) => showError(`Could not initialize this window: ${String(error)}`));

    // Another window handing this one a tab from its tab menu. Window-scoped
    // like the listener above, so only the addressee hears it.
    let unlistenOffer: (() => void) | undefined;
    void getCurrentWindow()
      .listen('tab-transfer-offered', () => void acceptOfferedTab())
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenOffer = unlisten;
      });

    let unlistenFocus: (() => void) | undefined;
    void getCurrentWindow()
      .onFocusChanged(({ payload: focused }) => {
        if (focused) void engine.setActiveDocument(activeTab()?.documentStore.state.docId ?? null);
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenFocus = unlisten;
      });

    // Native file drag-drop. A PDF let go over the Projects screen is copied
    // into the library - and filed, when let go on a project row; over the
    // page thumbnails in edit mode its pages are inserted there; anywhere
    // else it opens in a tab (or focuses the one it is in). The position is
    // relative to the webview; dropPointToCss makes it the CSS pixels the
    // DOM hit-test wants.
    let unlistenDrop: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === 'leave') {
          setDropOverlay(null);
          hoverThumbFileDrop(null);
          return;
        }
        const at = dropPointToCss(payload.position, window.devicePixelRatio, IS_MAC);
        const target = projectsDropTarget(at.x, at.y);
        const insertAt = target ? null : thumbFileDropAt(at.x, at.y);
        if (payload.type !== 'drop') {
          hoverThumbFileDrop(insertAt);
          setDropOverlay(
            insertAt === null ? dropOverlayText(target) : 'Drop PDF to insert its pages'
          );
          return;
        }
        setDropOverlay(null);
        hoverThumbFileDrop(null);
        const pdf = payload.paths.find(isPdf);
        if (target) {
          void addDroppedPdfs(payload.paths, target);
        } else if (insertAt !== null && pdf) {
          dropOnThumbs(insertAt, pdf);
        } else if (pdf) {
          void openInNewTabOrFocus(pdf);
        }
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenDrop = unlisten;
      });

    // unsaved-changes close guard, across every open tab
    let closing = false;
    let unlistenClose: (() => void) | undefined;
    const win = getCurrentWindow();
    void win
      .onCloseRequested(async (e) => {
        e.preventDefault();
        if (closing || windowTransferPending()) return;
        closing = true;
        try {
          if (await closeAllWithGuard()) {
            await prepareWindowClose();
            await win.destroy();
          } else {
            // Cancel in the unsaved-changes prompt calls off a quit too.
            void desktop.cancelQuit();
          }
        } finally {
          closing = false;
        }
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenClose = unlisten;
      });

    // apply persisted low-memory budget at startup
    if (settings.lowMemory) void engine.setLowMemory(true);
    // Recognizing scanned pages is on in the engine unless turned off here.
    if (!settings.recognizeText) void engine.setReaderOcr(false);
    // The engine decides whether a lookup may go out; the setting lives here.
    void engine.librarySetLookup(settings.onlineLookup, settings.lookupContact, settings.s2Key);
    void libraryStore.initializeLibrary();

    onCleanup(() => {
      disposed = true;
      cleanupShortcuts();
      cleanupPresentKeys();
      cleanupTitlebar();
      cleanupGuards();
      cleanupContextMenu();
      cleanupSettingsSync();
      stopTracking?.();
      stopSidebar();
      stopMenu?.();
      stopUpdates?.();
      unlistenProgress?.();
      stopLiveReload();
      stopCompare();
      stopVersionOffers();
      unlistenOcr?.();
      unlistenOpen?.();
      unlistenDrop?.();
      unlistenClose?.();
      unlistenFocus?.();
      unlistenOffer?.();
      clearImagePreviews();
      clearFormFields();
    });
  });

  return (
    <>
      <div
        class="app-shell"
        inert={windowTransferPending()}
        classList={{ 'drop-active': dropOverlay() !== null }}
      >
        <TabStrip />
        <Toolbar />
        <div class="content-area">
          <Show when={tabsStore.state.tabs.length > 0}>
            <div class="tab-workspaces">
              <For each={tabsStore.state.tabs}>
                {(tab) => {
                  // Sidebar state (open/mode) is window-level, so without this
                  // every open document would mount its own thumbnail list and
                  // race the others for the one engine thread - for panels
                  // nobody can see. The Viewer stays mounted either way and
                  // sheds its own page rasters internally.
                  const active = () => tab.id === tabsStore.state.activeId;
                  const visible = () => active() && tab.documentStore.state.loaded;
                  return (
                    <TabContext.Provider value={tab}>
                      <div class="tab-workspace" classList={{ 'is-active': active() }}>
                        <div class="app-body">
                          <Show when={ui.sidebarOpen && visible()}>
                            <Sidebar />
                          </Show>
                          {/* An edit made during a save would not be in it. */}
                          <main class="app-main" inert={tab.documentStore.state.saving}>
                            <ContextHeader />
                            <div class="viewer-area">
                              <Viewer />
                              <Show when={visible() && changesOnly(tab)}>
                                <ChangesSheet tab={tab} />
                              </Show>
                            </div>
                          </main>
                          <Show when={tab.viewport.state.searchOpen && visible()}>
                            <SearchPanel />
                          </Show>
                          <Show when={tab.viewport.state.formPanelOpen && visible()}>
                            <Show when={preparing(tab)} fallback={<FormPanel />}>
                              <PreparePanel />
                            </Show>
                          </Show>
                          <Show when={tab.viewport.state.signaturesPanelOpen && visible()}>
                            <SignaturesPanel />
                          </Show>
                          <Show when={visible()}>
                            <ReaderPaneDrawer />
                            <MarkupDrawer />
                          </Show>
                        </div>
                      </div>
                    </TabContext.Provider>
                  );
                }}
              </For>
            </div>
          </Show>
          <Show when={tabsStore.state.activeId === null}>
            <Show when={screen() === 'projects'} fallback={<HomeScreen />}>
              <ProjectsScreen />
            </Show>
          </Show>
        </div>
        <StatusBar />
        <Show when={dropOverlay()}>
          {(text) => (
            <div class="drop-overlay" aria-hidden="true">
              <div class="drop-card">{text()}</div>
            </div>
          )}
        </Show>
        <PresentOverlay />
        <Modals />
        <CommandPalette />
        <ShortcutSheet />
        <QuickOpen />
        <PreviewPopover />
        <MathPopover />
        <SelectionActions />
        <RegionCaptureLayer />
        <ProjectQuestion />
      </div>
      <Show when={windowTransferPending()}>
        <div class="window-transfer-overlay" role="status">
          Moving tab to another window...
        </div>
      </Show>
    </>
  );
}
