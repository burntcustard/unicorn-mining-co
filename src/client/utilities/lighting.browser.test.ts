import { expect, test } from 'vitest';
import { game } from '../game';
import { beginBeams, drawBeam, endBeams } from './lighting';

test('crossing beams add light without a full second wash', () => {
  const ctx = canvas.getContext('2d');
  const path = new Path2D();

  Object.assign(game, { canvas, ctx, scale: 1 });
  path.rect(0, -10, 100, 20);
  ctx.translate(0, 50);
  beginBeams();

  const surface = document.querySelector<HTMLCanvasElement>('.world-beams');
  const paint = surface.getContext('2d');

  const draw = (activationProgress: number) => {
    drawBeam({
      ctx,
      path,
      lit: path,
      color: '#fff',
      reach: 100,
      spread: 10,
      activationProgress,
    });

    return paint.getImageData(40, 50, 1, 1).data[0] / 255;
  };

  const single = draw(1);
  const overlap = draw(1);

  ctx.translate(-10, 0);
  const crossing = draw(0.4);

  endBeams();
  const style = getComputedStyle(surface);
  const opacity = Number(style.opacity);

  expect(style.mixBlendMode).toBe('screen');
  expect(single * opacity).toBeGreaterThan(0);
  expect(overlap).toBeGreaterThan(single);
  expect(overlap * opacity).toBeLessThan(1 - (1 - single * opacity) ** 2);
  expect(crossing).toBeGreaterThan(overlap);
});
