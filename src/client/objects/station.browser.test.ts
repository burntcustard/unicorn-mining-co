import { beforeEach, expect, test, vi } from 'vitest';
import { renderingLayers } from '../../specs/rendering-layers';
import { game } from '../game';
import { beginSurfaces, endSurfaces } from '../utilities/composited-surface';
import { Station } from './station';

beforeEach(() => {
  canvas.width = canvas.height = 768;
  Object.assign(game, { canvas, ctx: canvas.getContext('2d'), scale: 1.5 });
});

test('the cached bay seam matches a direct render at different rotations', () => {
  const station = new Station();
  const glow: number[][] = station.segments.find(
    (segment) => segment.glow,
  ).glow;
  const seam = glow.reduce((sum, [x]) => sum + x, 0) / glow.length;

  const render = (target: HTMLCanvasElement) => {
    const ctx = target.getContext('2d');

    game.canvas = target;
    game.ctx = ctx;
    ctx.reset();
    ctx.translate(384, 384);
    ctx.scale(game.scale, game.scale);
    beginSurfaces();

    for (const zIndex of Object.values(renderingLayers)) {
      station.render({ zIndex, guide: false });
    }

    endSurfaces();

    return [-8, 0, 8].flatMap((offset) => {
      const radius = (seam + offset) * game.scale;
      const x = Math.round(384 + radius * Math.cos(station.rotation));
      const y = Math.round(384 + radius * Math.sin(station.rotation));

      return [...ctx.getImageData(x, y, 1, 1).data];
    });
  };

  const reference = document.createElement('canvas');

  reference.width = reference.height = 768;

  for (station.rotation of [0, Math.PI - 0.17, Math.PI / 2]) {
    const actual = render(canvas);
    const direct = render(reference);

    expect(
      Math.max(...actual.map((value, i) => Math.abs(value - direct[i]))),
    ).toBeLessThanOrEqual(2);
  }
});

test('movement and damage reuse the guide while a scale change repaints it', () => {
  const station = new Station();

  const render = () => {
    beginSurfaces();
    station.render({ zIndex: renderingLayers.stationFloor });
    endSurfaces();
    return canvas.previousElementSibling as HTMLCanvasElement;
  };

  const guide = render();
  const initial = guide.style.transform;
  const repaint = vi.spyOn(guide.getContext('2d'), 'clearRect');

  station.position.x += 10;
  station.rotation += Math.PI / 18;
  station.segments[0].health--;
  expect(render().style.transform).not.toBe(initial);
  expect(repaint).not.toHaveBeenCalled();

  game.scale = 2;
  render();
  expect(repaint).toHaveBeenCalledOnce();
});
