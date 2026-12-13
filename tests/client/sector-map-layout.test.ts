import assert from 'node:assert/strict';
import { fitSectorMap } from '../../src/client/ui/sector-map-layout';
import * as Vec from '../../src/client/utilities/vector';

const options: Parameters<typeof fitSectorMap>[0] = {
  points: [
    Vec.create(55, 80),
    Vec.create(125, 85),
    Vec.create(195, 78),
    Vec.create(260, 82),
    Vec.create(290, 151),
  ],
  cells: [
    [0, 0],
    [1, 0],
    [2, 0],
    [3, 0],
    [2, 1],
  ],
  gates: [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 4],
  ],
  wormholes: [[2, 4]],
  enabledCount: 5,
  width: 350,
  height: 214,
  radius: 7,
  selectionExtent: 11.5,
  linkWidth: 3,
  measureLabel: () => 66,
  labelBounds: () => [-31, -9, 34, 6],
};

const isolated = fitSectorMap({
  ...options,
  points: [Vec.create(175, 107)],
  cells: [[0, 0]],
  gates: [],
  wormholes: [],
  enabledCount: 1,
});

assert.equal(isolated.labels.length, 1);
assert(Math.abs(isolated.labels[0].gap - options.radius - 8) < 0.000001);

// Fitting all five labels here requires moving a neighbor of the blocked marker.
const crowded = {
  ...options,
  width: 310,
  height: 106,
  points: [
    Vec.create(55, 50),
    Vec.create(125, 55),
    Vec.create(195, 48),
    Vec.create(260, 52),
    Vec.create(290, 91),
  ],
};

for (const map of [{ ...options, wormholes: [] }, options, crowded]) {
  const result = fitSectorMap(map);
  const links = [...map.gates, ...map.wormholes];

  assert.equal(result.labels.length, map.points.length);

  for (const [from, to] of links) {
    const { x, y } = Vec.subtract(result.points[from], result.points[to]);
    const axisAngle = Math.atan2(
      Math.min(Math.abs(x), Math.abs(y)),
      Math.max(Math.abs(x), Math.abs(y)),
    );

    assert(axisAngle >= Math.PI / 30, 'nearly aligned links tilt off the axes');
  }

  for (const [index, label] of result.labels.entries()) {
    const { left, top, right, bottom } = label.box;
    const bounds = map.labelBounds(label.index);
    const gapToBox = (x: number, y: number) =>
      Math.hypot(
        Math.max(0, left - x, x - right),
        Math.max(0, top - y, y - bottom),
      );

    assert(
      left >= 3 &&
        top >= 3 &&
        right <= map.width - 3 &&
        bottom <= map.height - 3,
    );
    assert(Math.abs(left - (label.position.x + bounds[0])) < 0.000001);
    assert(Math.abs(top - (label.position.y + bounds[1])) < 0.000001);

    result.points.forEach(({ x, y }, sector) => {
      const radius = sector === label.index ? map.radius : map.selectionExtent;
      const gap = gapToBox(x, y) - radius;

      if (label.index === sector) {
        assert(
          gap >= 7 - 0.000001 && gap <= 9.000001,
          'label stays about eight pixels from its marker',
        );
      } else {
        assert(gap >= 24 - 0.000001, 'label clears unrelated markers');
      }
    });

    for (const [from, to] of links) {
      const start = result.points[from];
      const end = result.points[to];
      const samples = Math.ceil(Vec.distance(start, end) * 4);
      const related = label.index === from || label.index === to;
      const minimum = (related ? 4 : 24) + map.linkWidth / 2;

      for (let step = 0; step <= samples; step++) {
        const x = start.x + ((end.x - start.x) * step) / samples;
        const y = start.y + ((end.y - start.y) * step) / samples;

        assert(
          gapToBox(x, y) >= minimum - 0.000001,
          'label clears the link stroke',
        );
      }
    }

    for (const { box } of result.labels.slice(index + 1)) {
      assert(
        Math.hypot(
          Math.max(0, left - box.right, box.left - right),
          Math.max(0, top - box.bottom, box.top - bottom),
        ) >=
          24 - 0.000001,
      );
    }
  }
}
