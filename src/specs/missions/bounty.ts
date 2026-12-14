import type { MissionSpec } from './types';

export const bounty = {
  kind: 'bounty',
  faction: 'Unicorn Mining Co.',
  difficulties: ['easy', 'medium', 'hard'],
  timeLimitMinutes: 60,
  ships: { easy: 'courser', medium: 'mustang', hard: 'arrow' },
  // Meters from the issuing station or the arrival gate. Allow closer
  // fields in sparse sectors while keeping the patrol away from traffic.
  patrolDistance: {
    easy: { min: 12_000, max: 16_000, fallbackMin: 8_000 },
    medium: { min: 28_000, max: 32_000, fallbackMin: 18_000 },
    hard: { min: 28_000, max: 32_000, fallbackMin: 18_000 },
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
  reward: {
    type: 'unicredits',
    amount: 155,
    perJump: 65,
  },
} satisfies MissionSpec;
