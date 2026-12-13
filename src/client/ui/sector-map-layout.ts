import * as Vec from '../utilities/vector';

type Edge = [number, number];

type Box = { left: number; right: number; top: number; bottom: number };

type Label = {
  index: number;
  position: Vec.Value;
  box: Box;
  gap: number;
};

type GeometryFit = {
  points: Vec.Value[];
  labelCount: number;
  clearance: number;
  labels?: Label[];
};

type FitOptions = {
  points: Vec.Value[];
  cells: Edge[];
  gates: Edge[];
  wormholes: Edge[];
  enabledCount: number;
  width: number;
  height: number;
  radius: number;
  selectionExtent: number;
  linkWidth: number;
  measureLabel: (index: number) => number;
  labelBounds: (index: number) => [number, number, number, number];
};

const square = (value: number) => value * value;
const boxDistanceSquared = (a: Box, b: Box) =>
  square(Math.max(0, a.left - b.right, b.left - a.right)) +
  square(Math.max(0, a.top - b.bottom, b.top - a.bottom));
const pointDistanceSquared = ({ x, y }: Vec.Value, box: Box) =>
  square(Math.max(0, box.left - x, x - box.right)) +
  square(Math.max(0, box.top - y, y - box.bottom));

// A dot alongside a text edge reads closer than one near the corner of its box.
const labelAlignmentCost = (label: Label, point: Vec.Value, radius: number) => {
  const { left, right, top, bottom } = label.box;
  const x = Math.abs(point.x - (left + right) / 2);
  const y = Math.abs(point.y - (top + bottom) / 2);
  const outsideX = x - (right - left) / 2;
  const outsideY = y - (bottom - top) / 2;
  const offset = outsideX > outsideY ? y : x;
  const cornerDepth = Math.max(0, Math.min(outsideX, outsideY));

  return 2 * Math.abs(label.gap - radius - 8) + offset / 4 + cornerDepth;
};

const side = (a: Vec.Value, b: Vec.Value, x: number, y: number) =>
  (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);

const lineOverlapsBox = (a: Vec.Value, b: Vec.Value, box: Box) =>
  Math.max(a.x, b.x) > box.left &&
  Math.min(a.x, b.x) < box.right &&
  Math.max(a.y, b.y) > box.top &&
  Math.min(a.y, b.y) < box.bottom;

const lineHitsBox = (a: Vec.Value, b: Vec.Value, box: Box, padding: number) => {
  const padded = {
    left: box.left - padding,
    right: box.right + padding,
    top: box.top - padding,
    bottom: box.bottom + padding,
  };

  if (!lineOverlapsBox(a, b, padded)) return false;

  const { left, right, top, bottom } = padded;
  const rightward = a.x < b.x;
  const downward = a.y < b.y;

  // The line's direction identifies the two corners farthest to each side.
  return (
    side(a, b, downward ? right : left, rightward ? top : bottom) < 0 &&
    side(a, b, downward ? left : right, rightward ? bottom : top) > 0
  );
};

const pointToSegmentSquared = (
  x: number,
  y: number,
  a: Vec.Value,
  b: Vec.Value,
) => {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const fraction = Math.max(
    0,
    Math.min(1, ((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy)),
  );

  return square(x - a.x - fraction * dx) + square(y - a.y - fraction * dy);
};

const lineWithinBox = (
  a: Vec.Value,
  b: Vec.Value,
  box: Box,
  padding: number,
) => {
  if (!lineHitsBox(a, b, box, padding)) return false;

  if (lineHitsBox(a, b, box, 0)) return true;

  const { left, right, top, bottom } = box;

  return (
    Math.min(
      pointDistanceSquared(a, box),
      pointDistanceSquared(b, box),
      pointToSegmentSquared(left, top, a, b),
      pointToSegmentSquared(left, bottom, a, b),
      pointToSegmentSquared(right, top, a, b),
      pointToSegmentSquared(right, bottom, a, b),
    ) < square(padding)
  );
};

const lineHitsLine = (a: Vec.Value, b: Vec.Value, c: Vec.Value, d: Vec.Value) =>
  side(a, b, c.x, c.y) * side(a, b, d.x, d.y) < 0 &&
  side(c, d, a.x, a.y) * side(c, d, b.x, b.y) < 0;

const directionsAroundCircle = (length: number) =>
  Array.from({ length }, (_, index) => {
    const angle = (index * Math.PI) / (length / 2);

    return Vec.create(Math.sin(angle), -Math.cos(angle));
  });

const bearings = directionsAroundCircle(36);
const shiftDirections = bearings.filter((_, index) => index % 4 === 0);
const preciseBearings = directionsAroundCircle(72);
const labelClearance = 24;
const seedClearances = [labelClearance, 16, 10, 6, 3, 1];
const connectedLineClearance = 4;
const minimumAngleCosine = Math.cos(Math.PI / 9);
const preferredAxisSlope = Math.tan(Math.PI / 30);
const missingLabelCost = 200;

const axisDeficit = (a: Vec.Value, b: Vec.Value) => {
  const x = Math.abs(a.x - b.x);
  const y = Math.abs(a.y - b.y);

  return Math.max(0, Math.max(x, y) * preferredAxisSlope - Math.min(x, y));
};

// Intersect a ray from the center with the outline of a rectangle padded by a circle.
const roundedBoxDistance = (
  direction: Vec.Value,
  halfWidth: number,
  halfHeight: number,
  radius: number,
) => {
  const x = Math.abs(direction.x);
  const y = Math.abs(direction.y);
  const horizontal = (halfWidth + radius) / x;
  const vertical = (halfHeight + radius) / y;

  if (horizontal * y <= halfHeight) return horizontal;

  if (vertical * x <= halfWidth) return vertical;

  return (
    x * halfWidth +
    y * halfHeight +
    Math.sqrt(
      Math.max(0, square(radius) - square(x * halfHeight - y * halfWidth)),
    )
  );
};

const latticeEdges = (cells: Edge[]): Edge[] => {
  const indexByCell = new Map(
    cells.map((cell, index) => [cell.join(','), index]),
  );
  const offsets = [
    [1, 0],
    [0, 1],
    [-1, 1],
  ];

  return cells.flatMap(([q, r], index) =>
    offsets.flatMap(([dq, dr]) => {
      const neighbor = indexByCell.get(`${q + dq},${r + dr}`);

      return neighbor === undefined ? [] : [[index, neighbor] as Edge];
    }),
  );
};

const geometryCheck = (
  points: Vec.Value[],
  edges: Edge[],
  options: FitOptions,
) => {
  const neighbors = points.map(() => [] as number[]);
  const { width, height, radius, selectionExtent } = options;
  const minimumSpacingSquared = square(radius + selectionExtent + 4);

  for (const [a, b] of edges) {
    neighbors[a].push(b);
    neighbors[b].push(a);
  }

  const sharp = (a: Vec.Value, corner: Vec.Value, b: Vec.Value) => {
    const u = Vec.subtract(a, corner);
    const v = Vec.subtract(b, corner);
    const dot = Vec.dot(u, v);

    return (
      dot > 0 &&
      dot * dot >
        square(minimumAngleCosine) * Vec.lengthSquared(u) * Vec.lengthSquared(v)
    );
  };

  return (index: number, point: Vec.Value) => {
    if (
      point.x < selectionExtent ||
      point.y < selectionExtent ||
      point.x > width - selectionExtent ||
      point.y > height - selectionExtent ||
      points.some(
        (p, i) =>
          i !== index && Vec.distanceSquared(p, point) < minimumSpacingSquared,
      )
    ) {
      return false;
    }

    return neighbors[index].every((end, i) => {
      const destination = points[end];
      const axisGap = Math.min(
        Math.abs(point.x - destination.x),
        Math.abs(point.y - destination.y),
      );

      return (
        axisGap > 0.2 &&
        neighbors[index]
          .slice(i + 1)
          .every((other) => !sharp(destination, point, points[other])) &&
        neighbors[end].every(
          (other) =>
            other === index || !sharp(point, destination, points[other]),
        ) &&
        edges.every(
          ([a, b]) =>
            a === index ||
            b === index ||
            a === end ||
            b === end ||
            !lineHitsLine(point, destination, points[a], points[b]),
        )
      );
    });
  };
};

const labelPass = (
  options: FitOptions,
  points: Vec.Value[],
  clearance: number,
  mode: 'seed' | 'strict' | 'align' = 'seed',
) => {
  const {
    enabledCount,
    width,
    height,
    radius,
    selectionExtent,
    measureLabel,
    labelBounds,
    linkWidth,
  } = options;
  const edges = options.gates;
  const precise = mode !== 'seed';
  const innerGap = radius + (precise ? 7 : 2);
  const directions = precise ? preciseBearings : bearings;
  const gaps = precise ? [0, 0.5, 1, 1.5, 2] : [0, 2, 4, 6, 8, 10, 12, 14, 16];
  const changedLinks = points.map((_, index) =>
    edges.filter((edge) => edge.includes(index)),
  );
  const labels = new Map<number, Label>();
  const linkPadding = precise ? linkWidth / 2 + clearance : clearance + 2;
  const connectedPadding = precise ? linkWidth / 2 + connectedLineClearance : 3;
  const linkMargin = Math.max(linkPadding, connectedPadding) + 1;
  const pointPadding = (gap: number) =>
    selectionExtent + Math.max(clearance, gap - radius + 4);
  const minimumGap = innerGap - 0.25;
  const maximumGap = precise ? innerGap + gaps.at(-1)! : radius + 36;
  const pointMargin = pointPadding(maximumGap) + 1;
  const localOrigin = Vec.create();

  const rects = points.map((_, index) => {
    const [left, top, right, bottom] = labelBounds(index);
    const halfWidth = precise
      ? (right - left) / 2
      : measureLabel(index) / 2 + 1;
    const halfHeight = precise ? (bottom - top) / 2 : 11;
    const anchor = precise
      ? Vec.create((left + right) / 2, (top + bottom) / 2)
      : localOrigin;

    const choices = gaps
      .flatMap((gap) =>
        directions.map((direction) => {
          const support =
            Math.abs(direction.x) * halfWidth +
            Math.abs(direction.y) * halfHeight;
          const center = Vec.scale(
            direction,
            precise
              ? roundedBoxDistance(
                  direction,
                  halfWidth,
                  halfHeight,
                  innerGap + gap,
                )
              : support + innerGap + gap,
          );

          const box = {
            left: center.x - halfWidth,
            right: center.x + halfWidth,
            top: center.y - halfHeight,
            bottom: center.y + halfHeight,
          };

          const distance = Math.sqrt(pointDistanceSquared(localOrigin, box));

          return {
            position: Vec.subtract(center, anchor),
            box,
            gap: distance,
            cost: distance + Vec.length(center) / 8,
          };
        }),
      )
      .filter(({ gap }) => gap >= minimumGap && gap <= radius + 36)
      .sort((a, b) => a.cost - b.cost);

    // A candidate reaches at most one full label width or height past its gap.
    const extent = Vec.create(
      2 * halfWidth + maximumGap,
      2 * halfHeight + maximumGap,
    );

    return { choices, extent };
  });

  const clearsPoint = (label: Label, point: Vec.Value) =>
    pointDistanceSquared(point, label.box) >= square(pointPadding(label.gap));

  const clearsLink = (label: Label, edge: Edge) =>
    !(precise ? lineWithinBox : lineHitsBox)(
      points[edge[0]],
      points[edge[1]],
      label.box,
      edge.includes(label.index) ? connectedPadding : linkPadding,
    );

  const clearsMove = (label: Label, moved: number) =>
    clearsPoint(label, points[moved]) &&
    changedLinks[moved].every((edge) => clearsLink(label, edge));

  function* candidates(index: number, ignore?: number) {
    const origin = points[index];
    const { choices, extent } = rects[index];
    const closePoints = points.filter(
      (point, other) =>
        other !== index &&
        other !== ignore &&
        Math.abs(point.x - origin.x) <= extent.x + pointMargin &&
        Math.abs(point.y - origin.y) <= extent.y + pointMargin,
    );

    const linkBounds = {
      left: origin.x - extent.x - linkMargin,
      right: origin.x + extent.x + linkMargin,
      top: origin.y - extent.y - linkMargin,
      bottom: origin.y + extent.y + linkMargin,
    };

    const closeLines = edges.filter(
      ([from, to]) =>
        from !== ignore &&
        to !== ignore &&
        lineOverlapsBox(points[from], points[to], linkBounds),
    );

    for (const option of choices) {
      const box = {
        left: origin.x + option.box.left,
        top: origin.y + option.box.top,
        right: origin.x + option.box.right,
        bottom: origin.y + option.box.bottom,
      };

      const position = Vec.add(origin, option.position);

      const candidate = { index, position, box, gap: option.gap };

      if (
        box.left >= 3 &&
        box.top >= 3 &&
        box.right <= width - 3 &&
        box.bottom <= height - 3 &&
        closePoints.every((point) => clearsPoint(candidate, point)) &&
        closeLines.every((edge) => clearsLink(candidate, edge))
      ) {
        yield candidate;
      }
    }
  }

  const separated = (a: Label, b: Label) =>
    boxDistanceSquared(a.box, b.box) >= square(clearance);

  const score = (label?: Label) => {
    if (!label) return missingLabelCost;

    return mode === 'align'
      ? labelAlignmentCost(label, points[label.index], radius)
      : label.gap;
  };

  const choose = (
    choices: Iterable<Label>,
    obstacles: Label[],
    fixed?: Label,
  ) => {
    let best: Label | undefined;

    for (const label of choices) {
      if (
        (mode !== 'align' || score(label) < score(best)) &&
        (!fixed || separated(label, fixed)) &&
        obstacles.every((other) => separated(label, other))
      ) {
        if (mode !== 'align') return label;

        best = label;
      }
    }

    return best;
  };

  // During repair only the trial marker and its links vary. A full placement
  // starts a new search from the accepted positions.
  const stable: Label[][][] = [];

  const place = (moved?: number) => {
    labels.clear();

    if (moved === undefined) stable.length = 0;

    const domains = points.map((_, index) => {
      if (moved === undefined || index === moved) return [...candidates(index)];

      const cache = (stable[moved] ??= []);
      const choices = (cache[index] ??= [...candidates(index, moved)]);

      return choices.filter((label) => clearsMove(label, moved));
    });

    const order = points
      .map((_, index) => index)
      .sort(
        (a, b) =>
          domains[a].length - domains[b].length ||
          Number(b < enabledCount) - Number(a < enabledCount),
      );

    const placeOne = (index: number) => {
      const occupied = [...labels.values()];
      const label = domains[index].find((candidate) =>
        occupied.every((other) => separated(candidate, other)),
      );

      if (label) labels.set(index, label);
    };

    order.forEach(placeOne);

    // Try the missing label in a crowded pocket and repack its immediate neighbors.
    for (const index of order.filter((index) => !labels.has(index))) {
      for (const label of domains[index]) {
        const blockers = [...labels.values()].filter(
          (other) => !separated(label, other),
        );

        if (blockers.length > 3) continue;

        blockers.forEach((other) => labels.delete(other.index));
        labels.set(index, label);
        blockers.forEach((other) => placeOne(other.index));

        if (blockers.every((other) => labels.has(other.index))) break;
        labels.delete(index);
        blockers.forEach((other) => labels.set(other.index, other));
      }
    }

    if (mode === 'align') {
      const placed = [...labels.values()].sort((a, b) => score(b) - score(a));

      for (const label of placed) {
        const better = choose(
          domains[label.index],
          [...labels.values()].filter((other) => other !== label),
        );

        if (better && score(better) < score(label)) {
          labels.set(label.index, better);
        }
      }
    }
  };

  place();

  return {
    labels,
    changedLinks,
    minimumScore: mode === 'align' ? 0 : minimumGap,
    choose,
    score,
    clearsMove,
    place,
    candidates,
  };
};

/**
 * Make room for nearby labels by testing bounded moves of their dots and
 * neighboring blockers. Reserve geometry for potential lattice links so the
 * dots can stay in place when wormholes are revealed.
 */
const fitSectorGeometry = (
  options: FitOptions,
  mode: 'lattice' | 'visible' | 'strict' | 'align' = 'lattice',
  targetClearance = labelClearance,
) => {
  const { points: original, cells, gates, radius, width, height } = options;
  const align = mode === 'align';
  const precise = mode === 'strict' || align;
  const expansion = mode !== 'lattice';
  const allEdges = precise ? gates : latticeEdges(cells);
  const spacious = width >= 1400 && height >= 700;
  const targetLimit = spacious ? 12 : 6;
  const latticeClearance = spacious ? labelClearance : 10;
  const maximumSeedClearance = expansion ? 6 : latticeClearance;
  const stages = precise
    ? [targetClearance]
    : seedClearances.filter((clearance) => clearance <= maximumSeedClearance);
  let shiftLengths: number[];

  if (precise) {
    shiftLengths = align
      ? [4, 8, 12, 16, 24, 32]
      : [4, 8, 12, 16, 24, 32, 40, 48, 56, 64, 72, 84, 96];
  } else {
    shiftLengths = expansion
      ? [8, 16, 24, 32, 40, 48, 56, 64]
      : [8, 16, 24, 32, 40];
  }

  const directions = precise
    ? preciseBearings.filter((_, index) => index % 3 === 0)
    : shiftDirections;
  const shifts = shiftLengths.flatMap((amount) =>
    directions.map((direction) => Vec.scale(direction, amount)),
  );
  const maximumShiftSquared = square(shiftLengths.at(-1)! + 4);

  let best: GeometryFit = {
    points: original,
    labelCount: 0,
    clearance: 6,
  };

  for (const clearance of stages) {
    const points = [...original];
    const legalMove = geometryCheck(points, allEdges, options);
    const pass = labelPass(options, points, clearance, precise ? mode : 'seed');

    const threshold = align ? 4 : radius + 12;
    const edgeDeficit = ([from, to]: Edge) =>
      axisDeficit(points[from], points[to]);
    const axisCost = (index: number) =>
      align
        ? 50 *
          pass.changedLinks[index].reduce(
            (cost, edge) => cost + edgeDeficit(edge),
            0,
          )
        : 0;
    const cost = (index: number) =>
      pass.score(pass.labels.get(index)) + axisCost(index);
    const order = points
      .map((_, index) => index)
      .sort((a, b) => cost(b) - cost(a));
    const moveTargets = order
      .filter((index) => cost(index) > threshold)
      .filter(
        (index, rank) =>
          mode === 'strict' || rank < targetLimit || axisCost(index) > 0,
      );

    for (const index of moveTargets) {
      const oldCost = cost(index);
      const previousAxisCost = axisCost(index);

      if (oldCost <= threshold) continue;

      const neighbors = align
        ? pass.changedLinks[index]
            .filter((edge) => edgeDeficit(edge) > 0)
            .map(([from, to]) => (from === index ? to : from))
        : order.filter(
            (i) =>
              i !== index &&
              Vec.distanceSquared(points[index], points[i]) <= square(145),
          );

      const nearby = [index, ...neighbors].map((moved) => ({
        moved,
        oldLabelCost: pass.score(pass.labels.get(moved)),
        oldAxisCost: axisCost(moved),
        fixed: [...pass.labels.values()].filter(
          (label) => label.index !== index && label.index !== moved,
        ),
      }));

      let winner:
        | { moved: number; position: Vec.Value; label: Label; other?: Label }
        | undefined;

      let bestCost = oldCost - 0.5;

      for (const shift of shifts) {
        const movementCost = Vec.length(shift) / 6;

        for (const { moved, fixed, oldLabelCost, oldAxisCost } of nearby) {
          const previous = points[moved];
          const position = Vec.add(previous, shift);

          if (
            Vec.distanceSquared(position, original[moved]) >
              maximumShiftSquared ||
            !legalMove(moved, position)
          ) {
            continue;
          }

          points[moved] = position;

          const nextAxisCost = axisCost(moved);
          const moveCost = (own: number, other: number) =>
            own +
            (moved === index ? 0 : other - oldLabelCost) +
            movementCost +
            previousAxisCost +
            nextAxisCost -
            oldAxisCost;

          if (
            moveCost(pass.minimumScore, pass.minimumScore) < bestCost &&
            fixed.every((label) => pass.clearsMove(label, moved))
          ) {
            const label = pass.choose(pass.candidates(index), fixed);
            const other =
              label && moved !== index
                ? pass.choose(pass.candidates(moved), fixed, label)
                : undefined;
            const cost = moveCost(pass.score(label), pass.score(other));

            // A moved neighbor cannot keep its old label at the old position.
            const keepsLabels =
              moved === index || other || !pass.labels.has(moved);

            if (keepsLabels && label && cost < bestCost) {
              winner = { moved, position, label, other };
              bestCost = cost;
            }
          }

          points[moved] = previous;
        }
      }

      if (winner) {
        points[winner.moved] = winner.position;
        pass.labels.set(index, winner.label);

        if (winner.other) pass.labels.set(winner.moved, winner.other);
      }
    }

    if (pass.labels.size > best.labelCount) {
      best = {
        points,
        labelCount: pass.labels.size,
        clearance,
        labels: align ? [...pass.labels.values()] : undefined,
      };

      if (pass.labels.size === points.length) break;
    }
  }

  return best;
};

const fitGeometrySeed = (options: FitOptions, geometry: GeometryFit) => {
  const countLabels = ({ points, clearance }: GeometryFit) => {
    let best = 0;

    for (const spacing of seedClearances) {
      if (spacing > clearance) continue;

      const pass = labelPass(options, points, spacing);

      best = Math.max(best, pass.labels.size);

      if (best === points.length) break;
    }

    return best;
  };

  let labelCount = countLabels(geometry);

  // Reuse the seed positions when there is room for every label.
  for (const points of new Set([geometry.points, options.points])) {
    if (labelCount === points.length) break;

    const refitted = fitSectorGeometry({ ...options, points }, 'visible');
    const count = countLabels(refitted);

    if (count > labelCount) {
      geometry = refitted;
      labelCount = count;
    }
  }

  return geometry.points;
};

const repairLabelSpacing = (options: FitOptions, points: Vec.Value[]) => {
  const { gates } = options;
  const pass = labelPass(options, points, labelClearance, 'strict');
  const legalMove = geometryCheck(points, gates, options);

  const missing = points.flatMap((_, index) =>
    pass.labels.has(index) ? [] : [index],
  );

  for (const index of missing) {
    if (pass.labels.has(index)) continue;

    const count = pass.labels.size;
    const neighbors = points.flatMap((point, neighbor) =>
      Vec.distanceSquared(point, points[index]) < square(165) ? [neighbor] : [],
    );

    // A move can make room by reflowing a nearby label as well as the missing one.
    repair: for (let distance = 2; distance <= 80; distance += 2) {
      for (const neighbor of neighbors) {
        const previous = points[neighbor];

        for (const direction of bearings) {
          const moved = Vec.add(previous, Vec.scale(direction, distance));

          if (!legalMove(neighbor, moved)) continue;

          points[neighbor] = moved;

          if (!pass.candidates(index).next().done) {
            pass.place(neighbor);

            if (pass.labels.size > count) break repair;
          }

          points[neighbor] = previous;
        }
      }
    }

    pass.place();
  }

  return [...pass.labels.values()];
};

export const fitSectorMap = (
  options: FitOptions,
  previous?: { lattice: GeometryFit; points: Vec.Value[] },
  expandedPoints?: Vec.Value[],
) => {
  const lattice = previous?.lattice ?? fitSectorGeometry(options);

  const visible = {
    ...options,
    gates: [...options.gates, ...options.wormholes],
  };

  const valid = (points: Vec.Value[]) => {
    const legalMove = geometryCheck(points, visible.gates, options);

    return points.every((point, index) => legalMove(index, point));
  };

  let start = previous?.points;

  if (!start || !valid(start)) {
    start = valid(lattice.points) ? lattice.points : options.points;
  }

  const finish = (points: Vec.Value[], labels: Label[]) => {
    // Reuse the feasible layout when another link is discovered.
    const geometry = { lattice, points };

    const aligned = fitSectorGeometry({ ...visible, points }, 'align');

    if (aligned.labels && aligned.labels.length >= labels.length) {
      points = aligned.points;
      labels = aligned.labels;
    }

    return {
      geometry,
      points,
      labels,
    };
  };

  let points = start;
  const pass = labelPass(visible, points, labelClearance, 'strict');

  let labels = [...pass.labels.values()];
  const reflow =
    expandedPoints && labels.length < points.length && valid(expandedPoints)
      ? fitSectorReflow({ ...visible, points: expandedPoints })
      : undefined;

  if (reflow?.labels.length === points.length) {
    return finish(reflow.points, reflow.labels);
  }

  if (labels.length < points.length) {
    const seed = fitGeometrySeed(visible, lattice);
    const origin = valid(seed) ? seed : start;
    const refitted = fitSectorGeometry(
      { ...visible, points: origin },
      'strict',
    );
    const moved = [...refitted.points];
    const repacked = repairLabelSpacing(visible, moved);

    if (repacked.length > labels.length) {
      points = moved;
      labels = repacked;
    }
  }

  return reflow && reflow.labels.length > labels.length
    ? finish(reflow.points, reflow.labels)
    : finish(points, labels);
};

/**
 * Open up a crowded graph in stages. Only return label placements checked at
 * the final clearance, using the first pass to make room across the graph.
 */
const fitSectorReflow = (options: FitOptions) => {
  const seed = fitSectorGeometry(options, 'strict', 20);
  const { points } = fitSectorGeometry(
    { ...options, points: seed.points },
    'strict',
  );
  const pass = labelPass(options, points, labelClearance, 'strict');

  return {
    points,
    labels: [...pass.labels.values()],
  };
};
