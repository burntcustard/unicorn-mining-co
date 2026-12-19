import type { StationId } from './stations';
import { stationDefaults } from './stations/docking-bay';

export const preGeneratedRadius = 50000;

const asteroidSizes = {
  asteroidBaseRadius: 50,
  asteroidAmethystRadius: 50,
  asteroidAmethystRange: 2,
  asteroidGoldRadius: 110,
  asteroidGoldRange: 60,
  asteroidMixedRadius: 1.25,
  asteroidMixedRange: 120,
} as const;

const maxAsteroidRadius =
  asteroidSizes.asteroidBaseRadius +
  Math.max(
    asteroidSizes.asteroidAmethystRadius + asteroidSizes.asteroidAmethystRange,
    asteroidSizes.asteroidGoldRadius + asteroidSizes.asteroidGoldRange,
    asteroidSizes.asteroidMixedRadius + asteroidSizes.asteroidMixedRange,
  );

// Procedural generation parameters. The server catalog is generated from this object.
export const regionGeneration = {
  features: [
    { size: 6000, chance: 0.82, clearance: 350, kind: 4 },
    { size: 10000, chance: 0.32, clearance: 8000, kind: 2 },
    { size: 10000, chance: 0.5, clearance: 5500, kind: 3 },
  ],
  stationStream: 9,
  // Equal family odds. Each Corral gets two slots, each Meridian one.
  // Keep the Meridian-6 departures in Axius on seed 25.
  stationIds: [
    'corral-5',
    'corral-6',
    'corral-5',
    'meridian-6',
    'corral-6',
    'meridian-8',
    'meridian-10',
    'meridian-12',
  ] satisfies StationId[],
  // About two station sites per sector fit inside an asteroid field.
  rockHavenInterval: 6,
  // Fit the rotating bay in the field, but leave more room for ships to pass.
  rockHavenRadius: 279,
  rockHavenClearance: 350,
  // Other stations exclude asteroid centers by the full movement radius plus
  // the largest possible rock, regardless of the candidate's size.
  stationAsteroidDistance:
    stationDefaults.localMovementRadius + maxAsteroidRadius,
  stationRadius: 400,
  wreckRadius: 100,
  fieldRadius: 2000,
  fieldRadiusRange: 2000,
  // Cumulative thresholds; smaller amethyst fields survive spacing more often.
  richFieldAmethystChance: 0.085,
  richFieldGoldChance: 0.18,
  nearestFieldInitialRange: 20000,
  fieldSearchMargin: 4000,
  asteroidCounts: { amethyst: 45, gold: 65, mixed: 75 },
  ...asteroidSizes,
  mixedItemChance: 0.3,
  mixedItemLimit: 6,
  asteroidSpacing: 30,
  asteroidVariance: 0.2,
  asteroidPointCountScale: 0.3,
} as const;
