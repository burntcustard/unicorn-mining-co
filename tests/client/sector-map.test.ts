import assert from 'node:assert/strict';
import { renderSectorMap, mapRange } from '../../src/client/ui/sector-map';
import { createPlayerShip } from '../../src/client/objects/create-ship';
import { createWorld } from '../../src/client/simulation/world';
import { colors } from '../../src/specs/colors';
import * as Vec from '../../src/client/utilities/vector';

const ship = createPlayerShip(createWorld());
const labels: string[] = [];
const labelColors: string[] = [];
const wormholeMarks: [string, number, number][] = [];
const arcs: number[][] = [];
const clips: number[][] = [];
const translations: number[][] = [];
let depth = 0;
let sides = 0;
const orangeShapes: number[] = [];
const targetShapes: number[] = [];

class MarkerPath {
  corners = 0;
  moveTo() {
    this.corners++;
  }
  lineTo() {}
}

Object.assign(globalThis, { Path2D: MarkerPath });

const ctx = {
  clearRect() {},
  save() {
    depth++;
  },
  restore() {
    depth--;
  },
  beginPath() {
    sides = 0;
  },
  clip() {
    clips.push(arcs.at(-1)!);
  },
  stroke(path?: MarkerPath) {
    if (path && ctx.strokeStyle === colors.violet[2]) {
      targetShapes.push(path.corners);
    }

    if (ctx.strokeStyle !== colors.orange[2]) return;

    if (path) {
      orangeShapes.push(path.corners);
    } else if (sides) {
      orangeShapes.push(sides);
    }
  },
  fill() {},
  closePath() {},
  moveTo() {
    sides++;
  },
  lineTo() {
    sides++;
  },
  rotate() {},
  scale() {},
  strokeText() {},
  measureText() {
    return {
      width: 52,
      actualBoundingBoxLeft: -1,
      actualBoundingBoxRight: 5,
      actualBoundingBoxAscent: 5,
      actualBoundingBoxDescent: 1,
    };
  },
  fillText(text: string, x: number, y: number) {
    if (text === '?') {
      wormholeMarks.push([ctx.fillStyle as string, x, y]);
      return;
    }

    labels.push(text);
    labelColors.push(ctx.fillStyle as string);
  },
  arc(x: number, y: number, radius: number) {
    arcs.push([x, y, radius]);
  },
  translate(x: number, y: number) {
    translations.push([x, y]);
  },
} as unknown as CanvasRenderingContext2D;

Vec.setXY(ship.position, 1000, 2000);

const field = {
  kind: 'field' as const,
  id: 20,
  position: Vec.create(3000, 4000),
  radius: 2500,
  name: '',
  definitionId: '',
  color: '',
};

Object.defineProperty(field, 'shapeOutline', {
  get() {
    throw new Error('Map must not read asteroid geometry');
  },
});

const markers = [
  field,
  {
    kind: 'ship' as const,
    id: ship.id,
    position: ship.position,
    radius: 0,
    name: 'Stale own name',
    senderRole: 'owner',
    definitionId: '',
    color: '#fff',
  },
  {
    kind: 'ship' as const,
    id: 99,
    position: Vec.create(4000, 2000),
    radius: 0,
    name: 'Other Pilot',
    senderRole: 'admin',
    definitionId: '',
    color: '#3f7',
  },
  ...(['station', 'jumpGate', 'wormhole'] as const).map((kind, id) => ({
    kind,
    id: id + 30,
    position: Vec.create(2000, 3000),
    radius: 0,
    name: '',
    definitionId: 'corral-6',
    color: '',
  })),
];

const options = {
  ctx,
  ship,
  poses: new Map([[99, { position: Vec.create(5000, 2000), rotation: 0 }]]),
  mapCenter: Vec.clone(ship.position),
  mapMarkers: markers,
  displayName: 'Your Pilot',
  displayScale: 1,
};

renderSectorMap(options);
assert.deepEqual(
  clips,
  [[300, 300, 298]],
  'all map drawing is clipped to the circular viewport',
);
assert.deepEqual(
  labels,
  ['Other Pilot', 'Your Pilot'],
  'players are labeled once, including your own ship',
);
assert.deepEqual(
  labelColors,
  ['#4df', '#ff0'],
  'labels use player roles, including your own',
);
assert.deepEqual(
  wormholeMarks,
  [[colors.white[2], -3, 2]],
  'the untraveled wormhole centers the white question mark by its visible bounds',
);
assert(
  arcs.some(([, , radius]) => radius === (2500 * 296) / mapRange),
  'field circles show their real radius',
);
assert(
  translations.some(([x, y]) => x === (4000 * 296) / mapRange && y === 0),
  'nearby players use their smoothed poses',
);
assert.equal(
  depth,
  0,
  'map clipping and nested marker transforms are restored',
);
labels.length = arcs.length = translations.length = wormholeMarks.length = 0;
options.mapCenter.x += 6000;
renderSectorMap({ ...options, traversedWormholeIds: new Set([32]) });
assert(
  translations.some(([x, y]) => x === (-6000 * 296) / mapRange && y === 0),
  'panning moves your own marker away from the map center',
);
assert.deepEqual(wormholeMarks, [], 'a traversed wormhole shows only its ring');
assert.equal(depth, 0);

const pointer = Vec.create((-2000 * 296) / (mapRange / 2), 0);

assert.equal(
  renderSectorMap({
    ...options,
    range: mapRange / 2,
    pointer,
    target: markers[2],
  }),
  markers[2],
  'a click follows the rendered pose after zoom and pan',
);

assert.deepEqual(targetShapes, [6], 'the targeted pilot gets violet corners');

// At maximum zoom the arrow is inside the rim even when its station is not.
const station = { ...markers[3], position: Vec.create(-7000, 2000) };
const distant = { ...station, id: 33, position: Vec.create(-40000, 2000) };

const zoomed = {
  ...options,
  range: mapRange / 4,
  displayScale: 2,
  pointer: Vec.create(-282, 0),
};

assert.equal(
  renderSectorMap({ ...zoomed, mapMarkers: [station, distant] }),
  station,
  'a suppressed station arrow cannot take the click from a visible one',
);
assert.equal(
  renderSectorMap({ ...zoomed, mapMarkers: [distant] }),
  undefined,
  'a suppressed arrow leaves the rim empty',
);
assert.equal(
  renderSectorMap({ ...zoomed, mapMarkers: [distant], target: distant }),
  distant,
  'targeting a distant station makes its arrow visible and selectable',
);

for (const marker of markers) {
  const pointed = renderSectorMap({
    ...options,
    mapCenter: marker.position,
    pointer: Vec.create(),
    mapMarkers: [marker],
    poses: new Map(),
  });

  assert.equal(
    pointed,
    marker === field || marker.id === ship.id ? undefined : marker,
    'only other pilots, stations and portals are targetable',
  );
}

// Docked contacts share the station label area and have no ship marker.
ship.dockedTo = 30;
markers[1].definitionId = '30';
markers[1].name = 'Your Pilot';
markers[2].definitionId = '30';
labels.length = labelColors.length = translations.length = 0;
assert.equal(
  renderSectorMap({ ...options, range: mapRange / 2, pointer }),
  undefined,
  'docked players have no targetable contact',
);
assert.deepEqual(labels, ['Your Pilot', 'Other Pilot']);
assert.deepEqual(labelColors, ['#ff0', '#4df']);
assert.equal(depth, 0);
ship.dockedTo = undefined;
markers[1].definitionId = markers[2].definitionId = '';

// Grid lines stay anchored to world coordinates as the viewport zooms.
for (const range of [mapRange, mapRange * 2]) {
  const lines: number[] = [];
  let grid = true;

  const gridContext = Object.assign(
    Object.create(ctx) as CanvasRenderingContext2D,
    {
      moveTo(x: number, y: number) {
        if (grid && y === -300) lines.push(x);
      },
      stroke() {
        grid = false;
      },
    },
  );

  renderSectorMap({
    ...options,
    ctx: gridContext,
    mapCenter: Vec.create(),
    range,
  });

  assert(lines.includes(0));
  assert(lines.includes((10000 * 296) / range));
}

// Panning changes the bearing on the map, but distances stay relative to the ship.
const nextPortal = {
  ...markers[4],
  position: Vec.create(41000, 2000),
  radius: 100,
};

for (const x of [1000, 7000, 41000]) {
  labels.length = labelColors.length = orangeShapes.length = 0;

  const pointed = renderSectorMap({
    ...options,
    mapCenter: Vec.create(x, 2000),
    mapMarkers: [nextPortal],
    nextPortal,
    pointer: Vec.create(290, 0),
  });

  const waypoint = labelColors.indexOf(colors.orange[2]);

  if (x === 41000) {
    assert.deepEqual(orangeShapes, [6]);
    assert.equal(waypoint, -1);
    assert.equal(pointed, undefined);
  } else {
    assert.deepEqual(orangeShapes, [3]);
    assert.equal(labels[waypoint], '40km');
    assert.equal(pointed, nextPortal);
  }

  assert.equal(depth, 0);
}

// Panning away can put even a nearby waypoint outside the viewport.
for (const [distance, label] of [
  [999, '999m'],
  [1000, '1km'],
  [1499, '1km'],
  [1500, '2km'],
] as const) {
  const portal = {
    ...nextPortal,
    position: Vec.create(
      ship.position.x + distance + nextPortal.radius,
      ship.position.y,
    ),
  };

  labels.length = labelColors.length = 0;

  renderSectorMap({
    ...options,
    mapCenter: Vec.create(-40000, 0),
    mapMarkers: [portal],
    nextPortal: portal,
  });

  assert.equal(labels[labelColors.indexOf(colors.orange[2])], label);
}
