import {
  bayInset,
  bayRecess,
  dockingBay,
  stationDefaults,
} from './docking-bay';
import { rotatePoints } from '../geometry';
import type { StationSpec } from './types';

type ShapeOutline = number[][];

export const createCorral = ({
  sideCount,
  baySides,
}: {
  sideCount: number;
  baySides: number[];
}) => {
  const face = 250;
  const corner = face * Math.tan(Math.PI / sideCount);
  const inner = 138;
  const innerCorner = inner * Math.tan(Math.PI / sideCount);
  const bay = face - bayInset;
  const { back, front, edge, cut, notch } = bayRecess(bay);
  const chamfer = notch - back;
  const side = [
    [
      [face, -corner],
      [face, -edge],
      [notch, -edge],
      [back, -cut],
      [inner, -innerCorner],
    ],
    [
      [face, corner],
      [inner, innerCorner],
      [back, cut],
      [notch, edge],
      [face, edge],
    ],
    [
      [inner, -innerCorner],
      [back, -cut],
      [back, cut],
      [inner, innerCorner],
    ],
  ];
  const angles = Array.from(
    { length: sideCount },
    (_, index) => (index * Math.PI * 2) / sideCount,
  );
  const core = angles.flatMap((angle) =>
    rotatePoints([[inner, -innerCorner]], angle),
  ) as ShapeOutline;
  const panel = [
    [back, -cut],
    [notch, -edge],
    [front - chamfer, -edge],
    [front, -cut],
    [front, cut],
    [front - chamfer, edge],
    [notch, edge],
    [back, cut],
  ];

  const stationSides = angles.flatMap((angle, sideIndex) =>
    side.map((shapeOutline, piece) => ({
      opening: baySides.includes(sideIndex) && piece === 2,
      shapeOutline: rotatePoints(shapeOutline, angle) as ShapeOutline,
    })),
  );

  const stationPanels = angles
    .filter((_, index) => !baySides.includes(index))
    .map((angle) => rotatePoints(panel, angle) as ShapeOutline);

  const dockingBays = baySides.map((index) => angles[index]);

  return {
    ...stationDefaults,
    name: `Corral-${sideCount}`,
    dockingBays,
    bayBack: bay,
    hullSegments: [
      ...stationSides.map(({ opening, shapeOutline }) => ({
        disablePhysics: opening,
        points: shapeOutline,
      })),
      { disablePhysics: true, dockSegment: true, points: core },
      ...stationPanels.map((points) => ({ points })),
      ...dockingBays.flatMap((angle) => dockingBay({ back: bay, angle })),
    ],
  } satisfies StationSpec;
};
