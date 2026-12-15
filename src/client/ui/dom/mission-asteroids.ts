import { colors } from '../../../specs/colors';
import { gold } from '../../../specs/items';
import { Asteroid, shapeOutlineOf } from '../../objects/asteroid';
import { makeAsteroid } from '../../simulation/region-generation';
import { shapePath } from '../../utilities/drawing';
import { createRandom } from '../../utilities/seeded-random';
import * as Vec from '../../utilities/vector';
import { cornerHexagonPath } from '../path-outline';

// Both compositions use the same gold-rich rock from the object viewer.
const rock = makeAsteroid({
  seed: 1,
  index: 0,
  random: createRandom(1),
  region: Vec.create(),
  resource: gold.resource,
});

let rockPath: Path2D;
let surveyMarker: Path2D;

// Diameter, rotation in degrees and center in a 160px preview.
const surveyField = [
  [56, 43, 65, 69],
  [39, 9, 103, 98],
  [26, 120, 57, 111],
  [25, 30, 105, 52],
];
const shippingLane = [
  [92, 17, 97, 91],
  [49, 33, 33, 113],
  [41, 46, 47, 32],
];

export const drawMissionAsteroids = (
  target: HTMLCanvasElement,
  kind: 'survey' | 'clear',
) => {
  const width = target.clientWidth;
  const size = Math.round(width * Math.min(devicePixelRatio, 2));

  if (!size || (target.width === size && target.height === size)) return;

  rockPath ??= shapePath(
    shapeOutlineOf(
      new Asteroid({
        ...rock,
        health: rock.radius * 2,
        maxHealth: rock.radius * 2,
      }),
    ),
  );

  const ctx = target.getContext('2d');
  const field = kind === 'survey' ? surveyField : shippingLane;
  const compact = width < 60;
  const lineWidth = ((compact ? 1.4 : 2.5) * 160) / width;

  target.width = target.height = size;
  ctx.scale(size / 160, size / 160);
  ctx.fillStyle = colors.black[2];
  ctx.strokeStyle = colors.white[2];
  ctx.lineJoin = 'bevel';

  for (const [diameter, rotation, x, y] of field) {
    const scale = diameter / (rock.radius * 2 + 6);

    ctx.save();
    ctx.translate(x, y);
    ctx.rotate((rotation * Math.PI) / 180);
    ctx.scale(scale, scale);
    ctx.lineWidth = lineWidth / scale;
    ctx.fill(rockPath);
    ctx.stroke(rockPath);
    ctx.restore();
  }

  if (kind === 'survey') {
    surveyMarker ??= cornerHexagonPath({
      center: Vec.create(80, 80),
      reach: 75,
      cornerLength: 22,
    });

    ctx.strokeStyle = colors.orange[2];
    ctx.lineJoin = ctx.lineCap = 'round';
    ctx.lineWidth = compact ? 7 : 2.5;
    ctx.stroke(surveyMarker);
  }
};
