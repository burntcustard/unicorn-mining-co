import { type GalacticMap } from '../protocol/network';

export const findSectorRoute = ({
  map,
  destination,
  currentSector = map.currentSector,
}: {
  map: GalacticMap;
  destination: number;
  currentSector?: number;
}) => {
  const route: [linkIndex: number, sectorIndex: number][] = [];

  if (
    currentSector === destination ||
    !map.sectors[currentSector] ||
    !map.sectors[destination]
  ) {
    return route;
  }

  const neighbors = map.sectors.map(() => [] as [number, number][]);

  [...map.links, ...map.wormholeLinks].forEach(([from, to], link) => {
    neighbors[from].push([to, link]);
    neighbors[to].push([from, link]);
  });

  // Insertion order lets the predecessor map double as the breadth-first queue.
  const previous = new Map<number, [sector: number, link: number]>([
    [currentSector, [currentSector, -1]],
  ]);

  for (const sector of previous.keys()) {
    if (sector === destination) break;

    for (const [neighbor, link] of neighbors[sector]) {
      if (!previous.has(neighbor)) previous.set(neighbor, [sector, link]);
    }
  }

  let sector = destination;

  while (sector !== currentSector) {
    const step = previous.get(sector);

    if (!step) break;

    const [origin, link] = step;

    route.push([link, sector]);
    sector = origin;
  }

  return route.reverse();
};
