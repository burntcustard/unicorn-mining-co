import { decodeClientMessage } from '../../src/client/protocol/binary-control';
import { expect, test } from './test';

test('startup', async ({ page }) => {
  const messages: string[] = [];
  let snapshots = 0;

  page.on('websocket', (socket) => {
    socket.on('framesent', ({ payload }) => {
      if (Buffer.isBuffer(payload)) {
        messages.push(decodeClientMessage(payload).type);
      }
    });

    socket.on('framereceived', ({ payload }) => {
      if (Buffer.isBuffer(payload) && payload[1] === 0x4d) snapshots++;
    });
  });

  await page.addInitScript(() => {
    new MutationObserver((_, observer) => {
      if (!document.querySelector('.ui-main')) return;
      observer.disconnect();
      requestAnimationFrame(() => performance.mark('menu'));
    }).observe(document, { childList: true, subtree: true });

    const clear = CanvasRenderingContext2D.prototype.clearRect;

    CanvasRenderingContext2D.prototype.clearRect = function (...args) {
      if (this.canvas.matches('.ui-preview')) {
        performance.mark('preview');
        CanvasRenderingContext2D.prototype.clearRect = clear;
      }

      return clear.apply(this, args);
    };

    window.AudioContext = class extends AudioContext {
      constructor(options?: AudioContextOptions) {
        super(options);
        performance.mark('audio');
      }
    };
  });

  await Promise.all([
    page.waitForResponse('**/ship-preview-*.js'),
    page.waitForResponse('**/sound-*.js'),
    page.waitForResponse('**/docked-*.js'),
    page.waitForResponse('**/docked-*.css'),
    page.goto('/'),
  ]);
  await page.waitForFunction(() => localStorage.getItem('playerToken'));

  const { initial, submenu, preview, gameplay } = await page.evaluate(() => {
    const resources = performance.getEntriesByType('resource');
    const menu = performance.getEntriesByName('menu')[0].startTime;

    return {
      initial: resources
        .filter((r) => r.startTime <= menu && r.name.endsWith('.js'))
        .map((r) => new URL(r.name).pathname)
        .sort(),
      submenu: resources.some((r) => r.name.includes('/menu-screens-')),
      preview: performance.getEntriesByName('preview')[0].startTime,
      gameplay: resources.find((r) => /\/gameplay-.*\.js$/.test(r.name))
        .startTime,
    };
  });

  expect(initial).toEqual([
    expect.stringMatching(/^\/audio-context-/),
    expect.stringMatching(/^\/index-/),
  ]);
  expect(gameplay).toBeGreaterThanOrEqual(preview);
  expect(submenu).toBe(false);
  expect(messages).toContain('prepare');
  expect(messages).not.toContain('play');
  expect(snapshots).toBe(0);

  const ship = page.locator('.ui-preview');

  await expect(ship).toBeInViewport({ ratio: 1 });
  await expect(ship).toHaveCSS('opacity', '1');

  const previewImage = await ship.evaluate((canvas: HTMLCanvasElement) => {
    const { width, height } = canvas;
    const ctx = canvas.getContext('2d');
    const painted = (x: number, y: number, w: number, h: number) =>
      ctx.getImageData(x, y, w, h).data.some(Boolean);

    return {
      onRight: canvas.getBoundingClientRect().left >= innerWidth / 2,
      painted: painted(0, 0, width, height),
      clipped:
        painted(0, 0, width, 1) ||
        painted(0, height - 1, width, 1) ||
        painted(0, 0, 1, height) ||
        painted(width - 1, 0, 1, height),
    };
  });

  expect(previewImage).toEqual({
    onRight: true,
    painted: true,
    clipped: false,
  });

  const audioContexts = () =>
    page.evaluate(() => performance.getEntriesByName('audio').length);

  await page.locator('[command="--credits"]').hover();
  expect(await audioContexts()).toBe(0);
  await page.keyboard.press('ArrowDown');
  await expect(page.locator('[command="--play"]')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.locator('[command="--saves"]')).toBeFocused();
  expect(await audioContexts()).toBe(1);
});
