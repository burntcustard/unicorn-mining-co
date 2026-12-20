import { SavesPanel } from '../components/dialogs/saves-panel';

import { createScreen } from './ui';
import { playerIdStorageKey, verifyIdentity } from './identity';

export const createSaves = () => {
  const screen = createScreen(SavesPanel());
  const playerIdInput =
    screen.element.querySelector<HTMLInputElement>('[data-private-id]');

  const saveStatus =
    screen.element.querySelector<HTMLElement>('[data-save-status]');
  const importStatus = screen.element.querySelector<HTMLElement>(
    '[data-import-status]',
  );
  const reveal = screen.element.querySelector<HTMLButtonElement>(
    '[command="--reveal"]',
  );
  const clearDialog =
    screen.element.querySelector<HTMLDialogElement>('#clear-save');

  screen.update = () => {
    const playerId = localStorage.getItem(playerIdStorageKey) || '';

    playerIdInput.value = playerId;

    for (const button of saveStatus.parentElement.querySelectorAll('button')) {
      button.disabled = !playerId;
    }

    saveStatus.textContent = playerId
      ? ''
      : 'Connecting to create a pilot, or import an existing private ID.';
  };

  window.addEventListener('ui-identity', screen.update, {
    signal: screen.signal,
  });

  const setVisible = (visible: boolean) => {
    playerIdInput.setAttribute('type', visible ? 'text' : 'password');
    reveal.ariaPressed = String(visible);
  };

  screen.element.oncommand = async (event) => {
    const { command } = event as CommandEvent;

    if (command === '--reveal') {
      setVisible(playerIdInput.getAttribute('type') === 'password');
      return;
    }

    try {
      await navigator.clipboard.writeText(playerIdInput.value);
      saveStatus.textContent = 'Private ID copied.';
    } catch {
      setVisible(true);
      playerIdInput.select();
      saveStatus.textContent =
        'Copy is unavailable. Select and copy your private ID manually.';
    }
  };

  clearDialog.onclose = () => {
    if (clearDialog.returnValue !== 'confirm') return;
    clearDialog.returnValue = '';

    try {
      localStorage.removeItem(playerIdStorageKey);
      localStorage.removeItem('unicorn-preview');
      location.reload();
    } catch {
      saveStatus.textContent =
        'Unable to clear the save. Storage is unavailable.';
    }
  };

  const input =
    screen.element.querySelector<HTMLInputElement>('[data-import-id]');
  const verify = screen.element.querySelector<HTMLButtonElement>(
    '[data-import] [type="submit"]',
  );
  const dialog =
    screen.element.querySelector<HTMLDialogElement>('#import-save');
  const form = screen.element.querySelector<HTMLFormElement>('[data-import]');
  let verifiedPlayerId = '';

  form.onsubmit = async (event) => {
    event.preventDefault();

    if (verify.disabled) return;
    verifiedPlayerId = '';
    verify.disabled = true;
    input.readOnly = true;
    importStatus.textContent = 'Verifying with the server…';
    const candidate = input.value.trim().toLowerCase();

    try {
      const identity = await verifyIdentity(candidate, screen.signal);

      if (screen.signal.aborted) return;
      verifiedPlayerId = candidate;
      screen.element.querySelector('[data-preview]').textContent =
        `${identity[0]} / ${identity[2][0]} / ${identity[1]}$`;
      importStatus.textContent = 'Identity verified. Confirm to switch pilots.';
      dialog.showModal();
    } catch (error) {
      if (!screen.signal.aborted) {
        importStatus.textContent =
          error instanceof Error ? error.message : 'Verification failed.';
      }
    } finally {
      verify.disabled = false;
      input.readOnly = false;

      // Disabling the focused submit button can leave keyboard navigation
      // without a starting point after a failed verification.
      if (document.activeElement === document.body) verify.focus();
    }
  };

  dialog.onclose = () => {
    if (dialog.returnValue === 'confirm' && verifiedPlayerId) {
      try {
        localStorage.setItem(playerIdStorageKey, verifiedPlayerId);
        location.reload();
      } catch {
        importStatus.textContent =
          'Storage is unavailable. Your identity was not changed.';
      }
    } else {
      importStatus.textContent = 'Import canceled. Your identity is unchanged.';
    }

    verifiedPlayerId = '';
    dialog.returnValue = '';
  };

  return screen;
};
