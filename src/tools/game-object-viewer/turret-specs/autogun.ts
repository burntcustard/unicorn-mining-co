import { colors } from '../../../specs/colors';
import { autogun } from '../../../specs/modules/offense/autogun';
import { autogunTurret } from '../../../specs/modules/offense/autogun-turret';
import type { TurretExampleSpec } from './types';

const barrelPack = (
  deployment: TurretExampleSpec['model'][number]['deployment'],
) => autogun.model.slice(0, 3).map((part) => ({ ...part, deployment }));

const lengthwise = {
  ...autogunTurret,
  name: 'Autogun Turret — Drum Cassette (Lengthwise)',
  description:
    'The front and back of the receiver slide apart before the barrels extend.',
};

const widthwise = {
  ...autogunTurret,
  name: 'Autogun Turret — Drum Cassette',
  description:
    'The receiver widens across the drum before the barrel pack telescopes forward.',
  model: autogunTurret.model.map((part) => {
    if (!('deployment' in part) || !('fold' in part.deployment)) return part;

    return {
      ...part,
      deployment: {
        ...part.deployment,
        fold: {
          axis: 'width' as const,
          scale: part.deployment.fold.scale ? 2 / 3 : 0,
        },
      },
    };
  }),
};

export const autogunExamples = [
  { id: 'autogun-drum', spec: widthwise },
  { id: 'autogun-drum-length', spec: lengthwise },
  {
    id: 'autogun-cradle',
    spec: {
      ...autogunTurret,
      name: 'Autogun Turret — Swing Cradle',
      barrelLength: autogun.barrelLength,
      ejectionOffsetX: 0,
      description: 'The two cheeks open while the barrel pack stays centered.',
      model: [
        {
          turretBase: true,
          radius: 6.5,
          color: colors.purple[1],
          lineWidth: 0.55,
        },
        ...barrelPack({ scaleX: 0.33, offsetX: 0.3, start: 0.36 }),
        {
          color: colors.purple[4],
          outline: false,
          deployment: { scaleX: 0.42, offsetX: 0.4, start: 0.2, end: 0.9 },
          points: [
            [2.15, -2.95],
            [8.7, -2.95],
            [10.2, -1.7],
            [10.2, 1.7],
            [8.7, 2.95],
            [2.15, 2.95],
          ],
        },
        {
          color: colors.violet[3],
          lineWidth: 0.55,
          deployment: {},
          points: [
            [-7.4, 0],
            [-4.8, -4.3],
            [0.5, -4.65],
            [3.4, -2.4],
            [3.4, 2.4],
            [0.5, 4.65],
            [-4.8, 4.3],
          ],
        },
        ...[-1, 1].map((side) => ({
          color: side < 0 ? colors.purple[4] : colors.purple[2],
          lineWidth: 0.55,
          deployment: {
            scaleX: 0.68,
            offsetX: -0.7,
            offsetY: -side * 2.8,
            end: 0.56,
          },
          points: [
            [-3.65, 4.1],
            [6.8, 3.85],
            [11.6, 4.55],
            [8, 7.45],
            [1.2, 8.5],
            [-2.8, 6.9],
          ].map(([x, y]) => [x, y * side]),
        })),
        {
          color: colors.violet[2],
          outline: false,
          deployment: {},
          points: [
            [-5.15, -1.35],
            [-3.85, -1.35],
            [-2.9, 0],
            [-3.85, 1.35],
            [-5.15, 1.35],
            [-4.2, 0],
          ],
        },
      ],
    },
  },
  {
    id: 'autogun-sleeve',
    spec: {
      ...autogunTurret,
      name: 'Autogun Turret — Stepped Sleeve',
      barrelLength: autogun.barrelLength,
      ejectionOffsetX: 0,
      description:
        'Two nested collars extend in sequence from a fixed housing.',
      model: [
        {
          turretBase: true,
          radius: 6.5,
          color: colors.purple[1],
          lineWidth: 0.55,
        },
        ...barrelPack({ scaleX: 0.32, offsetX: 0.45, start: 0.42 }),
        {
          color: colors.purple[2],
          lineWidth: 0.55,
          deployment: { scaleX: 0.34, offsetX: 1.2, start: 0.27, end: 0.92 },
          points: [
            [6.6, -2.6],
            [14.65, -2.6],
            [16.2, -1.8],
            [16.2, 1.8],
            [14.65, 2.6],
            [6.6, 2.6],
          ],
        },
        {
          color: colors.purple[4],
          lineWidth: 0.58,
          deployment: { scaleX: 0.55, offsetX: 0.8, end: 0.58 },
          points: [
            [3.55, -3.55],
            [10.25, -3.55],
            [12.3, -2.05],
            [12.3, 2.05],
            [10.25, 3.55],
            [3.55, 3.55],
          ],
        },
        {
          color: colors.violet[3],
          lineWidth: 0.64,
          deployment: {},
          points: [
            [-9.25, -3.7],
            [-5.8, -6.35],
            [1.2, -6.35],
            [7.15, -3.75],
            [7.15, 3.75],
            [1.2, 6.35],
            [-5.8, 6.35],
            [-9.25, 3.7],
          ],
        },
        {
          color: colors.purple[1],
          outline: false,
          deployment: {},
          points: [
            [-7.1, -2.35],
            [-4.3, -4.1],
            [0.65, -4.1],
            [5.45, -2.55],
            [3.75, -1.15],
            [-7.1, -1.15],
          ],
        },
        {
          color: colors.violet[2],
          outline: false,
          deployment: {},
          points: [
            [-4.55, 1.45],
            [4.95, 1.45],
            [3.25, 2.3],
            [-4.55, 2.3],
          ],
        },
      ],
    },
  },
] satisfies { id: string; spec: TurretExampleSpec }[];
