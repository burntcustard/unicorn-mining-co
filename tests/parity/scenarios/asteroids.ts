import * as Vec from '../../../src/client/utilities/vector';
import { createWorld } from '../../../src/client/simulation/world';
import {
  createAsteroid,
  shapeOutlineOf,
  shapeOutlinesFrom,
  asteroidContact,
} from '../../../src/client/objects/asteroid';

const properties: Parameters<typeof createAsteroid>[1][] = [
  1, 25, 9128, 4294967295,
].flatMap((id) =>
  [25, 57, 150].map((radius, index) => ({
    id,
    radius,
    ...(index === 1 ? { radiusEven: 9, pointCount: 10 } : {}),
    contents: [0, 1, 2, 3, 1, 0],
    position: Vec.create(-32.375, 79.25),
    rotation: 0.7125,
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
        position: Vec.create(-32.375, 79.25),
      });
    }
  }
}

const samples = properties.map((properties) => {
  const radius = properties.radius ?? 25;
  const asteroid = createAsteroid(createWorld(), properties).lockGeometry();

  const initial = {
    mass: asteroid.mass,
    health: asteroid.health,
    outline: shapeOutlineOf(asteroid),
    segments: asteroid.segments ?? [],
    boundaries: asteroid.segments ? shapeOutlinesFrom(asteroid.segments) : [],
  };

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

  return {
    properties: {
      ...properties,
      ...(properties.shapeOutline && {
        shapeOutline: { points: properties.shapeOutline },
      }),
    },
    initial,
    contacts,
  };
});

export default samples;
