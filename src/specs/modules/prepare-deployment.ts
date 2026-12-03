import { radiusOf } from '../../client/utilities/polygon';
import * as Vec from '../../client/utilities/vector';
import type { ModuleSpec } from './types';

/**
 * Prepare the same vertex poses and collision radius for the game and the server catalog.
 * A hinged part stores its vertices relative to its pin so it turns rigidly between poses.
 */
export function prepareDeployment(
  points: number[][],
  {
    offsetX = 0,
    offsetY = 0,
    scaleX = 1,
    start = 0,
    end = 1,
    fold,
    hinge,
  }: NonNullable<ModuleSpec['model'][number]['deployment']>,
) {
  const pivot = Vec.create(hinge?.x, hinge?.y);

  const frame = (at: number, vertices: number[][], angle = 0) => ({
    at,
    angle,
    points: hinge
      ? vertices.map(([x, y]) => [x - pivot.x, y - pivot.y])
      : vertices,
  });

  const parked = points.map(([x, y]) => [x * scaleX + offsetX, y + offsetY]);
  const frames = [frame(start, parked, hinge?.angle), frame(end, points)];

  if (fold && start > 0) {
    const folded = parked.map(([x, y]) =>
      fold.axis === 'length' ? [x * fold.scale, y] : [x, y * fold.scale],
    );

    frames.unshift(frame(0, folded, hinge?.angle));
  }

  const radius =
    Math.hypot(pivot.x, pivot.y) +
    Math.max(...frames.map((pose) => radiusOf(pose.points)));

  return { frames, pivot, radius };
}
