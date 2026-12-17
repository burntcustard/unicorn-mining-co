import { decodeClientMessage } from '../../src/client/protocol/binary-control';
import { expect, test } from './test';

test('flight', async ({ page }) => {
  const connection = page.waitForEvent('websocket');
  const { keyboard } = page;

  await page.goto('/');
  await page.locator('[command="--play"]').click();
  await page
    .locator('#profile-name')
    .fill('Pilot' + crypto.randomUUID().slice(0, 8));
  await keyboard.press('Enter');
  await expect(page.locator('.hud-panels')).toBeVisible();

  const telemetry = page.locator('.hud-telemetry');

  await keyboard.press('v');
  await expect(telemetry.locator('.telemetry-player')).toHaveText([
    /Pos /,
    /Pos /,
  ]);
  await expect(telemetry).not.toContainText('NaN');
  await keyboard.press('t');
  await expect(telemetry.locator('.telemetry-target').first()).toContainText(
    'Distance',
  );
  await keyboard.press('Enter');
  await expect(page.locator('.chat-panel input')).toBeFocused();
  await keyboard.press('v');
  await expect(telemetry, 'typing in chat suppresses shortcuts').toBeVisible();
  await keyboard.press('Escape');
  await keyboard.press('v');
  await expect(telemetry).toBeHidden();

  const socket = await connection;
  let requests = 0;

  socket.on('framesent', ({ payload }) => {
    if (
      Buffer.isBuffer(payload) &&
      decodeClientMessage(payload).type === 'galacticMap'
    ) {
      requests++;
    }
  });

  await keyboard.press('m');
  const plot = page.locator('.sector-map-plot');
  const map = plot.locator('canvas');

  await expect(map).toBeVisible();
  await expect(plot.locator('[role=status]')).toBeHidden();
  await expect(page.locator('.sector-map-current')).toHaveText(
    await page.locator('.hud-sector [data-sector]').textContent(),
  );
  const painted = await map.elementHandle();

  expect(
    await painted.evaluate((canvas: HTMLCanvasElement) =>
      canvas
        .getContext('2d')
        .getImageData(0, 0, canvas.width, canvas.height)
        .data.some(Boolean),
    ),
  ).toBe(true);
  await keyboard.press('m');
  await expect(plot).toBeHidden();
  await keyboard.press('m');
  expect(await painted.isVisible(), 'the painted map is reused').toBe(true);
  expect(requests).toBe(0);
  await keyboard.press('m');

  const hatch = page
    .locator('.hud-modules > button')
    .filter({ has: page.locator('kbd', { hasText: /^h$/i }) });

  const release = socket.waitForEvent('framesent', ({ payload }) => {
    if (!Buffer.isBuffer(payload)) return false;
    const message = decodeClientMessage(payload);

    return message.type === 'input' && message.input.cargoRelease;
  });

  await keyboard.down('h');
  await release;
  await expect(hatch).toHaveAttribute('aria-pressed', 'true');
  await keyboard.up('h');
  await expect(hatch).toHaveAttribute('aria-pressed', 'false');
  await keyboard.press('h');
  await expect(hatch).toHaveAttribute('aria-pressed', 'true');

  await page.setViewportSize({ width: 800, height: 700 });

  for (const panel of [
    'modules',
    'stores',
    'credits',
    'target',
    'sector',
    'map',
  ]) {
    await expect(page.locator('.hud-' + panel)).toBeInViewport({ ratio: 1 });
  }
});
