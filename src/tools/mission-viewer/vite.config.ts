import { fileURLToPath } from 'node:url';
import { defineConfig, type UserConfig } from 'vite';
import { pagePlugin } from '../../../plugins/page.ts';
import { buildPrePlugin } from '../../../plugins/build-plugins.ts';
import { writeFont } from '../../../scripts/generate-font.ts';
import { missionSource, worlds } from './worlds.ts';

export default defineConfig(async ({ command }): Promise<UserConfig> => {
  if (command !== 'serve') {
    throw new Error('The Mission Viewer is a development-only tool.');
  }

  await writeFont();

  return {
    root: fileURLToPath(new URL('.', import.meta.url)),
    server: {
      port: 3100,
      watch: { ignored: ['**/target/**'] },
      // Keep the world database out of Vite's static file server.
      fs: {
        allow: ['src', 'font', 'node_modules'].map((directory) =>
          fileURLToPath(new URL(`../../../${directory}`, import.meta.url)),
        ),
      },
    },
    plugins: [
      pagePlugin(),
      buildPrePlugin({ DEBUG: true }),
      {
        name: 'mission-viewer',
        configureServer(server) {
          server.middlewares.use('/api/missions', async (request, response) => {
            response.setHeader('Cache-Control', 'no-store');

            try {
              const files = await worlds();
              const world = new URL(
                request.url!,
                'http://localhost',
              ).searchParams.get('world');

              if (!world) {
                response.setHeader('Content-Type', 'application/json');
                response.end(JSON.stringify([...files.keys()]));
                return;
              }

              const path = files.get(world);

              if (!path) {
                response.statusCode = 404;
                response.end('World no longer available.');
                return;
              }

              const source = await missionSource(path);

              if (source.live) response.setHeader('X-World-Tick', source.tick);

              if (request.headers['if-none-match'] === source.tag) {
                response.statusCode = 304;
                response.end();
                return;
              }

              const snapshot = await source.export();

              response.setHeader('ETag', source.tag);
              response.setHeader(
                'X-World-Source',
                source.live ? 'Live' : 'Saved',
              );
              response.setHeader('Content-Type', 'application/json');
              response.end(snapshot);
            } catch (error) {
              response.statusCode = 500;
              response.end(
                error instanceof Error ? error.message : String(error),
              );
            }
          });
        },
      },
    ],
  };
});
