// Beamer - reads a slide deck for SpeedyF's presenter mode.
//
// SpeedyF presents any PDF one page per slide. This tells it three things a
// Beamer deck knows and a plain PDF does not:
//
//   * Overlay steps are one slide. Beamer gives every step of a frame the
//     same page label (the frame number), so pages that share a label and
//     a frame title are steps of one slide. The title check matters: a
//     `noframenumbering` frame (a section divider, a closing "Thank you")
//     repeats the previous frame's label without being part of it.
//   * Where the talk ends. Everything from the appendix on is backup - found
//     from an outline entry called Appendix (or Backup, Supplementary...) or,
//     with `appendixnumberbeamer`, from frame numbers starting again - and so
//     are reference slides just before it. The closing slide is the end.
//   * Notes written with `\note`, when the deck was built with
//     `\setbeameroption{show notes on second screen}`: each page is double
//     width, slide on one side, notes on the other. SpeedyF shows only the
//     slide; the note's text, without Beamer's header (title, date, section,
//     frame title, a thumbnail of the slide), goes beside it.
//
// It reads the document's own text and labels, nothing else, and answers
// with `slides.contribute`. A deck that is not landscape is left alone.
//
// This file is ASCII on purpose.

/** Pages read for titles and notes. Past this, steps are not grouped. */
const MAX_PAGES = 800;
/** Pages fetched at once. */
const BATCH = 8;
/** How long an invoke waits before answering; the reading goes on after. */
const INVOKE_BUDGET_MS = 4000;
/** The band at the top of a slide where its frame title sits. */
const TITLE_BAND = 0.22;
/** Beamer's note header (title, date, section, frame title) ends about here. */
const NOTE_HEADER = 0.23;

const APPENDIX_RE =
  /^\s*(appendix|appendices|backup|back-up|backup slides|extra slides|additional slides|supplementary|supplemental)\b/i;
/** A list item's mark: Beamer's triangles and balls arrive as these. */
const BULLET_RE = /^\s*(?:[\u2022\u25b6\u25b8\u25ba\u2023\u2043\u2013\u2014*-]|\d{1,2}[.)])\s/;
const REFERENCES_RE = /^\s*(references|bibliography|works cited|literature|citations|sources)\b/i;

let nextRequestId = 1;
const pending = new Map();

self.onmessage = (event) => {
  const message = event.data;
  if (message.type === 'invoke') {
    handle(message.command, message.value)
      .then(() => done(message.requestId, true))
      .catch((err) => done(message.requestId, false, String(err?.message ?? err)));
    return;
  }
  if (message.type === 'reply') {
    const waiting = pending.get(message.requestId);
    if (!waiting) return;
    pending.delete(message.requestId);
    if (message.ok) waiting.resolve(message.value);
    else waiting.reject(new Error(message.error));
  }
};

function call(api, args) {
  const requestId = nextRequestId++;
  return new Promise((resolve, reject) => {
    pending.set(requestId, { resolve, reject });
    self.postMessage({ type: 'call', requestId, api, args });
  });
}

function done(requestId, ok, error) {
  self.postMessage({ type: 'done', requestId, ok, ...(error ? { error } : {}) });
}

async function setting(key) {
  try {
    return await call('settings.get', { key });
  } catch {
    return null;
  }
}

function withinBudget(promise) {
  let timer;
  const budget = new Promise((resolve) => {
    timer = setTimeout(resolve, INVOKE_BUDGET_MS);
  });
  return Promise.race([promise, budget]).finally(() => clearTimeout(timer));
}

async function handle(command, value) {
  if (command === 'slides') return provide(value);
  throw new Error(`unknown command "${command}"`);
}

/** Answer SpeedyF's question about the deck being presented. */
async function provide(value) {
  const document = value && typeof value === 'object' ? value.document : null;
  if (typeof document !== 'string') throw new Error('no document to read');
  await withinBudget(contribute(document));
}

async function contribute(document) {
  const [pages, outline, notesSide, backups] = await Promise.all([
    call('document.pages'),
    call('document.outline').catch(() => []),
    setting('notesSide'),
    setting('backups'),
  ]);
  const runs = [];
  if (pages.length <= MAX_PAGES) {
    for (let start = 0; start < pages.length; start += BATCH) {
      const batch = [];
      for (let page = start; page < Math.min(pages.length, start + BATCH); page++) {
        batch.push(call('document.pageRuns', { page }).catch(() => []));
      }
      runs.push(...(await Promise.all(batch)));
    }
  }
  const deck = readDeck({
    pages,
    outline,
    runs: runs.length === pages.length ? runs : null,
    notesSide: notesSide ?? 'auto',
    findBackups: backups !== 'false',
  });
  await call('slides.contribute', { document, ...deck });
}

// ---------- reading ----------

/** Everything the deck says, from its pages (`{ width, height, label }`),
 * outline, and each page's text runs (or null when there are too many to
 * read). Pure. */
function readDeck({ pages, outline, runs, notesSide, findBackups }) {
  if (pages.length === 0) return {};
  const layout = notesLayout(pages, notesSide);
  const slideRegion = layout ? layout.slide : FULL;
  if (!looksLikeSlides(pages, slideRegion)) return {};

  const slideLines = runs ? runs.map((r, i) => linesIn(r, pages[i], slideRegion)) : null;
  const titles = slideLines ? slideLines.map(titleOf) : null;
  const heads = slideLines ? slideLines.map(headOf) : null;
  const words = slideLines ? slideLines.map(wordsOf) : null;

  const notes =
    layout && runs
      ? runs.map((r, page) => noteText(linesIn(r, pages[page], layout.notes), titles[page]))
      : null;

  const out = {};
  // With notes on the page Beamer's page labels run out of step with its
  // frames, so steps are told by their title band and their note instead.
  if (heads) out.slideStarts = groupSteps(pages, heads, notes, words);
  if (findBackups) out.endPage = findEnd(pages, outline, heads, !layout);
  if (layout) {
    out.slideRegion = layout.slide;
    if (notes) {
      out.notes = [];
      notes.forEach((text, page) => {
        if (text) out.notes.push({ page, text });
      });
    }
  }
  return out;
}

const FULL = { x: 0, y: 0, w: 1, h: 1 };

/** Where the slide and the notes are on a page built with "show notes on
 * second screen", or null for a deck without. Regions are fractions of the
 * page, y down. */
function notesLayout(pages, side) {
  if (side === 'none') return null;
  const wide = pages.filter((p) => p.width / p.height >= 2.4).length;
  const tall = pages.filter((p) => p.height / p.width >= 1.0 && p.height / p.width <= 1.6).length;
  const most = pages.length / 2;
  const halves = {
    right: { slide: { x: 0, y: 0, w: 0.5, h: 1 }, notes: { x: 0.5, y: 0, w: 0.5, h: 1 } },
    left: { slide: { x: 0.5, y: 0, w: 0.5, h: 1 }, notes: { x: 0, y: 0, w: 0.5, h: 1 } },
    bottom: { slide: { x: 0, y: 0, w: 1, h: 0.5 }, notes: { x: 0, y: 0.5, w: 1, h: 0.5 } },
    top: { slide: { x: 0, y: 0.5, w: 1, h: 0.5 }, notes: { x: 0, y: 0, w: 1, h: 0.5 } },
  };
  if (side === 'right' || side === 'left') return wide > most ? halves[side] : null;
  if (side === 'bottom' || side === 'top') return tall > most ? halves[side] : null;
  // Auto: only the unmistakable case. A portrait page is a paper far more
  // often than two slides stacked.
  return wide > most ? halves.right : null;
}

/** Landscape slides, as opposed to a paper someone is presenting. */
function looksLikeSlides(pages, region) {
  const landscape = pages.filter((p) => (p.width * region.w) / (p.height * region.h) >= 1.15);
  return landscape.length > pages.length / 2;
}

/** A page's text inside `region`, as lines from the top: `{ top, depth, h,
 * x, text }`, `top` a fraction of the region's height (0 at its top edge),
 * `depth` the same in points, `h` in points. */
function linesIn(runs, page, region) {
  const W = page.width;
  const H = page.height;
  const x0 = W * region.x;
  const x1 = W * (region.x + region.w);
  const topY = H * (1 - region.y);
  const bottomY = H * (1 - region.y - region.h);
  const regionH = H * region.h;
  const inside = [];
  for (const run of runs || []) {
    const b = run.box;
    const cx = b.x + b.w / 2;
    const cy = b.y - b.h / 2;
    if (cx < x0 || cx > x1 || cy < bottomY || cy > topY) continue;
    inside.push({
      top: (topY - b.y) / regionH,
      depth: topY - b.y,
      h: b.h,
      x: b.x,
      w: b.w,
      text: run.text,
    });
  }
  inside.sort((a, b) => a.top - b.top || a.x - b.x);
  const lines = [];
  for (const run of inside) {
    const line = lines[lines.length - 1];
    const tolerance = (Math.min(run.h, line ? line.h : run.h) * 0.5) / regionH;
    if (line && Math.abs(run.top - line.top) <= tolerance) {
      line.parts.push(run);
      line.h = Math.max(line.h, run.h);
    } else {
      lines.push({ top: run.top, depth: run.depth, h: run.h, parts: [run] });
    }
  }
  return lines.map((line) => {
    line.parts.sort((a, b) => a.x - b.x);
    return {
      top: line.top,
      depth: line.depth,
      h: line.h,
      x: line.parts[0].x,
      right: Math.max(...line.parts.map((p) => p.x + p.w)),
      text: line.parts
        .map((p) => p.text)
        .join(' ')
        .replace(/\s+/g, ' ')
        .trim(),
    };
  });
}

const normal = (text) => text.replace(/\s+/g, ' ').trim().toLowerCase();

/** The frame title: the first line in the title band. */
function titleOf(lines) {
  const first = lines.find((l) => l.top < TITLE_BAND && l.text);
  return first ? normal(first.text) : '';
}

/** Everything in the title band: what steps of one frame share. */
function headOf(lines) {
  return normal(
    lines
      .filter((l) => l.top < TITLE_BAND)
      .map((l) => l.text)
      .join(' ')
  );
}

/** Pages that begin a slide: a page continues the one before when both carry
 * the same title band and the same label - or, on pages with notes, whose
 * labels cannot be trusted, the same note. */
function groupSteps(pages, heads, notes, words) {
  const starts = [0];
  for (let i = 1; i < pages.length; i++) {
    const sameHead = heads[i] === heads[i - 1];
    // Without labels, a step must also keep the words the step before it
    // showed (\pause, \uncover): two frames that only share a title differ.
    const same = notes
      ? sameHead && notes[i] === notes[i - 1] && keeps(words[i - 1], words[i])
      : sameHead && pages[i].label !== null && pages[i].label === pages[i - 1].label;
    if (!same) starts.push(i);
  }
  return starts;
}

/** The words on a slide, for telling steps from frames. */
function wordsOf(lines) {
  const set = new Set();
  for (const line of lines) for (const w of normal(line.text).split(' ')) if (w) set.add(w);
  return set;
}

/** Whether every word of `before` is still in `after`. */
function keeps(before, after) {
  for (const w of before) if (!after.has(w)) return false;
  return true;
}

/** The talk's last page: before the appendix and any references in front of
 * it. Null when the whole deck is the talk. */
function findEnd(pages, outline, heads, trustLabels) {
  let appendix = null;
  for (const node of outline || []) {
    if (node.page !== null && node.page > 0 && APPENDIX_RE.test(node.title)) {
      appendix = node.page;
      break;
    }
  }
  if (appendix === null && trustLabels) {
    // appendixnumberbeamer: frame numbers start again at the appendix.
    for (let i = 1; i < pages.length; i++) {
      const a = Number(pages[i - 1].label);
      const b = Number(pages[i].label);
      if (/^\d+$/.test(pages[i].label ?? '') && Number.isFinite(a) && b <= 1 && a > b) {
        appendix = i;
        break;
      }
    }
  }
  let end = appendix === null ? pages.length - 1 : appendix - 1;
  if (heads) {
    while (end > 0 && REFERENCES_RE.test(heads[end] ?? '')) end -= 1;
  }
  // A talk of one page is a misreading, and so is an end past the last page.
  if (end < 1 || end >= pages.length - 1) return null;
  return end;
}

/** A note page's text without Beamer's header: everything below the header
 * band, and below the header's own copy of the frame title, leaving out the
 * slide thumbnail's tiny text. Paragraphs are kept apart by blank lines. */
function noteText(lines, title) {
  let cut = NOTE_HEADER;
  if (title) {
    for (const line of lines) {
      if (line.top < 0.4 && normal(line.text) === title) cut = Math.max(cut, line.top + 0.01);
    }
  }
  const body = lines.filter((l) => l.top > cut && l.text);
  if (body.length === 0) return '';
  const heights = body.map((l) => l.h).sort((a, b) => a - b);
  const median = heights[Math.floor(heights.length / 2)];
  const kept = body.filter((l) => l.h >= median * 0.55 && l.h <= median * 2.5);
  const left = Math.min(...kept.map((l) => l.x));
  const right = Math.max(...kept.map((l) => l.right));
  let out = '';
  let previous = null;
  for (const line of kept) {
    if (previous) {
      const gap = line.depth - previous.depth;
      // More than a line and a half between baselines: a new paragraph. A
      // line that ran to the margin wrapped, unless what follows is an item.
      if (gap > previous.h * 1.8) out += '\n\n';
      else if (previous.right >= right - (right - left) * 0.12 && !BULLET_RE.test(line.text)) {
        out += ' ';
      } else out += '\n';
    }
    out += line.text;
    previous = line;
  }
  return out.trim();
}
