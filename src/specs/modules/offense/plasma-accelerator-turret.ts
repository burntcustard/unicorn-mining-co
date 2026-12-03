import { renderingLayers } from '../../rendering-layers';
import { colors } from '../../colors';
import { plasmaExplosion } from '../../effects/plasma-explosion';
import { plasmaMuzzleFlash } from '../../effects/plasma-muzzle-flash';
import type { ModuleSpec } from '../types';
import { plasmaAccelerator } from './plasma-accelerator';

const [backing, casing, ...cells] = plasmaAccelerator.model;

const barrel = [
  { ...backing, color: casing.color, rechargeColor: casing.color },
  {
    ...casing,
    color: backing.color,
    // The fixed casing's angled shoulder closes the window at the muzzle end.
    points: [
      [0, -1.75],
      [10.5, -1.75],
      [12, 0],
      [10.5, 1.75],
      [0, 1.75],
    ],
  },
  ...cells.map((cell) => ({
    ...cell,
    rechargeColor: colors.violet[1],
    points: cell.points.map(([x, y]) => [x, y < 2.25 ? -1 : 1]),
  })),
];

export const plasmaTurretBarrel = ({
  offsetX,
  deployment,
  exposedFromX,
}: {
  offsetX: number;
  deployment: NonNullable<ModuleSpec['model'][number]['deployment']>;
  exposedFromX?: number;
}) =>
  barrel.map((part) => ({
    ...part,
    deployment,
    exposedFromX,
    points: part.points.map(([x, y]) => [x + offsetX, y]),
  }));

export const plasmaAcceleratorTurret = {
  icon: './plasma-accelerator.svg',
  description: 'Launch a charged plasma projectile.',
  behavior: 'weapon',
  mass: 100,
  name: 'Plasma Accelerator Turret',
  turret: true,
  turretTurnRate: 3,
  health: 0,
  healthActivated: 20,
  power: 0.3,
  powerActivated: 0.5,
  powerCharging: 4,
  price: 1000,
  zIndex: renderingLayers.modulesAboveShipHull,
  shades: colors.violet,
  activationDuration: 700,
  chargeDuration: 3000,
  retractionDistance: 17,
  damage: 15,
  fireInterval: 3000,
  muzzleFlash: plasmaMuzzleFlash,
  recoil: 35,
  projectile: {
    speed: 600,
    lifetime: 1800,
    radius: 2.5,
    color: colors.violet[2],
    explosion: {
      radius: 32,
      impulse: 2000,
      maxSpeed: 32,
      damage: 10,
      effect: plasmaExplosion,
    },
    glow: {
      color: colors.violet[2],
      alpha: 0.3,
      radius: 20,
    },
  },
  barrelLength: 17,
  model: [
    {
      turretBase: true,
      radius: 8.4,
      hullPaint: true,
    },
    {
      outline: false,
      color: colors.violet[1],
      deployment: {},
      points: [
        [-6.75, -2],
        [-4, -4.5],
        [-2.5, -4.5],
        [-1, -3.5],
        [4, -3.5],
        [4, 3.5],
        [-1, 3.5],
        [-2.5, 4.5],
        [-4, 4.5],
        [-6.75, 2],
      ],
    },
    ...plasmaTurretBarrel({
      offsetX: -1,
      deployment: { offsetX: -13.25, start: 0.38 },
      exposedFromX: -4,
    }),
    ...[-1, 1].map((side) => ({
      color: colors.violet[1],
      lineWidth: 1.75,
      deployment: { offsetY: -3.1 * side, end: 0.52 },
      points: [
        [-6.5, 3],
        [6.5, 3],
        [6.5, 4.75],
        [3.5, 7.5],
        [-3.5, 7.5],
        [-6.5, 4.75],
      ].map(([x, y]) => [x, y * side]),
    })),
  ],
} satisfies ModuleSpec;
