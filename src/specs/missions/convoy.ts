// A transport can be under contract to either side.
export const pilots = [
  'Ira Bell',
  'Rae Quinn',
  'Juno Dale',
  'Enzo Vega',
  'Dara Singh',
  'Otis Hall',
  'Rory Reed',
  'Petra Knox',
  'Aiden Park',
  'Kim Brooks',
  'Robin Chen',
  'Nia Marsh',
  'Lucia Rios',
  'Sami Cole',
  'Kai Tan',
];

// The same cargo moves on both contracts. At 30$ per unit the gold is
// worth roughly 70% of the reward for completing the trip.
export const transports = {
  easy: {
    ship: 'finch',
    gold: 4,
    reward: { type: 'unicredits', amount: 180, perJump: 0 },
  },
  medium: {
    ship: 'kestrel',
    gold: 8,
    reward: { type: 'unicredits', amount: 360, perJump: 0 },
  },
  hard: {
    ship: 'kestrel',
    gold: 14,
    reward: { type: 'unicredits', amount: 600, perJump: 0 },
  },
} as const;
