import { ProfileScreen } from '../components/profile-screen';
import { createScreen, ui } from './ui';

export const createProfile = ({
  onSave,
}: {
  onSave: (displayName: string) => Promise<void>;
}) => {
  const screen = createScreen(ProfileScreen());
  const input = screen.element.querySelector('input');
  const status = screen.element.querySelector<HTMLElement>('.ui-status');
  const form = screen.element.querySelector('form');
  const buttons = screen.element.querySelectorAll<HTMLButtonElement>('button');

  screen.update = () => input.focus();

  screen.escape = () => {
    if (!input.readOnly) ui.back();
  };

  form.onsubmit = async (event) => {
    event.preventDefault();

    if (input.readOnly) return;
    input.readOnly = true;

    buttons.forEach((button) => {
      button.disabled = true;
    });

    status.textContent = 'Creating profile…';

    try {
      await onSave(input.value);
    } catch (error) {
      if (!screen.signal.aborted) {
        status.textContent =
          error instanceof Error
            ? error.message
            : 'Unable to save. Please try again.';
      }
    } finally {
      input.readOnly = false;

      buttons.forEach((button) => {
        button.disabled = false;
      });
    }
  };

  return screen;
};
