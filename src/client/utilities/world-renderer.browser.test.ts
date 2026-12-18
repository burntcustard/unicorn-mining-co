import { expect, onTestFinished, test, vi } from 'vitest';
import { clearFrame, hudContext, init } from '../core';
import { saveNativeHud } from '../ui/dom/graphics';
import { DrawingPath } from './drawing-path';
import { WorldRenderer } from './world-renderer';

// DrawingPath reads the renderer preference at import time.
vi.hoisted(() => localStorage.setItem('unicorn-renderer', 'webgl'));

test('WebGL keeps a separate 2D overlay at world resolution', () => {
  const { canvas, context } = init();

  if (!(context instanceof WorldRenderer)) {
    throw Error('Expected a WebGL world');
  }

  onTestFinished(() => {
    context.gl.getExtension('WEBGL_lose_context')?.loseContext();
    localStorage.removeItem('unicorn-renderer');
    saveNativeHud(true);
  });

  const overlay = hudContext();

  overlay.fillRect(0, 0, 1, 1);
  saveNativeHud(false);
  clearFrame();
  // Check the clear before resizing the overlay, which also erases the pixels.
  expect(overlay.getImageData(0, 0, 1, 1).data[3]).toBe(0);
  expect(hudContext()).toBe(overlay);
  expect(overlay.canvas.width).toBe(canvas.width);
  expect(overlay.canvas.height).toBe(canvas.height);
});

/*
 * Compare interiors and thin, axis-aligned edges with the native canvas renderer.
 * Diagonal coverage may differ; holes, clipping, blending, and order must agree.
 */
test('WebGL agrees with Canvas on fills, clipping, transforms and blending', async () => {
  const nativeCanvas = document.createElement('canvas');
  const worldCanvas = document.createElement('canvas');

  nativeCanvas.width = worldCanvas.width = 96;
  nativeCanvas.height = worldCanvas.height = 96;
  const native = nativeCanvas.getContext('2d', { willReadFrequently: true });
  const renderer = WorldRenderer.create(worldCanvas);

  if (!renderer) throw Error('The graphics regression check requires WebGL2');
  const image = document.createElement('canvas');

  image.width = image.height = 32;

  const paint = image.getContext('2d');

  paint.fillStyle = 'rgba(255,0,0,0.25)';
  paint.fillRect(0, 0, 32, 32);

  const bitmap = await createImageBitmap(image);

  // Both renderers accept DrawingPath, but Canvas also overloads fill and
  // clip with a single fill-rule argument.
  type DrawingContext = (CanvasRenderingContext2D | WorldRenderer) & {
    fill(path: DrawingPath, rule?: CanvasFillRule): void;
    clip(path: DrawingPath): void;
  };

  const cases: {
    name: string;
    probes: number[][];
    draw: (ctx: DrawingContext) => void;
  }[] = [
    {
      name: 'pixel-aligned thin outlines and gaps',
      probes: [
        [16, 16],
        [17, 16],
        [18, 16],
        [19, 16],
        [20, 16],
        [21, 16],
        [16, 23],
        [18, 23],
        [15, 16],
        [16, 15],
      ],
      draw: (ctx) => {
        ctx.fillStyle = '#fff';
        ctx.fillRect(16, 16, 2, 8);
        ctx.fillRect(20, 16, 2, 8);
      },
    },
    {
      name: 'subpixel thin outline coverage',
      probes: [
        [16, 20],
        [17, 20],
        [18, 20],
        [19, 20],
        [20, 20],
        [21, 20],
        [22, 20],
      ],
      draw: (ctx) => {
        ctx.fillStyle = '#fff';
        ctx.fillRect(16.5, 16, 2, 8);
        ctx.fillRect(20.5, 16, 2, 8);
      },
    },
    {
      name: 'concave fill and draw order',
      probes: [
        [20, 20],
        [20, 60],
        [60, 20],
        [60, 60],
        [40, 20],
      ],
      draw: (ctx) => {
        const path = new DrawingPath();

        path.moveTo(8, 8);
        path.lineTo(80, 8);
        path.lineTo(80, 32);
        path.lineTo(32, 32);
        path.lineTo(32, 80);
        path.lineTo(8, 80);
        path.closePath();
        ctx.fillStyle = '#f00';
        ctx.fill(path);
        ctx.fillStyle = '#0f0';
        ctx.fillRect(32, 8, 16, 16);
      },
    },
    {
      name: 'nonzero hole',
      probes: [
        [12, 12],
        [40, 40],
        [60, 60],
        [80, 80],
      ],
      draw: (ctx) => {
        const path = new DrawingPath();

        path.rect(8, 8, 64, 64);
        path.moveTo(24, 24);
        path.lineTo(24, 56);
        path.lineTo(56, 56);
        path.lineTo(56, 24);
        path.closePath();
        ctx.fillStyle = '#f00';
        ctx.fill(path);
      },
    },
    {
      name: 'evenodd overlap',
      probes: [
        [20, 20],
        [40, 40],
        [68, 68],
        [80, 80],
      ],
      draw: (ctx) => {
        const path = new DrawingPath();

        path.rect(8, 8, 48, 48);
        path.rect(32, 32, 40, 40);
        ctx.fillStyle = '#0f0';
        ctx.fill(path, 'evenodd');
      },
    },
    {
      name: 'nested clips and restore',
      probes: [
        [48, 48],
        [70, 48],
        [20, 48],
        [12, 80],
      ],
      draw: (ctx) => {
        const circle = new DrawingPath();
        const rectangle = new DrawingPath();

        circle.arc(48, 48, 24, 0, Math.PI * 2);
        rectangle.rect(32, 16, 32, 64);
        ctx.save();
        ctx.clip(circle);
        ctx.clip(rectangle);
        ctx.fillStyle = '#ff0';
        ctx.fillRect(0, 0, 96, 96);
        ctx.restore();
        ctx.fillStyle = '#0f0';
        ctx.fillRect(8, 72, 16, 16);
      },
    },
    {
      name: 'translucent lighten',
      probes: [
        [20, 20],
        [40, 40],
        [60, 60],
        [80, 80],
      ],
      draw: (ctx) => {
        ctx.save();
        ctx.fillStyle = '#e13';
        ctx.globalAlpha = 0.6;
        ctx.fillRect(8, 8, 48, 48);
        ctx.globalCompositeOperation = 'lighten';
        ctx.fillStyle = '#1e3';
        ctx.globalAlpha = 0.4;
        ctx.fillRect(32, 32, 40, 40);
        ctx.restore();
      },
    },
    {
      name: 'gradient and transform',
      probes: [
        [16, 20],
        [40, 20],
        [64, 20],
        [48, 64],
        [80, 80],
      ],
      draw: (ctx) => {
        const gradient = ctx.createLinearGradient(8, 8, 72, 8);

        gradient.addColorStop(0, '#f00');
        gradient.addColorStop(0.5, '#0f0');
        gradient.addColorStop(1, '#00f');
        ctx.fillStyle = gradient;
        ctx.fillRect(8, 8, 64, 32);
        ctx.save();
        ctx.translate(48, 64);
        ctx.rotate(0.3);
        ctx.scale(1.5, 0.8);
        ctx.fillStyle = '#ff0';
        ctx.fillRect(-12, -12, 24, 24);
        ctx.restore();
      },
    },
    {
      name: 'translucent bitmap upload',
      probes: [
        [16, 16],
        [24, 24],
        [60, 60],
      ],
      draw: (ctx) => ctx.drawImage(bitmap, 8, 8),
    },
    ...['#f00', '#00f'].map((color) => ({
      name: `cropped changing image ${color}`,
      probes: [
        [20, 20],
        [40, 40],
        [60, 60],
      ],
      draw: (ctx: DrawingContext) => {
        paint.clearRect(0, 0, 32, 32);
        paint.fillStyle = color;
        paint.fillRect(4, 0, 16, 16);
        ctx.drawImage(image, 4, 0, 16, 16, 8, 8, 24, 24);
      },
    })),
  ];

  for (const { name, probes, draw } of cases) {
    native.clearRect(0, 0, 96, 96);
    renderer.clearRect();

    [native, renderer].forEach((ctx) => {
      ctx.fillStyle = '#123';
      ctx.fillRect(0, 0, 96, 96);
      draw(ctx);
    });

    renderer.present();
    const expected = native.getImageData(0, 0, 96, 96).data;
    const actual = new Uint8Array(96 * 96 * 4);

    renderer.gl.readPixels(
      0,
      0,
      96,
      96,
      renderer.gl.RGBA,
      renderer.gl.UNSIGNED_BYTE,
      actual,
    );
    const difference = Math.max(
      ...probes.flatMap(([x, y]) =>
        Array.from({ length: 4 }, (_, channel) =>
          Math.abs(
            expected[(y * 96 + x) * 4 + channel] -
              actual[((95 - y) * 96 + x) * 4 + channel],
          ),
        ),
      ),
    );

    expect(difference, name).toBeLessThanOrEqual(2);
  }

  bitmap.close();
  renderer.gl.getExtension('WEBGL_lose_context')?.loseContext();
});
