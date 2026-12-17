import { expect, test } from 'vitest';
import { CreditsScreen } from './credits-screen';
import { DockedScreen } from './dock/docked-screen';
import { MainMenu } from './main-menu';
import { ProfileScreen } from './profile-screen';

test('screen templates omit whitespace between elements', () => {
  for (const screen of [CreditsScreen, DockedScreen, MainMenu, ProfileScreen]) {
    expect(screen(), screen.name).not.toMatch(/>\s+</);
  }
});
