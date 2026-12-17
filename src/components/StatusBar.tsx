import { createResource, createSignal, onCleanup, onMount, Show } from 'solid-js';
import { activeTab } from '../stores/tabsStore';
import { sleepyActive, toggleSleepy } from '../stores/settings';
import { engine } from '../lib/transport/engine';
import type { EngineMetrics, LookupActivity } from '../lib/transport/engine';
import { libraryStore } from '../features/citations/libraryStore';
import { extensionsOnline } from '../features/extensions/extensionStore';
import { installLibraryUndo } from '../features/projects/libraryUndo';
import StatusMessage from './StatusMessage';
import { formFields, isFillable, requiredCount, requiredLeft } from '../features/forms/formStore';
import { IconLock } from './icons';
import { openProtect } from '../features/protect/protectStore';
import { describeProtection } from '../features/protect/protectForm';
import '../features/protect/protect.css';
import {
  documentSignatures,
  statusTone,
  statusLine,
  worstStatus,
} from '../features/signatures/signatureStore';
import { toggleSignaturesPanel } from '../features/signatures/signatureCommands';
import { openUpdatePanel, updateState } from '../features/update/updateStore';
import { statusBarLabel } from '../features/update/updateText';
import { ocrCounts, ocrProgressLabel } from '../features/ocr/ocrStore';

export default function StatusBar() {
  const doc = () => activeTab()?.documentStore.state;
  const s = () => activeTab()?.searchStore.state;
  const [metrics, setMetrics] = createSignal<EngineMetrics | null>(null);
  // The one moment SpeedyF talks to a server. Shown for as long as any
  // lookup is in flight, never hidden behind a setting.
  const [lookingUp, setLookingUp] = createSignal<LookupActivity | null>(null);
  // Only documents with fields say anything about forms.
  const [fields] = createResource(
    () => (doc()?.loaded ? doc()!.docId : null),
    (docId) => formFields(docId)
  );
  // Only signed documents say anything about signatures.
  const [signatures] = createResource(
    () => (doc()?.loaded ? { docId: doc()!.docId, path: doc()!.path } : null),
    ({ docId, path }) => documentSignatures(docId, path)
  );
  const signedStatus = () => {
    const reports = doc()?.loaded ? (signatures() ?? []) : [];
    const worst = worstStatus(reports);
    const label = statusLine(reports);
    return worst && label ? { label, tone: statusTone(worst) } : null;
  };
  const formStatus = () => {
    const state = doc();
    const all = fields() ?? [];
    if (!state?.loaded || !all.some(isFillable)) return null;
    return requiredCount(all) > 0 ? `Form - ${requiredLeft(state, all)} required left` : 'Form';
  };

  onMount(() => {
    // Says each library action with its Undo (libraryUndo.ts).
    void installLibraryUndo();
    let disposed = false;
    // Both polls cross the IPC boundary and take engine locks, so they are
    // skipped whenever their answer cannot be seen or cannot have changed:
    // metrics while the window is hidden, library status while no scan is
    // running. Idling with tabs open should cost nothing.
    const hidden = () => document.visibilityState === 'hidden';
    const refresh = async () => {
      if (!doc()?.loaded) {
        setMetrics(null);
        return;
      }
      if (hidden()) return;
      try {
        const next = await engine.metrics();
        if (!disposed) setMetrics(next);
      } catch {
        // Diagnostics must never interfere with document interaction.
      }
    };
    // Only a running scan changes this status, and every scan is started by a
    // command that refreshes explicitly — so an idle library needs no polling.
    const refreshLibrary = async () => {
      if (hidden() || !libraryStore.state.library.scanning) return;
      await libraryStore.refreshLibraryStatus();
    };
    let unlistenLookup: (() => void) | undefined;
    void engine
      .onLookupActivity((status) => setLookingUp(status.active ? status : null))
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenLookup = unlisten;
      });
    void refresh();
    const timer = window.setInterval(() => void refresh(), 1_500);
    const libraryTimer = window.setInterval(() => void refreshLibrary(), 1_200);
    // A hidden window skips its polls entirely; catch up as soon as it returns.
    const onVisibility = () => {
      if (!hidden()) {
        void refresh();
        void refreshLibrary();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    onCleanup(() => {
      disposed = true;
      unlistenLookup?.();
      window.clearInterval(timer);
      window.clearInterval(libraryTimer);
      document.removeEventListener('visibilitychange', onVisibility);
    });
  });

  return (
    <footer class="status-bar">
      <div class="sb-left">
        <Show when={doc()?.loaded} fallback={<span class="sb-dim">No document</span>}>
          <span class="sb-name" title={doc()!.path ?? doc()!.name}>
            {doc()!.name}
          </span>
          <Show when={doc()!.protection?.encrypted || doc()!.protectChange}>
            <button
              type="button"
              class="sb-lock"
              classList={{ 'is-pending': doc()!.protectChange !== null }}
              title={`${describeProtection(doc()!.protection, doc()!.protectChange)} Click for Protect...`}
              aria-label="Protection"
              onClick={() => {
                const tab = activeTab();
                if (tab) openProtect(tab);
              }}
            >
              <IconLock />
            </button>
          </Show>
          <Show when={doc()!.dirty}>
            <span class="sb-dirty" title="Unsaved changes">
              edited
            </span>
          </Show>
          <Show when={doc()!.saving}>
            <span class="sb-dim">saving...</span>
          </Show>
        </Show>
      </div>
      <div class="sb-center" aria-live="polite">
        <StatusMessage />
        <Show when={doc()?.loaded && !s()!.indexingDone && s()!.total > 0}>
          <span class="sb-dim">
            Indexing text {s()!.indexed}/{s()!.total}
          </span>
        </Show>
        <Show when={doc()?.loaded && ocrProgressLabel(ocrCounts(doc()!.docId))}>
          {(label) => <span class="sb-dim">{label()}</span>}
        </Show>
        <Show when={libraryStore.state.library.scanning}>
          <span class="sb-dim">
            Citation library {libraryStore.state.library.indexed}/{libraryStore.state.library.total}
          </span>
        </Show>
        <Show when={libraryStore.state.libraryError}>
          <span class="sb-warn" title={libraryStore.state.libraryError ?? undefined}>
            citation library error
          </span>
        </Show>
        <Show when={lookingUp()}>
          {(status) => (
            <span
              class="sb-dim"
              title="Fetching item metadata from the lookup services you turned on"
            >
              looking up metadata online
              {status().total > 0 ? ` ${status().done}/${status().total}` : ''}...
            </span>
          )}
        </Show>
        {/* Install Update, while it runs and until its result is dealt with.
            Never opens anything by itself: a click shows the panel. */}
        <Show when={statusBarLabel(updateState.status)}>
          {(label) => (
            <button
              type="button"
              class="sb-sleepy sb-update"
              classList={{ 'sb-warn': updateState.status?.phase.kind === 'failed' }}
              title="Show the update"
              onClick={() => openUpdatePanel()}
            >
              {label()}
            </button>
          )}
        </Show>
        {/* An extension's requests, made by the core on its behalf. Shown for
            as long as one is in flight, like the lookup indicator. */}
        <Show when={extensionsOnline().length > 0}>
          <span
            class="sb-dim sb-online"
            title="An extension you enabled is fetching from the hosts listed on its card"
          >
            {extensionsOnline().length === 1
              ? `${extensionsOnline()[0]} is using the internet...`
              : `${extensionsOnline().length} extensions are using the internet...`}
          </span>
        </Show>
        <Show when={s()?.truncated}>
          <span class="sb-warn" title="Text index reached its memory budget">
            index truncated
          </span>
        </Show>
        <Show when={doc()?.loaded && (doc()?.pages.length ?? 0) > 65_535}>
          <span
            class="sb-warn"
            title="Viewing and search support all pages, but PDFium output documents are limited to 65,535 pages. Delete pages below that limit before saving."
          >
            save disabled above 65,535 pages
          </span>
        </Show>
      </div>
      <div class="sb-right">
        <Show when={signedStatus()}>
          {(status) => (
            <button
              type="button"
              class="sb-sleepy sb-signed"
              data-tone={status().tone}
              title="Show the document's digital signatures"
              onClick={() => {
                const tab = activeTab();
                if (tab) toggleSignaturesPanel(tab);
              }}
            >
              {status().label}
            </button>
          )}
        </Show>
        <Show when={formStatus()}>
          {(label) => (
            <button
              type="button"
              class="sb-sleepy sb-form"
              title="Show the form's fields"
              onClick={() => {
                const tab = activeTab();
                if (tab) tab.viewport.setState('formPanelOpen', !tab.viewport.state.formPanelOpen);
              }}
            >
              {label()}
            </button>
          )}
        </Show>
        <Show when={sleepyActive()}>
          <button
            type="button"
            class="sb-sleepy"
            title="SleepyF is on. Click to turn it off."
            onClick={toggleSleepy}
          >
            SleepyF
          </button>
        </Show>
        {/* Engine diagnostics: for development builds only. */}
        <Show when={import.meta.env.DEV && doc()?.loaded && metrics()}>
          {(value) => (
            <span
              class="sb-dim"
              title={`Engine diagnostics: ${value().rendered} renders, queue ${value().queueDepth}`}
              aria-label={`Engine cache ${value().cacheHits} hits from ${value().cacheLookups} lookups; ${value().skippedStale} stale tasks skipped`}
            >
              cache {value().cacheHits}/{value().cacheLookups}, stale {value().skippedStale}
            </span>
          )}
        </Show>
        <Show when={doc()?.loaded}>
          <span class="sb-dim">
            p. {(activeTab()?.viewport.state.currentPage ?? 0) + 1}/{doc()!.pages.length},{' '}
            {Math.round((activeTab()?.viewport.state.zoom ?? 1) * 100)}%
          </span>
        </Show>
      </div>
    </footer>
  );
}
