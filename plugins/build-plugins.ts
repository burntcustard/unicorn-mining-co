import { compileUi } from './ui-tsx.ts';
import { randomBytes } from 'node:crypto';
import { gzipSync } from 'node:zlib';
import { minify } from 'terser';
import { minify as minifyHtml } from 'html-minifier-terser';
import { replacePreTerser, stripIfdef } from './replace-pre-terser.ts';
import { resolve } from 'node:path';
import { rolldown } from 'rolldown';
import { readFileSync, readdirSync } from 'node:fs';
import { parseAst } from 'rolldown/parseAst';
import {
  transformWithOxc,
  type Plugin,
  type IndexHtmlTransformContext,
} from 'vite';
import type { Node } from '@oxc-project/types';
import type { MinifyOptions } from 'terser';
import { glyphPaths } from '../font/glyph-paths.ts';

const gzipOptions = { level: 1 };
// Leave 600B for response overhead inside the 14,600B initial TCP window:
// ten 1,500B packets minus 40B of TCP/IP headers each.
const gzipBudget = 14_000;

const propertyMangleOptions = (
  nameCache: object,
  reserved: string[],
): MinifyOptions => ({
  compress: false,
  mangle: { properties: { reserved } },
  nameCache,
});

const sourceFiles = (directory: URL): URL[] =>
  readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const url = new URL(
      entry.name + (entry.isDirectory() ? '/' : ''),
      directory,
    );

    if (entry.isDirectory()) return sourceFiles(url);
    return /\.tsx?$/.test(entry.name) ? [url] : [];
  });

const reservedProperties = (files: URL[]) => {
  const reserved = new Set([
    'background',
    'bufferedAmount',
    // Native options missing from Terser's built-in DOM property list.
    'willReadFrequently',
    'preventScroll',
    'focusVisible',
  ]);

  const reserve = (name: string) => {
    reserved.add(name);
    // Keep the Vec.distance export literal; its unrelated _distance field may mangle.

    if (name !== 'distance') reserved.add(replacePreTerser(name));
  };

  for (const url of files) {
    const source = parseAst(
      readFileSync(url, 'utf8'),
      { lang: url.pathname.endsWith('.tsx') ? 'tsx' : 'ts' },
      url.pathname,
    );

    const visit = (value: unknown) => {
      if (!value || typeof value !== 'object') return;
      const node = value as Node;

      if (node.type === 'ExportNamedDeclaration') {
        const declaration = node.declaration;

        if (
          declaration &&
          'id' in declaration &&
          declaration.id &&
          'name' in declaration.id
        ) {
          reserve(declaration.id.name);
        }

        if (declaration?.type === 'VariableDeclaration') {
          declaration.declarations.forEach(({ id }) => {
            if (id.type === 'Identifier') reserve(id.name);
          });
        }

        node.specifiers?.forEach(({ exported }) => {
          if (exported.type === 'Identifier') reserve(exported.name);
        });
      }

      Object.values(node).forEach((value) => {
        if (Array.isArray(value)) {
          value.forEach(visit);
        } else if (value && typeof value === 'object') {
          visit(value);
        }
      });
    };

    visit(source);
  }

  return [...reserved];
};

const annotateStateKeys = (code: string, id: string) => {
  if (!id.endsWith('/simulation/entity-state.ts')) return code;

  const starts: number[] = [];

  const visit = (value: unknown) => {
    if (!value || typeof value !== 'object') return;
    const node = value as Node;

    if (node.type === 'ArrayExpression') {
      node.elements.forEach((element) => {
        if (element?.type === 'Literal' && typeof element.value === 'string') {
          starts.push(element.start);
        }
      });
    }

    Object.values(node).forEach((value) => {
      if (Array.isArray(value)) {
        value.forEach(visit);
      } else if (value && typeof value === 'object') {
        visit(value);
      }
    });
  };

  visit(parseAst(code, { lang: 'js' }, id));
  return starts
    .sort((a, b) => b - a)
    .reduce(
      (source, start) =>
        source.slice(0, start) + '/*@__KEY__*/' + source.slice(start),
      code,
    );
};

export function viteBackground(flags: Record<string, boolean> = {}) {
  return {
    name: 'vite-background',
    enforce: 'pre',
    transformIndexHtml: {
      order: 'pre',
      async handler(
        this: void,
        html: string,
        context: Pick<IndexHtmlTransformContext, 'server'>,
      ) {
        if (context.server) return;

        const bundle = await rolldown({
          input: resolve(
            process.cwd(),
            'src/client/background/background-boot.ts',
          ),
          plugins: [
            {
              name: 'background-flags',
              transform: (source) => ({
                code: stripIfdef(source, flags),
                map: null,
              }),
            },
          ],
        });

        const { output } = await bundle.generate({
          format: 'iife',
          name: 'background',
          minify: true,
        });

        await bundle.close();
        return html.replace(
          /<script\s+type=module\s+src="src\/client\/background\/background-boot\.ts"\s*>\s*<\/script>/,
          `<script>${output[0].code}</script>`,
        );
      },
    },
  } satisfies Plugin;
}

export function buildHtmlPlugin() {
  // The deployment packages the server and this page together. Keep the
  // build ID out of the hashed chunks so unchanged assets stay cached.
  const version = randomBytes(8).toString('hex');

  const compact = (html: string) =>
    minifyHtml(html, {
      collapseWhitespace: true,
      collapseInlineTagWhitespace: true,
      removeComments: true,
    });

  return {
    name: 'vite-build-html',
    apply: 'build',
    enforce: 'pre',
    generateBundle() {
      this.emitFile({
        type: 'asset',
        fileName: 'version.json',
        source: JSON.stringify(version),
      });
    },
    transformIndexHtml: {
      order: 'post',
      handler: (html: string) =>
        compact(html.replace('<html', `<html data-build="${version}"`)),
    },
  } satisfies Plugin;
}

const isTsx = (id: string) => /\.tsx(?:\?|$)/.test(id);

// Protect markup and DOM lookup keys from protocol and property rewrites.
const isUiSource = (id: string) => /\/ui\/(dom|components)\//.test(id);

const prepareSource = (
  source: string,
  id: string,
  flags: Record<string, boolean>,
) => {
  const code = stripIfdef(source, flags);

  return isTsx(id) ? compileUi(code, id) : code;
};

export function buildPrePlugin(flags: Record<string, boolean> = {}) {
  return {
    name: 'vite-build-pre',
    enforce: 'pre',
    resolveId(id) {
      if (id === 'virtual:font-characters') return '\0' + id;
    },
    load(id) {
      if (id !== '\0virtual:font-characters') return;

      const characters = Object.entries(glyphPaths)
        .filter(
          ([character, path]) => Array.from(character).length === 1 && !!path,
        )
        .map(([character]) => character)
        .sort((a, b) => a.codePointAt(0)! - b.codePointAt(0)!)
        .join('');

      return `export default ${JSON.stringify(characters)};`;
    },
    transform(source, id) {
      if (id.includes('/src/') && /\.tsx?(?:\?|$)/.test(id)) {
        return {
          code: prepareSource(source, id, flags),
          map: null,
        };
      }
    },
  } satisfies Plugin;
}

/**
 * Prepare deterministic property names for one build or a group of fixtures.
 */
export async function preparePropertyCache(
  flags: Record<string, boolean> = {},
) {
  const nameCache = {};
  // Seed the cache in source-path order. Rolldown's parallel transform
  // order otherwise changes the chosen short names between builds.
  const files = ['client', 'specs']
    .flatMap((directory) =>
      sourceFiles(new URL(`../src/${directory}/`, import.meta.url)),
    )
    .sort((a, b) => a.pathname.localeCompare(b.pathname, 'en-US'));

  const reserved = reservedProperties(files);

  for (const url of files) {
    const code = prepareSource(readFileSync(url, 'utf8'), url.pathname, flags);

    const javascript = annotateStateKeys(
      replacePreTerser((await transformWithOxc(code, url.pathname)).code, {
        preserveStrings: isUiSource(url.pathname),
      }),
      url.pathname,
    );

    await minify(javascript, propertyMangleOptions(nameCache, reserved));
  }

  return { nameCache, reserved };
}

/**
 * Keep JavaScript chunks as ordinary files and warn when their gzip level 1
 * transfer size exceeds the 14 KB target.
 */
export function buildPlugin(
  flags: Record<string, boolean> = {},
  cache?: Awaited<ReturnType<typeof preparePropertyCache>>,
  { sourceMaps = false }: { sourceMaps?: boolean } = {},
) {
  const nameCache = {};
  const sourceMap = sourceMaps ? { includeSources: true } : undefined;
  let reserved: string[];
  let mangleQueue = Promise.resolve();

  return {
    name: 'vite-build',
    apply: 'build',
    enforce: 'post',
    async buildStart() {
      const prepared = cache ?? (await preparePropertyCache(flags));

      Object.assign(nameCache, structuredClone(prepared.nameCache));
      reserved = prepared.reserved;
    },
    async transform(code, id) {
      if (!id.includes('/src/') || !/\.tsx?(?:\?|$)/.test(id)) return;

      // Vite resolves the worker factory's URL placeholder after transforms.
      if (/[?&]worker(?:&|$)/.test(id)) return;

      // Direct Rolldown consumers can reach this hook with TypeScript intact.
      const javascript = annotateStateKeys(
        replacePreTerser((await transformWithOxc(code, id)).code, {
          preserveStrings: isUiSource(id),
        }),
        id,
      );

      // Transform modules before Rolldown assigns them to chunks. One cache
      // gives every use of a property the same spelling across lazy imports.
      const result = mangleQueue.then(() =>
        minify(sourceMaps ? { [id]: javascript } : javascript, {
          ...propertyMangleOptions(nameCache, reserved),
          sourceMap,
        }),
      );

      mangleQueue = result.then(() => {});

      return result.then(({ code, map }) => ({
        code,
        map: map as string | undefined,
      }));
    },
    renderChunk: {
      order: 'post',
      handler(code, { fileName }) {
        return minify(sourceMaps ? { [fileName]: code } : code, {
          // Fold branches and component calls after modules share a chunk.
          compress: { passes: 2 },
          mangle: true,
          module: true,
          sourceMap,
        }).then(({ code, map }) => ({ code, map: map as string | undefined }));
      },
    },
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const chunks = Object.values(bundle).filter(
          (item) => item.type === 'chunk',
        );

        for (const chunk of chunks) {
          const gzipSize = gzipSync(chunk.code, gzipOptions).length;

          if (gzipSize > gzipBudget) {
            this.warn(`${chunk.fileName} is ${gzipSize}B gzipped (over 14 KB)`);
          }
        }
      },
    },
  } satisfies Plugin;
}
