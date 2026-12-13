import { SettingsPanel } from '../components/settings/settings-panel';
import { createScreen } from './ui';
import {
  bindingEntries,
  hasBindingMode,
  bindingLabel,
  saveBindings,
  resetBindings,
} from '../../input/keybindings';
import {
  graphics,
  saveGraphics,
  saveRenderer,
  saveNativeHud,
  saveHideUi,
  saveBackdropBlur,
} from './graphics';

export const createSettings = () => {
  const screen = createScreen(SettingsPanel());
  const status = screen.element.querySelector<HTMLElement>('.ui-status');
  const dialog =
    screen.element.querySelector<HTMLDialogElement>('#change-binding');
  const prompt = dialog.querySelector<HTMLElement>('#binding-prompt');
  const feedback = dialog.querySelector<HTMLElement>('.ui-status');
  let capture = -1;
  const bindingButtons = screen.element.querySelectorAll<HTMLButtonElement>(
    '#controls-panel button[value]',
  );

  const update = () => {
    bindingButtons.forEach((button) => {
      const binding = bindingEntries[Number(button.value)][1];

      if (button.command === 'show-modal') {
        button.textContent = bindingLabel(binding);
      } else {
        button.ariaPressed = String(button.command === `--${binding.mode}`);
      }
    });
  };

  dialog.onkeydown = (event) => {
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
  };

  dialog.oncommand = (event) => {
    const { command, source } = event as CommandEvent;

    if (command !== 'show-modal') return;
    capture = Number((source as HTMLButtonElement).value);
    prompt.textContent = `Press a new key for ${bindingEntries[capture][0]}.`;
    feedback.textContent = '';
    dialog.returnValue = '';
  };

  dialog.onclose = () => {
    capture = -1;
    status.textContent =
      dialog.returnValue === 'saved' ? 'Binding saved.' : 'Binding unchanged.';
  };

  const tabs =
    screen.element.querySelectorAll<HTMLButtonElement>('[command="--tab"]');

  tabs.forEach((tab) => {
    const panel = tab.commandForElement as HTMLElement;

    panel.oncommand = () => {
      status.textContent = '';

      tabs.forEach((button) => {
        button.ariaCurrent = button === tab ? 'page' : null;
        (button.commandForElement as HTMLElement).hidden = button !== tab;
      });
    };
  });

  screen.element.oncommand = (event) => {
    const { command, source } = event as CommandEvent;

    if (command === '--reset') {
      capture = -1;
      resetBindings();
      update();
      status.textContent = 'Default controls restored.';
      return;
    }

    const binding =
      bindingEntries[Number((source as HTMLButtonElement).value)][1];

    binding.mode = command === '--hold' ? 'hold' : 'toggle';
    saveBindings();
    update();
  };

  screen.element.onchange = (event) => {
    const control = event.composedPath()[0] as
      | HTMLInputElement
      | HTMLSelectElement;
    const name = control.getAttribute('name');

    if (control instanceof HTMLInputElement) {
      if (name === 'hide-ui') saveHideUi(control.checked);

      if (name === 'backdrop-blur') saveBackdropBlur(control.checked);

      if (name === 'graphic') {
        graphics[Number(control.value)] = control.checked;
        saveGraphics();
      }
    } else if (name === 'resolution') {
      graphics[3] = Number(control.value);
      saveGraphics();
    } else if (name === 'hud-resolution') {
      saveNativeHud(control.value === 'native');
    } else if (name === 'renderer') {
      saveRenderer(control.value);
      status.textContent = 'Renderer saved. Reload the page to apply it.';
    }
  };

  screen.update = update;
  return screen;
};
