// @vitest-environment happy-dom
/**
 * The project list's Suggested section: absent with nothing to suggest,
 * folded until opened, Add files the item in the project shown, and a
 * dismissal hides the item for that project only and outlives the session.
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
