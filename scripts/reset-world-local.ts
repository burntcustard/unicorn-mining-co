import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';

function run(command: string, ...args: string[]) {
  const { error, status } = spawnSync(command, args, { stdio: 'inherit' });

  if (error) throw error;

  if (status !== 0) process.exit(status ?? 1);
}

const dev = './bin/local-dev/server';
const server = existsSync(dev) ? dev : './bin/server';

if (!existsSync(server)) run(process.execPath, 'scripts/build-server.ts');

process.env.APP_ENV = 'development';
process.env.NODE_ENV = 'development';
run(server, '--reset-world');
