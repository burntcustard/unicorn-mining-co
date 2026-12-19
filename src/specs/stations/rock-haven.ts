import { bayRecess, dockingBay, stationDefaults } from './docking-bay';
import type { StationSpec } from './types';

// A single dark, white-edged rock like the mineable asteroids. Its three
// solid sections leave a straight tunnel under the rock to the dock.
const upper = [
  [-98, -97],
  [-195, -164],
  [-52, -268],
  [131, -241],
  [239, -97],
];
const lower = [
  [239, 97],
  [178, 195],
  [-6, 256],
  [-201, 158],
  [-98, 97],
];
const rear = [
  [-195, -164],
  [-98, -97],
  [-98, 97],
  [-201, 158],
  [-266, -39],
];

const bay = 220;
const { edge, cut, notch, back } = bayRecess(bay);

// A few broad rock faces meet the cut around the bay.
const ridge = [-70, -120];
const top = [72, -52];
const bottom = [94, 66];

export const rockHaven = {
  ...stationDefaults,
  name: 'Rock Haven',
  dockingBays: [0],
  bayBack: bay,
  hullSegments: [
    {
      disablePhysics: true,
      dockSegment: true,
      points: [
        [-98, -97],
        [126, -97],
        [126, 97],
        [-98, 97],
      ],
    },
    {
      color: '#222',
      points: [
        ...upper.slice(1),
        [notch, -edge],
        [back, -cut],
        [back, cut],
        [notch, edge],
        ...lower.slice(0, -1),
        rear[4],
      ],
      collisionParts: [upper, lower, rear],
    },
    {
      disablePhysics: true,
      // Leave the rock's white edge exposed behind the pad.
      unclosed: true,
      fillAlpha: 0,
      shades: ['#111', '#292929', '#555', '#222', '#bbc'],
      points: [[back, cut], bottom, top, [back, -cut]],
      lines: [
        [upper[2], ridge, top, upper[3]],
        [rear[4], ridge],
        [lower[3], bottom, lower[1]],
      ],
    },
    ...dockingBay({ back: bay, angle: 0 }),
  ],
} satisfies StationSpec;
