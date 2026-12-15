import { pilots, transports } from './convoy';
import type { MissionSpec } from './types';

export const ambush = {
  kind: 'ambush',
  faction: 'Unicorn Mining Co.',
  pilots,
  difficulties: {
    easy: {
      ...transports.easy,
      jumps: { min: 0, max: 0 },
      jumpWeights: [100],
      stations: { min: 3, max: 3 },
      guards: { min: 1, max: 1 },
      turrets: { min: 0, max: 0 },
      timeLimitMinutes: 60,
    },
    medium: {
      ...transports.medium,
      jumps: { min: 0, max: 1 },
      jumpWeights: [80, 20],
      stations: { min: 3, max: 4 },
      guards: { min: 1, max: 2 },
      turrets: { min: 0, max: 1 },
      timeLimitMinutes: 60,
    },
    hard: {
      ...transports.hard,
      jumps: { min: 1, max: 3 },
      jumpWeights: [75, 20, 5],
      stations: { min: 3, max: 5 },
      guards: { min: 2, max: 2 },
      turrets: { min: 2, max: 2 },
      timeLimitMinutes: 60,
    },
  },
  title: 'Ambush',
  shortDescription: 'Intercept a {ship} with {guards} in {sector}.',
  longDescription: [
    '{pilot} runs gold between {stationCount} stations in {sector}. Pick a spot on the dashed route on your Mini Map. Destroy the {ship} to collect your reward. Expect {guards}{defenses}.',
    'A {ship} carrying gold is making the rounds in {sector}. Follow the dashed route on your Mini Map and ambush {pilot} between stations. The convoy has {guards}{defenses}. Only the transport needs to be destroyed.',
  ],
} satisfies MissionSpec;
