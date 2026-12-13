import { type Sector } from '../../client/simulation/sector-generation';
import { projectSectorPositions } from '../../client/ui/sector-positions';

type SectorLink = {
  id: string;
  sectors: [string, string];
  sites: [number, number];
  rotation: number;
};

export type SectorMapData = {
  sectors: Sector[];
  links: SectorLink[];
  wormholeLinks: SectorLink[];
  enabled: string[];
  cells: [string, Cell][];
};

type Cell = [number, number];

export const projectSectorMap = ({
  worldSeed,
  map: { cells, sectors, ...map },
}: {
  worldSeed: number;
  map: SectorMapData;
}) => {
  const positions = projectSectorPositions({
    worldSeed,
    cells,
    links: [...map.links, ...map.wormholeLinks].map(({ sectors }) => sectors),
  });

  return {
    ...map,
    sectors: sectors.map((sector) => ({
      ...sector,
      mapPosition: positions.get(sector.id)!,
    })),
  };
};

export type SectorMap = ReturnType<typeof projectSectorMap>;
