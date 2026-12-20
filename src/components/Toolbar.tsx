import { createMemo, createSignal, Show } from 'solid-js';
import IconButton from './IconButton';
import OverflowRow, { type ToolbarGroup } from './OverflowRow';
import { formatShortcut } from '../app/shortcutLabel';
import {
  IconBack,
  IconChevronDown,
  IconChevronUp,
  IconEdit,
  IconFitPage,
  IconFitWidth,
  IconForward,
  IconForm,
  IconBubble,
  IconHighlight,
  IconImage,
  IconInk,
  IconLock,
  IconNote,
  IconOpen,
  IconPrint,
  IconRect,
  IconRedo,
  IconRotate,
  IconPresent,
  IconSave,
  IconSaveAs,
  IconSearch,
  IconSelect,
  IconSidebar,
  IconTextBox,
  IconUndo,
  IconZoomIn,
  IconZoomOut,
} from './icons';
import { saveDocument } from '../features/document/controller';
import { openFromDialog } from '../features/document/tabsController';
import { activeTab, tabsStore } from '../stores/tabsStore';
import { stepPage } from '../lib/coordinates/layout';
import { hasDistinctLabels, pageDisplayLabel, resolvePageInput } from '../lib/pageLabels';
import { pageLabelsOf } from '../features/viewer/pageLabelsStore';
import { looksLikeDeck, startPresenting } from '../features/present/presentStore';
import {
  canGoBack,
  canGoForward,
  goBack,
  goForward,
  jumpToPage,
} from '../features/viewer/navHistory';
import { setUi, ui } from '../stores/uiStore';
import {
  activeStyle,
  toggleTool,
  toolState,
  updateActiveStyle,
} from '../features/annotations/toolStore';
import { addImageFromDialog } from '../features/editor/editorActions';
import { beginPrint } from '../features/print/printStore';
import { openProtect } from '../features/protect/protectStore';
import { deniedReason } from '../features/protect/permissions';
import TextTools from '../features/annotations/TextTools';
import { ReaderPaneToggles } from '../features/extensions/ReaderPane';
import { MarkupToggle } from '../features/markup/MarkupToggle';
import { SignMenu } from '../features/sign/SignMenu';
import { RedactMenu } from '../features/protect/redact/RedactMenu';
import FillTools from '../features/sign/FillTools';
import PrepareTools from '../features/prepare/PrepareTools';

export default function Toolbar() {
  const maxSavePages = 65_535;
  const doc = () => activeTab()?.documentStore.state;
  const loaded = () => doc()?.loaded ?? false;
  const pageCount = () => doc()?.pages.length ?? 0;
  const saveSupported = () => pageCount() <= maxSavePages;
  const printDenied = () => deniedReason(doc()?.protection, 'print');
  const [pageInput, setPageInput] = createSignal<string | null>(null);
  const [zoomInput, setZoomInput] = createSignal<string | null>(null);

  // Printed labels ("xii") when the document has its own; see lib/pageLabels.
  const labels = createMemo(() => {
    const d = doc();
    return d ? pageLabelsOf(d) : [];
  });
  const labelled = () => hasDistinctLabels(labels());
  const currentPage = () => activeTab()?.viewport.state.currentPage ?? 0;

  const commitPageInput = (raw: string) => {
    setPageInput(null);
    const page = resolvePageInput(raw, labels(), pageCount());
    const tab = activeTab();
    if (page !== null && tab) jumpToPage(tab, page);
  };

  /** Previous/next page, or spread in a two-page layout. */
  const stepBy = (direction: 1 | -1) => {
    const tab = activeTab();
    if (!tab) return;
    const vp = tab.viewport.state;
    tab.viewport.requestScrollToPage(
      stepPage(pageCount(), vp.pageLayout, vp.currentPage, direction)
    );
  };
  const onLastRow = () => {
    const vp = activeTab()?.viewport.state;
    if (!vp) return true;
    return stepPage(pageCount(), vp.pageLayout, vp.currentPage, 1) <= vp.currentPage;
  };

  const commitZoomInput = (raw: string) => {
    setZoomInput(null);
    const n = parseFloat(raw.replace('%', ''));
    if (Number.isFinite(n) && n > 0) activeTab()?.zoom.setZoomAnchored(n / 100);
  };

  const showStroke = () => toolState.active === 'ink' || toolState.active === 'rect';
  const showStyle = () =>
    toolState.active !== 'select' && toolState.active !== 'textbox' && toolState.active !== 'fill';
  // Home and Projects show no document, so every reader control would sit
  // there disabled, and Open alone would be an empty bar: there is no bar.
  // Open stays on Cmd+O, Home's own Open PDF... button and the palette.
  const reader = () => tabsStore.state.activeId !== null;

  const groups: ToolbarGroup[] = [
    {
      id: 'sidebar',
      label: 'Sidebar',
      priority: Infinity,
      render: () => (
        <>
          <IconButton
            label="Toggle sidebar"
            active={ui.sidebarOpen}
            onClick={() => setUi('sidebarOpen', !ui.sidebarOpen)}
          >
            <IconSidebar />
          </IconButton>
        </>
      ),
    },
    {
      id: 'file',
      label: 'File',
      priority: 1,
      render: () => (
        <>
          <IconButton
            label={`Open PDF (${formatShortcut('mod+o')})`}
            onClick={() => void openFromDialog()}
          >
            <IconOpen />
          </IconButton>
          <IconButton
            label={`Save (${formatShortcut('mod+s')})`}
            disabled={!loaded() || !doc()?.dirty || doc()?.saving || !saveSupported()}
            onClick={() => {
              const tab = activeTab();
              if (tab) void saveDocument(tab, false);
            }}
          >
            <IconSave />
          </IconButton>
          <IconButton
            label={`Save As... (${formatShortcut('mod+shift+s')})`}
            disabled={!loaded() || doc()?.saving || !saveSupported()}
            onClick={() => {
              const tab = activeTab();
              if (tab) void saveDocument(tab, true);
            }}
          >
            <IconSaveAs />
          </IconButton>
          <IconButton
            label={`Print (${formatShortcut('mod+p')})${printDenied() ? ` - ${printDenied()}` : ''}`}
            disabled={!loaded() || printDenied() !== null}
            onClick={() => {
              const tab = activeTab();
              if (tab) void beginPrint(tab);
            }}
          >
            <IconPrint />
          </IconButton>
          <IconButton
            label="Protect..."
            disabled={!loaded() || doc()?.saving === true}
            onClick={() => {
              const tab = activeTab();
              if (tab) openProtect(tab);
            }}
          >
            <IconLock />
          </IconButton>
        </>
      ),
    },
    {
      id: 'history',
      label: 'Undo and redo',
      priority: 2,
      render: () => (
        <>
          <IconButton
            label={`Undo (${formatShortcut('mod+z')})`}
            disabled={(doc()?.historyDepth ?? 0) === 0}
            onClick={() => activeTab()?.documentStore.undo()}
          >
            <IconUndo />
          </IconButton>
          <IconButton
            label={`Redo (${formatShortcut('mod+shift+z')})`}
            disabled={(doc()?.redoDepth ?? 0) === 0}
            onClick={() => activeTab()?.documentStore.redo()}
          >
            <IconRedo />
          </IconButton>
        </>
      ),
    },
    {
      id: 'navigate',
      label: 'Navigation',
      priority: 6,
      render: () => (
        <>
          <IconButton
            label={`Back (${formatShortcut('mod+[')})`}
            disabled={!loaded() || !canGoBack()}
            onClick={() => goBack()}
          >
            <IconBack />
          </IconButton>
          <IconButton
            label={`Forward (${formatShortcut('mod+]')})`}
            disabled={!loaded() || !canGoForward()}
            onClick={() => goForward()}
          >
            <IconForward />
          </IconButton>
          <IconButton
            label="Previous page (Page Up)"
            disabled={!loaded() || (activeTab()?.viewport.state.currentPage ?? 0) <= 0}
            onClick={() => stepBy(-1)}
          >
            <IconChevronUp />
          </IconButton>
          <IconButton
            label="Next page (Page Down)"
            disabled={!loaded() || onLastRow()}
            onClick={() => stepBy(1)}
          >
            <IconChevronDown />
          </IconButton>
          <span class="tb-page-field">
            <label
              class="tb-field"
              title={
                labelled()
                  ? 'Current page. Type a printed page number, or #12 for the 12th page of the file.'
                  : 'Current page'
              }
            >
              <span class="sr-only">Current page</span>
              <input
                class="tb-input page-input"
                classList={{ 'has-label': labelled() }}
                type="text"
                inputmode={labelled() ? 'text' : 'numeric'}
                disabled={!loaded()}
                value={pageInput() ?? (loaded() ? pageDisplayLabel(labels(), currentPage()) : '-')}
                onFocus={(e) => {
                  setPageInput(e.currentTarget.value);
                  e.currentTarget.select();
                }}
                onInput={(e) => setPageInput(e.currentTarget.value)}
                onBlur={(e) => commitPageInput(e.currentTarget.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') e.currentTarget.blur();
                  if (e.key === 'Escape') {
                    setPageInput(null);
                    e.currentTarget.blur();
                  }
                }}
                aria-label="Current page number"
              />
            </label>
            <Show
              when={loaded() && labelled()}
              fallback={
                <span class="tb-total" aria-label="Total pages">
                  / {loaded() ? pageCount() : '-'}
                </span>
              }
            >
              <span class="tb-total">
                ({currentPage() + 1} of {pageCount()})
              </span>
            </Show>
          </span>
        </>
      ),
    },
    {
      id: 'zoom',
      label: 'Zoom',
      priority: 5,
      render: () => (
        <>
          <IconButton
            label={`Zoom out (${formatShortcut('mod+minus')})`}
            disabled={!loaded()}
            onClick={() => activeTab()?.zoom.zoomStep(-1)}
          >
            <IconZoomOut />
          </IconButton>
          <input
            class="tb-input zoom-input"
            type="text"
            disabled={!loaded()}
            value={zoomInput() ?? `${Math.round((activeTab()?.viewport.state.zoom ?? 1) * 100)}%`}
            onFocus={(e) => {
              setZoomInput(e.currentTarget.value);
              e.currentTarget.select();
            }}
            onInput={(e) => setZoomInput(e.currentTarget.value)}
            onBlur={(e) => commitZoomInput(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur();
              if (e.key === 'Escape') {
                setZoomInput(null);
                e.currentTarget.blur();
              }
            }}
            aria-label="Zoom percentage"
          />
          <IconButton
            label={`Zoom in (${formatShortcut('mod+plus')})`}
            disabled={!loaded()}
            onClick={() => activeTab()?.zoom.zoomStep(1)}
          >
            <IconZoomIn />
          </IconButton>
          <IconButton
            label={`Fit page (${formatShortcut('mod+0')})`}
            disabled={!loaded()}
            active={activeTab()?.viewport.state.fitMode === 'fit-page'}
            onClick={() => activeTab()?.zoom.applyFit('fit-page')}
          >
            <IconFitPage />
          </IconButton>
          <IconButton
            label={`Fit width (${formatShortcut('mod+shift+9')})`}
            disabled={!loaded()}
            active={activeTab()?.viewport.state.fitMode === 'fit-width'}
            onClick={() => activeTab()?.zoom.applyFit('fit-width')}
          >
            <IconFitWidth />
          </IconButton>
          <IconButton
            label="Rotate view"
            disabled={!loaded()}
            onClick={() => {
              const tab = activeTab();
              if (!tab) return;
              tab.viewport.rotateView();
              tab.zoom.refreshFit();
            }}
          >
            <IconRotate />
          </IconButton>
          <Show when={looksLikeDeck(activeTab())}>
            <IconButton
              label={`Start presenting (${formatShortcut('mod+alt+p')})`}
              onClick={() => {
                const tab = activeTab();
                if (tab) void startPresenting(tab);
              }}
            >
              <IconPresent />
            </IconButton>
          </Show>
        </>
      ),
    },
    {
      id: 'tools',
      label: 'Annotation tools',
      priority: 3,
      render: () => (
        <>
          <IconButton
            label="Select tool (Esc)"
            disabled={!loaded()}
            active={toolState.active === 'select'}
            onClick={() => toggleTool('select')}
          >
            <IconSelect />
          </IconButton>
          <IconButton
            label="Highlight tool"
            disabled={!loaded()}
            active={toolState.active === 'highlight'}
            onClick={() => toggleTool('highlight')}
          >
            <IconHighlight />
          </IconButton>
          <IconButton
            label="Ink tool"
            disabled={!loaded()}
            active={toolState.active === 'ink'}
            onClick={() => toggleTool('ink')}
          >
            <IconInk />
          </IconButton>
          <IconButton
            label="Rectangle tool"
            disabled={!loaded()}
            active={toolState.active === 'rect'}
            onClick={() => toggleTool('rect')}
          >
            <IconRect />
          </IconButton>
          <IconButton
            label="Text box tool"
            disabled={!loaded()}
            active={toolState.active === 'textbox'}
            onClick={() => toggleTool('textbox')}
          >
            <IconTextBox />
          </IconButton>
          <IconButton
            label="Sticky note tool"
            disabled={!loaded()}
            active={toolState.active === 'note'}
            onClick={() => toggleTool('note')}
          >
            <IconNote />
          </IconButton>
          <IconButton
            label="Shade bubbles"
            disabled={!loaded()}
            active={toolState.active === 'bubble'}
            onClick={() => toggleTool('bubble')}
          >
            <IconBubble />
          </IconButton>
          <SignMenu />
          <RedactMenu />
          <Show when={showStyle()}>
            <div class="tool-options" role="group" aria-label="Tool style">
              <input
                type="color"
                class="tb-color"
                value={activeStyle().color}
                onInput={(e) => updateActiveStyle({ color: e.currentTarget.value })}
                title="Color"
                aria-label="Annotation color"
              />
              <label class="tb-slider" title="Opacity" hidden={toolState.active === 'redact'}>
                <span class="sr-only">Opacity</span>
                <input
                  type="range"
                  min="0.1"
                  max="1"
                  step="0.05"
                  value={activeStyle().opacity}
                  onInput={(e) => updateActiveStyle({ opacity: parseFloat(e.currentTarget.value) })}
                  aria-label="Annotation opacity"
                />
              </label>
              <Show when={showStroke()}>
                <label class="tb-slider" title="Stroke width">
                  <span class="sr-only">Stroke width</span>
                  <input
                    type="range"
                    min="0.5"
                    max="12"
                    step="0.5"
                    value={activeStyle().strokeWidth}
                    onInput={(e) =>
                      updateActiveStyle({ strokeWidth: parseFloat(e.currentTarget.value) })
                    }
                    aria-label="Stroke width"
                  />
                </label>
              </Show>
            </div>
          </Show>
        </>
      ),
    },
    {
      id: 'panels',
      label: 'Panels',
      priority: 4,
      render: () => (
        <>
          <IconButton
            label="Add image to page"
            disabled={!loaded() || !activeTab()?.viewport.state.editMode}
            onClick={() => {
              const tab = activeTab();
              if (tab) void addImageFromDialog(tab.documentStore, tab.viewport);
            }}
          >
            <IconImage />
          </IconButton>
          <IconButton
            label="Form fields"
            disabled={!loaded()}
            active={activeTab()?.viewport.state.formPanelOpen ?? false}
            onClick={() => {
              const tab = activeTab();
              if (tab) tab.viewport.setState('formPanelOpen', !tab.viewport.state.formPanelOpen);
            }}
          >
            <IconForm />
          </IconButton>
          <IconButton
            label="Edit mode (reorder, delete, rotate pages)"
            disabled={!loaded()}
            active={activeTab()?.viewport.state.editMode ?? false}
            onClick={() => {
              const tab = activeTab();
              if (tab) tab.viewport.setState('editMode', !tab.viewport.state.editMode);
            }}
          >
            <IconEdit />
          </IconButton>
          <IconButton
            label={`Search (${formatShortcut('mod+f')})`}
            disabled={!loaded()}
            active={activeTab()?.viewport.state.searchOpen ?? false}
            onClick={() => {
              const tab = activeTab();
              if (tab) tab.viewport.setState('searchOpen', !tab.viewport.state.searchOpen);
            }}
          >
            <IconSearch />
          </IconButton>
          <ReaderPaneToggles />
          <MarkupToggle />
        </>
      ),
    },
  ];

  return (
    <Show when={reader()}>
      <div class="toolbar" role="toolbar" aria-label="Main toolbar" data-window-drag="">
        <OverflowRow groups={groups} trailingId="panels" />
        <TextTools />
        <FillTools />
        <PrepareTools />
      </div>
    </Show>
  );
}
