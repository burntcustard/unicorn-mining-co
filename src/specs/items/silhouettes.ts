import { itemTypes } from './index';
import { itemDefaults } from './defaults';
import type { ItemSpec } from './types';

export const itemLineWidth = 2;

// Canvas bevel joins connect the two offset ends at each corner. The ore
// models are convex and wound clockwise in screen coordinates.
export const itemSilhouettes = itemTypes.map(({ points, radius }: ItemSpec) => {
  const half = itemLineWidth / 2;

  if (!points) {
    return { radius: (radius ?? itemDefaults.radius) + half, points: [] };
  }

  const outline = points.flatMap(([x, y], i) => {
    const [u, v] = points[(i + 1) % points.length];
    const scale = half / Math.hypot(u - x, v - y);
    const dx = (v - y) * scale;
    const dy = (x - u) * scale;

    return [
      [x + dx, y + dy],
      [u + dx, v + dy],
    ];
  });

  return {
    radius: Math.max(...outline.map(([x, y]) => Math.hypot(x, y))),
    points: outline,
  };
});
