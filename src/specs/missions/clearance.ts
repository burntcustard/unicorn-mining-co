import type { MissionSpec } from './types';

export const clearance = {
  kind: 'clear',
  faction: 'Unicorn Mining Co.',
  difficulties: ['easy', 'medium', 'hard'],
  timeLimitMinutes: 60,
  asteroidCount: 8,
  title: 'Clear shipping lane',
  shortDescription: 'Destroy {asteroidCount} whole asteroids.',
  longDescription: [
    'In {sector}, destroy the {asteroidCount} marked obstructions between {lane}. Follow the orange markers until the last piece of each asteroid is gone.',
    'My crew flies the route between {lane} in {sector} twice a shift. We’ve had three near misses this week. Please break up all {asteroidCount} marked asteroids and clear every last piece.',
  ],
  reward: {
    type: 'unicredits',
    amount: 200,
    perJump: 60,
  },
} satisfies MissionSpec;
