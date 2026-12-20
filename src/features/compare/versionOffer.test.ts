// @vitest-environment happy-dom
/** Offering to compare a document with another version of it. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { engine, type KnownVersion } from '../../lib/transport/engine';
import { dismissStatus, statusMessage } from '../../stores/statusMessage';
import { addTab, createTab, removeTab, setActiveId, tabsStore } from '../../stores/tabsStore';
import type { Comparison, DocChange } from '../../types/engine';
import {
  comparing,
  heldVersion,
  knownVersion,
  pickedFile,
  resetCompareForTest,
} from './compareStore';
import { COMPARE_COMMANDS } from './compareCommands';
import { resetVersionOffersForTest, startVersionOffers } from './versionOffer';

const opened = vi.hoisted(() => vi.fn<(path: string) => Promise<boolean>>());
vi.mock('../document/tabsController', () => ({ openInNewTabOrFocus: opened }));

const meta = (docId: number, path: string, pages = 3) => ({
  docId,
  path,
  name: path.split('/').pop()!,
  pageCount: pages,
  sizes: [[612, 792, 0, 0, 0]] as [number, number, number, number, number][],
  estimatedSize: [612, 792] as [number, number],
});
const change = { kind: 'changed', page: 0, newLines: [], oldLines: [] } as unknown as DocChange;
const result = (n: number): Comparison => ({
  changes: Array.from({ length: n }, () => change),
  renumbered: 0,
  noText: [],
});
const V1: KnownVersion = { path: '/p/paper-v1.pdf', name: 'paper-v1.pdf', newer: false };

let next = 900;
let stop: () => void;
let find: ReturnType<typeof vi.spyOn>;

function openTab(path: string, pages = 3) {
  const tab = createTab();
  tab.documentStore.initFromMeta(meta(next++, path, pages));
  addTab(tab);
  setActiveId(tab.id);
  return tabsStore.state.tabs.find((t) => t.id === tab.id)!;
}
const settle = () => vi.advanceTimersByTimeAsync(1_300);

beforeEach(() => {
  vi.useFakeTimers();
  const kept = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
  opened.mockReset();
  find = vi.spyOn(engine, 'findVersion').mockResolvedValue(V1);
  vi.spyOn(engine, 'open').mockImplementation((path) => Promise.resolve(meta(next++, path)));
  vi.spyOn(engine, 'close').mockResolvedValue();
  vi.spyOn(engine, 'compareDocuments').mockResolvedValue(result(4));
  stop = startVersionOffers();
});

afterEach(() => {
  stop();
  for (const t of [...tabsStore.state.tabs]) removeTab(t.id);
  setActiveId(null);
  resetCompareForTest();
  resetVersionOffersForTest();
  dismissStatus();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it('says that an earlier version is there, and shows what changed', async () => {
  const tab = openTab('/p/paper-v2.pdf');
  await settle();
  expect(statusMessage()?.text).toBe('You have an earlier version: paper-v1.pdf - 4 changes');
  // Only counted: it is not kept open.
  expect(engine.close).toHaveBeenCalledTimes(1);
  expect(comparing(tab)).toBe(false);
  statusMessage()!.action!.run();
  await vi.advanceTimersByTimeAsync(0);
  expect(comparing(tab)).toBe(true);
  expect(pickedFile(tab)?.name).toBe('paper-v1.pdf');
});

it('opens the newer version when the older one is on the page', async () => {
  find.mockResolvedValue({ path: '/p/paper-v3.pdf', name: 'paper-v3.pdf', newer: true });
  openTab('/p/paper-v2.pdf');
  await settle();
  expect(statusMessage()?.text).toBe('You have a newer version: paper-v3.pdf');
  opened.mockImplementation((path) => {
    find.mockResolvedValue(null);
    openTab(path);
    return Promise.resolve(true);
  });
  statusMessage()!.action!.run();
  await vi.advanceTimersByTimeAsync(0);
  const newer = tabsStore.state.tabs.at(-1)!;
  expect(newer.documentStore.state.path).toBe('/p/paper-v3.pdf');
  expect(pickedFile(newer)?.name).toBe('paper-v2.pdf');
});

it('says nothing when the words are the same, or no version is known', async () => {
  vi.mocked(engine.compareDocuments).mockResolvedValue(result(0));
  const same = openTab('/p/paper-v2.pdf');
  await settle();
  expect(statusMessage()).toBeNull();
  expect(knownVersion(same)).toBeNull();
  find.mockResolvedValue(null);
  openTab('/p/receipt.pdf');
  await settle();
  expect(statusMessage()).toBeNull();
});

it('brings up the same two files a few times at most, and keeps the menu item', async () => {
  for (let launch = 1; launch <= 4; launch += 1) {
    resetVersionOffersForTest();
    dismissStatus();
    const tab = openTab('/p/paper-v2.pdf');
    await settle();
    expect(statusMessage() !== null, `launch ${launch}`).toBe(launch <= 3);
    const last = COMPARE_COMMANDS.find((c) => c.id === 'compare.last')!;
    expect(heldVersion(tab)).toBeNull();
    expect(last.enabled!({ tab } as never)).toBe(true);
    removeTab(tab.id);
  }
});

it('knows a file opened with it, before looking for its versions', async () => {
  const order: string[] = [];
  find.mockImplementation((_doc: number, path: string) => {
    order.push(path);
    return Promise.resolve(path.endsWith('v2.pdf') ? V1 : null);
  });
  openTab('/p/paper-v1.pdf');
  openTab('/p/paper-v2.pdf');
  await settle();
  expect(order).toEqual(['/p/paper-v1.pdf', '/p/paper-v2.pdf']);
  expect(statusMessage()?.text).toBe('You have an earlier version: paper-v1.pdf - 4 changes');
});

it('leaves alone a tab passed by, and a book', async () => {
  openTab('/p/a.pdf');
  openTab('/p/book.pdf', 900);
  await settle();
  expect(find).not.toHaveBeenCalled();
});
