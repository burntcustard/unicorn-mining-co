import { namedSeed } from '../utilities/seed-hash';
import { sinCos } from '../utilities/sin-cos';
import * as Vec from '../utilities/vector';

type Cell = [number, number];

const directions: Cell[] = [
  [1, 0],
  [0, 1],
  [-1, 1],
  [-1, 0],
  [0, -1],
  [1, -1],
];
const cellKey = (cell: Cell) => cell.join(',');
const neighbor = ([q, r]: Cell, [dq, dr]: Cell): Cell => [q + dq, r + dr];
const secondRing = directions.flatMap((direction, index) => [
  neighbor(direction, direction),
  neighbor(direction, directions[(index + 1) % directions.length]),
]);

const seededAngle = (seed: number, name: string) =>
  (namedSeed({ seed, name }) / 2 ** 32) * Math.PI * 2;
const sin = (angle: number) => sinCos({ sin: 0, cos: 0 }, angle).sin;

/**
 * Vary the spacing smoothly along an axis.
 */
const spread = (
  position: number,
  period: number,
  phase: number,
  amplitude: number,
) =>
  1.7 * position +
  amplitude * period * (sin(position / period + phase) - sin(phase));

const roundMapPosition = (x: number, y: number) =>
  Vec.create(Math.round(0.9 * x + 0.435 * y), Math.round(0.9 * y - 0.435 * x));

const minimumTriangleAngleCosineSquared = Math.cos((25 * Math.PI) / 180) ** 2;
const minimumSpacingSquared = 96 ** 2;

const validMapTriangle = (position: Vec.Value, a: Vec.Value, b: Vec.Value) => {
  if (Vec.cross(Vec.subtract(a, position), Vec.subtract(b, position)) <= 0) {
    return false;
  }

  const sides = [
    Vec.distanceSquared(position, a),
    Vec.distanceSquared(a, b),
    Vec.distanceSquared(b, position),
  ];

  return sides.every((opposite, i) => {
    const u = sides[(i + 1) % 3];
    const v = sides[(i + 2) % 3];
    const dot = (u + v - opposite) / 2;

    return (
      opposite >= minimumSpacingSquared &&
      (dot <= 0 || dot * dot <= minimumTriangleAngleCosineSquared * u * v)
    );
  });
};

// Warp the lattice, then add bounded jitter while preserving every face.
export const projectSectorPositions = ({
  worldSeed,
  cells,
  links,
}: {
  worldSeed: number;
  cells: [string, Cell][];
  links: [string, string][];
}) => {
  const placed = new Map(
    cells.map(([id, cell]) => [cellKey(cell), { cell, id }]),
  );
  const straightTurnLimit = Math.cos((12 * Math.PI) / 180) ** 2;

  const straightTurn = (a: Vec.Value, corner: Vec.Value, b: Vec.Value) => {
    const u = Vec.subtract(a, corner);
    const v = Vec.subtract(b, corner);
    const dot = Vec.dot(u, v);

    return (
      dot < 0 &&
      dot * dot >
        straightTurnLimit * Vec.lengthSquared(u) * Vec.lengthSquared(v)
    );
  };

  const positions = new Map<string, Vec.Value>();
  const adjacent = new Map(
    [...placed.values()].map(({ id }) => [id, [] as string[]]),
  );

  for (const [a, b] of links) {
    adjacent.get(a)!.push(b);
    adjacent.get(b)!.push(a);
  }

  const earlierNeighbors = (id: string) =>
    adjacent.get(id)!.filter((end) => positions.has(end));

  const phaseX = seededAngle(worldSeed, 'map-spacing-x');
  const phaseY = seededAngle(worldSeed, 'map-spacing-y');
  const bendPhase = seededAngle(worldSeed, 'map-bend');

  const basePosition = ([q, r]: Cell) => {
    const x = spread(100 * q + 50 * r, 190, phaseX, 0.12);
    const y = 1.1 * spread(87 * r, 230, phaseY, 0.3);

    // Taper spacing beyond the central band so loose branches stay nearby.
    return Vec.create(
      x,
      y -
        0.5 * Math.sign(y) * Math.max(0, Math.abs(y) - 250) -
        35 * sin(x / 400 + bendPhase),
    );
  };

  for (const [key, { cell, id }] of placed) {
    const { x, y } = basePosition(cell);

    const pointAt = (offset: Cell) => {
      const next = neighbor(cell, offset);
      const earlier = placed.get(cellKey(next));
      const position = earlier && positions.get(earlier.id);

      if (position) return position;
      const base = basePosition(next);

      return roundMapPosition(base.x, base.y);
    };

    const neighbors = directions.map(pointAt);
    const nearbyDots = secondRing.map(pointAt);

    const attached = earlierNeighbors(id).map((end) => ({
      point: positions.get(end)!,
      neighbors: earlierNeighbors(end).map((other) => positions.get(other)!),
    }));

    // Only check junctions completed by this move. Later sectors cannot affect
    // the coordinates already chosen for a catalog prefix.
    const straightJunctions = (candidate: Vec.Value) =>
      attached.filter(
        ({ point, neighbors }, index) =>
          attached
            .slice(index + 1)
            .some((other) => straightTurn(point, candidate, other.point)) ||
          neighbors.some((other) => straightTurn(candidate, point, other)),
      ).length;

    // Keep the seed prefix literal through the production property transform.
    const angle = seededAngle(worldSeed, 'map-offset:' + key);
    const base = roundMapPosition(x, y);
    let position = base;
    let fewest = Infinity;

    offsets: for (const turn of [0, 2, -2, 4, 1, -1, 3, -3]) {
      const heading = sinCos({ sin: 0, cos: 0 }, angle + turn * (Math.PI / 4));

      for (const distance of [54, 36, 18]) {
        const candidate = roundMapPosition(
          x + distance * heading.cos,
          y + distance * heading.sin,
        );

        if (
          nearbyDots.some(
            (p) => Vec.distanceSquared(p, candidate) < minimumSpacingSquared,
          ) ||
          !neighbors.every((point, index) =>
            validMapTriangle(
              candidate,
              point,
              neighbors[(index + 1) % neighbors.length],
            ),
          )
        ) {
          continue;
        }

        const count = straightJunctions(candidate);

        if (count < fewest) {
          position = candidate;
          fewest = count;

          if (!count) break offsets;
        }
      }

      if (fewest === Infinity && !attached.length) break;
    }

    positions.set(id, straightJunctions(base) < fewest ? base : position);
  }

  return positions;
};
