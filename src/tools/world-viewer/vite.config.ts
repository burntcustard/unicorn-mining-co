import { pagePlugin } from '../../../plugins/page.ts';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import { exportSectorMapJson } from './export-sector-map.ts';

const sourcePath = (directory: string) =>
  fileURLToPath(new URL(`../../${directory}/`, import.meta.url));
const reloadSources = ['specs', 'server'].map(sourcePath);

export default defineConfig(({ command }) => {
  if (command !== 'serve') {
    throw new Error('The World Viewer is a development-only tool.');
  }

  return {
    root: fileURLToPath(new URL('.', import.meta.url)),
    server: { port: 3100, watch: { ignored: ['**/target/**'] } },
    plugins: [
      pagePlugin(),
      {
        name: 'world-viewer-sources',
        configureServer(server) {
          server.watcher.add([sourcePath('client'), ...reloadSources]);

          server.middlewares.use(
            '/api/sector-map',
            async (request, response) => {
              const seed = new URL(
                request.url!,
                'http://localhost',
              ).searchParams.get('seed');
              const worldSeed = Number(seed);

              if (!seed || !/^\d+$/.test(seed) || worldSeed > 0xffffffff) {
                response.statusCode = 400;
                response.end('Enter a world seed from 0 to 4294967295.');
                return;
              }

              try {
                const json = await exportSectorMapJson({
                  worldSeed,
                  fromSource: true,
                });

                response.setHeader('Content-Type', 'application/json');
                response.setHeader('Cache-Control', 'no-store');
                response.end(json);
              } catch (error) {
                response.statusCode = 500;
                response.end(
                  error instanceof Error ? error.message : String(error),
                );
              }
            },
          );
        },
        hotUpdate({ type, file, server }) {
          if (
            type !== 'update' ||
            reloadSources.some((source) => file.startsWith(source))
          ) {
            server.ws.send({ type: 'full-reload' });
            return [];
          }
        },
      },
    ],
  };
});
