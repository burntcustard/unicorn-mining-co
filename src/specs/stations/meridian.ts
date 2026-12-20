import { createPolygon, rotatePoints } from '../geometry';
import { colors } from '../colors';
import {
  bayInset,
  bayRecess,
  dockingBay,
  stationDefaults,
} from './docking-bay';
import type { StationSpec } from './types';

const mirror = (side: number[][]) => [
  ...side,
  ...side.map(([x, y]) => [x, -y]).reverse(),
];

export const createMeridian = ({
  sideCount,
  baySides,
  radius,
}: {
  sideCount: number;
  baySides: number[];
  radius: number;
}): StationSpec => {
  // Give every hangar the same width. Split the remaining arc among
  // narrower pods so the approaches stay clear on the larger rings.
  const bayAngle = 2 * Math.atan(114 / (radius - 30));
  const podAngle =
    (2 * Math.PI - baySides.length * bayAngle) / (sideCount - baySides.length);
  // Leave extra clearance beside the hangars on the tighter six-sided ring.
  const podWidth =
    sideCount === 6 ? 80 : (radius - 24) * Math.tan(podAngle / 2) - 7;
  let start = -bayAngle / 2;

  const pods = Array.from({ length: sideCount }, (_, index) => {
    const bay = baySides.includes(index);
    const arc = bay ? bayAngle : podAngle;
    const angle = start + arc / 2;
    const reach = !bay && sideCount === 6 ? 41 : 26;

    start += arc;
    return { bay, angle, end: start, reach };
  });

  const dockingBays = pods.filter(({ bay }) => bay).map(({ angle }) => angle);

  // Center each spoke on a hub point, halfway along the faces on either side.
  const hub = createPolygon({ pointCount: 12, radius: 86 });
  const hubX = (hub[0][0] + hub[1][0]) / 2;
  const hubY = hub[1][1] / 2;
  const inner = radius - 54;
  const shoulder = 34;
  const armWidth = (x: number) =>
    hubY + ((x - hubX) * (shoulder - hubY)) / (inner - hubX);

  // Extend the taper under the hub and roof so its bounds cover the trigger.
  const arm = mirror([
    [40, -armWidth(40)],
    [radius - 32, -armWidth(radius - 32)],
  ]);
  const trigger = mirror([
    [48, -26],
    [radius - 40, -46],
  ]);

  // The hangar roof wraps around the bay but stays above the flight path.
  const bayBack = radius + 51;
  const face = bayBack + bayInset;
  const { edge, cut, notch, back } = bayRecess(bayBack);
  const side = [
    [inner, -88],
    [radius - 34, -108],
    [face - 16, -128],
    [face, -112],
    [face, -edge],
    [notch, -edge],
    [back, -cut],
  ];
  const hangar = mirror(side);
  // Split each wall at the recessed corner. The roof between them is open.
  const walls = [
    [side[0], side[1], side[2], side[5], side[6]],
    side.slice(2, 6),
  ].flatMap((wall) => [wall, wall.map(([x, y]) => [x, -y]).reverse()]);

  // Continue the spoke edges across the roof to the corners of the recess.
  const flare = shoulder + 8;
  const crossbar = [
    side[1],
    [radius, -flare],
    [radius, flare],
    hangar[hangar.length - 2],
  ];
  const dividers = [-1, 1].map((sign) => [
    [inner, sign * shoulder],
    [radius, sign * flare],
    [back, sign * cut],
  ]);

  // Keep each bridge near the middle of the pod's flat side.
  const podRadius = radius + (sideCount === 6 ? 19.5 : 21);
  const podCenter = Math.sqrt(podRadius ** 2 - podWidth ** 2) + 6;
  const panelWidth = podWidth * 0.6 - 5;
  // Taper the inner edges about halfway towards a radial wedge.
  const taper = (span: number, outer: number) =>
    1 - (0.48 * span) / (podCenter + outer);
  const smallPod = mirror([
    [podCenter - 51, -panelWidth * taper(102, 51)],
    [podCenter - 35, -podWidth * taper(66, 31)],
    [podCenter + 31, -podWidth],
    [podCenter + 51, -panelWidth],
  ]);
  const seam = [smallPod[0], smallPod[3]];
  const oppositeSeam = [smallPod[7], smallPod[4]];

  return {
    ...stationDefaults,
    name: `Meridian-${sideCount}`,
    dockingBays,
    bayBack,
    // Start under the connecting arm, the same distance from each rim.
    launchOffset: radius - 150,
    hullSegments: [
      ...pods.map(({ end, reach }, index) => {
        // Extend only the pod end of a bridge beside a narrower pod.
        const nextReach = pods[(index + 1) % sideCount].reach;

        return {
          shades: colors.gray,
          points: rotatePoints(
            [
              [radius + 10, -reach],
              [radius + 34, -reach],
              [radius + 34, nextReach],
              [radius + 10, nextReach],
            ],
            end,
          ),
        };
      }),
      ...dockingBays.map((angle) => ({
        disablePhysics: true,
        dockSegment: true,
        collisionParts: [rotatePoints(trigger, angle)],
        points: rotatePoints(arm, angle),
      })),
      {
        disablePhysics: true,
        points: hub,
      },
      ...pods.flatMap(({ angle, bay }) => [
        {
          collisionParts: bay
            ? walls.map((wall) => rotatePoints(wall, angle))
            : undefined,
          points: rotatePoints(bay ? hangar : smallPod, angle),
        },
        {
          disablePhysics: true,
          fillAlpha: 0,
          unclosed: true,
          points: rotatePoints(bay ? crossbar : seam, angle),
          lines: (bay ? dividers : [oppositeSeam]).map((line) =>
            rotatePoints(line, angle),
          ),
        },
      ]),
      ...dockingBays.flatMap((angle) => dockingBay({ back: bayBack, angle })),
    ],
  };
};

export const meridian6 = createMeridian({
  sideCount: 6,
  baySides: [0, 2, 4],
  radius: 208,
});

export const meridian8 = createMeridian({
  sideCount: 8,
  baySides: [0, 2, 4, 6],
  radius: 230,
});

export const meridian10 = createMeridian({
  sideCount: 10,
  baySides: [0, 5],
  radius: 261,
});

export const meridian12 = createMeridian({
  sideCount: 12,
  baySides: [0, 3, 6, 9],
  radius: 292,
});
