import type { MissionSpec } from './types';

const reward = {
  type: 'unicredits',
  amount: 200,
  perJump: 60,
} as const;

export const clearance = {
  kind: 'clear',
  faction: 'Unicorn Mining Co.',
  difficulties: {
    easy: {
      jumps: { min: 0, max: 0 },
      maxAsteroids: 6,
      timeLimitMinutes: 60,
      reward,
    },
    medium: {
      jumps: { min: 1, max: 1 },
      maxAsteroids: 8,
      timeLimitMinutes: 60,
      reward,
    },
    hard: {
      jumps: { min: 2, max: 2 },
      maxAsteroids: 10,
      timeLimitMinutes: 60,
      reward,
    },
  },
  title: 'Clear shipping lane',
  shortDescription: 'Destroy {asteroidCount} whole asteroids.',
  longDescription: [
    'In {sector}, destroy the {asteroidCount} marked obstructions between {lane}. Follow the orange markers until the last piece of each asteroid is gone.',
    'My crew flies the route between {lane} in {sector} twice a shift. We’ve had three near misses this week. Please break up all {asteroidCount} marked asteroids and clear every last piece.',
  ],
} satisfies MissionSpec;
