import { execFileSync } from 'node:child_process';
import { globSync, readFileSync } from 'node:fs';
import type { WebSocketRoute } from 'playwright';
import {
  decodeClientMessage,
  decodeServerControl,
  encodeServerControl,
} from '../../src/client/protocol/binary-control';
import { expect, test } from './test';

function dockingPackets() {
  // CI passes the setup response from the Rust fixture job.
  if (process.env.DOCKING_PACKETS !== undefined) {
    return process.env.DOCKING_PACKETS;
  }

  // A local run may need to compile the fixture on a clean checkout.
  test.setTimeout(180_000);
  return execFileSync(
    'cargo',
    [
      'run',
      '--quiet',
      '--locked',
      '--no-default-features',
      '--features=test-fixtures',
      '--example=trade_fixture',
    ],
    { cwd: 'src/server', input: '{"Kind":"setup"}\n', encoding: 'utf8' },
  );
}

test('docking', async ({ page }) => {
  const css = globSync('dist/*.css')
    .map((file) => readFileSync(file, 'utf8'))
    .join('');

  expect(css).not.toMatch(/\.mx-1\b/);
  expect(css).toMatch(/:is\(\.ui-choice,\.ui-tab\):is\([^)]*hover/);

  for (const selector of [
    '.dock-paints',
    '.toast-notifications-expanded',
    '.hud-notification-countdown',
  ]) {
    expect(css).toContain(selector);
  }

  const [first, ...packets]: string[] = JSON.parse(dockingPackets());
  const welcome = decodeServerControl(Buffer.from(first, 'hex'));

  if (welcome.type !== 'welcome') {
    throw new Error('Missing trade fixture welcome');
  }

  // Give the docked pilot a name to skip profile creation.
  const pilot = encodeServerControl({ ...welcome, displayName: 'Pilot' });
  let connection: WebSocketRoute;

  await page.routeWebSocket('**/game-socket*', (socket) => {
    connection = socket;

    socket.onMessage((packet) => {
      if (!Buffer.isBuffer(packet)) return;
      const { type } = decodeClientMessage(packet);

      if (type === 'prepare') socket.send(Buffer.from(pilot));

      if (type === 'play') {
        for (const hex of packets) socket.send(Buffer.from(hex, 'hex'));
      }
    });
  });

  await page.addInitScript(() =>
    localStorage.setItem('unicorn-hide-ui', 'true'),
  );
  await page.goto('/');
  await page.locator('[command="--play"]').click();
  await page.locator('.ui-tab[value="outfitting"]').click();
  await page.locator('.dock-row[value="mount:0"]').click();
  await page.locator('[value="REMOVE"]').click();
  await expect(
    page.locator('.toast-notifications[hidden] .notification'),
  ).toContainText('Removed');
  await connection.close({ code: 4002 });

  const alert = page.locator('.center-notifications .notification', {
    hasText: 'AWAY TOO LONG',
  });

  await expect(alert).toBeInViewport({ ratio: 1 });
  expect(
    await alert.evaluate((card) =>
      card.checkVisibility({ opacityProperty: true, visibilityProperty: true }),
    ),
  ).toBe(true);
});
