import { colors } from '../colors';
import type { ItemSpec } from './types';

export const dispatch = {
  resource: 6,
  name: 'Chart case',
  price: 5,
  points: [
    [-6, -4],
    [6, -4],
    [7, -3],
    [7, 3],
    [6, 4],
    [-6, 4],
    [-7, 3],
    [-7, -3],
  ],
  lines: [
    [
      [-4, -4],
      [-4, 4],
    ],
    [
      [4, -4],
      [4, 4],
    ],
  ],
  shades: colors.orange,
} satisfies ItemSpec;
