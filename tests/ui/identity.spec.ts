import { encodeClientMessage } from '../../src/client/protocol/binary-control';
import { expect, test } from './test';

test('identity', async ({ page }) => {
  const play = encodeClientMessage({ type: 'play' });
  let sockets = 0;
  let plays = 0;

  page.on('websocket', (socket) => {
    sockets++;

    socket.on('framesent', ({ payload }) => {
      if (Buffer.isBuffer(payload) && payload.equals(play)) plays++;
    });
  });

  const readSave = () =>
    page.evaluate(() => ({
      token: localStorage.getItem('playerToken'),
      preview: JSON.parse(localStorage.getItem('unicorn-preview')),
      preferences: [
        localStorage.getItem('unicorn-controls'),
        localStorage.getItem('unicorn-graphics'),
      ],
    }));

  const pilot = page.locator('.ui-main [data-pilot]');
  const saves = page.locator('[command="--saves"]');
  const name = `UI${crypto.randomUUID().slice(0, 8)}`;
  const displayName = name + '🦄<&';

  await page.goto('/');
  await page.waitForFunction(() => localStorage.getItem('playerToken'));
  expect(sockets).toBe(1);
  await page.locator('[command="--settings"]').click();
  await page.locator('[data-bindings] button').first().click();
  await page.keyboard.press('q');
  await page.locator('[commandfor="graphics-panel"]').click();
  await page.locator('[name="resolution"]').selectOption('0.5');
  await page.locator('[command="--back"]').click();
  const { token, preferences } = await readSave();

  expect(preferences.every(Boolean)).toBe(true);
  await page.locator('[command="--play"]').click();
  await page.locator('#profile-name').fill(displayName);
  expect(plays).toBe(0);
  await page.keyboard.press('Enter');
  await expect(page.locator('.hud-panels')).toBeVisible();
  expect(plays).toBe(1);
  expect(sockets, 'Play reuses the prepared connection').toBe(1);
  expect(
    await page.evaluate(
      () => canvas.width === Math.trunc(innerWidth * devicePixelRatio * 0.5),
    ),
  ).toBe(true);

  const response = await page.request.post('/api/identity', { data: token });

  await expect(response).toBeOK();
  expect((await response.json())[0]).toBe(displayName);

  // Repeating a held Escape must leave the resume menu open.
  await page.keyboard.down('Escape');
  await page.keyboard.down('Escape');
  await page.keyboard.up('Escape');
  await expect(pilot).toHaveText(name + '□□&');
  await page.keyboard.press('Escape');
  await expect(page.locator('.ui-main')).not.toBeAttached();
  await page.keyboard.press('Escape');
  await page.locator('[command="--disconnect"]').click();
  await expect(pilot).toBeVisible();
  expect(sockets, 'Disconnect keeps the prepared connection').toBe(1);
  expect(await readSave()).toMatchObject({ token, preferences });

  await saves.click();
  await page.locator('[commandfor="clear-save"][command="show-modal"]').click();
  await page.locator('#clear-save [value="confirm"]').click();
  await page.waitForFunction(
    (old) =>
      localStorage.getItem('playerToken') &&
      localStorage.getItem('playerToken') !== old,
    token,
  );
  expect(await readSave()).toMatchObject({ preview: null, preferences });

  await saves.click();
  await page.locator('[data-import-id]').fill(token);
  await page.locator('[data-import] [type="submit"]').click();
  await page.locator('#import-save [value="confirm"]').click();
  await expect(pilot).toHaveText(name + '□□&');
  const restored = await readSave();

  expect(restored).toMatchObject({ token, preferences });
  expect(restored.preview[0]).toBe(token);
  expect(restored.preview[1][0]).toBe(displayName);
});
