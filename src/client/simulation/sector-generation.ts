import {
  sectorNames,
  sectorNameShuffleCount,
  sectorGeneration as spec,
} from '../../specs/sectors';
import * as Vec from '../utilities/vector';
import { createRandom } from '../utilities/seeded-random';
import { namedSeed } from '../utilities/seed-hash';
import { sinCos } from '../utilities/sin-cos';

export type SectorConnectionSite = {
  id: string;
  position: Vec.Value;
  arrival: Vec.Value;
  radius: number;
};

export type Sector = {
  id: string;
  name: string;
  seed: number;
  radiusX: number;
  radiusY: number;
  rotation: number;
  gateSites: SectorConnectionSite[];
  wormholeSites: SectorConnectionSite[];
};

const shuffledSectorNames = (worldSeed: number) => {
  const names: string[] = sectorNames.slice(0, sectorNameShuffleCount);
  // Match Rust's conversion of world seeds to u32.
  const seed = Math.min(Math.max(worldSeed, 0), 0xffffffff);
  const random = createRandom(
    namedSeed({ seed, name: 'galactic-sector-label' }),
  );

  // Sattolo's shuffle moves every name, including the starting sector's.
  for (let index = names.length - 1; index > 0; index--) {
    const swap = Math.floor(random.next() * index);

    [names[index], names[swap]] = [names[swap], names[index]];
  }

  return names;
};

export const sectorGeometry = ({
  worldSeed,
  name,
}: {
  worldSeed: number;
  name: string;
}): Sector => {
  const id = name.toLowerCase();
  const seed = namedSeed({ seed: worldSeed, name: id });
  const random = createRandom(seed);
  const size = random.next();
  const radiusX = Math.round(
    (spec.cruiseSpeed *
      60 *
      (spec.crossingMinutes + size * spec.crossingMinutesRange)) /
      2,
  );
  const radiusY = Math.round(
    radiusX * (spec.aspectRatio + random.next() * spec.aspectRatioRange),
  );
  const rotation = (Math.round(random.next() * 360) * Math.PI) / 180;

  return {
    id,
    name,
    seed,
    radiusX,
    radiusY,
    rotation,
    gateSites: [],
    wormholeSites: [],
  };
};

export const sectorGeometryFromDisplayName = ({
  worldSeed,
  name,
}: Parameters<typeof sectorGeometry>[0]) => {
  const index = shuffledSectorNames(worldSeed).indexOf(name);

  return {
    ...sectorGeometry({ worldSeed, name: sectorNames[index] ?? name }),
    name,
  };
};

export const sectorDensity = ({
  sector,
  position,
  kind,
}: {
  sector: Sector;
  position: Vec.Value;
  kind: number;
}) => {
  const falloff = spec.density[kind];
  const axis = sinCos({ sin: 0, cos: 0 }, sector.rotation);
  const x =
    (position.x * axis.cos + position.y * axis.sin) /
    (sector.radiusX * falloff.scale);
  const y =
    (-position.x * axis.sin + position.y * axis.cos) /
    (sector.radiusY * falloff.scale);
  const distance = x * x + y * y;
  const edge = falloff.cutoff ? 2 ** -(falloff.cutoff * falloff.cutoff) : 0;
  const density = Math.max(0, (2 ** -distance - edge) / (1 - edge));

  // Match probability thresholds despite tiny platform differences in exp2.
  return (
    Math.round(
      (falloff.floor + (falloff.peak - falloff.floor) * density) * 1e9,
    ) / 1e9
  );
};
