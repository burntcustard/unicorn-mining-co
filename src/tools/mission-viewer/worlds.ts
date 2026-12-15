import { execFile } from 'node:child_process';
import { hash } from 'node:crypto';
import { readdir, stat } from 'node:fs/promises';
import { request } from 'node:http';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const execute = promisify(execFile);
const root = fileURLToPath(new URL('../../../', import.meta.url));
const database = resolve(
  root,
  process.env.DATABASE_PATH || '.data/world.sqlite',
);
const backups = resolve(
  root,
  process.env.BACKUP_DIRECTORY || join(dirname(database), 'backups'),
);

const entries = async (directory: string) => {
  try {
    return await readdir(directory, { withFileTypes: true });
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return [];
    throw error;
  }
};

// The browser can select a known world, never supply a filesystem path.
export const worlds = async () => {
  const files = new Map([['local', database]]);
  const name = basename(database);
  const parent = dirname(database);

  for (const entry of (await entries(parent)).reverse()) {
    if (entry.isDirectory() && entry.name.startsWith(name + '.reset-')) {
      const file = join(parent, entry.name, name);

      if (
        (await entries(join(parent, entry.name))).some(
          (e) => e.name === name && e.isFile(),
        )
      ) {
        files.set(entry.name.slice(name.length + 1), file);
      }
    }
  }

  for (const entry of (await entries(backups)).reverse()) {
    if (entry.isFile() && /^world-[\dT.]+\.sqlite$/.test(entry.name)) {
      files.set(entry.name, join(backups, entry.name));
    }
  }

  return files;
};

const liveState = () =>
  new Promise<string | null>((resolve, reject) => {
    const client = request(
      {
        socketPath: database + '.control.sock',
        path: '/missions',
        method: 'POST',
        timeout: 3000,
      },
      (response) => {
        let body = '';

        response.setEncoding('utf8');
        response.on('data', (part) => (body += part));
        response.on('error', reject);

        response.on('end', () => {
          if (response.statusCode === 200) {
            resolve(body);
          } else {
            reject(
              new Error(
                'The running server could not provide a mission snapshot. Check that it is an up-to-date development server.',
              ),
            );
          }
        });
      },
    );

    client.on('timeout', () =>
      client.destroy(new Error('Mission snapshot timed out.')),
    );

    client.on('error', (error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT' || error.code === 'ECONNREFUSED') {
        resolve(null);
      } else {
        reject(error);
      }
    });

    client.end();
  });

export const missionSource = async (path: string) => {
  const live = path === database ? await liveState() : null;
  let version: string;
  let tick: number;

  if (live) {
    // Don't rebuild every board when only the simulation clock is advancing.
    const state = JSON.parse(live);

    tick = state.tick;
    version = JSON.stringify({ ...state, tick: undefined });
  } else {
    const file = await stat(path, { throwIfNoEntry: false });

    if (!file) {
      throw new Error(
        'No saved world found. Start a local game or select an archive.',
      );
    }

    const wal = await stat(path + '-wal', { throwIfNoEntry: false });

    version = JSON.stringify([path, file.ino, file.mtimeMs, wal?.mtimeMs]);
  }

  return {
    tag: '"' + hash('sha256', version) + '"',
    tick,
    live: !!live,
    async export() {
      const task = execute(
        'cargo',
        [
          'run',
          '--quiet',
          '--locked',
          '--profile',
          'local-dev',
          '--manifest-path',
          'src/server/Cargo.toml',
          '--features',
          'mission-viewer',
          '--example',
          'mission_viewer',
          '--',
          path,
        ],
        { cwd: root, maxBuffer: 32 << 20 },
      );

      task.child.stdin.on('error', () => {
        // A build failure closes stdin and rejects the command with the diagnostic.
      });

      task.child.stdin.end(live ?? 'null');

      return (await task).stdout;
    },
  };
};
