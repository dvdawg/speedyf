// @vitest-environment happy-dom
/** Comments from one version of a document to the next: kept where their
 * words are found, unplaced where not, never lost, never written under the
 * wrong version, and not given to an unrelated file. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AnchorPlace, PlacedAnchor } from '../../types/engine';
import type { Anchor, MarkupComment } from './types';

type Answer<T> = (docId: number, anchors: PlacedAnchor[]) => Promise<T[]>;
const describeAnchors = vi.fn<Answer<AnchorPlace | null>>();
const placeAnchors = vi.fn<Answer<PlacedAnchor | null>>();
const status = vi.fn();

vi.mock('../extensions/extensionStore', () => ({ extensionUsable: () => true }));
vi.mock('../extensions/surfaces', () => ({ closeReaderPane: vi.fn(), shownPane: () => null }));
vi.mock('../extensions/paperDocs', () => ({ docStatements: async () => [] }));
vi.mock('../extensions/regionCapture', () => ({ pickRegion: async () => null }));
vi.mock('../extensions/equationBlocks', () => ({ equationBlocksFor: async () => [] }));
vi.mock('../../stores/statusMessage', () => ({ flashStatus: (...a: unknown[]) => status(...a) }));
vi.mock('../../lib/transport/engine', () => ({
  engine: {
    libraryPapers: async () => ({ rows: [], total: 0 }),
    onLibraryChanged: async () => () => {},
    getTextLayout: async () => ({ src: 0, runs: [], charCount: 0 }),
    describeAnchors: (d: number, a: PlacedAnchor[]) => describeAnchors(d, a),
    placeAnchors: (d: number, a: PlacedAnchor[]) => placeAnchors(d, a),
  },
}));

const store = await import('./markupStore');
const { applyPlace, enoughFound, toEngineAnchor } = await import('./carry');
const { parseMarkup, serializeMarkup } = await import('./model');
const { addTab, createTab, removeTab, setActiveId, tabsStore } =
  await import('../../stores/tabsStore');

const PATH = '/papers/draft.pdf';
/** What is on disk: reviews by key, the file's key, and the path index. */
let disk: Map<string, string>;
let fileKey: string;
let indexed: string | null;
let saveWorks: boolean;

const known = (text: string): AnchorPlace => ({
  text,
  before: '',
  after: '',
  above: '',
  aboveDy: 0,
  below: '',
  belowDy: 0,
});
const anchor = (page: number, quote: string): Anchor => ({
  page,
  quads: [{ x1: 72, y1: 700, x2: 172, y2: 700, x3: 72, y3: 690, x4: 172, y4: 690 }],
  rect: null,
  quote,
});
const comment = (id: string, page = 0, over: Partial<MarkupComment> = {}): MarkupComment => ({
  id,
  kind: 'comment',
  anchor: anchor(page, `words of ${id}`),
  body: `about ${id}`,
  replacement: null,
  quickmark: null,
  created: 1,
  ...over,
});
/** Finds, a page further on, every anchor whose quote names one of `ids`. */
const finds =
  (...ids: string[]): Answer<PlacedAnchor | null> =>
  async (_doc, anchors) =>
    anchors.map((a) =>
      ids.some((id) => a.quote === `words of ${id}`)
        ? { ...a, page: a.page + 1, place: known(a.quote) }
        : null
    );
const review = (...comments: MarkupComment[]) =>
  serializeMarkup({ version: 1, summary: '', comments });
const now = () => store.reviewFor(PATH)!.doc.comments;
const onDisk = (key: string) => parseMarkup(disk.get(key)).comments;
const tick = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

function open(docId: number) {
  const tab = createTab();
  tab.documentStore.initFromMeta({
    docId,
    path: PATH,
    name: 'draft.pdf',
    pageCount: 4,
    sizes: Array.from({ length: 4 }, () => [612, 792, 0, 0, 0] as never),
    estimatedSize: [612, 792],
  });
  addTab(tab);
  setActiveId(tab.id);
}

/** Reviewing starts, with whatever is on the disk. */
async function begin() {
  store.startReviewing();
  store.ensureLoaded(PATH);
  await tick();
}

/** The file is rewritten, and the new version swapped in. */
async function recompile(key: string, docs: [number, number], related = true) {
  fileKey = key;
  let moved = false;
  const ready = store.prepareCarry(PATH, docs[0], docs[1], related).then((land) => {
    tabsStore.state.tabs[0]!.documentStore.initFromMeta({
      docId: docs[1],
      path: PATH,
      name: 'draft.pdf',
      pageCount: 4,
      sizes: Array.from({ length: 4 }, () => [612, 792, 0, 0, 0] as never),
      estimatedSize: [612, 792],
    });
    land();
    moved = true;
  });
  for (let waited = 0; !moved && waited < 5000; waited += 100) await tick(100);
  expect(moved).toBe(true);
  await ready;
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  disk = new Map();
  fileKey = 'id-a-4';
  indexed = null;
  saveWorks = true;
  describeAnchors.mockImplementation(async (_d, a) => a.map((x) => known(x.quote)));
  placeAnchors.mockImplementation(finds());
  store.setMarkupTransport({
    load: async () => {
      const key = fileKey;
      const json = disk.get(key) ?? null;
      if (json !== null) indexed = key;
      const earlier = json === null && indexed ? (disk.get(indexed) ?? null) : null;
      return { key, json, earlier };
    },
    save: async (_path, key, json) => {
      if (!saveWorks) throw new Error('disk full');
      disk.set(key, json);
      indexed = key;
    },
    exportPdf: async () => ({ path: '', pages: 0, links: 0 }),
  });
  open(1);
});

afterEach(() => {
  store.resetMarkupForTest();
  for (const tab of [...tabsStore.state.tabs]) removeTab(tab.id);
  setActiveId(null);
  vi.useRealTimers();
  vi.clearAllMocks();
});

it('keeps every comment on a recompile, placed or not, under the new key', async () => {
  disk.set('id-a-4', review(comment('one'), comment('two', 1)));
  await begin();
  // Written just before the recompile: still waiting to be saved.
  store.updateComment(PATH, 'one', { body: 'changed' });
  placeAnchors.mockImplementation(finds('one'));
  await recompile('id-b-4', [1, 2]);

  expect(now().map((c) => [c.id, c.anchor.page, !!c.unplaced])).toEqual([
    ['one', 1, false],
    ['two', 1, true],
  ]);
  // The waiting save went under the old key, with the old places.
  expect(onDisk('id-a-4')[0]).toMatchObject({ body: 'changed', anchor: { page: 0 } });
  await tick(600);
  expect(onDisk('id-b-4').map((c) => !!c.unplaced)).toEqual([false, true]);
  expect(onDisk('id-a-4')[0]!.anchor.page).toBe(0);

  // Its words come back: so does its place.
  placeAnchors.mockImplementation(finds('one', 'two'));
  await recompile('id-c-4', [2, 3]);
  expect(now().map((c) => !!c.unplaced)).toEqual([false, false]);
  // The unplaced one was not described from a document it is not in.
  expect(describeAnchors).toHaveBeenCalledTimes(1);
});

it('loses nothing when the engine fails, and places them when it is only slow', async () => {
  disk.set('id-a-4', review(comment('one')));
  await begin();
  describeAnchors.mockRejectedValue(new Error('closed'));
  placeAnchors.mockRejectedValue(new Error('closed'));
  await recompile('id-b-4', [1, 2]);
  expect(now()).toMatchObject([{ id: 'one', unplaced: true }]);

  let answer!: (places: (PlacedAnchor | null)[]) => void;
  placeAnchors.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await recompile('id-c-4', [2, 3]);
  expect(now()).toMatchObject([{ id: 'one', unplaced: true }]);
  answer(await finds('one')(3, [toEngineAnchor(now()[0]!.anchor)]));
  await tick();
  expect(now()[0]!.unplaced).toBeUndefined();
  expect(now()[0]!.anchor.page).toBe(1);
});

it('does not give an unrelated file the comments, but offers them', async () => {
  disk.set('id-a-4', review(comment('one'), comment('two'), comment('three')));
  await begin();
  placeAnchors.mockImplementation(finds('one'));
  await recompile('id-x-9', [1, 2], false);
  await tick();
  expect(now()).toEqual([]);
  expect(status).toHaveBeenCalledWith(
    'Comments from an earlier file at this path',
    expect.anything()
  );
  expect(onDisk('id-a-4')).toHaveLength(3);
  expect(disk.has('id-x-9')).toBe(false);

  await store.bringOver(PATH);
  expect(now().map((c) => !!c.unplaced)).toEqual([false, true, true]);
  expect(store.reviewFor(PATH)!.earlier).toBeNull();
});

it('keeps them in hand when they could not be written down first', async () => {
  disk.set('id-a-4', review(comment('one')));
  await begin();
  saveWorks = false;
  await recompile('id-x-9', [1, 2], false);
  expect(now()).toMatchObject([{ id: 'one', unplaced: true }]);
});

it('finds the review of a draft recompiled while it was closed', async () => {
  disk.set('id-old-4', review(comment('one'), comment('two')));
  indexed = 'id-old-4';
  placeAnchors.mockImplementation(finds('two'));
  await begin();
  expect(now().map((c) => [c.id, !!c.unplaced])).toEqual([
    ['one', true],
    ['two', false],
  ]);
  await tick(600);
  expect(onDisk('id-a-4')).toHaveLength(2);
  expect(onDisk('id-old-4')[1]!.anchor.page).toBe(0);
});

it('does not bring a deleted comment back', async () => {
  disk.set('id-a-4', review(comment('one')));
  await begin();
  store.deleteComment(PATH, 'one');
  await recompile('id-b-4', [1, 2]);
  await tick(600);
  expect(now()).toEqual([]);
  expect(store.reviewFor(PATH)!.earlier).toBeNull();
});

it('joins a review the new file already had', async () => {
  disk.set('id-a-4', review(comment('one')));
  disk.set('id-b-4', review(comment('theirs', 2)));
  await begin();
  placeAnchors.mockImplementation(finds('one'));
  await recompile('id-b-4', [1, 2]);
  await tick(600);
  expect(onDisk('id-b-4').map((c) => [c.id, c.anchor.page])).toEqual([
    ['one', 1],
    ['theirs', 2],
  ]);
});

it('keeps a comment being written, with or without its words', async () => {
  disk.set('id-a-4', review(comment('one')));
  await begin();
  const start = { kind: 'comment' as const, body: 'half a tho', quickmark: null };
  store.beginCommentAt(PATH, anchor(0, 'words of draft'), start);
  placeAnchors.mockImplementation(finds('one'));
  await recompile('id-b-4', [1, 2]);
  expect(store.draft()).toMatchObject({ body: 'half a tho', unplaced: true });
  placeAnchors.mockImplementation(finds('one', 'draft'));
  await recompile('id-c-4', [2, 3]);
  expect(store.draft()).toMatchObject({ unplaced: false, anchor: { page: 1 } });
});

it('remembers what a new comment is found by', async () => {
  await begin();
  store.beginCommentAt(PATH, anchor(0, 'by compactness'), {
    kind: 'comment',
    body: '',
    quickmark: null,
  });
  store.commitDraft({ body: 'why', kind: 'comment', quickmark: null, replacement: null });
  await tick();
  expect(now()[0]!.anchor.place?.text).toBe('by compactness');
  await tick(600);
  expect(onDisk('id-a-4')[0]!.anchor.place?.text).toBe('by compactness');
});

it("speaks the engine's boxes", () => {
  const a = anchor(2, 'words');
  expect(toEngineAnchor(a).quads).toEqual([[72, 690, 172, 700]]);
  // An equation's name is not looked for among the words.
  expect(toEngineAnchor({ ...a, quote: 'Equation (3)' }).quote).toBe('');
  const region = {
    ...comment('r'),
    anchor: { ...a, quads: null, rect: { x: 1, y: 2, w: 3, h: 4 } },
  };
  expect(toEngineAnchor(region.anchor)).toMatchObject({ quads: [], rect: [1, 2, 4, 6] });
  applyPlace(region, { ...toEngineAnchor(region.anchor), page: 5, rect: [1, 12, 4, 16] });
  expect(region.anchor).toMatchObject({ page: 5, rect: { x: 1, y: 12, w: 3, h: 4 } });
  const placed = { ...comment('p'), anchor: anchor(0, 'p') };
  applyPlace(placed, toEngineAnchor(a));
  expect(placed.anchor.quads).toEqual(a.quads);
});

it('takes half of the quoted comments as the same document', () => {
  const at = toEngineAnchor(anchor(0, ''));
  const region = comment('r', 0, {
    anchor: { page: 0, quads: null, rect: { x: 0, y: 0, w: 1, h: 1 }, quote: '' },
  });
  const words = [comment('a'), comment('b'), region];
  expect(enoughFound(words, [at, null, null])).toBe(true);
  expect(enoughFound(words, [null, null, at])).toBe(false);
  expect(enoughFound([region], [at])).toBe(true);
  expect(enoughFound([], [])).toBe(false);
});
