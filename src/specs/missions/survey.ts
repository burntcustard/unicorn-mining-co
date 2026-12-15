import type { MissionSpec } from './types';

const reward = {
  type: 'unicredits',
  amount: 115,
  perJump: 55,
} as const;

const rates = {
  perKm: 3,
  perAsteroid: 6,
  perSide: 1,
  riskPremium: 55,
};

export const survey = {
  kind: 'survey',
  faction: 'Unicorn Mining Co.',
  // Meters from the issuer or the destination sector’s arrival gate.
  difficulties: {
    easy: {
      jumps: { min: 0, max: 0 },
      distance: { min: 15_000, max: 25_000 },
      asteroidCount: { min: 3, max: 8 },
      pirateChance: 0,
      range: 100,
      rates,
      timeLimitMinutes: 60,
      reward,
    },
    medium: {
      jumps: { min: 0, max: 1 },
      distance: { min: 15_000, max: 35_000 },
      asteroidCount: { min: 3, max: 16 },
      pirateChance: 0.5,
      range: 100,
      rates,
      timeLimitMinutes: 60,
      reward,
    },
    hard: {
      jumps: { min: 1, max: 2 },
      distance: { min: 25_000, max: 40_000 },
      asteroidCount: { min: 3, max: 24 },
      pirateChance: 1,
      range: 100,
      rates,
      timeLimitMinutes: 60,
      reward,
    },
  },
  title: 'Field survey',
  shortDescription:
    'Scan {asteroidCount} asteroids in {sector}{distance}.{risk}',
  longDescription: [
    'We’re scouting a mining site in {sector}{distance}. {scope} Fly within {range}m of the field center. Sweep your search light across each marked asteroid until the scan completes. Bring the results to {origin} in {home}.{warning}',
    'Two prospectors disagree about a deposit in {sector}{distance}. {scope} Start within {range}m of the field center. Sweep your search light over each marked rock. Return the readings to {origin} in {home}.{warning}',
  ],
} satisfies MissionSpec;
