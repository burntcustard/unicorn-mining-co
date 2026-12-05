import assert from 'node:assert/strict';
import { type GalacticMap } from '../../src/client/protocol/network';
import { findSectorRoute } from '../../src/client/ui/sector-map-route';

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

assert.deepEqual(findSectorRoute({ map, destination: 3 }), [
  [3, 4],
  [4, 3],
]);
assert.deepEqual(findSectorRoute({ map, destination: 5 }), []);
assert.deepEqual(findSectorRoute({ map, destination: 8 }), []);
assert.deepEqual(findSectorRoute({ map, destination: 0 }), []);

const discovered: GalacticMap = {
  ...map,
  wormholeLinks: [
    [3, 0],
    [2, 5],
  ],
};

assert.deepEqual(
  findSectorRoute({ map: discovered, destination: 3 }),
  [[5, 3]],
  'a discovered wormhole can shorten the route in either direction',
);
assert.deepEqual(
  findSectorRoute({ map: discovered, currentSector: 3, destination: 0 }),
  [[5, 0]],
  'an updated current sector can route over the painted map',
);
assert.deepEqual(
  findSectorRoute({ map: discovered, currentSector: 3, destination: 5 }),
  [
    [2, 2],
    [6, 5],
  ],
  'each jump identifies its combined link index and the sector reached next',
);
assert.deepEqual(
  findSectorRoute({ map: discovered, currentSector: 5, destination: 3 }),
  [
    [6, 2],
    [2, 3],
  ],
  'traveling the opposite way reverses the edge order and flips each endpoint',
);
