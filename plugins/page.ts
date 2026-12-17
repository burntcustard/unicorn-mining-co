import { readFile } from 'node:fs/promises';
import { posix } from 'node:path';
import type { Plugin } from 'vite';
import { compileUi } from './ui-tsx.ts';

export async function renderPage(source: string) {
  const code = compileUi(await readFile(source, 'utf8'), source);
  const page = await import(`data:text/javascript,${encodeURIComponent(code)}`);

  return '<!doctype html>' + page.default;
}

/**
 * Give Vite a normal HTML entry without shipping a renderer to the browser.
 * Each index.tsx is a self-contained document with a default export.
 */
export function pagePlugin(): Plugin {
  let entry: string;
  let source: string;

  return {
    name: 'tsx-page',
    enforce: 'pre',
    configResolved({ root }) {
      entry = posix.join(root, 'index.html');
      source = posix.join(root, 'index.tsx');
    },
    resolveId(id) {
      if (id === entry) return id;
    },
    load(id) {
      if (id !== entry) return;
      this.addWatchFile(source);
      return renderPage(source);
    },
    configureServer(server) {
      // Run after Vite's SPA fallback has resolved the request to /index.html.
      return () => {
        server.middlewares.use(async (request, response, next) => {
          if (request.url?.split('?')[0] !== '/index.html') return next();

          try {
            const html = await server.transformIndexHtml(
              '/index.html',
              await renderPage(source),
            );

            response.setHeader('Content-Type', 'text/html; charset=utf-8');
            response.end(html);
          } catch (error) {
            next(error);
          }
        });
      };
    },
    hotUpdate({ file, server }) {
      if (file === source) server.ws.send({ type: 'full-reload' });
    },
  };
}
