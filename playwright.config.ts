import { defineConfig } from 'playwright/test';
import { launchOptions } from './tests/ui/chromium';

export default defineConfig({
  testDir: './tests/ui',
  outputDir: './.tmp/playwright',
  // Local runs use the developer's existing services and normal Vite proxy.
  webServer: process.env.CI
    ? [
        {
          command: './bin/server',
          url: 'http://127.0.0.1:3001/healthz',
          env: { DATABASE_PATH: '.tmp/playwright-world.sqlite' },
        },
        {
          command: 'npm run preview -- --strictPort',
          url: 'http://localhost:3000',
        },
      ]
    : undefined,
  use: {
    baseURL: 'http://localhost:3000',
    actionTimeout: 10000,
    permissions: ['local-network-access'],
    launchOptions,
  },
});
