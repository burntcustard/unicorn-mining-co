import { playwright } from '@vitest/browser-playwright';
import { defineConfig } from 'vitest/config';
import { buildPrePlugin } from './plugins/build-plugins.ts';
import { writeFont } from './scripts/generate-font.ts';
import { launchOptions } from './tests/ui/chromium.ts';

await writeFont({ cache: true });

export default defineConfig({
  plugins: [buildPrePlugin()],
  test: {
    include: ['src/**/*.browser.test.ts'],
    maxWorkers: 4,
    restoreMocks: true,
    unstubGlobals: true,
    setupFiles: ['tests/ui/setup.ts'],
    browser: {
      enabled: true,
      provider: playwright({ launchOptions }),
      instances: [{ browser: 'chromium' }],
      headless: launchOptions.headless,
      viewport: { width: 1280, height: 900 },
      screenshotFailures: false,
    },
  },
});
