import { colors } from '../colors';
import type { ItemSpec } from './types';

export const supplies = {
  resource: 8,
  name: 'Supply crate',
  price: 4,
  points: [
    [-4, -6],
    [4, -6],
    [6, -4],
    [6, 4],
    [4, 6],
    [-4, 6],
    [-6, 4],
    [-6, -4],
  ],
  lines: [
    [
      [-6, -3],
      [6, -3],
    ],
    [
      [-6, 3],
      [6, 3],
    ],
  ],
  shades: colors.yellow,
} satisfies ItemSpec;
