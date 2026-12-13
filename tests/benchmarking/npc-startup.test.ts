import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { prepareNPCFixture } from '../../benchmarking/npc/fixture.ts';

const entry = resolve('benchmarking/npc/run.ts');
const directory = mkdtempSync(join(tmpdir(), 'unicorn-npc-startup-'));

/*
 * Run the real CLI and its validation. Replace only process inspection and
 * external side effects; each case owns its manifest and report.
 */
const stubs = {
  'benchmarking/server/observer.ts': String.raw`
    export async function localServerPid() {
      if (globalThis.npcStartupTest.scenario.kind === 'no-server') {
        throw new Error('Cannot identify exactly one local server on port3001');
      }
      return 424242;
    }
    export async function observeServerCpu() { throw new Error('Unexpected CPU observation'); }
  `,
  'benchmarking/server/cores.ts': String.raw`
    export async function limitServerCores() {
      globalThis.npcStartupTest.record('affinity');
      throw new Error('Unexpected CPU affinity mutation before valid startup');
    }
  `,
  'benchmarking/npc/browser.ts': String.raw`
    export async function openNPCBrowser() {
      globalThis.npcStartupTest.record('browser');
      throw new Error('Unexpected browser launch before valid startup');
    }
  `,
  'benchmarking/server/client.ts': String.raw`
    export class ProtocolClient {
      constructor() {
        globalThis.npcStartupTest.record('client');
        throw new Error('Unexpected game connection before valid startup');
      }
    }
  `,
  'benchmarking/utilities/protocol-runtime.ts': String.raw`
    export async function loadProtocolRuntime() {
      globalThis.npcStartupTest.record('runtime');
      throw new Error('Unexpected protocol build before valid startup');
    }
  `,
};

const loader = String.raw`
import { registerHooks } from 'node:module';
import { appendFileSync } from 'node:fs';
import * as filesystem from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const scenario = JSON.parse(process.env.NPC_STARTUP_CASE);
const real = filesystem.promises;
const record = (action) => appendFileSync(scenario.actions, action + '\n');
const environment = [
  ...(scenario.kind === 'watched-server' ? ['NPC_BENCHMARK_WATCH=1'] : []),
  ...(scenario.kind === 'missing-feature' ? [] : ['SERVER_BENCHMARK_FIXTURES=1']),
  'NPC_BENCHMARK_FIXTURE=' + (scenario.kind === 'wrong-manifest' ? scenario.otherManifest : scenario.manifest),
].join('\0') + '\0';

const files = {
  ...real,
  async readFile(path, ...args) {
    if (String(path) === '/proc/424242/environ') return environment;
    return real.readFile(path, ...args);
  },
  async readlink(path, ...args) {
    if (String(path) === '/proc/424242/cwd') return process.cwd();
    return real.readlink(path, ...args);
  },
};

globalThis.npcStartupTest = { files, record, scenario };
globalThis.fetch = async () => {
  if (scenario.kind === 'no-frontend') throw new Error('Connection refused');
  return new Response('local frontend fixture', { status: 200 });
};



const replacements = new Map(Object.entries(scenario.stubs).map(([path, source]) => [
  pathToFileURL(resolve(scenario.root, path)).href,
  source,
]));

registerHooks({
  load(url, context, nextLoad) {
    let source = replacements.get(url);
    if (url === 'node:fs/promises') {
      source = Object.keys(files).filter((name) => /^[a-zA-Z_$][\w$]*$/.test(name))
        .map((name) => 'export const ' + name + ' = globalThis.npcStartupTest.files.' + name + ';').join('\n');
    }
    return source === undefined ? nextLoad(url, context) : { format: 'module', source, shortCircuit: true };
  },
});
`;

try {
  const preload = join(directory, 'loader.ts');
  const miners = ['miner-empty-64,miner-active-16', '--gameplay-time'];

  writeFileSync(preload, loader);

  for (const scenario of [
    { kind: 'missing-fixture', message: /benchmark:npc:prepare/ },
    {
      kind: 'no-server',
      args: miners,
      message: /3001/,
      command: /\.\/bin\/benchmark\/server/,
    },
    { kind: 'watched-server', args: miners, message: /NPC_BENCHMARK_WATCH=0/ },
    {
      kind: 'headless-server',
      args: [...miners, '--watch'],
      message: /NPC_BENCHMARK_WATCH=1/,
    },
    {
      kind: 'missing-feature',
      message: /fixture manifest/,
      command: /dev:server/,
    },
    {
      kind: 'wrong-manifest',
      message: /fixture manifest/,
      command: /dev:server/,
    },
    {
      kind: 'no-frontend',
      message: /3000/,
      command: /npm run dev -- --strictPort/,
    },
  ]) {
    const cwd = join(directory, scenario.kind);
    const fixture = join(cwd, 'fixture');
    const otherManifest = join(fixture, 'other-manifest.json');
    const manifest = join(cwd, 'benchmarking/_local/npc-fixture.json');
    const output = join(cwd, 'report.json');
    const actions = join(cwd, 'actions.log');

    prepareNPCFixture({ directory: fixture, manifestPath: otherManifest });
    writeFileSync(actions, '');

    if (scenario.kind !== 'missing-fixture') {
      prepareNPCFixture({ directory: fixture, manifestPath: manifest });
    }

    const result = spawnSync(
      process.execPath,
      [
        '--import',
        pathToFileURL(preload).href,
        entry,
        '--scenario',
        ...(scenario.args ?? ['collector-empty', '--watch']),
        '--seconds',
        '5',
        '--warmup',
        '0',
        '--repetitions',
        '1',
        '--output',
        output,
      ],
      {
        cwd,
        encoding: 'utf8',
        timeout: 20000,
        env: {
          ...process.env,
          NPC_STARTUP_CASE: JSON.stringify({
            ...scenario,
            root: process.cwd(),
            stubs,
            actions,
            manifest,
            otherManifest,
          }),
        },
      },
    );

    assert.ifError(result.error);
    assert.equal(result.signal, null, result.stderr);
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /NPC benchmark failed:/);
    assert.match(result.stderr, scenario.message);

    if (scenario.command) assert.match(result.stderr, scenario.command);

    assert(result.stderr.includes(`Report: ${output}`), result.stderr);
    assert.equal(
      readFileSync(actions, 'utf8'),
      '',
      'Invalid startup must not launch a browser, connect a client, change affinity, or build the protocol runtime',
    );

    const report = JSON.parse(readFileSync(output, 'utf8')) as {
      complete: boolean;
      timeBasis: string;
      results: unknown[];
      error: string;
    };

    assert.equal(report.complete, false);
    assert.equal(report.timeBasis, scenario.args ? 'simulation' : 'wall-clock');
    assert.deepEqual(report.results, []);
    assert.match(report.error, scenario.message);
  }
} finally {
  rmSync(directory, { recursive: true, force: true });
}
