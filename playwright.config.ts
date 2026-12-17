import { defineConfig } from 'playwright/test';
import { launchOptions } from './tests/ui/chromium';

export default defineConfig({
  testDir: './tests/ui',
  outputDir: './.tmp/playwright',
  use: {
    baseURL: 'http://localhost:3000',
    actionTimeout: 10000,
    permissions: ['local-network-access'],
    launchOptions,
  },
});
