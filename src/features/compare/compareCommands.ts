/** Comparing two versions, in the palette and the File menu. */
import type { Command, CommandCtx } from '../../app/commands';
import { compareWithFile, heldVersion, showChanges } from './compareStore';

const loaded = (ctx: CommandCtx) =>
  ctx.tab?.documentStore.state.loaded === true && !ctx.tab.documentStore.state.saving;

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
    enabled: (ctx) => loaded(ctx) && ctx.tab !== null && heldVersion(ctx.tab) !== null,
    disabledReason: 'needs a document that was reloaded after its file changed',
    run: (ctx) => {
      if (ctx.tab) void showChanges(ctx.tab, 'held');
    },
  },
];
