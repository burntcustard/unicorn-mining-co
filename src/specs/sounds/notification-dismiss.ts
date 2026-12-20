import type { SoundEffect } from '../../client/audio/synthesis';

// A shorter, softer version of the falling fifth in Main Menu Close.
export default [
  {
    volume: 0.04,
    attack: 2,
    decay: 42,
    release: 6,
    frequency: 1020,
  },
  {
    volume: 0.045,
    attack: 2,
    decay: 60,
    delay: 28,
    release: 6,
    waveform: 'triangle',
    frequency: 680,
    cutoff: 5000,
  },
] satisfies SoundEffect[];
