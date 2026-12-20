/** Comparing two versions, in the palette and the File menu. */
import type { Command, CommandCtx } from '../../app/commands';
import type { TabRecord } from '../../stores/tabsStore';
import { changesOnly, compareWithFile, heldVersion, knownVersion } from './compareStore';
import { compareKnown } from './versionOffer';

const loaded = (ctx: CommandCtx) =>
  ctx.tab?.documentStore.state.loaded === true && !ctx.tab.documentStore.state.saving;

/** Page Down and Page Up on the sheet of changes, which lies over the pages,
 * scroll it. Whether it is there. */
export function pageSheet(tab: TabRecord, by: 1 | -1): boolean {
  if (!changesOnly(tab)) return false;
  const sheet = document.querySelector('.cmp-sheet-scroll');
  if (sheet) sheet.scrollTop += by * 0.9 * sheet.clientHeight;
  return true;
}

export const COMPARE_COMMANDS: Command[] = [
  {
    id: 'compare.with',
    title: 'Compare With...',
    group: 'File',
    keywords: ['diff', 'version', 'changes', 'draft', 'difference'],
    enabled: loaded,
    run: (ctx) => {
      if (ctx.tab) void compareWithFile(ctx.tab);
    },
  },
  {
    id: 'compare.last',
    title: 'Show Changes Since Last Version',
    group: 'File',
    keywords: ['diff', 'compare', 'recompiled', 'updated'],
    enabled: (ctx) =>
      loaded(ctx) &&
      ctx.tab !== null &&
      (heldVersion(ctx.tab) !== null || knownVersion(ctx.tab) !== null),
    disabledReason: 'no other version of this document is known',
    run: (ctx) => {
      if (ctx.tab) void compareKnown(ctx.tab);
    },
  },
];
