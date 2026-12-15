import type { MissionSpec } from './types';

const reward = {
  type: 'unicredits',
  amount: 45,
  perJump: 25,
} as const;

export const requisition = {
  kind: 'fetch',
  faction: 'Unicorn Mining Co.',
  difficulties: {
    easy: {
      jumps: { min: 0, max: 0 },
      prospectDistance: 32_000,
      minerals: [
        { item: 'gold', itemCount: { min: 8, max: 12 } },
        {
          item: 'diamond',
          itemCount: { min: 1, max: 1 },
          jumps: { min: 1, max: 1 },
        },
        { item: 'opal', itemCount: { min: 3, max: 5 } },
        { item: 'amethyst', itemCount: { min: 4, max: 6 } },
      ],
      timeLimitMinutes: 60,
      reward,
    },
    medium: {
      jumps: { min: 1, max: 1 },
      prospectDistance: 32_000,
      minerals: [
        { item: 'gold', itemCount: { min: 10, max: 12 } },
        { item: 'diamond', itemCount: { min: 2, max: 3 } },
        { item: 'opal', itemCount: { min: 6, max: 8 } },
        { item: 'amethyst', itemCount: { min: 7, max: 10 } },
      ],
      timeLimitMinutes: 60,
      reward,
    },
    hard: {
      jumps: { min: 2, max: 2 },
      prospectDistance: 32_000,
      minerals: [
        { item: 'gold', itemCount: { min: 14, max: 20 } },
        { item: 'diamond', itemCount: { min: 4, max: 5 } },
        { item: 'opal', itemCount: { min: 9, max: 12 } },
        { item: 'amethyst', itemCount: { min: 11, max: 14 } },
      ],
      timeLimitMinutes: 60,
      reward,
    },
  },
  title: '{Item} requisition',
  shortDescription: 'Mine {itemCount} {ore} and return to {origin}.',
  longDescription: [
    'Mine {itemCount} {ore} in {sector} after accepting. Sell it at {origin} in {home} in one or more loads, or use Complete mission. You keep the sale price plus the reward.',
    'We’re short {itemCount} {ore} for the next shift. The assay office needs a fresh batch from {sector}. Start mining after you sign on and bring it back to {origin} in {home}. We’ll pay for each load, plus a bonus on the last one.',
  ],
} satisfies MissionSpec;
