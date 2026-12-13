import { pagePlugin } from '../../../plugins/page.ts';
import { Buffer } from 'node:buffer';
import { execFile } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { defineConfig, type Plugin } from 'vite';

const root = new URL('../../../', import.meta.url);
const glyphSource = new URL('font/glyph-paths.ts', root);
const generator = new URL('scripts/generate-font.ts', root);
const sources = [
  glyphSource,
  generator,
  new URL('scripts/compact-font.ts', root),
  new URL('scripts/variable-font.ts', root),
].map((source) => fileURLToPath(source));

export default defineConfig(async ({ command }) => {
  if (command !== 'serve') {
    throw new Error('The Gemetric Font Viewer is a development-only tool.');
  }

  let revision = 0;

  const generate = async () => {
    // A fresh Node process reads edited TypeScript without a stale module cache.
    const { stdout } = await promisify(execFile)(process.execPath, [
      fileURLToPath(generator),
      '--preview',
    ]);

    const { characters, bytes, font } = JSON.parse(stdout) as {
      characters: string[];
      bytes: number;
      font: string;
    };

    return {
      buffer: Buffer.from(font, 'base64'),
      metadata: {
        characters,
        bytes,
        revision: ++revision,
      },
    };
  };

  let current = await generate();
  let pending = Promise.resolve();

  return {
    root: fileURLToPath(new URL('.', import.meta.url)),
    server: { port: 3100 },
    plugins: [
      pagePlugin(),
      {
        name: 'gemetric-font-preview',
        configureServer(server) {
          server.watcher.add(sources);

          server.middlewares.use((request, response, next) => {
            const path = request.url?.split('?')[0];

            if (path !== '/gemetric.json' && path !== '/gemetric.woff2') {
              return next();
            }

            response.setHeader('Cache-Control', 'no-store');
            response.setHeader(
              'Content-Type',
              path.endsWith('.json') ? 'application/json' : 'font/woff2',
            );
            response.end(
              path.endsWith('.json')
                ? JSON.stringify(current.metadata)
                : current.buffer,
            );
          });
        },
        async hotUpdate({ file, server }) {
          if (!sources.includes(file)) return;

          // Serialize rapid saves so an older generation cannot replace a newer one.
          pending = pending.then(async () => {
            try {
              current = await generate();

              server.ws.send({
                type: 'custom',
                event: 'gemetric:updated',
                data: current.metadata,
              });
            } catch (error) {
              server.ws.send({
                type: 'custom',
                event: 'gemetric:error',
                data:
                  error instanceof Error
                    ? error.message
                    : JSON.stringify(error),
              });
            }
          });

          await pending;
          return [];
        },
      } satisfies Plugin,
    ],
  };
});
