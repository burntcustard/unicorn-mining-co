import { readdirSync } from 'node:fs';
import { test as base, expect } from 'playwright/test';

const captures = process.env.UI_CAPTURE_DIR;

export { expect };

export const test = base.extend({
  page: async ({ page }, use, { title }) => {
    const files = new Set(readdirSync('dist'));

    // Serve the built client while the normal proxy handles the game.
    await page.route('/**', (route) => {
      const path = new URL(route.request().url()).pathname;
      const file = path.slice(1) || 'index.html';

      if (path.startsWith('/api/') || path === '/game-socket') {
        return route.continue();
      }

      if (files.has(file)) return route.fulfill({ path: 'dist/' + file });
      return route.fulfill({ status: 404 });
    });

    await use(page);

    if (captures && !page.isClosed()) {
      await page.screenshot({ path: `${captures}/${title}.png` });
    }

    expect(await page.pageErrors()).toEqual([]);
  },
});
