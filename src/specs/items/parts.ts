import { colors } from '../colors';
import type { ItemSpec } from './types';

export const parts = {
  resource: 7,
  name: 'Parts crate',
  price: 10,
  points: [
    [-6, -6],
    [6, -6],
    [6, 6],
    [-6, 6],
  ],
  lines: [
    [
      [-6, -6],
      [6, 6],
    ],
    [
      [-6, 6],
      [6, -6],
    ],
  ],
  shades: colors.gray,
} satisfies ItemSpec;
