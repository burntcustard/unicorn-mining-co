import { spawn } from 'node:child_process';
import { once } from 'node:events';

async function run(executable: string, args: string[]) {
  const child = spawn(executable, args, { stdio: 'inherit' });
  const [code, signal] = await once(child, 'exit');

  if (code !== 0) {
    throw new Error(`${executable} exited with ${signal ?? code}`);
  }
}

await run(process.execPath, [
  '--import=@oxc-node/core/register',
  'scripts/generate-example-modules.ts',
]);
await run(process.execPath, [
  '--import=@oxc-node/core/register',
  '--localstorage-file=:memory:',
  'tests/parity/generate-fixtures.ts',
]);
await run('cargo', [
  'test',
  '--locked',
  '--manifest-path',
  'src/server/Cargo.toml',
  '--target-dir',
  'src/server/target',
  '--no-default-features',
  '--features',
  'test-fixtures,benchmark-fixtures',
  '--lib',
  '--',
  '--include-ignored',
  ...process.argv.slice(2),
]);
