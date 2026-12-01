import * as Vec from '../../../src/client/utilities/vector';
import { addEntity, createWorld } from '../../../src/client/simulation/world';
import {
  Asteroid,
  createAsteroid,
  shapeOutlineOf,
  shapeOutlinesFrom,
  asteroidContact,
} from '../../../src/client/objects/asteroid';
import { Item } from '../../../src/client/objects/item';
import { type SimulationEvent } from '../../../src/client/protocol/events';

const recordFragment = (asteroid: Asteroid) =>
  structuredClone({
    id: asteroid.id,
    position: asteroid.position,
    velocity: asteroid.velocity,
    rotation: asteroid.rotation,
    spin: asteroid.spin,
    radius: asteroid.radius,
    mass: asteroid.mass,
    health: asteroid.health,
    maxHealth: asteroid.maxHealth,
    decay: asteroid.decay ?? 0,
    decaying: asteroid.decaying,
    angularDrag: asteroid.angularDrag,
    contents: asteroid.contents,
    outline: shapeOutlineOf(asteroid),
    segments: asteroid.segments ?? [],
  });

const properties: Parameters<typeof createAsteroid>[1][] = [
  1, 25, 9128, 4294967295,
].flatMap((id) =>
  [25, 57, 150].map((radius, index) => ({
    id,
    radius,
    ...(index === 1 ? { radiusEven: 9, pointCount: 10 } : {}),
    contents: [0, 1, 2, 3, 1, 0],
    position: Vec.create(-32.375, 79.25),
    velocity: Vec.create(2.125, -3.5),
    rotation: 0.7125,
    spin: -0.125,
  })),
);

for (const size of [4, 12, 24, 80]) {
  for (const height of [1, size]) {
    for (const reverse of [false, true]) {
      const shapeOutline = [
        [-size, -height],
        [size, -height],
        [0, height * 2],
      ];

      properties.push({
        id: 9128,
        radius: size,
        contents: [0, 1, 2, 3, 4, 5],
        shapeOutline: reverse ? shapeOutline.reverse() : shapeOutline,
        rotation: 0.7125,
        spin: -0.125,
        velocity: Vec.create(2.125, -3.5),
        position: Vec.create(-32.375, 79.25),
      });
    }
  }
}

const samples = properties.map((properties) => {
  const world = createWorld();
  const radius = properties.radius ?? 25;
  const asteroid = addEntity(
    world,
    createAsteroid(world, properties).lockGeometry(),
  );

  const initial = structuredClone({
    mass: asteroid.mass,
    health: asteroid.health,
    outline: shapeOutlineOf(asteroid),
    segments: asteroid.segments ?? [],
    boundaries: asteroid.segments ? shapeOutlinesFrom(asteroid.segments) : [],
  });

  const contacts = [
    Vec.create(),
    Vec.create(radius, 0),
    Vec.create(0, radius),
    Vec.create(radius * 2, radius),
  ].map((offset) => {
    const position = Vec.add(asteroid.position, offset);

    return {
      position,
      radius: 3,
      contact: asteroidContact({ asteroid, position, radius: 3 }) || null,
    };
  });

  const asteroids = () =>
    [...world.entities.values()].filter((entity) => entity instanceof Asteroid);
  const steps = [];

  for (let step = 0; step < 12; step++) {
    const target = asteroids().find((entity) => entity.segments?.length);

    if (!target) break;
    const segments = target.segments!;
    const segmentIndex = (step * 7) % segments.length;
    const asteroidSegment = segments[segmentIndex];
    const events: SimulationEvent[] = [];

    asteroidSegment.health = 0;
    const changed = target.fracture({ asteroidSegment, by: 1, events, world });

    steps.push({
      id: target.id,
      segmentIndex,
      changed,
      events,
      entities: asteroids().map(recordFragment),
    });
  }

  for (const asteroid of asteroids()) {
    asteroid.health = 0;
    asteroid.fracture({ by: 1, events: [], world });
  }

  const debris = asteroids().map(recordFragment);

  const drops = [...world.entities.values()]
    .filter((entity) => entity instanceof Item)
    .map((item) => ({
      id: item.id,
      position: item.position,
      velocity: item.velocity,
      rotation: item.rotation,
      spin: item.spin,
      resource: item.resource,
    }));

  return {
    properties: {
      ...properties,
      ...(properties.shapeOutline && {
        shapeOutline: { points: properties.shapeOutline },
      }),
    },
    initial,
    contacts,
    steps,
    drops,
    debris,
  };
});

export default samples;
