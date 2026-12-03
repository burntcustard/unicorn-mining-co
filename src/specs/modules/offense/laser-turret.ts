import { renderingLayers } from '../../rendering-layers';
import { colors } from '../../colors';
import { laserBeam } from '../../effects/laser-beam';
import type { ModuleSpec } from '../types';
import { laser } from './laser';

// Seat the stock optic deeper in the bearing.
const opticInset = 6;

const counterweightOptic = laser.model.map((part) => ({
  ...part,
  // Bring the back edge of the narrow center slot one unit forward.
  points: part.points.map(([x, y]) => [(x === 9 ? 10 : x) - opticInset, y]),
  exposedFromX: 2.5,
  deployment: { offsetX: -10 },
}));

export const laserTurret = {
  icon: './laser.svg',
  description: 'Focus a continuous beam onto your target.',
  behavior: 'beam',
  mass: 100,
  name: 'Beam Laser Turret',
  turret: true,
  turretTurnRate: 3,
  health: 0,
  healthActivated: 40,
  power: 0.3,
  powerActivated: 1.8,
  powerFiring: 3.5,
  price: 875,
  zIndex: renderingLayers.modulesAboveShipHull,
  shades: colors.violet,
  activationDuration: 500,
  retractionDistance: 16,
  damage: 0.2,
  barrelLength: laser.barrelLength - opticInset,
  reach: 700,
  beamEffect: laserBeam,
  model: [
    {
      turretBase: true,
      radius: 8.4,
      hullPaint: true,
    },
    // The moving housing covers the optic up to its front edge.
    ...counterweightOptic.slice(0, -1),
    {
      outline: false,
      color: colors.gray[0],
      deployment: { offsetX: 2.5 },
      points: [
        [-7.5, -3],
        [-6, -4.5],
        [1, -4.5],
        [2.5, -3],
        [2.5, 3],
        [1, 4.5],
        [-6, 4.5],
        [-7.5, 3],
      ],
    },
    {
      outline: false,
      color: colors.gray[2],
      deployment: { offsetX: 2.5 },
      points: [
        [-5.5, -2.5],
        [0.5, -2.5],
        [0.5, 2.5],
        [-5.5, 2.5],
      ],
    },
    // The native beam renderer draws the last segment over the beam.
    ...counterweightOptic.slice(-1),
  ],
} satisfies ModuleSpec;
