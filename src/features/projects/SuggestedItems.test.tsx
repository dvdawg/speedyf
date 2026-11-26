// @vitest-environment happy-dom
/**
 * The project list's Suggested section: absent with nothing to suggest,
 * folded until opened, Add files the item in the project shown, and a
 * dismissal hides the item for that project only and outlives the session.
 * In the graph, behind the View toggle: dashed nodes beside the members
 * they tie to, arrows the way the citations run, no item moved.
 */
import { cleanup, fireEvent, render, screen, waitFor } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/transport/engine', async () => {
  const { fakeEngine, isEngineError } = await import('./testFixtures');
  return { engine: fakeEngine(), isEngineError };
});
vi.mock('../document/tabsController', () => ({
  openInNewTabOrFocus: vi.fn(async () => true),
  openFromDialog: vi.fn(async () => {}),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
}));
vi.mock('../home/HomeScreen', () => ({
  showHomePanel: vi.fn(),
  default: () => null,
}));

const { default: PaperList } = await import('./PaperList');
const { default: GraphView } = await import('./GraphView');
const { projectsStore } = await import('./projectsStore');
const { engine } = await import('../../lib/transport/engine');
const { fixture, resetFixture, memoryStorage, EVANS } = await import('./testFixtures');
const { resetSuggestedFold } = await import('./SuggestedItems');
const { DISMISSED_KEY, reloadItemDismissals, itemSuggestionDismissed } =
  await import('./itemSuggestionDismissals');

const JARZYNSKI = 'Nonequilibrium equality for free energy differences';
const SUGGESTED = { ...EVANS, id: 's1', title: 'Work theorem for small systems', projectIds: [] };

function suggest() {
  fixture.suggestedItems = [
    {
      row: SUGGESTED,
      score: 5,
      cites: 2,
      citedBy: 0,
      sharedRefs: 1,
      reason: 'cites 2 members, shares 1 reference',
      linked: ['a', 'b'],
      cited: ['a', 'b'],
    },
  ];
}

beforeEach(async () => {
  resetFixture();
  vi.stubGlobal('localStorage', memoryStorage());
  reloadItemDismissals();
  resetSuggestedFold();
  projectsStore.setScope({ kind: 'all' });
  projectsStore.select(null);
  await projectsStore.initialize();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.restoreAllMocks();
  projectsStore.setSuggestedOn(false);
  projectsStore.setCitedWith(false);
});

const showProject = async () => {
  projectsStore.setScope({ kind: 'project', id: 'p1' });
  await projectsStore.refresh();
};

describe('Suggested items under a project', () => {
  it('is absent when nothing is suggested', async () => {
    await showProject();
    const { container } = render(() => <PaperList onMoveFocus={() => {}} />);
    await screen.findByText(JARZYNSKI);
    expect(container.querySelector('.paper-suggested')).toBeNull();
  });

  it('is absent outside a project and reads nothing there', async () => {
    suggest();
    await projectsStore.refresh();
    const { container } = render(() => <PaperList onMoveFocus={() => {}} />);
    await screen.findAllByText(JARZYNSKI);
    expect(container.querySelector('.paper-suggested')).toBeNull();
    expect(engine.librarySuggestItems).not.toHaveBeenCalled();
  });

  it('starts folded, opens with a reason per row, and Add files the item', async () => {
    suggest();
    await showProject();
    expect(engine.librarySuggestItems).toHaveBeenCalledWith('p1');
    const { container } = render(() => <PaperList onMoveFocus={() => {}} />);
    await screen.findByText(JARZYNSKI);
    const head = container.querySelector('.paper-suggested-head')!;
    expect(head.textContent).toContain('Suggested');
    expect(head.textContent).toContain('1');
    expect(screen.queryByText(SUGGESTED.title)).toBeNull();

    fireEvent.click(head);
    expect(head.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByText(SUGGESTED.title)).toBeTruthy();
    expect(screen.getByText('cites 2 members, shares 1 reference')).toBeTruthy();
    // Not one of the project's own rows.
    expect(screen.getAllByRole('option')).toHaveLength(2);

    fireEvent.click(screen.getByRole('button', { name: `Add ${SUGGESTED.title} to this project` }));
    await waitFor(() => expect(engine.librarySetMembership).toHaveBeenCalledWith('s1', 'p1', true));
  });

  it('dismisses for this project only, and remembers it', async () => {
    suggest();
    await showProject();
    const { container } = render(() => <PaperList onMoveFocus={() => {}} />);
    await screen.findByText(JARZYNSKI);
    fireEvent.click(container.querySelector('.paper-suggested-head')!);
    fireEvent.click(
      screen.getByRole('button', { name: `Not for this project: ${SUGGESTED.title}` })
    );
    await waitFor(() => expect(container.querySelector('.paper-suggested')).toBeNull());
    expect(engine.librarySetMembership).not.toHaveBeenCalled();

    // A new session reads it back; another project is unaffected.
    reloadItemDismissals();
    expect(itemSuggestionDismissed('p1', 's1')).toBe(true);
    expect(itemSuggestionDismissed('p2', 's1')).toBe(false);
    expect(JSON.parse(localStorage.getItem(DISMISSED_KEY)!)).toEqual({ p1: ['s1'] });
  });

  it('survives broken storage', () => {
    localStorage.setItem(DISMISSED_KEY, '{not json');
    reloadItemDismissals();
    expect(itemSuggestionDismissed('p1', 's1')).toBe(false);
  });
});

describe('Suggested items in the graph', () => {
  const nodeFor = (root: HTMLElement, id: string) =>
    root.querySelector<SVGGElement>(`.graph-node[data-id="${id}"]`);
  const suggestedNodes = (root: HTMLElement) =>
    Array.from(root.querySelectorAll('.graph-node.is-suggested'));

  async function graph() {
    vi.spyOn(window, 'matchMedia').mockImplementation(
      (query: string) =>
        ({
          matches: query.includes('reduce'),
          media: query,
          addEventListener: () => {},
          removeEventListener: () => {},
        }) as unknown as MediaQueryList
    );
    const view = render(() => <GraphView />);
    await waitFor(() =>
      expect(view.container.querySelectorAll('.graph-node:not(.is-suggested)')).toHaveLength(3)
    );
    return view;
  }

  it('draws only while toggled on, arrows as the citations run, moving no item', async () => {
    fixture.suggestedItems = [
      {
        row: SUGGESTED,
        score: 4,
        cites: 1,
        citedBy: 1,
        sharedRefs: 0,
        reason: 'cites 1 member, cited by 1 member',
        linked: ['a', 'b'],
        cited: ['a'],
      },
    ];
    await showProject();
    const { container } = await graph();
    const before = ['a', 'b', 'g'].map((id) => nodeFor(container, id)!.getAttribute('transform'));
    expect(suggestedNodes(container)).toHaveLength(0);

    projectsStore.setSuggestedOn(true);
    await waitFor(() => expect(suggestedNodes(container)).toHaveLength(1));
    const after = ['a', 'b', 'g'].map((id) => nodeFor(container, id)!.getAttribute('transform'));
    expect(after).toEqual(before);
    const edges = Array.from(container.querySelectorAll('.graph-edge.is-suggested')).map(
      (e) => `${e.getAttribute('data-from')}>${e.getAttribute('data-to')}`
    );
    expect(edges).toEqual(['s1>a', 'b>s1']);
    expect(nodeFor(container, 's1')!.getAttribute('aria-label')).toBe(
      `Suggested: ${SUGGESTED.title}, cites 1 member, cited by 1 member`
    );

    // A click selects the item itself.
    fireEvent.click(nodeFor(container, 's1')!);
    expect(projectsStore.state.selectedId).toBe('s1');

    projectsStore.setSuggestedOn(false);
    await waitFor(() => expect(suggestedNodes(container)).toHaveLength(0));
  });

  it('never draws a dismissed item, nor one item twice as a cited-with ghost', async () => {
    fixture.suggestedItems = [
      {
        row: { ...SUGGESTED, id: 'e', title: 'A cited-with item outside the project' },
        score: 3,
        cites: 0,
        citedBy: 0,
        sharedRefs: 3,
        reason: 'shares 3 references',
        linked: ['a'],
        cited: [],
      },
    ];
    await showProject();
    const { container } = await graph();
    projectsStore.setSuggestedOn(true);
    projectsStore.setCitedWith(true);
    await waitFor(() => expect(suggestedNodes(container)).toHaveLength(1));
    // The cited-with ghost for the same item steps aside; the other stays.
    expect(container.querySelectorAll('.graph-node.is-with')).toHaveLength(1);

    const { dismissItemSuggestion } = await import('./itemSuggestionDismissals');
    dismissItemSuggestion('p1', 'e');
    await waitFor(() => expect(suggestedNodes(container)).toHaveLength(0));
    expect(container.querySelectorAll('.graph-node.is-with')).toHaveLength(2);
  });
});
