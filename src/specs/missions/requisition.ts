import type { MissionSpec } from './types';

export const requisition = {
  kind: 'fetch',
  faction: 'Unicorn Mining Co.',
  difficulties: ['easy', 'medium', 'hard'],
  timeLimitMinutes: 60,
  minerals: [
    {
      item: 'gold',
      itemCount: {
        easy: { min: 8, max: 12 },
        medium: { min: 10, max: 12 },
        hard: { min: 14, max: 20 },
      },
    },
    {
      item: 'diamond',
      adjacent: true,
      itemCount: {
        easy: { min: 1, max: 1 },
        medium: { min: 2, max: 3 },
        hard: { min: 4, max: 5 },
      },
    },
    {
      item: 'opal',
      itemCount: {
        easy: { min: 3, max: 5 },
        medium: { min: 6, max: 8 },
        hard: { min: 9, max: 12 },
      },
    },
    {
      item: 'amethyst',
      itemCount: {
        easy: { min: 4, max: 6 },
        medium: { min: 7, max: 10 },
        hard: { min: 11, max: 14 },
      },
    },
  ],
  title: '{Item} requisition',
  shortDescription: 'Mine {itemCount} {ore} and return to {origin}.',
  longDescription: [
    'Mine {itemCount} {ore} in {sector} after accepting. Sell it at {origin} in {home} in one or more loads, or use Complete mission. You keep the sale price plus the reward.',
    'We’re short {itemCount} {ore} for the next shift. The assay office needs a fresh batch from {sector}. Start mining after you sign on and bring it back to {origin} in {home}. We’ll pay for each load, plus a bonus on the last one.',
  ],
  reward: {
    type: 'unicredits',
    amount: 45,
    perJump: 25,
  },
} satisfies MissionSpec;
