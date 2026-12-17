import { beforeEach, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { playerIdStorageKey } from './identity';
import { createSaves } from './saves';
import { ui } from './ui';

beforeEach(() => {
  localStorage.setItem(playerIdStorageKey, crypto.randomUUID());
  ui.push(createSaves());

  return () => {
    ui.clear();
    localStorage.removeItem(playerIdStorageKey);
  };
});

test('revealing a private ID swaps labels without moving the controls', () => {
  const id = document.querySelector('[data-private-id]');
  const reveal = document.querySelector<HTMLButtonElement>(
    '[command="--reveal"]',
  );
  const [show, hide] = reveal.querySelectorAll('span');
  const width = reveal.getBoundingClientRect().width;

  expect(id).toHaveValue(localStorage.getItem(playerIdStorageKey));
  expect(id).toHaveAttribute('type', 'password');

  for (const visible of [true, false]) {
    reveal.click();
    expect(id).toHaveAttribute('type', visible ? 'text' : 'password');
    expect(reveal).toHaveAttribute('aria-pressed', String(visible));
    expect(getComputedStyle(show).opacity).toBe(visible ? '0' : '1');
    expect(getComputedStyle(hide).opacity).toBe(visible ? '1' : '0');
    expect(reveal.getBoundingClientRect().width).toBe(width);
  }
});

test('failed clipboard access reveals and selects the ID for manual copying', async () => {
  const id = document.querySelector<HTMLInputElement>('[data-private-id]');
  using copy = vi
    .spyOn(navigator.clipboard, 'writeText')
    .mockRejectedValue(new Error());

  await userEvent.click(document.querySelector('[command="--copy"]'));
  expect(copy).toHaveBeenCalledWith(id.value);
  expect(document.querySelector('[data-save-status]').textContent).toContain(
    'Copy is unavailable',
  );
  expect(id.type).toBe('text');
  expect([id.selectionStart, id.selectionEnd]).toEqual([0, id.value.length]);
  expect(document.querySelector('[command="--reveal"]')).toHaveAttribute(
    'aria-pressed',
    'true',
  );
});

test('Saves reports invalid IDs and navigates the action group as a single row', async () => {
  const field = document.querySelector<HTMLInputElement>('[data-import-id]');
  const verify = document.querySelector('[data-import] [type="submit"]');
  const [copy, clear, reveal] = document.querySelectorAll(
    '#saves [data-action-group] button',
  );

  await userEvent.fill(field, 'invalid');
  await userEvent.keyboard('{ArrowDown}');
  expect(verify).toHaveFocus();
  await userEvent.keyboard('{Enter}');
  expect(document.querySelector('[data-import-status]').textContent).toContain(
    'valid private ID',
  );

  await userEvent.keyboard('{ArrowUp}{ArrowUp}');
  expect(copy).toHaveFocus();
  await userEvent.keyboard('{ArrowRight}');
  expect(clear).toHaveFocus();
  await userEvent.keyboard('{ArrowRight}');
  expect(reveal).toHaveFocus();
  await userEvent.keyboard('{ArrowDown}');
  expect(field).toHaveFocus();
});
