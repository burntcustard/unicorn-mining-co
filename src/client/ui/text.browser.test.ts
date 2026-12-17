import { expect, test, vi } from 'vitest';
import { clearFrame, hudContext, init } from '../core';
import { game } from '../game';
import { withAlpha } from '../utilities/color';
import { graphics, saveNativeHud } from './dom/graphics';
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

test('cached HUD text matches native pixels independently of world resolution', () => {
  const { context } = init();
  const state = { ...game, canvas, ctx: context };
  const text = 'CARGO 12/34';

  for (const [density, resolution] of [
    [1, 2],
    [1.25, 1],
    [2, 0.5],
  ]) {
    vi.stubGlobal('devicePixelRatio', density);
    graphics[3] = resolution;
    setSizing(state);
    const ctx = hudContext();
    const pixels = () => ctx.getImageData(0, 0, 900, 140).data;

    state.ctx = ctx;
    expect(ctx.canvas.width).toBe(innerWidth * density);
    expect(ctx.canvas.height).toBe(innerHeight * density);

    for (const [align, alignment] of [
      [-1, 'left'],
      [0, 'center'],
      [1, 'right'],
    ] as const) {
      clearFrame();
      hudContext();
      // Rasterize an independent reference without the game's bitmap cache.
      ctx.save();
      ctx.scale(state.uiScale, state.uiScale);
      ctx.translate(200.3, 20.1);
      const { a, d, e, f } = ctx.getTransform();

      ctx.setTransform(a, 0, 0, d, Math.round(e), Math.round(f));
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

      for (let frame = 0; frame < 2; frame++) {
        clearFrame();
        hudContext();
        renderText({ game: state, text, x: 200.3, y: 20.1, align, size: 1 });
      }

      const actual = pixels();
      let ink = 0;
      let error = 0;

      for (let i = 3; i < actual.length; i += 4) {
        ink += expected[i];
        error += Math.abs(actual[i] - expected[i]);
      }

      expect(ink).toBeGreaterThan(0);
      expect(error / ink).toBeLessThan(0.05);
    }
  }

  saveNativeHud(false);
  clearFrame();
  expect(hudContext().canvas).toBe(canvas);
  expect(document.querySelector('.foreground-hud')).toBeNull();
});
