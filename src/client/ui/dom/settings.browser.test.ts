import { beforeEach, expect, onTestFinished, test } from 'vitest';
import { userEvent } from 'vitest/browser';
import { bindingEntries, resetBindings } from '../../input/keybindings';
import { elementFromHtml } from '../components/element';
import { HudPanels } from '../components/hud/hud-panels';
import { createSettings } from './settings';
import { ui } from './ui';

beforeEach(() => {
  ui.push(createSettings());
  return ui.clear;
});

test('switching a module to hold saves its mode and preserves its keys', () => {
  onTestFinished(resetBindings);
  const [hold, toggle] = document.querySelectorAll<HTMLButtonElement>(
    '.ui-binding-modes button',
  );
  const index = Number(hold.value);
  const keys = [...bindingEntries[index][1].keys];

  expect(toggle.ariaPressed).toBe('true');
  hold.click();
  expect(hold.ariaPressed).toBe('true');
  expect(toggle.ariaPressed).toBe('false');
  expect(JSON.parse(localStorage.getItem('unicorn-controls'))[index]).toEqual([
    keys,
    0,
  ]);
});

test('arrow navigation keeps the selected column across module rows and skips absent mode buttons', async () => {
  const rows = [
    ...document.querySelectorAll('[data-module-bindings] > div'),
  ].map((row) => row.querySelectorAll('button'));
  const boost = rows.pop();

  await userEvent.keyboard(
    '{ArrowDown}'.repeat(
      document.querySelectorAll('[data-bindings] button').length + 2,
    ),
  );
  expect(rows[0][2]).toHaveFocus();
  await userEvent.keyboard('{ArrowLeft}{ArrowDown}');
  expect(rows[1][1]).toHaveFocus();
  await userEvent.keyboard(
    '{ArrowRight}' + '{ArrowDown}'.repeat(rows.length - 1),
  );
  expect(boost[0]).toHaveFocus();
  await userEvent.keyboard('{ArrowUp}');
  expect(rows.at(-1)[2]).toHaveFocus();
  await userEvent.keyboard('{ArrowDown}{ArrowDown}');
  expect(document.querySelector('[command="--reset"]')).toHaveFocus();
});

test('rebinding rejects conflicts and reserved keys, saves a valid key and supports cancel and reset', async () => {
  onTestFinished(resetBindings);
  const binding = document.querySelector('[data-bindings] button');
  const dialog = document.querySelector('#change-binding');
  const status = document.querySelector<HTMLElement>('#settings > .ui-status');

  await userEvent.click(binding);
  expect(dialog.querySelector('#binding-prompt').textContent).toBe(
    'Press a new key for Forward thrust.',
  );

  for (const [key, message] of [
    ['{ArrowLeft}', 'Turn left'],
    ['{Shift}', 'Thrust boost'],
    ['{Alt}', 'reserved'],
  ]) {
    await userEvent.keyboard(key);
    expect(dialog).toBeVisible();
    expect(dialog.querySelector('.ui-status').textContent).toContain(message);
  }

  await userEvent.keyboard('q');
  await expect.element(status).toHaveTextContent('Binding saved.');
  expect(binding.textContent).toBe('q');
  expect(JSON.parse(localStorage.getItem('unicorn-controls'))[0][0]).toEqual([
    'q',
  ]);

  await userEvent.keyboard('{Enter}{Escape}');
  await expect.element(status).toHaveTextContent('Binding unchanged.');
  expect(binding.textContent).toBe('q');
  document.querySelector<HTMLButtonElement>('[command="--reset"]').click();
  expect(binding.textContent).toBe('↑');
});

test('tab navigation distinguishes focus from selection and preserves the Settings layout', async () => {
  const [controls, graphics] = document.querySelectorAll('.ui-tab');
  const panel = document.querySelector('#controls-panel');
  const bounds = panel.getBoundingClientRect().toJSON();

  await userEvent.keyboard('{ArrowDown}{ArrowRight}');
  expect(graphics).toHaveFocus();
  expect(controls.ariaCurrent).toBe('page');
  await userEvent.keyboard('{ArrowDown}');
  expect(document.querySelector('[data-bindings] button')).toHaveFocus();
  await userEvent.keyboard('{ArrowUp}');
  expect(controls).toHaveFocus();
  await userEvent.keyboard('{ArrowRight}{Enter}');
  expect(graphics.ariaCurrent).toBe('page');
  expect(
    document.querySelector('#graphics-panel').getBoundingClientRect().toJSON(),
  ).toEqual(bounds);
});

test('graphics settings apply immediately and keep the HUD independent of the world', async () => {
  const hud = elementFromHtml(HudPanels());

  ui.element.prepend(hud);
  onTestFinished(() => hud.remove());
  document
    .querySelector<HTMLButtonElement>('[commandfor="graphics-panel"]')
    .click();
  const blur = document.querySelector<HTMLInputElement>(
    '[name="backdrop-blur"]',
  );
  const hide = document.querySelector<HTMLInputElement>('[name="hide-ui"]');
  const resolution = document.querySelector<HTMLSelectElement>(
    '[name="hud-resolution"]',
  );
  const effects =
    document.querySelectorAll<HTMLInputElement>('[name="graphic"]');

  const renderer =
    document.querySelector<HTMLSelectElement>('[name="renderer"]');

  await userEvent.selectOptions(renderer, 'webgl');
  expect(localStorage.getItem('unicorn-renderer')).toBe('webgl');
  expect(
    document.querySelector('#settings > .ui-status').textContent,
  ).toContain('Reload');
  await userEvent.selectOptions(renderer, 'canvas');
  expect(blur).toBeChecked();
  expect(hide).not.toBeChecked();
  expect(resolution).toHaveValue('native');
  expect(effects).toHaveLength(3);
  effects[1].click();
  await userEvent.selectOptions(
    document.querySelector('[name="resolution"]'),
    '0.5',
  );
  expect(JSON.parse(localStorage.getItem('unicorn-graphics'))).toEqual([
    true,
    false,
    true,
    0.5,
  ]);

  for (const enabled of [false, true]) {
    blur.click();
    expect(localStorage.getItem('unicorn-backdrop-blur')).toBe(String(enabled));
    expect(ui.element.style.getPropertyValue('--ui-backdrop-filter')).toBe(
      enabled ? 'blur(4px)' : 'none',
    );
    hide.click();
    expect(localStorage.getItem('unicorn-hide-ui')).toBe(String(!enabled));
    expect(getComputedStyle(hud).opacity).toBe(enabled ? '1' : '0');
    expect(getComputedStyle(ui.element).opacity).toBe('1');
    expect(getComputedStyle(ui.current.element).opacity).toBe('1');
    await userEvent.selectOptions(resolution, enabled ? 'native' : 'world');
    expect(localStorage.getItem('unicorn-native-hud')).toBe(String(enabled));
  }
});
