import {
  encodeClientMessage,
  encodeServerControl,
} from '../../src/client/protocol/binary-control';
import { expect, test } from './test';

test('identity', async ({ page }) => {
  const play = encodeClientMessage({ type: 'play' });
  const connection = page.waitForEvent('websocket');
  let sockets = 0;
  let plays = 0;

  page.on('websocket', () => sockets++);

  await page.addInitScript(() => {
    const clear = CanvasRenderingContext2D.prototype.clearRect;

    CanvasRenderingContext2D.prototype.clearRect = function (...args) {
      if (this.canvas.id === 'canvas') performance.mark('world-frame');
      return clear.apply(this, args);
    };
  });

  const worldFrames = () =>
    page.evaluate(() => performance.getEntriesByName('world-frame').length);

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
  const playButton = page.locator('[command="--play"]');
  const saves = page.locator('[command="--saves"]');
  const name = `UI${crypto.randomUUID().slice(0, 8)}`;
  const displayName = name + '🦄<&';

  await page.goto('/');
  const socket = await connection;

  socket.on('framesent', ({ payload }) => {
    if (Buffer.isBuffer(payload) && payload.equals(play)) plays++;
  });

  await page.waitForFunction(() => localStorage.getItem('playerToken'));
  await page.locator('[command="--settings"]').click();
  await page.locator('[data-bindings] button').first().click();
  await page.keyboard.press('q');
  await page.locator('[commandfor="graphics-panel"]').click();
  await page.locator('[name="resolution"]').selectOption('0.5');
  await page.locator('[command="--back"]').click();
  const { token, preferences } = await readSave();

  expect(preferences.every(Boolean)).toBe(true);
  await playButton.click();
  await page.locator('#profile-name').fill(displayName);
  expect(plays).toBe(0);
  expect(await worldFrames()).toBe(0);
  await page.keyboard.press('Enter');
  await expect.poll(worldFrames).toBeGreaterThan(0);
  expect(
    await page.evaluate(
      () => canvas.width === Math.trunc(innerWidth * devicePixelRatio * 0.5),
    ),
  ).toBe(true);

  const response = await page.request.post('/api/identity', { data: token });

  await expect(response).toBeOK();
  expect((await response.json())[0]).toBe(displayName);

  await expect(page.locator('#dock')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#dock')).not.toBeAttached();

  // Repeating a held Escape must leave the resume menu open.
  await page.keyboard.down('Escape');
  await page.keyboard.down('Escape');
  await page.keyboard.up('Escape');
  await expect(pilot).toHaveText(name + '□□&');
  await page.keyboard.press('Escape');
  await expect(page.locator('.ui-main')).not.toBeAttached();

  const disconnect = async () => {
    await page.keyboard.press('Escape');
    await page.locator('[command="--disconnect"]').click();
  };

  const left = encodeServerControl({ type: 'leave' });

  await Promise.all([
    socket.waitForEvent(
      'framereceived',
      ({ payload }) => Buffer.isBuffer(payload) && payload.equals(left),
    ),
    disconnect(),
  ]);

  // Disconnect clears the world once. Subsequent menu frames must leave it idle.
  await page.evaluate(async () => {
    performance.clearMarks('world-frame');
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
  });

  expect(await worldFrames()).toBe(0);
  expect(await readSave()).toMatchObject({ token, preferences });

  await playButton.click();
  await expect.poll(worldFrames).toBeGreaterThan(0);
  expect(sockets, 'Both plays reuse the prepared connection').toBe(1);
  expect(plays).toBe(2);
  await disconnect();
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
