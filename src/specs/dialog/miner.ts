import type { DialogSpec } from './types';

export const minerDialog = {
  stolen: [
    'Hey, {player}! I just drilled that out!',
    'Get your own rock, {player}!',
    "That was mine, {player}! I've been working this seam all day.",
  ],
  blockedExit: [
    "You're blocking the exit, {player}!",
    'Clear the bay, {player}! We have a miner waiting to launch.',
  ],
} satisfies DialogSpec;
