import { describe, expect, it, vi } from 'vitest';
import {
  chooseSlideProvider,
  readSlideHints,
  SlideSession,
  type SlideHints,
} from './slideProvider';

const ext = (over: Partial<Parameters<typeof chooseSlideProvider>[0][number]> = {}) => ({
  id: 'dev.example.slides',
  version: '1.0.0',
  enabled: true,
  error: null,
  permissions: ['document:contributeSlides'],
  slideProvider: 'slides',
  ...over,
});

describe('chooseSlideProvider', () => {
  it('takes the first enabled, permitted extension declaring one', () => {
    expect(chooseSlideProvider([ext()])?.command).toBe('slides');
    expect(chooseSlideProvider([ext({ enabled: false })])).toBeNull();
    expect(chooseSlideProvider([ext({ permissions: [] })])).toBeNull();
    expect(chooseSlideProvider([ext({ slideProvider: null })])).toBeNull();
    expect(chooseSlideProvider([ext({ error: 'broken' })])).toBeNull();
  });
});

describe('readSlideHints', () => {
  it('keeps what is in range and drops the rest one by one', () => {
    const h = readSlideHints(
      {
        slideStarts: [0, 3, 3, 1, -1, 99, 2.5, 'x'],
        endPage: 7,
        sections: [
          { title: ' Intro ', page: 0 },
          { title: '', page: 1 },
          { title: 'Late', page: 40 },
          null,
        ],
        notes: [
          { page: 2, text: '  Say hello\r\nthen move on  ' },
          { page: 2.5, text: 'no' },
          { page: 3, text: '   ' },
          { page: 4, text: 5 },
        ],
        slideRegion: { x: 0, y: 0, w: 0.5, h: 1 },
      },
      10
    );
    expect(h.slideStarts).toEqual([0, 1, 3]);
    expect(h.endPage).toBe(7);
    expect(h.sections).toEqual([{ title: 'Intro', page: 0 }]);
    expect(h.notes).toEqual({ 2: 'Say hello\nthen move on' });
    expect(h.slideRegion).toEqual({ x: 0, y: 0, w: 0.5, h: 1 });
  });

  it('leaves out what was not sent', () => {
    const h = readSlideHints({}, 5);
    expect(h.slideStarts).toBeUndefined();
    expect(h.endPage).toBeUndefined();
    expect(h.sections).toBeUndefined();
    expect(h.notes).toEqual({});
    expect(h.slideRegion).toBeNull();
  });

  it('refuses a slide region outside the page or too small', () => {
    expect(
      readSlideHints({ slideRegion: { x: 0.6, y: 0, w: 0.5, h: 1 } }, 3).slideRegion
    ).toBeNull();
    expect(
      readSlideHints({ slideRegion: { x: 0, y: 0, w: 0.01, h: 1 } }, 3).slideRegion
    ).toBeNull();
    expect(readSlideHints({ slideRegion: { x: 0, y: 0, w: 'a', h: 1 } }, 3).slideRegion).toBeNull();
  });

  it('accepts an explicit null end: the whole document is the talk', () => {
    expect(readSlideHints({ endPage: null }, 3).endPage).toBeNull();
  });

  it('survives garbage', () => {
    expect(readSlideHints(null, 3).notes).toEqual({});
    expect(readSlideHints('nope', 3).slideRegion).toBeNull();
  });
});

describe('SlideSession', () => {
  const setup = () => {
    const stored: [number, SlideHints | null][] = [];
    const asked: string[] = [];
    const session = new SlideSession({
      invoke: async (_choice, value) => {
        asked.push(value.document);
      },
      store: (docId, hints) => stored.push([docId, hints]),
      log: vi.fn(),
    });
    session.setProvider({ extensionId: 'p', version: '1', command: 'slides' });
    return { session, stored, asked };
  };

  it('asks when a presentation starts and stores the answer', () => {
    const { session, stored, asked } = setup();
    session.notePresenting(4);
    expect(asked).toHaveLength(1);
    const res = session.contribute(
      'p',
      { document: asked[0], endPage: 1 },
      { docId: 4, pageCount: 3 }
    );
    expect(res.stored).toBe(true);
    expect(stored[0]?.[0]).toBe(4);
    expect(stored[0]?.[1]?.endPage).toBe(1);
  });

  it('drops an answer once the presentation has ended or moved on', () => {
    const { session, stored, asked } = setup();
    session.notePresenting(4);
    session.notePresenting(null);
    expect(session.contribute('p', { document: asked[0] }, { docId: 4, pageCount: 3 }).stored).toBe(
      false
    );
    session.notePresenting(5);
    expect(session.contribute('p', { document: asked[0] }, { docId: 5, pageCount: 3 }).stored).toBe(
      false
    );
    expect(stored).toEqual([]);
  });

  it('refuses anyone but the active provider', () => {
    const { session, asked } = setup();
    session.notePresenting(4);
    expect(() =>
      session.contribute('q', { document: asked[0] }, { docId: 4, pageCount: 3 })
    ).toThrow();
  });

  it('asks again, and forgets old hints, when the provider changes mid-talk', () => {
    const { session, stored, asked } = setup();
    session.notePresenting(4);
    session.setProvider({ extensionId: 'p', version: '2', command: 'slides' });
    expect(asked).toHaveLength(2);
    expect(stored).toEqual([[4, null]]);
  });
});
