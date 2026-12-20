// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest';
import { engine } from '../../lib/transport/engine';
import { createTab } from '../../stores/tabsStore';
import { saveDocument } from './controller';

vi.mock('../../stores/modalStore', () => ({ showError: vi.fn() }));

afterEach(() => {
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});

it.each(['app-main', 'form-panel'])('saves what is being typed in a field in %s', async (where) => {
  const save = vi.spyOn(engine, 'saveDocument').mockRejectedValue(new Error('disk full'));
  const tab = createTab();
  tab.documentStore.initFromMeta({
    docId: 1,
    path: '/tmp/a.pdf',
    name: 'a.pdf',
    pageCount: 1,
    sizes: [[612, 792, 0, 0, 0]],
    estimatedSize: [612, 792],
  });
  document.body.innerHTML = `<div class="${where}"><input value="typed" /></div>`;
  const input = document.querySelector('input')!;
  input.addEventListener('blur', () =>
    tab.documentStore.apply({ type: 'setForm', field: 'a', value: input.value })
  );
  input.focus();
  await saveDocument(tab, false);
  expect(save.mock.calls[0]![1].form).toEqual([['a', 'typed']]);
  tab.citationStore.dispose();
});
