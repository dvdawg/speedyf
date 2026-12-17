import { expect, it } from 'vitest';
import {
  askConfirm,
  askPassword,
  dismissError,
  modal,
  resolveConfirm,
  resolvePassword,
  showError,
} from './modalStore';

it('queues a second prompt instead of orphaning the first', async () => {
  const first = askPassword('first');
  const second = askPassword('second');
  expect(modal.message).toBe('first');
  resolvePassword('one');
  expect(await first).toBe('one');
  expect(modal).toMatchObject({ kind: 'password', message: 'second' });
  resolvePassword(null);
  expect(await second).toBeNull();
  expect(modal.kind).toBeNull();
});

it('shows an error after the open prompt, never in place of it', async () => {
  const confirm = askConfirm('sure?');
  showError('broken');
  showError('broken');
  expect(modal.kind).toBe('confirm');
  // Answering a kind that is not on screen does nothing.
  dismissError();
  expect(modal.kind).toBe('confirm');
  resolveConfirm(true);
  expect(await confirm).toBe(true);
  expect(modal).toMatchObject({ kind: 'error', message: 'broken' });
  dismissError();
  // The duplicate notice was folded into the first.
  expect(modal.kind).toBeNull();
});
