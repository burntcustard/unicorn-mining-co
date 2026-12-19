import * as Vec from '../../src/client/utilities/vector';
import { colors } from '../../src/specs/colors';
import { type Ship } from '../../src/client/objects/ship';
import assert from 'node:assert/strict';
import { minimapRange, renderMinimap } from '../../src/client/ui/minimap';
import { renderSectorMap } from '../../src/client/ui/sector-map';
import { type GameObject } from '../../src/client/objects/game-object';

class MarkerPath {
  corners: number[][][] = [];
  moveTo(x: number, y: number) {
    this.corners.push([[x, y]]);
  }
  lineTo(x: number, y: number) {
    this.corners.at(-1)!.push([x, y]);
  }
}

Object.assign(globalThis, { Path2D: MarkerPath });

const contacts: number[][] = [];
const rotations: number[] = [];
const scales: number[][] = [];
let depth = 0;
let points: number[][] = [];

const strokes: { points: number[][]; width: number; color: string }[] = [];

const fills: number[][][] = [];
const fillColors: string[] = [];
const draws: string[] = [];
const closed: number[][][] = [];

const labels: { text: string; color: string }[] = [];

const arcs: {
  x: number;
  y: number;
  radius: number;
  color: string;
  fill: string;
}[] = [];

const ctx = {
  clearRect() {},
  save() {
    depth++;
  },
  restore() {
    depth--;
  },
  translate(x: number, y: number) {
    contacts.push([x, y]);
  },
  rotate(angle: number) {
    rotations.push(angle);
  },
  scale(x: number, y: number) {
    scales.push([x, y]);
  },
  beginPath() {
    points = [];
  },
  arc(this: CanvasRenderingContext2D, x: number, y: number, radius: number) {
    arcs.push({
      x,
      y,
      radius,
      color: this.strokeStyle as string,
      fill: this.fillStyle as string,
    });
  },
  fill(this: CanvasRenderingContext2D) {
    draws.push('fill');
    fills.push([...points]);
    fillColors.push(this.fillStyle as string);
  },
  strokeText() {},
  measureText() {
    return {
      width: 44,
      actualBoundingBoxLeft: -1,
      actualBoundingBoxRight: 5,
      actualBoundingBoxAscent: 5,
      actualBoundingBoxDescent: 1,
    };
  },
  fillText(this: CanvasRenderingContext2D, text: string) {
    labels.push({ text, color: this.fillStyle as string });
  },
  stroke(this: CanvasRenderingContext2D, path?: MarkerPath) {
    if (path) {
      assert.deepEqual(
        path.corners.map((corner) => corner.length),
        [3, 3, 3, 3, 3, 3],
        'six separate two-line corners',
      );
    }

    draws.push('stroke');

    strokes.push({
      points: path?.corners.flat() ?? [...points],
      width: this.lineWidth,
      color: this.strokeStyle as string,
    });
  },
  clip() {},
  moveTo(x: number, y: number) {
    points.push([x, y]);
  },
  lineTo(x: number, y: number) {
    points.push([x, y]);
  },
  setLineDash() {},
  closePath() {
    closed.push(points);
  },
} as unknown as CanvasRenderingContext2D;

const object = (id: number, kind: string, x: number, extra = {}) =>
  ({
    id,
    kind,
    radius: 20,
    position: { x, y: 0 },
    rotation: 0,
    shades: colors.white,
    ...extra,
  }) as unknown as GameObject;

const hullPoints = [
  [-3, -5],
  [9, 0],
  [-3, 5],
  [-1, 0],
];

const secondHullPoints = [
  [-3, -5],
  [-3, 5],
  [-9, 0],
];

const ship = object(1, 'ship', 100, {
  shades: colors.cyan,
  segments: [
    {
      hull: true,
      module: {},
      health: 1,
      points: hullPoints,
      localPosition: { x: 0, y: 0 },
    },
    {
      hull: true,
      module: {},
      health: 1,
      points: secondHullPoints,
      localPosition: { x: 0, y: 0 },
    },
    {
      hull: false,
      module: { drillTip: {} },
      health: 1,
      points: [
        [0, 0],
        [50, 0],
        [0, 3],
      ],
      localPosition: { x: 0, y: 0 },
    },
  ],
}) as Ship;

const visible = object(2, 'asteroid', 200);

Object.defineProperties(visible, {
  shapeOutline: {
    get() {
      throw new Error('Radar must not read asteroid geometry');
    },
  },
  rotation: {
    get() {
      throw new Error('Radar must not read asteroid rotation');
    },
  },
});

const smoothed = object(3, 'ship', 10000);

renderMinimap({
  ctx,
  ship,
  objects: [
    ship,
    visible,
    smoothed,
    object(4, 'item', 200, { buried: true }),
    object(5, 'ship', 200, { dead: true }),
    object(6, 'projectile', 200),
    object(7, 'asteroid', 10000),
    object(8, 'station', 300, { definitionId: 'corral-6' }),
    object(9, 'item', 400),
    object(10, 'jumpGate', 500),
    object(11, 'asteroid', 150 + minimapRange - 1),
  ],
  poses: new Map([
    [ship.id, { position: { x: 150, y: 0 }, rotation: 1.5 }],
    [smoothed.id, { position: { x: 250, y: 0 }, rotation: 0.75 }],
  ]),
});

assert.equal(
  contacts.length,
  7,
  'only visible supported contacts within radar range are drawn',
);
assert.deepEqual(
  contacts[1],
  [(50 * 148) / minimapRange, 0],
  'contacts are relative to rendered ship position',
);
assert.deepEqual(
  contacts[2],
  [(100 * 148) / minimapRange, 0],
  'remote contacts use smoothed positions',
);
assert(!rotations.includes(0.75), 'remote ship triangles keep a fixed heading');
assert.equal(
  rotations.at(-1),
  1.5,
  'center arrow uses the rendered player heading',
);
assert.equal(depth, 0, 'map clipping and transforms are restored');
assert.deepEqual(
  strokes[0].points.slice(-4),
  [
    [-148, 0],
    [148, 0],
    [0, -148],
    [0, 148],
  ],
  'map guides include horizontal and vertical diameters in the ring stroke',
);
assert.equal(strokes[0].width, 2, 'map guides have a 2px stroke');

const iconRadius = Math.max(
  ...strokes
    .find(({ points, color }) => points.length === 6 && color === '#3f7')!
    .points.map(([x, y]) => Math.hypot(x, y)),
);

assert(
  arcs.some(
    ({ radius, fill }) =>
      radius < iconRadius * 0.85 && radius > 0 && fill === '#fff',
  ),
  'asteroids use white circles smaller than the previous outline markers',
);
assert(
  strokes.some(({ points, color }) => points.length === 6 && color === '#3f7'),
  'six-sided Corral stations retain their hexagonal icon',
);
assert(
  Math.max(
    ...[...hullPoints, ...secondHullPoints].map(([x, y]) => Math.hypot(x, y)),
  ) *
    scales.at(-1)![0] >
    iconRadius,
  'the player hull is larger than other contacts',
);
assert.deepEqual(
  fills.at(-1),
  [...hullPoints, ...secondHullPoints],
  'the center marker fills all hull segments together without module geometry',
);
assert.deepEqual(
  strokes.at(-1)!.points,
  fills.at(-1),
  'the outline follows the full player hull',
);
assert(
  strokes.at(-1)!.color.startsWith('#000'),
  'the player hull has a dark outline',
);
assert(
  Math.abs((strokes.at(-1)!.width * scales.at(-1)![0]) / 2 - 2) < 1e-8,
  'the visible player outline matches other map outlines after scaling and filling',
);
assert.deepEqual(
  draws.slice(-2),
  ['stroke', 'fill'],
  'the outlined player hull is drawn above every map contact',
);

assert(
  contacts.at(-1)![0] > 147 && contacts.at(-1)![0] < 148,
  'retained contacts near the unload limit reach the map edge',
);

const portalRingColors = new Map<string, string[]>();

for (const kind of [
  'asteroid',
  'station',
  'ship',
  'craft',
  'item',
  'jumpGate',
  'wormhole',
]) {
  const contact = object(100, kind, 200, {
    rotation: 0.5,
    shapeOutline: [
      [20, 0],
      [5, 14],
      [-12, 10],
      [-15, -8],
      [7, -12],
    ],
  });

  const drawContact = (
    target?: GameObject,
    traversedWormholeIds?: ReadonlySet<number>,
  ) => {
    strokes.length = 0;
    fills.length = 0;
    arcs.length = 0;
    labels.length = 0;
    ctx.lineWidth = 1;
    ctx.strokeStyle = '#000';

    renderMinimap({
      ctx,
      ship,
      objects: [contact],
      poses: new Map(),
      target,
      traversedWormholeIds,
    });

    return {
      strokes: [...strokes],
      arcs: [...arcs],
      fills: [...fills],
      labels: [...labels],
    };
  };

  const normal = drawContact();
  const targeted = drawContact(contact);

  if (kind === 'asteroid' || kind === 'item') {
    assert.equal(normal.strokes.length, 3, `${kind}: dots have an outline`);
    assert.equal(
      normal.fills[0].length,
      0,
      `${kind}: dots use no polygon vertices`,
    );
    assert.equal(normal.arcs.at(-1)!.radius, 4, `${kind}: dots share a size`);
    assert.equal(
      normal.arcs.at(-1)!.fill,
      kind === 'item' ? '#4df' : '#fff',
      `${kind}: item dots are cyan and asteroid dots are white`,
    );
  }

  const markerStrokes = normal.strokes.slice(1, -1);
  const outline = markerStrokes.find(({ points }) => points.length);

  if (kind === 'jumpGate' || kind === 'wormhole') {
    const polygons = markerStrokes
      .filter(({ points, color }) => points.length && !color.startsWith('#000'))
      .map(({ points, color }) => [points.length, color]);
    const ring = normal.arcs.filter(
      ({ radius, color }) =>
        radius <= iconRadius + 1e-8 && !color.startsWith('#000'),
    );
    const ringColors = ring.map(({ color }) => color);

    assert.deepEqual(
      polygons,
      kind === 'jumpGate' ? [[8, '#fff']] : [],
      `${kind}: only jump gates have a white octagon`,
    );
    assert(
      new Set(ringColors).size > 1 &&
        ring.every(({ radius }) => radius > 0 && radius < iconRadius),
      `${kind}: the colorful ring fits inside the marker radius`,
    );
    assert.deepEqual(
      normal.labels,
      kind === 'wormhole' ? [{ text: '?', color: colors.white[2] }] : [],
      `${kind}: the white question mark identifies an untraveled wormhole`,
    );

    if (kind === 'wormhole') {
      assert.deepEqual(
        drawContact(undefined, new Set([contact.id])).labels,
        [],
        'a traversed wormhole shows the ring without a question mark',
      );
    }

    portalRingColors.set(kind, ringColors);
  }

  const radius =
    kind === 'asteroid' || kind === 'item'
      ? normal.arcs.at(-1)!.radius
      : outline
        ? Math.max(...outline.points.map(([x, y]) => Math.hypot(x, y)))
        : normal.arcs.at(-1)!.radius;

  assert(
    kind === 'asteroid' || kind === 'item' || kind === 'wormhole'
      ? radius > 0 && radius < iconRadius
      : Math.abs(radius - iconRadius) < 1e-8,
    `${kind}: the contact icon has the expected radius`,
  );
  const filled = ['asteroid', 'item', 'ship', 'craft'].includes(kind);

  assert(
    markerStrokes.every(
      ({ width, color }) =>
        width === (color.startsWith('#000') ? (filled ? 4 : 6) : 2),
    ),
    `${kind}: contacts include a 2px dark border`,
  );
  const highlight = targeted.strokes.filter(
    ({ points, color }) => points.length === 18 && color === '#e6f',
  );

  assert.equal(
    highlight.length,
    1,
    `${kind}: target highlight has six open corners`,
  );
  assert.deepEqual(
    targeted.strokes.filter(({ points }) => points.length !== 18),
    normal.strokes,
    `${kind}: targeting preserves the icon outline and color`,
  );
  assert.deepEqual(
    targeted.arcs,
    normal.arcs,
    `${kind}: targeting adds no circular highlight`,
  );
}

assert.deepEqual(
  portalRingColors.get('wormhole'),
  portalRingColors.get('jumpGate'),
  'wormholes and jump gates use the same ring colors',
);

arcs.length = 0;
fills.length = 0;
contacts.length = 0;

renderMinimap({
  ctx,
  ship,
  objects: [visible],
  poses: new Map(),
  asteroidPositions: [
    { x: ship.position.x + minimapRange - 1, y: 0 },
    { x: ship.position.x + minimapRange + 1, y: 0 },
    { x: ship.position.x + minimapRange * (155 / 148), y: 0 },
  ],
});

const radarContacts = arcs.filter(({ radius }) => radius < 10);

assert.equal(
  radarContacts.length,
  2,
  'position-only contacts remain until their entire dot clears the map',
);
assert(
  radarContacts[0].x > 147,
  'unloaded asteroid positions reach the radar edge',
);
assert(
  radarContacts[1].x > 148,
  'asteroid dots whose centers are outside the map still reach the clip',
);
assert.equal(
  contacts.length,
  1,
  'full asteroid entities do not duplicate position-only contacts',
);

contacts.length = 0;

renderMinimap({
  ctx,
  ship,
  objects: [visible, object(80, 'asteroid', 300)],
  poses: new Map(),
  asteroidPositions: [visible.position],
  targets: [visible.id],
});

assert.equal(
  contacts.length,
  2,
  'only the mission target needs a full contact',
);

for (const clientWidth of [300, 150]) {
  Object.defineProperty(ctx, 'canvas', {
    value: { clientWidth },
    configurable: true,
  });

  const displayScale = 300 / clientWidth;

  for (const kind of ['asteroid', 'item', 'ship', 'station']) {
    for (const targeted of [false, true]) {
      const markerRadius =
        (targeted ? 16 : kind === 'asteroid' || kind === 'item' ? 6 : 10) *
        displayScale;

      for (const overlap of [-0.5, 0.5]) {
        const contact = object(
          100,
          kind,
          ship.position.x +
            ((148 + markerRadius + overlap) * minimapRange) / 148,
        );

        contacts.length = labels.length = 0;

        renderMinimap({
          ctx,
          ship,
          objects: [contact],
          poses: new Map(),
          target: targeted ? contact : undefined,
        });

        assert.equal(
          contacts[1]?.[0] > 148,
          overlap < 0,
          `${clientWidth}px ${kind}${targeted ? ' target' : ''}: only fully outside markers are culled`,
        );

        if (kind === 'station' && overlap > 0) {
          assert.equal(labels.length, 1);
          const arrowColor = targeted ? colors.violet[2] : colors.green[2];

          assert.equal(labels[0].color, arrowColor);
          assert.match(labels[0].text, /^[34]km$/);
          assert.deepEqual(contacts[1], [148 / displayScale - 8, 0]);
          const arrow = strokes.findLast(({ color }) => color === arrowColor)!;

          assert.equal(arrow.width, 2);
          assert.deepEqual(arrow.points, [
            [5, 0],
            [0, -5],
            [0, 5],
          ]);
        }
      }
    }
  }

  arcs.length = 0;
  const padding = (6 * displayScale * minimapRange) / 148;

  renderMinimap({
    ctx,
    ship,
    objects: [],
    poses: new Map(),
    asteroidPositions: [
      { x: ship.position.x + minimapRange + padding / 2, y: 0 },
      { x: ship.position.x + minimapRange + padding + 1, y: 0 },
    ],
  });

  assert.equal(
    arcs.filter(({ radius }) => radius < 10).length,
    1,
    `${clientWidth}px: streamed asteroid dots retain their overlapping edge`,
  );
}

fillColors.length = 0;

renderMinimap({
  ctx,
  ship,
  objects: [object(99, 'ship', 200, { shades: colors.green })],
  poses: new Map(),
});

assert.deepEqual(
  fillColors,
  [colors.green[2], colors.cyan[2]],
  'neutral and player ship markers match their hull paint',
);

const station = object(101, 'station', 200, { definitionId: 'corral-6' });
const dockingShip = object(102, 'ship', 200, { shades: colors.green });

for (const dockedTo of [station.id, undefined]) {
  ship.dockedTo = dockingShip.dockedTo = dockedTo;
  contacts.length = 0;
  fillColors.length = 0;
  strokes.length = 0;

  renderMinimap({
    ctx,
    ship,
    objects: [ship, station, dockingShip],
    poses: new Map(),
    target: dockingShip,
  });

  assert.equal(
    contacts.length,
    dockedTo ? 2 : 3,
    'the station stays visible while docked ships disappear and undocked ships return',
  );
  assert.deepEqual(
    fillColors,
    dockedTo ? [] : [colors.green[2], colors.cyan[2]],
    'both remote and player ship icons are hidden only while docked',
  );
  assert.equal(
    strokes.some(({ color }) => color === '#e6f'),
    !dockedTo,
    'a docked ship also loses its target highlight',
  );
  assert.equal(depth, 0, 'docking preserves balanced canvas transforms');
}

// The selected gate can enter radar range before its full entity loads.
const nextPortal = {
  id: 303,
  kind: 'jumpGate' as const,
  position: { x: ship.position.x + 2700, y: 0 },
  radius: 100,
  definitionId: '',
  name: '',
  color: '',
};

for (const kind of ['jumpGate', 'wormhole'] as const) {
  const portal = object(nextPortal.id, kind, nextPortal.position.x);

  for (const target of [undefined, portal]) {
    strokes.length = 0;

    renderMinimap({
      ctx,
      ship,
      objects: target ? [portal] : [],
      target,
      poses: new Map(),
      nextPortal: { ...nextPortal, kind },
    });

    assert.equal(
      strokes.filter(({ color }) => color === colors.red[2]).length,
      1,
      'the portal ring is drawn once',
    );
    assert.deepEqual(
      strokes
        .filter(
          ({ points, color }) =>
            points.length === 18 &&
            (color === colors.orange[2] || color === '#e6f'),
        )
        .map(({ color }) => color),
      [colors.orange[2]],
      'the waypoint hexagon takes priority over normal targeting',
    );
  }
}

// A convoy route stays in world space. Only a distant waypoint is clamped.
const position = Vec.create(250, 50);
const waypoint = Vec.add(position, Vec.create(200, 0));
const far = Vec.add(position, Vec.create(0, 6400));
const poses = new Map([[ship.id, { position, rotation: 0 }]]);
const route = [position, waypoint, far];

for (const dockedTo of [station.id, undefined]) {
  ship.dockedTo = dockedTo;
  closed.length = contacts.length = 0;
  renderMinimap({ ctx, ship, poses, route, waypoint, objects: [] });
  const [step, y] = contacts.at(-1)!;

  assert(step > 0 && y === 0);
  assert.deepEqual(
    closed.find((path) => path.length === route.length),
    [
      [0, 0],
      [step, 0],
      [0, 32 * step],
    ],
    'route follows the smoothed ship position',
  );
  renderMinimap({ ctx, ship, poses, waypoint: far, objects: [] });
  const [x, edge] = contacts.at(-1)!;

  assert(x === 0 && edge > step && edge < 32 * step);
  assert.equal(rotations.at(-1), Math.PI / 2, 'the arrow points south');

  assert.deepEqual(strokes.at(-1), {
    color: colors.orange[2],
    width: 2,
    points: [
      [5, 0],
      [0, -5],
      [0, 5],
    ],
  });

  closed.length = contacts.length = 0;

  renderSectorMap({
    ctx,
    ship,
    poses,
    route,
    waypoint: position,
    mapCenter: waypoint,
    mapMarkers: [],
    displayScale: 1,
    displayName: 'Pilot',
  });

  const [west, north] = contacts.at(-1)!;

  assert(west < 0 && north === 0);
  assert.equal(rotations.at(-1), Math.PI, 'panning turns the arrow west');
  assert.equal(strokes.at(-1)?.color, colors.orange[2]);
  assert.deepEqual(
    closed.find((path) => path.length === route.length),
    [
      [west, 0],
      [0, 0],
      [west, -32 * west],
    ],
    'the route and waypoint pan together',
  );
  assert.equal(depth, 0);
}
