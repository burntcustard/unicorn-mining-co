import { pilots, transports } from './convoy';
import type { MissionSpec } from './types';

export const escort = {
  kind: 'escort',
  faction: 'Unicorn Mining Co.',
  pilots,
  difficulties: {
    easy: {
      ...transports.easy,
      jumps: { min: 0, max: 0 },
      destination: 'nearest',
      radius: 500,
      raids: { min: 0, max: 0 },
      raiders: { min: 0, max: 0 },
      timeLimitMinutes: 60,
    },
    medium: {
      ...transports.medium,
      jumps: { min: 0, max: 0 },
      destination: 'farthest',
      radius: 500,
      raids: { min: 1, max: 1 },
      raiders: { min: 1, max: 1 },
      timeLimitMinutes: 60,
    },
    hard: {
      ...transports.hard,
      jumps: { min: 1, max: 1 },
      destination: 'nearest',
      radius: 500,
      raids: { min: 2, max: 3 },
      raiders: { min: 2, max: 3 },
      timeLimitMinutes: 60,
    },
  },
  title: 'Escort',
  shortDescription: 'Protect a {ship} carrying gold.{risk}',
  longDescription: [
    '{pilot} is hauling gold to {station} at {position} in {sector}. Stay inside the dashed {radius}m ring or the {ship} will cut thrust. Keep it alive until it docks.{warning}',
    'Meet {pilot} outside this station and guide the {ship} to {station} at {position} in {sector}. Stay within {radius}m to keep the gold shipment moving. You get paid when the ship docks.{warning}',
  ],
} satisfies MissionSpec;
