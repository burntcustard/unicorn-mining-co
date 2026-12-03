import { colors } from '../../../specs/colors';
import { plasmaAccelerator } from '../../../specs/modules/offense/plasma-accelerator';
import {
  plasmaAcceleratorTurret,
  plasmaTurretBarrel,
} from '../../../specs/modules/offense/plasma-accelerator-turret';
import type { TurretExamplePart, TurretExampleSpec } from './types';

type Deployment = NonNullable<TurretExamplePart['deployment']>;

const bearing = { turretBase: true, radius: 8.4, hullPaint: true } as const;
const [backing, casing] = plasmaAccelerator.model;

const [, ...stationaryChargeBank] = plasmaTurretBarrel({
  offsetX: -4.25,
  deployment: {},
});

const pairedParts = (
  part: TurretExamplePart & { points: number[][]; deployment: Deployment },
): TurretExamplePart[] =>
  [-1, 1].map((side) => ({
    ...part,
    points: part.points.map(([x, y]) => [x, y * side]),
    deployment: {
      ...part.deployment,
      offsetY: (part.deployment.offsetY ?? 0) * side,
      hinge: part.deployment.hinge && {
        x: part.deployment.hinge.x,
        y: part.deployment.hinge.y * side,
        angle: part.deployment.hinge.angle * side,
      },
    },
  }));

export const plasmaExamples: { id: string; spec: TurretExampleSpec }[] = [
  {
    id: 'plasma-coil-carriage',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Pocket Doors',
      description:
        'The two shutters slide sideways beneath the deck pockets. The rectangular barrel draws forward between them.',
      barrelLength: 17,
      model: [
        bearing,
        {
          outline: false,
          color: colors.violet[1],
          deployment: {},
          points: [
            [-6, -2.5],
            [-4.5, -4],
            [3, -4],
            [3, 4],
            [-4.5, 4],
            [-6, 2.5],
          ],
        },
        ...plasmaTurretBarrel({
          offsetX: -1,
          deployment: { offsetX: -13, start: 0.42 },
          exposedFromX: -2,
        }),
        ...pairedParts({
          outline: false,
          color: colors.violet[1],
          deployment: { offsetY: -3.75, end: 0.48 },
          points: [
            [-5.5, 3.5],
            [4.75, 3.5],
            [4.75, 7.5],
            [-5.5, 7.5],
          ],
        }),
        ...pairedParts({
          outline: false,
          color: casing.color,
          deployment: { offsetY: -3.75, end: 0.48 },
          points: [
            [-5.5, 4.5],
            [4.75, 4.5],
            [4.75, 7.5],
            [-5.5, 7.5],
          ],
        }),
        {
          // Both pocket lips are part of this single three-sided frame.
          hullPaint: true,
          lineWidth: 2,
          deployment: {},
          points: [
            [6, -4.25],
            [-4.5, -4.25],
            [-4.5, 4.25],
            [6, 4.25],
            [6, 6.5],
            [4, 8.5],
            [-5.25, 8.5],
            [-7.5, 6.25],
            [-7.5, -6.25],
            [-5.25, -8.5],
            [4, -8.5],
            [6, -6.5],
          ],
        },
      ],
    },
  },
  {
    id: 'plasma-mount-a',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Split Drum',
      description:
        'Two halves of the drum open over a common breech. The barrel slides forward between their flat faces.',
    },
  },
  {
    id: 'plasma-mount-b',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Drawbar',
      description:
        'The barrel draws a central stem out of its rear mounting block as the two deck doors clear its path.',
      barrelLength: 19.5,
      model: [
        bearing,
        {
          outline: false,
          color: colors.violet[1],
          deployment: { offsetX: -16, start: 0.4 },
          exposedFromX: -5.5,
          points: [
            [-8, -1.75],
            [4, -1.75],
            [4, 1.75],
            [-8, 1.75],
          ],
        },
        ...plasmaTurretBarrel({
          offsetX: 1.5,
          deployment: { offsetX: -16, start: 0.4 },
          exposedFromX: -5.5,
        }),
        {
          outline: false,
          color: casing.color,
          deployment: {},
          points: [
            [-9, -2.75],
            [-7.5, -4.25],
            [-4, -4.25],
            [-4, 4.25],
            [-7.5, 4.25],
            [-9, 2.75],
          ],
        },
        ...pairedParts({
          hullPaint: true,
          lineWidth: 1.75,
          deployment: { offsetY: -4, end: 0.55 },
          points: [
            [-4, 4],
            [5, 4],
            [5, 5.5],
            [3, 7.5],
            [-3, 7.5],
            [-4, 6.5],
          ],
        }),
      ],
    },
  },
  {
    id: 'plasma-mount-c',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Axle Bed',
      description:
        'The charge bank stays fixed across a rear axle. Two shutters slide under its bar as the square muzzle extends.',
      barrelLength: 17.5,
      model: [
        bearing,
        {
          ...backing,
          color: casing.color,
          rechargeColor: casing.color,
          glow: { ...backing.glow, offset: [6, 0] },
          deployment: { offsetX: -10, start: 0.38 },
          points: [
            [5.5, -3],
            [17.5, -3],
            [17.5, 3],
            [5.5, 3],
          ],
        },
        {
          outline: false,
          color: casing.color,
          deployment: {},
          points: [
            [-8.5, -2.5],
            [-6.75, -4.25],
            [-4, -4.25],
            [-2.75, -3],
            [7.75, -3],
            [7.75, 3],
            [-2.75, 3],
            [-4, 4.25],
            [-6.75, 4.25],
            [-8.5, 2.5],
          ],
        },
        ...stationaryChargeBank,
        ...pairedParts({
          color: colors.violet[1],
          lineWidth: 1.5,
          exposedFromX: -4.75,
          deployment: { offsetX: 13, offsetY: -2, end: 0.55 },
          points: [
            [-18, 2],
            [-5, 2],
            [-5, 4],
            [-6.5, 5.5],
            [-16.75, 5.5],
            [-18, 4.25],
          ],
        }),
        {
          hullPaint: true,
          lineWidth: 1.75,
          deployment: {},
          points: [
            [-8, -5.75],
            [-6.5, -7.25],
            [-5, -7.25],
            [-4.5, -6.75],
            [-4.5, 6.75],
            [-5, 7.25],
            [-6.5, 7.25],
            [-8, 5.75],
          ],
        },
      ],
    },
  },
  {
    id: 'plasma-coil-sled',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Hinged Saddle',
      barrelLength: plasmaAccelerator.barrelLength,
      description:
        'Two short doors swing a quarter turn on fixed pins, leaving a transverse saddle behind the deployed barrel.',
      model: [
        { turretBase: true, radius: 8.4, color: colors.violet[1] },
        {
          outline: false,
          color: colors.violet[0],
          deployment: {},
          points: [
            [-6, -2.5],
            [-4.5, -4],
            [2, -4],
            [3, -3],
            [3, 3],
            [2, 4],
            [-4.5, 4],
            [-6, 2.5],
          ],
        },
        ...plasmaTurretBarrel({
          offsetX: 0,
          deployment: { offsetX: -14.75, start: 0.39 },
          exposedFromX: -1,
        }),
        ...pairedParts({
          outline: false,
          color: colors.violet[0],
          deployment: {
            hinge: { x: -2.5, y: 2.5, angle: -Math.PI / 2 },
            end: 0.62,
          },
          points: [
            [0.25, 0.25],
            [0.25, 7.75],
            [-1.25, 9.25],
            [-3.5, 9.25],
            [-5, 7.75],
            [-5, 0.25],
          ],
        }),
        ...pairedParts({
          outline: false,
          color: casing.color,
          deployment: {
            hinge: { x: -2.5, y: 2.5, angle: -Math.PI / 2 },
            end: 0.62,
          },
          points: [
            [-1.25, 0.25],
            [-1.25, 9.25],
            [-3.5, 9.25],
            [-5, 7.75],
            [-5, 0.25],
          ],
        }),
      ],
    },
  },
  {
    id: 'plasma-traveling-collar',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Traveling Collar',
      description:
        'The split collar opens and travels forward with the gun, settling on the two shoulders of the accelerator.',
      barrelLength: 16,
      model: [
        bearing,
        {
          outline: false,
          color: colors.violet[1],
          deployment: {},
          points: [
            [-6, -2.25],
            [-4.5, -3.75],
            [2, -3.75],
            [3.5, -2.25],
            [3.5, 2.25],
            [2, 3.75],
            [-4.5, 3.75],
            [-6, 2.25],
          ],
        },
        ...plasmaTurretBarrel({
          offsetX: -2,
          deployment: { offsetX: -14, start: 0.22 },
          exposedFromX: -2,
        }),
        ...pairedParts({
          lineWidth: 1.75,
          color: colors.violet[1],
          deployment: { offsetX: -5.5, offsetY: -2.9, end: 0.78 },
          points: [
            [-1, 2.75],
            [9.5, 2.75],
            [10.5, 3.75],
            [8.5, 6.25],
            [0.5, 6.25],
            [-1, 4.25],
          ],
        }),
      ],
    },
  },
  {
    id: 'plasma-split-collar',
    spec: {
      ...plasmaAcceleratorTurret,
      name: 'Plasma Accelerator Turret — Shutter Mount',
      barrelLength: plasmaAccelerator.barrelLength,
      description:
        'Two armored shutters part over the center of the bearing, then the rectangular accelerator advances through the opening.',
      model: [
        bearing,
        {
          outline: false,
          color: colors.violet[1],
          deployment: {},
          points: [
            [-5.5, -2.5],
            [-4, -4],
            [1, -4],
            [3, -2.5],
            [3, 2.5],
            [1, 4],
            [-4, 4],
            [-5.5, 2.5],
          ],
        },
        ...plasmaTurretBarrel({
          offsetX: 0,
          deployment: { offsetX: -11.75, start: 0.34 },
          exposedFromX: -3,
        }),
        ...pairedParts({
          outline: false,
          color: colors.violet[1],
          deployment: { offsetX: 2.5, offsetY: -2.9, end: 0.55 },
          points: [
            [-8, 2.75],
            [5, 2.75],
            [2, 6.75],
            [-5.5, 6.75],
            [-8, 4.5],
          ],
        }),
        ...pairedParts({
          outline: false,
          color: casing.color,
          deployment: { offsetX: 2.5, offsetY: -2.9, end: 0.55 },
          points: [
            [-7, 4.5],
            [3.75, 4.5],
            [2, 6.75],
            [-5.5, 6.75],
            [-7, 5.25],
          ],
        }),
      ],
    },
  },
];
