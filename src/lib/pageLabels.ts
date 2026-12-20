/** Printed page labels ("xii", "A-3", "12"): what the page box shows and
 * what it, Go to Page and the palette accept. Pure.
 *
 * How typed input is read, in order:
 *  1. `#12` is always the 12th page of the file, whatever the labels say: the
 *     escape hatch when a label hides a physical number.
 *  2. Text equal to a page's label goes to that page; roman numerals match
 *     whatever their case ("XII" finds "xii"). With duplicates (two sections
 *     that both start at "1") the first page carrying it wins.
 *  3. Otherwise a whole number is a physical page, 1-based.
 *
 * So a label wins even when it is a plain number that is also a valid page
 * index: in a book whose body starts at "1" after twelve pages of front
 * matter, typing 12 goes to the page printed "12", the one you are reading
 * the number off. That is what Acrobat does with "use logical page numbers"
 * on (its default), and what Preview does; a number with no label of its own
 * still goes where it always did. */

/** Each displayed page's label, or null, from the engine's per-source-page
 * list: pages follow their source page through reorders, and a page with no
 * source in the file (an inserted blank) has none. */
export function labelsForPages(
  sourceLabels: readonly (string | null)[],
  pages: readonly { srcIndex?: number | null }[]
): (string | null)[] {
  return pages.map((p) =>
    typeof p.srcIndex === 'number' ? (sourceLabels[p.srcIndex] ?? null) : null
  );
}

/** Whether any label says something the physical number does not: a
 * document labelled "1", "2", "3"... reads as an unlabelled one. */
export function hasDistinctLabels(labels: readonly (string | null)[]): boolean {
  return labels.some((label, i) => label !== null && label !== '' && label !== String(i + 1));
}

const ROMAN = /^[ivxlcdm]+$/i;

/** The 0-based page `input` names, or null when it names none. */
export function resolvePageInput(
  input: string,
  labels: readonly (string | null)[],
  pageCount: number
): number | null {
  const text = input.trim();
  if (text === '') return null;

  const physical = (digits: string): number | null => {
    if (!/^\d{1,7}$/.test(digits)) return null;
    const n = Number(digits);
    return n >= 1 && n <= pageCount ? n - 1 : null;
  };

  if (text.startsWith('#')) return physical(text.slice(1).trim());

  const count = Math.min(labels.length, pageCount);
  for (let i = 0; i < count; i++) {
    if (labels[i] === text) return i;
  }
  if (ROMAN.test(text)) {
    const lower = text.toLowerCase();
    for (let i = 0; i < count; i++) {
      const label = labels[i];
      if (label && ROMAN.test(label) && label.toLowerCase() === lower) return i;
    }
  }
  return physical(text);
}

/** What the page box reads for page `index`: its label when the document
 * has distinct labels, else the physical number. */
export function pageDisplayLabel(labels: readonly (string | null)[], index: number): string {
  if (!hasDistinctLabels(labels)) return String(index + 1);
  return labels[index] || String(index + 1);
}
