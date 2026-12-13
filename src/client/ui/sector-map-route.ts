import { type GalacticMap, type MapMarker } from '../protocol/network';

export type Route = [link: number, sector: number][];

export const sectorRoutes = ({
  map,
  currentSector = map.currentSector,
}: {
  map: GalacticMap;
  currentSector?: number;
}) => {
  const routes = new Map<number, Route>();

  if (currentSector >= map.enabledCount || !map.sectors[currentSector]) {
    return routes;
  }

  const neighbors = map.sectors.map((): Route => []);

  [...map.links, ...map.wormholeLinks].forEach(([from, to], link) => {
    if (from >= map.enabledCount || to >= map.enabledCount) return;
    neighbors[from].push([link, to]);
    neighbors[to].push([link, from]);
  });

  // Map insertion order gives us a breadth-first queue.
  routes.set(currentSector, []);

  for (const [sector, route] of routes) {
    for (const jump of neighbors[sector]) {
      if (!routes.has(jump[1])) routes.set(jump[1], [...route, jump]);
    }
  }

  return routes;
};

export const portalForRoute = ({
  map,
  route,
}: {
  map: GalacticMap;
  route: Route;
}) => {
  if (!route.length) return;

  const [link, sector] = route[0];
  const kind = link < map.links.length ? 'jumpGate' : 'wormhole';
  const destination = map.sectors[sector].id;

  return (marker: Pick<MapMarker, 'kind' | 'definitionId'>) =>
    marker.kind === kind && marker.definitionId === destination;
};
