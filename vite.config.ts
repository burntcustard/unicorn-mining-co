import { pagePlugin } from './plugins/page.ts';
import {
  viteBackground,
  buildHtmlPlugin,
  buildPlugin,
  buildPrePlugin,
} from './plugins/build-plugins.ts';
import { writeFont } from './scripts/generate-font.ts';
import { defineConfig, type UserConfig } from 'vite';
import purgeCSS from '@fullhuman/postcss-purgecss';

export default defineConfig(
  async ({ command, isPreview }): Promise<UserConfig> => {
    if (!isPreview) await writeFont({ cache: command === 'serve' });

    const flags = { DEBUG: command === 'serve' };

    const proxy = {
      '/api': { target: 'http://127.0.0.1:3001' },
      '/game-socket': {
        target: process.env.GAME_SERVER_URL || 'ws://127.0.0.1:3001',
        ws: true,
      },
    };

    return {
      base: './',
      css: {
        postcss: {
          plugins:
            command === 'build'
              ? [
                  purgeCSS({
                    content: [
                      'index.tsx',
                      'src/client/**/*.{ts,tsx,svg}',
                      'src/specs/**/*.ts',
                    ],
                    // Interaction states are supplied by the browser, not markup.
                    safelist: [/^:/],
                  }),
                ]
              : [],
        },
      },
      preview: {
        proxy,
      },
      server: {
        port: 3000,
        proxy,
        watch: {
          ignored: [
            '**/.agents/**',
            '**/.data/**',
            '**/.github/**',
            '**/.tmp/**',
            '**/benchmarking/**',
            '**/bin/**',
            '**/docs/**',
            '**/src/server/**',
            '**/src/tools/**',
            '**/tests/**',
          ],
        },
      },
      plugins: [
        pagePlugin(),
        buildHtmlPlugin(),
        buildPrePlugin(flags),
        viteBackground(flags),
        buildPlugin(flags),
      ],
      build: {
        minify: 'oxc',
        assetsInlineLimit: 0,
        modulePreload: {
          polyfill: false,
        },
        reportCompressedSize: false,
        rollupOptions: {
          output: {
            // Keep chunk URLs relative so the output works from any path.
            entryFileNames: '[name]-[hash].js',
            chunkFileNames: '[name]-[hash].js',
            assetFileNames: '[name]-[hash][extname]',
          },
        },
      },
    };
  },
);
