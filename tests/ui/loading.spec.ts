import { expect, test } from './test';

test('loading', async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem('playerToken', crypto.randomUUID()),
  );

  // Leave the identity request pending until this page closes.
  await page.route('/api/identity', () => {});

  await page.route(/\/gameplay-.*\.js$/, (route) => route.abort());
  await Promise.all([
    page.waitForRequest('**/api/identity'),
    page.waitForEvent('requestfailed', (r) =>
      /\/gameplay-.*\.js$/.test(r.url()),
    ),
    page.goto('/'),
  ]);
  await expect(page.locator('.ui-preview')).toBeVisible();
  await page.locator('[command="--settings"]').click();
  await page.locator('[command="--back"]').click();
  await expect(page.locator('[command="--play"]')).toBeEnabled();
});
