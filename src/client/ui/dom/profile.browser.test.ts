import { expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createProfile } from './profile';
import { ui } from './ui';

test('profile creation blocks repeat submissions and allows a retry after an error', async ({
  onTestFinished,
}) => {
  const pending = Promise.withResolvers<void>();
  const onSave = vi.fn().mockReturnValueOnce(pending.promise);

  ui.push(createProfile({ onSave }));
  onTestFinished(ui.clear);
  const input = document.querySelector<HTMLInputElement>('#profile-name');
  const form = input.form;

  expect(input).toHaveFocus();
  await userEvent.keyboard('Pilot{Enter}');
  form.requestSubmit();
  expect(onSave).toHaveBeenCalledExactlyOnceWith('Pilot');
  expect(input.readOnly).toBe(true);

  pending.reject(new Error('Connection lost'));
  await expect
    .element(form.querySelector<HTMLElement>('.ui-status'))
    .toHaveTextContent('Connection lost');
  expect(input.readOnly).toBe(false);
  form.requestSubmit();
  expect(onSave).toHaveBeenCalledTimes(2);
});
