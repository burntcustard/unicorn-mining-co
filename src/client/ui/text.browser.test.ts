import { expect, onTestFinished, test, vi } from 'vitest';
import { clearFrame, hudContext, init } from '../core';
import { game } from '../game';
import { withAlpha } from '../utilities/color';
import { graphics, nativeHud, saveNativeHud } from './dom/graphics';
import { setSizing } from './set-sizing';
import { renderText } from './text';

test('Gemetric unit ligatures take two character cells in HUD labels and canvas text', () => {
  const span = document.createElement('span');
  const ctx = canvas.getContext('2d');

  span.style.font = ctx.font = '32px Gemetric';
  span.style.position = 'absolute';
  document.body.append(span);
  const width = ctx.measureText('AA').width;

  for (const unit of ['kg', 'm/s', 'm/s²', '°/s']) {
    span.textContent = unit;
    expect(span.getBoundingClientRect().width).toBeCloseTo(width, 1);
    expect(ctx.measureText(unit).width).toBeCloseTo(width, 1);
  }

  span.remove();
});

function pixelError(actual: Uint8ClampedArray, expected: Uint8ClampedArray) {
  let ink = 0;
  let error = 0;

  // Weight each color by its coverage so faint glyph edges count less.
  for (let i = 0; i < actual.length; i += 4) {
    const alpha = actual[i + 3];
    const expectedAlpha = expected[i + 3];

    ink += expectedAlpha;
    error += Math.abs(alpha - expectedAlpha);

    for (let channel = i; channel < i + 3; channel++) {
      const reference = (expected[channel] * expectedAlpha) / 255;

      ink += reference;
      error += Math.abs((actual[channel] * alpha) / 255 - reference);
    }
  }

  expect(ink).toBeGreaterThan(0);
  return error / ink;
}

test('cached HUD text matches native pixels independently of world resolution', () => {
  const { context } = init();
  const previousResolution = graphics[3];
  const previousNative = nativeHud;
  const text = 'CARGO 12/34';
  const x = 200.3;
  const y = 20.1;

  onTestFinished(() => {
    graphics[3] = previousResolution;
    saveNativeHud(previousNative);
  });

  // Native text has one raster size per display density. The Node test
  // covers the full density and world resolution matrix.
  for (const [density, resolution] of [
    [1, 2],
    [1.25, 1],
    [1.5, 1],
    [2, 0.5],
  ]) {
    vi.stubGlobal('devicePixelRatio', density);
    graphics[3] = resolution;
    const state = { ...game, canvas, ctx: context };

    setSizing(state);
    const ctx = hudContext();
    const pixels = () => ctx.getImageData(0, 0, 900, 140).data;
    const scale = state.uiScale / resolution;

    state.ctx = ctx;
    expect(ctx.canvas.width).toBe(innerWidth * density);
    expect(ctx.canvas.height).toBe(innerHeight * density);

    for (const [align, alignment] of [
      [-1, 'left'],
      [0, 'center'],
      [1, 'right'],
    ] as const) {
      for (const size of [undefined, 1]) {
        // Draw directly in display pixels, independent of the HUD transform.
        ctx.clearRect(0, 0, canvas.width, canvas.height);
        ctx.save();
        ctx.setTransform(
          scale,
          0,
          0,
          scale,
          Math.round(x * scale),
          Math.round(y * scale),
        );
        ctx.scale(size ?? 0.6, size ?? 0.6);
        ctx.font = '16px Gemetric';
        ctx.textAlign = alignment;
        ctx.lineJoin = 'round';
        ctx.lineWidth = 2;
        ctx.strokeStyle = withAlpha({ color: '#000', alpha: 0.5 });
        ctx.fillStyle = '#fff';
        ctx.strokeText(text, 0, 13);
        ctx.fillText(text, 0, 13);
        ctx.restore();
        const expected = pixels();

        ctx.clearRect(0, 0, canvas.width, canvas.height);
        renderText({ game: state, text, x, y, align, size });
        expect(
          pixelError(pixels(), expected),
          `${alignment}, size ${size ?? 'default'}, density ${density}`,
        ).toBeLessThan(0.05);
      }
    }
  }

  saveNativeHud(false);
  clearFrame();
  expect(hudContext()).toBe(context);
  expect(document.querySelector('.foreground-hud')).toBeNull();
});
