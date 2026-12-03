/** The active document's record survives a library change: it is kept and
 * asked for again, so the palette's rows built on it do not drop out. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Paper } from '../../types/engine';

const h = vi.hoisted(() => ({
  path: '/talk/freya_talk.pdf' as string | null,
  answers: [] as Array<(paper: Paper | null) => void>,
}));

vi.mock('../../stores/tabsStore', () => ({
  activeTab: () =>
    h.path ? { documentStore: { state: { loaded: true, path: h.path } } } : undefined,
}));
vi.mock('../../lib/transport/engine', () => ({
  engine: {
    libraryPaperForPath: () => new Promise<Paper | null>((resolve) => h.answers.push(resolve)),
  },
}));

const { activePaper, activePaperKnown, forgetPapers, rememberPaper } =
  await import('./activePaper');

const paper = (id: string) => ({ id }) as unknown as Paper;

afterEach(() => {
  h.answers = [];
  h.path = '/talk/freya_talk.pdf';
});

describe('active paper cache', () => {
  it('keeps the active answer through a library change and refreshes it', async () => {
    rememberPaper('/talk/freya_talk.pdf', null);
    rememberPaper('/other.pdf', paper('o'));
    forgetPapers();
    // Still known: the palette's Add to Project rows stay.
    expect(activePaperKnown()).toBe(true);
    expect(h.answers).toHaveLength(1);
    h.answers[0]!(paper('talk'));
    await vi.waitFor(() => expect(activePaper()?.id).toBe('talk'));
    // Another document's answer was let go.
    h.path = '/other.pdf';
    expect(activePaperKnown()).toBe(false);
  });

  it('a late answer does not overwrite a newer one', async () => {
    rememberPaper('/talk/freya_talk.pdf', null);
    forgetPapers();
    forgetPapers();
    expect(h.answers).toHaveLength(2);
    h.answers[1]!(paper('new'));
    await vi.waitFor(() => expect(activePaper()?.id).toBe('new'));
    h.answers[0]!(null);
    await Promise.resolve();
    expect(activePaper()?.id).toBe('new');
  });
});
