import type { MissionSpec } from './types';

const reward = {
  type: 'unicredits',
  amount: 155,
  perJump: 65,
} as const;

export const bounty = {
  kind: 'bounty',
  faction: 'Unicorn Mining Co.',
  // Allow closer patrols in sparse sectors while keeping them away from traffic.
  difficulties: {
    easy: {
      jumps: { min: 0, max: 0 },
      ship: 'courser',
      patrolDistance: { min: 12_000, max: 16_000, fallbackMin: 8_000 },
      timeLimitMinutes: 60,
      reward,
    },
    medium: {
      jumps: { min: 1, max: 1 },
      ship: 'mustang',
      patrolDistance: { min: 28_000, max: 32_000, fallbackMin: 18_000 },
      timeLimitMinutes: 60,
      reward,
    },
    hard: {
      jumps: { min: 2, max: 2 },
      ship: 'arrow',
      patrolDistance: { min: 28_000, max: 32_000, fallbackMin: 18_000 },
      timeLimitMinutes: 60,
      reward,
    },
  },
  pirates: [
    'Vex Mallory',
    'Cass Flint',
    'Silas Rook',
    'Nyx Calder',
    'Ida Sable',
  ],
  title: 'Bounty: {pirate}',
  shortDescription: 'Hunt the pirate in the asteroid field.',
  longDescription: [
    'Wanted for raiding ore freighters. {pirate} patrols the asteroid field near {position} in {sector} in {ship} equipped with {armament}. Destroy it to claim the bounty.',
    'Our last two haulers came home empty. Both captains identified {pirate}, flying {ship} with {armament}. Look among the rocks near {position} in {sector}. The bounty is yours when you destroy their ship.',
  ],
} satisfies MissionSpec;
