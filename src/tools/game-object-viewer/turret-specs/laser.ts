import { colors } from '../../../specs/colors';
import { laser } from '../../../specs/modules/offense/laser';
import { laserTurret } from '../../../specs/modules/offense/laser-turret';
import type { TurretExamplePart, TurretExampleSpec } from './types';

const bearing: TurretExamplePart = {
  turretBase: true,
  radius: 6.5,
  outline: true,
  color: colors.purple[1],
  lineWidth: 0.55,
  lines: [],
};

function beamLaser({
  name,
  description,
  housing,
  lensDeployment,
}: {
  name: string;
  description: string;
  housing: TurretExamplePart[];
  lensDeployment: NonNullable<TurretExamplePart['deployment']>;
}): Extract<TurretExampleSpec, { behavior: 'beam' }> {
  return {
    ...laserTurret,
    barrelLength: laser.barrelLength,
    name: `Beam Laser Turret — ${name}`,
    description,
    model: [
      bearing,
      ...housing,
      // Keep the factory optic stack in order so the beam stays visible through
      // its opening, with the gold muzzle cap drawn last.
      ...laser.model.map((part) => ({ ...part, deployment: lensDeployment })),
    ],
  };
}

const crossSlide = beamLaser({
  name: 'Cross Slide',
  description:
    'Two armored cheeks slide sideways and leave a channel for the optic.',
  lensDeployment: { scaleX: 0.29, offsetX: -0.8, start: 0.32 },
  housing: [
    {
      outline: false,
      color: colors.gray[0],
      deployment: {},
      points: [
        [-6, -3],
        [-3.6, -5.3],
        [2.4, -4.8],
        [5.3, -2.6],
        [5.3, 2.6],
        [2.4, 4.8],
        [-3.6, 5.3],
        [-6, 3],
      ],
    },
    ...[-1, 1].flatMap((side) => {
      const deployment = {
        scaleX: 0.76,
        offsetX: -0.6,
        offsetY: side * -2.3,
        end: 0.58,
      };

      return [
        {
          outline: false,
          color: colors.gray[1],
          deployment,
          points: [
            [-4.7, side * 3.8],
            [-2.5, side * 6.3],
            [2.5, side * 6.3],
            [7.6, side * 4.6],
            [7.6, side * 3.1],
            [-2.6, side * 3.1],
          ],
        },
        {
          outline: false,
          color: colors.yellow[2],
          deployment,
          points: [
            [-2.5, side * 5.1],
            [2.2, side * 5.1],
            [5.6, side * 4],
            [-1.8, side * 4],
          ],
        },
      ];
    }),
  ],
});

const relayRails = beamLaser({
  name: 'Relay Rails',
  description:
    'Two pairs of guide shoes extend in sequence ahead of the optic.',
  lensDeployment: { scaleX: 0.28, offsetX: -0.3, start: 0.43 },
  housing: [
    {
      outline: false,
      color: colors.gray[0],
      deployment: {},
      points: [
        [-6.2, 0],
        [-3.2, -5.4],
        [1.1, -6.1],
        [5.5, -3.7],
        [5.5, 3.7],
        [1.1, 6.1],
        [-3.2, 5.4],
      ],
    },
    ...[-1, 1].flatMap((side) => [
      {
        outline: false,
        color: colors.gray[1],
        deployment: { scaleX: 0.38, offsetX: -0.2, end: 0.55 },
        points: [
          [-3.2, side * 3.35],
          [4.7, side * 3.35],
          [7.1, side * 4.35],
          [4.2, side * 5.5],
          [-2.5, side * 5.5],
        ],
      },
      {
        outline: false,
        color: colors.gray[0],
        deployment: { scaleX: 0.37, offsetX: -2.25, start: 0.16, end: 0.64 },
        points: [
          [2.5, side * 2.9],
          [11.6, side * 2.9],
          [13.7, side * 3.6],
          [11.1, side * 4.75],
          [3, side * 4.75],
        ],
      },
      {
        outline: false,
        color: colors.yellow[2],
        deployment: { scaleX: 0.37, offsetX: -2.25, start: 0.16, end: 0.64 },
        points: [
          [7.7, side * 3.3],
          [11.35, side * 3.3],
          [12.4, side * 3.65],
          [10.87, side * 4.23],
          [8.15, side * 4.23],
        ],
      },
      {
        outline: false,
        color: colors.yellow[2],
        deployment: {},
        points: [
          [-4.45, side * 2.48],
          [-3.1, side * 4.65],
          [-1.25, side * 4.95],
          [-2.6, side * 2.48],
        ],
      },
    ]),
  ],
});

export const laserExamples = [
  { id: 'laser-cross-slide', spec: crossSlide },
  {
    id: 'laser-counterweight',
    spec: {
      ...laserTurret,
      name: 'Beam Laser Turret — Counterweight',
      description:
        'The gray housing slides forward to center over the bearing as the gold muzzle cap seats against its front.',
    },
  },
  { id: 'laser-relay-rails', spec: relayRails },
];
