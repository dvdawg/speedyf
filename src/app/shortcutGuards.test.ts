// @vitest-environment happy-dom
/** Global shortcuts stay quiet behind any sheet, and a chord with Option (or
 * Alt) added is not the plain chord. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const cycleTab = vi.fn();
vi.mock('../features/document/tabsController', () => ({
  closeOtherTabs: vi.fn(),
  closeTab: vi.fn(),
  closeTabsToTheRight: vi.fn(),
  cycleTab: (d: number) => cycleTab(d),
  detachTab: vi.fn(),
  goHome: vi.fn(),
  openFromDialog: vi.fn(),
  jumpToTab: vi.fn(),
}));
vi.mock('../features/home/HomeScreen', () => ({ showHomePanel: vi.fn(), default: () => null }));

const { installShortcuts } = await import('./shortcuts');
const { addTab, createTab, removeTab, setActiveId, tabsStore } =
  await import('../stores/tabsStore');
const { openProtect, closeProtect } = await import('../features/protect/protectStore');
const { openUpdatePanel, closeUpdatePanel } = await import('../features/update/updateStore');

const isMac = /mac/i.test(navigator.userAgent);

function openTab(path: string) {
  const tab = createTab();
  tab.documentStore.initFromMeta({
    docId: tabsStore.state.tabs.length + 1,
    path,
    name: path,
    pageCount: 1,
    sizes: [[612, 792, 0, 0, 0]],
    estimatedSize: [612, 792],
  });
  addTab(tab);
  setActiveId(tab.id);
  return tab;
}

function press(key: string, opts: { mod?: boolean; shift?: boolean; alt?: boolean } = {}) {
  const event = new KeyboardEvent('keydown', {
    key,
    metaKey: isMac && !!opts.mod,
    ctrlKey: !isMac && !!opts.mod,
    shiftKey: !!opts.shift,
    altKey: !!opts.alt,
    bubbles: true,
    cancelable: true,
  });
  window.dispatchEvent(event);
  return event;
}

let uninstall: () => void;
beforeEach(() => {
  uninstall = installShortcuts();
  openTab('/a.pdf');
  openTab('/b.pdf');
});
afterEach(() => {
  uninstall();
  closeProtect();
  closeUpdatePanel();
  for (const t of [...tabsStore.state.tabs]) removeTab(t.id);
  setActiveId(null);
  vi.clearAllMocks();
});

it('cycles tabs with no sheet up', () => {
  press(']', { mod: true, shift: true });
  expect(cycleTab).toHaveBeenCalledWith(1);
});

it('fires no shortcut behind a sheet with its own store', () => {
  openProtect(tabsStore.state.tabs[0]!);
  const event = press(']', { mod: true, shift: true });
  expect(cycleTab).not.toHaveBeenCalled();
  expect(event.defaultPrevented).toBe(false);
  closeProtect();
});

it("keeps shortcuts working under the update's popover, which is not modal", () => {
  openUpdatePanel();
  press(']', { mod: true, shift: true });
  expect(cycleTab).toHaveBeenCalledWith(1);
});

it('does not take a letter chord with Option added for the plain one', () => {
  const event = press('w', { mod: true, alt: true });
  expect(event.defaultPrevented).toBe(false);
  expect(press('w', { mod: true }).defaultPrevented).toBe(true);
});

it('still takes punctuation typed with Option, as some layouts must', () => {
  press(']', { mod: true, shift: true, alt: true });
  expect(cycleTab).toHaveBeenCalledWith(1);
});
