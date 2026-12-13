import { BindingRow } from '../components/settings/binding-row';
import { elementFromHtml } from '../components/element';
import { SettingsPanel } from '../components/settings/settings-panel';

import { createScreen, query, ui } from './ui';
import {
  bindingEntries,
  defaultKeybindings,
  bindingModes,
  hasBindingMode,
  type KeyBinding,
  bindingLabel,
  saveBindings,
  resetBindings,
} from '../../input/keybindings';
import {
  graphics,
  saveGraphics,
  rendererPreference,
  saveRenderer,
  nativeHud,
  saveNativeHud,
  hideUi,
  saveHideUi,
  backdropBlur,
  saveBackdropBlur,
} from './graphics';

export const createSettings = () => {
  const screen = createScreen(SettingsPanel());
  const status = query(screen.element, '.ui-status');
  const dialog = query<HTMLDialogElement>(
    screen.element,
    '[data-binding-dialog]',
  );
  const prompt = query(dialog, '#binding-prompt');
  const feedback = query(dialog, '.ui-status');
  let capture = -1;
  const bindings = query(screen.element, '[data-bindings]');
  const moduleBindings = query(screen.element, '[data-module-bindings]');

  const modeButtons: {
    button: HTMLButtonElement;
    binding: KeyBinding;
    mode: KeyBinding['mode'];
  }[] = [];

  const buttons = bindingEntries.map(([label, binding], i) => {
    const hasModes = hasBindingMode(binding);
    const row = elementFromHtml(BindingRow({ label, hasModes }));
    const button = query<HTMLButtonElement>(row, '[data-binding]');

    button.addEventListener(
      'ui-press',
      () => {
        capture = i;
        prompt.textContent = `Press a new key for ${label}.`;
        feedback.textContent = '';
        dialog.returnValue = '';
        dialog.showModal();
      },
      { signal: screen.signal },
    );

    if (hasModes) {
      const choices = row.querySelectorAll<HTMLButtonElement>(
        '.ui-binding-modes button',
      );

      bindingModes.forEach((mode, at) => {
        const choice = choices[at];

        choice.addEventListener(
          'ui-press',
          () => {
            binding.mode = mode;
            saveBindings();
            update();
          },
          { signal: screen.signal },
        );

        modeButtons.push({ button: choice, binding, mode });
      });
    }

    (hasModes || binding === defaultKeybindings.thrustBoost
      ? moduleBindings
      : bindings
    ).append(row);
    return button;
  });

  const update = () => {
    modeButtons.forEach(({ button, binding, mode }) =>
      button.setAttribute('aria-pressed', String(binding.mode === mode)),
    );

    buttons.forEach((button, i) => {
      button.textContent = bindingLabel(bindingEntries[i][1]);
    });
  };

  dialog.addEventListener(
    'keydown',
    (event) => {
      if (capture < 0 || event.key === 'Enter') return;

      if (
        event.key === 'Control' ||
        event.key === 'Meta' ||
        ((event.ctrlKey || event.metaKey) &&
          ['-', '+', '=', '0'].includes(event.key))
      ) {
        return;
      }

      event.stopPropagation();

      if (event.repeat) {
        event.preventDefault();
        return;
      }

      if (['Tab', 'Escape'].includes(event.key)) return;
      event.preventDefault();
      const key = event.key.toLowerCase();

      if (
        ['control', 'alt', 'meta'].includes(key) ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey
      ) {
        feedback.textContent =
          'That key is reserved for browser and menu navigation.';
        return;
      }

      const conflict = bindingEntries.findIndex(
        ([, binding], i) =>
          i !== capture &&
          (!hasBindingMode(binding) ||
            !hasBindingMode(bindingEntries[capture][1]) ||
            binding.mode === bindingEntries[capture][1].mode) &&
          binding.keys.some((bound) => bound.toLowerCase() === key),
      );

      if (conflict >= 0) {
        feedback.textContent = `Already assigned to ${bindingEntries[conflict][0]}. Choose another key.`;
        return;
      }

      bindingEntries[capture][1].keys = [event.key];
      capture = -1;
      saveBindings();
      update();
      dialog.close('saved');
    },
    { signal: screen.signal },
  );

  query(dialog, 'button').addEventListener('ui-press', () => dialog.close(), {
    signal: screen.signal,
  });

  dialog.addEventListener(
    'close',
    () => {
      capture = -1;
      status.textContent =
        dialog.returnValue === 'saved'
          ? 'Binding saved.'
          : 'Binding unchanged.';
    },
    { signal: screen.signal },
  );

  query(screen.element, '[data-back]').addEventListener('ui-press', ui.back, {
    signal: screen.signal,
  });

  query(screen.element, '[data-reset]').addEventListener(
    'ui-press',
    () => {
      capture = -1;
      resetBindings();
      update();
      status.textContent = 'Default controls restored.';
    },
    { signal: screen.signal },
  );

  const tabs = [
    {
      button: query(screen.element, '[data-controls]'),
      panel: query(screen.element, '[data-controls-panel]'),
    },
    {
      button: query(screen.element, '[data-graphics]'),
      panel: query(screen.element, '[data-graphics-panel]'),
    },
  ];

  tabs.forEach(({ button }, index) => {
    button.addEventListener(
      'ui-press',
      () => {
        status.textContent = '';

        tabs.forEach(({ button, panel }, at) => {
          panel.hidden = at !== index;

          if (at === index) {
            button.setAttribute('aria-current', 'page');
          } else {
            button.removeAttribute('aria-current');
          }
        });
      },
      { signal: screen.signal },
    );
  });

  screen.element
    .querySelectorAll<HTMLInputElement>('[data-graphic]')
    .forEach((input) => {
      const i = Number(input.getAttribute('data-graphic'));

      input.checked = Boolean(graphics[i]);

      input.addEventListener(
        'change',
        () => {
          graphics[i] = input.checked;
          saveGraphics();
        },
        { signal: screen.signal },
      );
    });

  const hide = query<HTMLInputElement>(screen.element, '[data-hide-ui]');

  hide.checked = hideUi;

  hide.addEventListener('change', () => saveHideUi(hide.checked), {
    signal: screen.signal,
  });

  const blur = query<HTMLInputElement>(screen.element, '[data-backdrop-blur]');

  blur.checked = backdropBlur;

  blur.addEventListener('change', () => saveBackdropBlur(blur.checked), {
    signal: screen.signal,
  });

  const resolution = query<HTMLSelectElement>(
    screen.element,
    '[data-resolution]',
  );

  resolution.value = String(graphics[3]);

  resolution.addEventListener(
    'change',
    () => {
      graphics[3] = Number(resolution.value);
      saveGraphics();
    },
    { signal: screen.signal },
  );

  const hudResolution = query<HTMLSelectElement>(
    screen.element,
    '[data-hud-resolution]',
  );

  hudResolution.value = nativeHud ? 'native' : 'world';
  hudResolution.addEventListener(
    'change',
    () => saveNativeHud(hudResolution.value === 'native'),
    { signal: screen.signal },
  );

  const renderer = query<HTMLSelectElement>(screen.element, '[data-renderer]');

  renderer.value = rendererPreference;

  renderer.addEventListener(
    'change',
    () => {
      saveRenderer(renderer.value);
      status.textContent = 'Renderer saved. Reload the page to apply it.';
    },
    { signal: screen.signal },
  );

  screen.update = update;
  return screen;
};
