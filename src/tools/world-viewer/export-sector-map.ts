import { execFile } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { type SectorMapData } from './sector-map.ts';

const execute = promisify(execFile);
const cwd = fileURLToPath(new URL('../../../', import.meta.url));
const sourceArgs = [
  'run',
  '--quiet',
  '--locked',
  '--profile',
  'local-dev',
  '--manifest-path',
  'src/server/Cargo.toml',
  '--bin',
  'unicorn-mining-server',
  '--',
];

export const exportSectorMapJson = async ({
  worldSeed,
  fromSource = false,
}: {
  worldSeed: number;
  fromSource?: boolean;
}) => {
  const { stdout } = await execute(
    fromSource ? 'cargo' : './bin/server',
    [
      ...(fromSource ? sourceArgs : []),
      '--export-sector-map',
      String(worldSeed),
    ],
    { cwd },
  );

  return stdout;
};

export const exportSectorMap = async (
  options: Parameters<typeof exportSectorMapJson>[0],
): Promise<SectorMapData> => JSON.parse(await exportSectorMapJson(options));
