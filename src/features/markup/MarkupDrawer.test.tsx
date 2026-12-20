// @vitest-environment happy-dom
/** The review drawer: there only while reviewing; comments grouped by
 * section and numbered in reading order; a filter by kind; a click going
 * to the comment on the page; Overall started from the counts; the two
 * ways out. */
import { cleanup, fireEvent, render, screen, within } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { quadsFromRects } from './geometry';
import type { MarkupComment } from './types';

vi.mock('../extensions/extensionStore', () => ({ extensionUsable: () => true }));
vi.mock('../extensions/surfaces', () => ({
  closeReaderPane: vi.fn(),
  shownPane: () => null,
  paneWidth: () => 380,
  setPaneWidth: vi.fn(),
}));
vi.mock('../extensions/readerContext', () => ({ readerItem: () => null }));
vi.mock('../extensions/paperDocs', () => ({ docStatements: async () => [] }));
vi.mock('../extensions/regionCapture', () => ({ pickRegion: async () => null }));
vi.mock('../../lib/transport/engine', () => ({
  engine: {
    getTextLayout: async () => ({ src: 0, runs: [], charCount: 0 }),
    libraryPapers: async () => ({ rows: [], total: 0 }),
    getOutline: async () => [
      { title: '1 Introduction', page: 0, y: 700, children: [] },
      { title: '2 Results', page: 2, y: 700, children: [] },
    ],
    onLibraryChanged: async () => () => {},
    describeAnchors: async (_d: number, a: unknown[]) => a.map(() => null),
    placeAnchors: (...args: unknown[]) => placeAnchors(...args),
  },
}));
vi.mock('./mathHtml', () => ({ loadMath: async () => {}, mathRenderer: () => null }));
const exportMarkupPdf = vi.fn();
const copyMarkupText = vi.fn();
vi.mock('./exportActions', () => ({
  exportMarkupPdf: () => exportMarkupPdf(),
  copyMarkupText: () => copyMarkupText(),
}));
const jumpToAnchor = vi.fn();
vi.mock('../outline/jumpToAnchor', () => ({
  jumpToAnchor: (...args: unknown[]) => jumpToAnchor(...args),
  layoutIndexOf: (_doc: unknown, page: number) => page,
}));

const store = await import('./markupStore');
const { default: MarkupDrawer } = await import('./MarkupDrawer');
const { addTab, createTab, removeTab, setActiveId, tabsStore } =
  await import('../../stores/tabsStore');

const PATH = '/papers/draft.pdf';

function comment(id: string, page: number, top: number, over: Partial<MarkupComment> = {}) {
  return {
    id,
    kind: 'comment',
    anchor: {
      page,
      quads: quadsFromRects([[72, top, 100, 10]], 792),
      rect: null,
      quote: `q ${id}`,
    },
    body: `Body ${id}`,
    replacement: null,
    quickmark: null,
    created: 1,
    ...over,
  } as MarkupComment;
}

let stored: string | null = null;
let earlier: string | null = null;
let selected: { docId: number; page: number; rects: [number, number, number, number][] } | null =
  null;
vi.mock('../../stores/selectionStore', () => ({
  selectedGeometry: () => selected,
  selectedText: () => (selected ? 'new words' : ''),
  selectedPieces: () => [],
  settleSelectionNow: () => {},
}));
const placeAnchors = vi.fn();

beforeEach(async () => {
  store.setMarkupTransport({
    load: async () => ({ key: 'id-1-1', json: stored, earlier, content: null }),
    save: async () => {},
    exportPdf: async () => ({ path: '', pages: 0, links: 0 }),
  });
  const tab = createTab();
  tab.documentStore.initFromMeta({
    docId: 3,
    path: PATH,
    name: 'draft.pdf',
    pageCount: 3,
    sizes: [
      [612, 792, 0, 0, 0],
      [612, 792, 0, 0, 0],
      [612, 792, 0, 0, 0],
    ],
    estimatedSize: [612, 792],
  });
  tab.structureStore.reset();
  addTab(tab);
  setActiveId(tab.id);
});

afterEach(() => {
  cleanup();
  store.resetMarkupForTest();
  for (const tab of [...tabsStore.state.tabs]) removeTab(tab.id);
  setActiveId(null);
  jumpToAnchor.mockClear();
  stored = null;
  earlier = null;
  selected = null;
});

async function open() {
  render(() => <MarkupDrawer />);
  store.startReviewing();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('MarkupDrawer', () => {
  it('is not there until review mode is on', () => {
    render(() => <MarkupDrawer />);
    expect(screen.queryByRole('complementary', { name: 'Review' })).toBeNull();
  });

  it('says how to start when there is nothing yet', async () => {
    await open();
    const drawer = screen.getByRole('complementary', { name: 'Review' });
    expect(drawer.textContent).toContain('to comment on it');
    expect(drawer.textContent).toContain('0 comments');
  });

  it('numbers comments in reading order and filters them by kind', async () => {
    stored = JSON.stringify({
      version: 1,
      summary: '',
      comments: [
        comment('b', 1, 300, { kind: 'question' }),
        comment('a', 0, 100),
        comment('c', 2, 50, { kind: 'typo', replacement: 'the' }),
      ],
    });
    await open();
    const cards = () => screen.getAllByRole('article').map((a) => a.getAttribute('aria-label'));
    expect(cards()).toEqual(['Comment 1', 'Comment 2', 'Comment 3']);
    const first = screen.getByRole('article', { name: 'Comment 1' });
    expect(first.textContent).toContain('Body a');
    expect(first.textContent).toContain('p. 1');
    expect(
      screen.getByRole('article', { name: 'Comment 3' }).querySelector('.mk-ins')?.textContent
    ).toBe('the');

    const filter = screen.getByRole('group', { name: 'Show comments of kind' });
    fireEvent.click(within(filter).getByRole('button', { name: /Question/ }));
    expect(cards()).toEqual(['Comment 2']);
    fireEvent.click(within(filter).getByRole('button', { name: /All/ }));
    expect(cards()).toHaveLength(3);
  });

  it('quotes words as text with their math, and shows a region as the page draws it', async () => {
    const region = {
      ...comment('r', 2, 100),
      anchor: { page: 2, quads: null, rect: { x: 72, y: 600, w: 100, h: 50 }, quote: '' },
    };
    stored = JSON.stringify({
      version: 1,
      summary: '',
      comments: [
        comment('a', 0, 100, {
          anchor: { ...comment('a', 0, 100).anchor, quoteTex: 'q $x$ *y*' },
        }),
        // a reading saved before readings were checked, and not to be trusted
        comment('b', 1, 100, { anchor: { ...comment('b', 1, 100).anchor, quoteTex: '$q$ 746' } }),
        region,
      ],
    });
    await open();
    const first = screen.getByRole('article', { name: 'Comment 1' });
    expect(first.querySelector('img')).toBeNull();
    const quote = first.querySelector('.mk-card-quote.is-tex')!;
    expect(quote.querySelector('.mk-math-raw')?.textContent).toBe('$x$');
    expect(quote.querySelector('.mk-math-plain')?.textContent).toBe('y');
    const second = screen.getByRole('article', { name: 'Comment 2' });
    expect(second.querySelector('.mk-card-quote')?.textContent).toBe('q b');
    // words can be read again; a region has none
    expect(first.querySelector('[aria-label="Re-read math"]')).not.toBeNull();
    const third = screen.getByRole('article', { name: 'Comment 3' });
    expect(third.querySelector('[aria-label="Re-read math"]')).toBeNull();
    const img = third.querySelector('.mk-crop img') as HTMLImageElement;
    expect(img.alt).toBe('Region on the page');
    expect(img.src).toContain('kind=preview');
    // the render fails, again and again: words instead
    for (let i = 0; i < 3; i += 1) fireEvent.error(third.querySelector('.mk-crop img')!);
    expect(third.querySelector('.mk-card-quote')?.textContent).toBe('Region on the page');
  });

  it('goes to a comment on the page from its label line', async () => {
    stored = JSON.stringify({ version: 1, summary: '', comments: [comment('a', 1, 100)] });
    await open();
    fireEvent.click(screen.getByTitle('Show on the page'));
    expect(jumpToAnchor).toHaveBeenCalled();
    expect(jumpToAnchor.mock.calls[0]![2]).toBe(1);
  });

  it('keeps comments without a place in a group at the end, to be placed by hand', async () => {
    stored = JSON.stringify({
      version: 1,
      summary: '',
      comments: [
        comment('lost', 0, 100, { unplaced: true }),
        comment('a', 1, 100),
        comment('area', 0, 100, {
          unplaced: true,
          anchor: { page: 0, quads: null, rect: { x: 1, y: 1, w: 9, h: 9 }, quote: '' },
        }),
      ],
    });
    await open();
    const titles = () =>
      [...document.querySelectorAll('.mk-group-title')].map((h) => h.textContent?.trim());
    expect(titles()).toEqual(['Front matter', 'Unplaced']);
    expect(screen.getByRole('article', { name: 'Comment 1' }).textContent).toContain('Body a');
    const cards = screen.getAllByRole('article');
    const lost = cards.find((c) => c.dataset.comment === 'lost')!;
    expect(lost.textContent).toContain('was on p. 1');
    expect(lost.textContent).toContain('q lost');
    // Not cut from a page it is no longer on.
    expect(cards.find((c) => c.dataset.comment === 'area')!.querySelector('img')).toBeNull();

    const place = within(lost).getByRole('button', { name: 'Place on selection' });
    fireEvent.click(place);
    expect(store.reviewFor(PATH)!.doc.comments[0]!.unplaced).toBe(true);
    selected = { docId: 3, page: 2, rects: [[72, 200, 50, 10]] };
    fireEvent.click(place);
    const c = store.reviewFor(PATH)!.doc.comments[0]!;
    expect(c.unplaced).toBeUndefined();
    expect(c.anchor).toMatchObject({ page: 2, quote: 'new words' });
    expect(c.body).toBe('Body lost');
  });

  it('offers the comments of another file that was at this path', async () => {
    earlier = JSON.stringify({ version: 1, summary: '', comments: [comment('old', 0, 100)] });
    placeAnchors.mockResolvedValue([null]);
    await open();
    expect(screen.queryAllByRole('article')).toHaveLength(0);
    expect(document.body.textContent).toContain('Comments from an earlier file at this path');
    fireEvent.click(screen.getByRole('button', { name: 'Bring over' }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.getAllByRole('article')).toHaveLength(1);
    expect(document.querySelector('.mk-group-title')?.textContent).toContain('Unplaced');
    expect(screen.queryByRole('button', { name: 'Bring over' })).toBeNull();
  });

  it('keeps what is being typed when the outline arrives', async () => {
    stored = JSON.stringify({ version: 1, summary: '', comments: [comment('a', 1, 100)] });
    await open();
    const { structureStore } = tabsStore.state.tabs[0]!;
    const box = () => document.querySelector<HTMLTextAreaElement>('.mk-textarea')!;
    const start = { kind: 'comment' as const, body: '', quickmark: null };
    for (const begin of [
      () => store.editComment(PATH, 'a'),
      () => store.beginCommentAt(PATH, comment('n', 1, 200).anchor, start),
    ]) {
      structureStore.reset();
      begin();
      const before = box();
      fireEvent.input(before, { target: { value: 'half a thought' } });
      structureStore.syncDocument(3);
      await vi.waitFor(() => expect(box()).not.toBe(before));
      expect(box().value).toBe('half a thought');
    }
  });

  it('starts Overall from the counts', async () => {
    stored = JSON.stringify({
      version: 1,
      summary: '',
      comments: [comment('a', 0, 100, { kind: 'comment' })],
    });
    await open();
    fireEvent.click(screen.getByRole('button', { name: 'Start from an outline' }));
    expect(store.reviewFor(PATH)?.doc.summary).toContain('1 note: 1 comment.');
  });

  it('exports and copies from its foot', async () => {
    await open();
    fireEvent.click(screen.getByRole('button', { name: 'Export PDF...' }));
    fireEvent.click(screen.getByRole('button', { name: 'Copy as text' }));
    expect(exportMarkupPdf).toHaveBeenCalled();
    expect(copyMarkupText).toHaveBeenCalled();
  });
});
