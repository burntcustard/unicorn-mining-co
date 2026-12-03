import { renderingLayers } from '../../rendering-layers';
import { colors } from '../../colors';
import { autogunExplosion } from '../../effects/autogun-explosion';
import { autogunMuzzleFlash } from '../../effects/autogun-muzzle-flash';
import { autogunAmmo } from '../../items';
import type { ModuleSpec } from '../types';
import { autogun } from './autogun';

const barrelShortening = 6;
const receiverX = -5.75;
const receiverSlide = { offsetX: -receiverX, start: 0.4 };

const hatchSlide = {
  ...receiverSlide,
  fold: { axis: 'length', scale: 0 },
} as const;

const hatch = [
  [receiverX - 2, -1.25],
  [receiverX + 2, -1.25],
  [receiverX + 2, 1.25],
  [receiverX - 2, 1.25],
];

export const autogunTurret = {
  icon: './autogun.svg',
  description: 'Fire a rapid stream of kinetic projectiles.',
  behavior: 'weapon',
  mass: 100,
  name: 'Autogun Turret',
  turret: true,
  turretTurnRate: 3,
  health: 0,
  healthActivated: 20,
  power: 0.2,
  powerActivated: 2,
  price: 750,
  zIndex: renderingLayers.modulesAboveShipHull,
  shades: colors.violet,
  activationDuration: 500,
  collisionMargin: 0,
  chargeDuration: 1000,
  dischargeDuration: 1000,
  retractionDistance: 15,
  damage: 3,
  fireInterval: 200,
  muzzleFlash: autogunMuzzleFlash,
  recoil: 12,
  projectile: {
    effect: autogunExplosion,
    speed: 1000,
    lifetime: 1000,
    fadeOut: 200,
    radius: 2,
    color: colors.yellow[2],
    glow: {
      color: colors.yellow[2],
      alpha: 0.2,
      radius: 14,
    },
  },
  ammo: autogunAmmo,
  barrelLength: autogun.barrelLength - barrelShortening,
  ejectionOffsetX: receiverX,
  model: [
    {
      turretBase: true,
      radius: 8,
      hullPaint: true,
    },
    ...autogun.model.slice(0, 3).map((part) => ({
      ...part,
      deployment: { scaleX: 0, start: receiverSlide.start },
      points: part.points.map(([x, y]) => [
        x > 0 ? x - barrelShortening : x,
        y,
      ]),
    })),
    {
      color: colors.violet[1],
      deployment: {
        ...receiverSlide,
        fold: { axis: 'length', scale: 5.25 / 9.5 },
      },
      points: [
        [receiverX - 4.75, -3.75],
        [receiverX + 4.75, -3.75],
        [receiverX + 4.75, 3.75],
        [receiverX - 4.75, 3.75],
      ],
    },
    {
      color: colors.violet[0],
      outline: false,
      deployment: hatchSlide,
      points: hatch,
    },
    {
      color: colors.violet[2],
      outline: false,
      deployment: hatchSlide,
      ejectionHingeX: receiverX + 2,
      points: hatch,
    },
  ],
} satisfies ModuleSpec;
