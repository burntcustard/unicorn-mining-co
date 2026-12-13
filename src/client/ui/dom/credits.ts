import { CreditsScreen } from '../components/credits-screen';
import { createScreen, query, ui } from './ui';

export const createCredits = () => {
  const screen = createScreen(CreditsScreen());

  query(screen.element, '[data-back]').addEventListener('ui-press', ui.back, {
    signal: screen.signal,
  });

  return screen;
};
