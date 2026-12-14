import type { MissionSpec } from './types';

export const survey = {
  kind: 'survey',
  faction: 'Unicorn Mining Co.',
  difficulties: ['easy', 'medium', 'hard'],
  timeLimitMinutes: 60,
  range: 100,
  asteroidCount: { min: 7, max: 9 },
  title: 'Field survey',
  shortDescription: 'Scan {asteroidCount} asteroids and return to {origin}.',
  longDescription: [
    'Fly within {range}m of the field center in {sector}. Use your search light to reveal the contents of {asteroidCount} marked asteroids, then return the survey to {origin} in {home}.',
    'The old charts for {sector} disagree about this field. Get within {range}m of the center to line up the readings. Scan all {asteroidCount} marked rocks with your search light and bring the results back to me at {origin} in {home}.',
  ],
  reward: {
    type: 'unicredits',
    amount: 115,
    perJump: 55,
  },
} satisfies MissionSpec;
