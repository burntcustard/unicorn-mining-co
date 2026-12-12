import assert from 'node:assert/strict';
import { type GalacticMap } from '../../src/client/protocol/network';
import {
  portalForRoute,
  sectorRoutes,
} from '../../src/client/ui/sector-map-route';

const map: GalacticMap = {
  sectors: Array.from({ length: 6 }, (_, index) => ({
    id: String(index),
    name: `Sector ${index}`,
    cell: [index, 0],
  })),
  links: [
    [0, 1],
    [1, 2],
    [2, 3],
    [0, 4],
    [4, 3],
  ],
  wormholeLinks: [],
  currentSector: 0,
  enabledCount: 6,
};

const routes = sectorRoutes({ map });

assert.deepEqual(routes.get(3), [
  [3, 4],
  [4, 3],
]);
assert(!routes.has(5));
assert(!routes.has(8));
assert.deepEqual(routes.get(0), []);
assert.equal(sectorRoutes({ map, currentSector: 8 }).size, 0);

const discovered: GalacticMap = {
  ...map,
  wormholeLinks: [
    [3, 0],
    [2, 5],
  ],
};

const fromStart = sectorRoutes({ map: discovered });
const fromSector3 = sectorRoutes({ map: discovered, currentSector: 3 });

assert.deepEqual(
  fromStart.get(2),
  [
    [0, 1],
    [1, 2],
  ],
  'the first route in link order wins a tie with a wormhole route',
);
assert.deepEqual(
  fromStart.get(3),
  [[5, 3]],
  'a discovered wormhole can shorten the route in either direction',
);
assert.deepEqual(
  fromSector3.get(0),
  [[5, 0]],
  'an updated current sector can route over the painted map',
);
assert.deepEqual(
  fromSector3.get(5),
  [
    [2, 2],
    [6, 5],
  ],
  'each jump identifies its combined link index and the sector reached next',
);
assert.deepEqual(
  sectorRoutes({ map: discovered, currentSector: 5 }).get(3),
  [
    [6, 2],
    [2, 3],
  ],
  'traveling the opposite way reverses the edge order and flips each endpoint',
);

const gate = portalForRoute({ map: discovered, route: fromSector3.get(5)! });

const wormhole = portalForRoute({
  map: discovered,
  route: sectorRoutes({ map: discovered, currentSector: 2 }).get(5)!,
});

assert(gate && wormhole);
assert(gate({ kind: 'jumpGate', definitionId: '2' }));
assert(!gate({ kind: 'jumpGate', definitionId: '5' }));
assert(!gate({ kind: 'wormhole', definitionId: '2' }));
assert(wormhole({ kind: 'wormhole', definitionId: '5' }));
assert(!wormhole({ kind: 'wormhole', definitionId: '' }));
assert.equal(portalForRoute({ map, route: routes.get(0)! }), undefined);
