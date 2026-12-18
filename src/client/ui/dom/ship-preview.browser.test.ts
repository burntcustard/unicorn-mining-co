import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { paintColors } from '../../../specs/colors';
import { renderingLayers } from '../../../specs/rendering-layers';
import { audio } from '../../audio/audio-context';
import { preloadSound, unlockAudio } from '../../audio/sound-loader';
import { game } from '../../game';
import { createPlayerShip } from '../../objects/create-ship';
import {
  Autogun,
  Laser,
  PlasmaAccelerator,
  PowerPlant2E,
} from '../../objects/modules';
import { Ship } from '../../objects/ship';
import { createWorld } from '../../simulation/world';
import type { ShipPreview } from './identity';
import shipPreview from './ship-preview';

let target: HTMLCanvasElement;
let preview: ReturnType<typeof shipPreview.createShipPreview>;

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ['requestAnimationFrame', 'cancelAnimationFrame'],
  });

  target = document.createElement('canvas');
  target.style.cssText = 'position:fixed;z-index:100;width:128px;height:128px';
  document.body.append(target);
  preview = shipPreview.createShipPreview(target);
});

afterEach(() => {
  preview.destroy();
  target.remove();
  vi.useRealTimers();
});

const hasImage = () =>
  target
    .getContext('2d')
    .getImageData(0, 0, target.width, target.height)
    .data.some(Boolean);

test('a fresh preview reconstructs the same idle image from a saved ship as a live ship', () => {
  const ship = createPlayerShip(createWorld());
  const saved: ShipPreview = [
    ship.definitionId,
    paintColors.findIndex((shades) => shades === ship.shades),
    ship.hullHealth,
    ship.moduleStates
      .filter((module) => module.mount >= 0)
      .map((module) => [
        module.type,
        module.mount,
        paintColors.findIndex((shades) => shades === module.shades),
        module.health ?? null,
      ]),
  ];

  preview.update(ship);
  vi.advanceTimersToNextFrame();
  expect(hasImage()).toBe(true);
  const image = target.toDataURL();

  // A matching live loadout would otherwise skip fitting the saved modules.
  preview.destroy();
  target.getContext('2d').reset();
  preview = shipPreview.createShipPreview(target);
  preview.update(saved);
  vi.advanceTimersToNextFrame();
  expect(target.toDataURL()).toBe(image);
  expect(vi.getTimerCount()).toBe(0);
});

test('an active preview pauses at zero width or height and resumes on resize alone', async () => {
  const resize = async (width: number, height: number) => {
    target.style.width = `${width}px`;
    target.style.height = `${height}px`;

    // Let the preview's observer schedule the next frame without an update.
    await new Promise<void>((resolve) => {
      const observer = new ResizeObserver(() => {
        observer.disconnect();
        resolve();
      });

      observer.observe(target);
    });

    vi.advanceTimersToNextFrame();
  };

  preview.update(createPlayerShip(createWorld()), { mount: 0 });
  vi.advanceTimersToNextFrame();
  expect(vi.getTimerCount()).toBe(1);
  await resize(0, 128);
  expect(vi.getTimerCount()).toBe(0);
  await resize(128, 0);
  expect(vi.getTimerCount()).toBe(0);
  target.getContext('2d').reset();
  await resize(128, 128);
  expect(hasImage()).toBe(true);
  expect(vi.getTimerCount()).toBe(1);
  preview.destroy();
  expect(vi.getTimerCount()).toBe(0);
});

test('thumbnail rendering caches unchanged loadouts and restores the live rendering state', () => {
  const ship = createPlayerShip(createWorld());
  const { rotation, moduleStates } = ship;
  const { ctx, scale } = game;
  const render = vi.spyOn(Ship.prototype, 'render');

  shipPreview.shipThumbnail(target, ship);
  const thumbnail = render.mock.contexts[0];

  if (!(thumbnail instanceof Ship)) throw new Error('Missing ship thumbnail');
  expect(thumbnail.rotation).toBe(-Math.PI / 4);
  expect(
    thumbnail.segments.every(
      (segment) => segment.activationProgress === (segment.flareSize ? 1 : 0),
    ),
  ).toBe(true);
  const image = target.toDataURL();

  render.mockClear();
  shipPreview.shipThumbnail(target, ship);
  expect(render).not.toHaveBeenCalled();
  target.style.width = '64px';
  shipPreview.shipThumbnail(target, ship);
  expect(target.toDataURL()).not.toBe(image);
  expect(ship.rotation).toBe(rotation);
  expect(ship.moduleStates).toEqual(moduleStates);
  expect(game.ctx).toBe(ctx);
  expect(game.scale).toBe(scale);
});

test('showroom previews deploy equipment except search lights and leave the real ship idle', () => {
  const source = createPlayerShip(createWorld(), { shipType: 'arrow' });
  const before = source.moduleStates;
  const activate = vi.spyOn(Ship.prototype, 'setSegmentActive');

  preview.update(source, { active: 'all' });
  expect(
    activate.mock.calls.some(
      ([segment]) => segment.module.definitionId === 'searchLight',
    ),
  ).toBe(true);
  expect(activate.mock.calls.some(([, active]) => active === 1)).toBe(true);

  for (const [segment, active] of activate.mock.calls) {
    expect(active).toBe(
      segment.hull || segment.module.definitionId === 'searchLight' ? 0 : 1,
    );
  }

  expect(source.moduleStates).toEqual(before);
});

test('a candidate retracts before replacement and keeps its deployment when equipped or repainted', () => {
  const source = new Ship();
  const updates = vi.spyOn(Ship.prototype, 'updateModules');

  preview.update(source, { mount: 0, candidate: Autogun });
  vi.advanceTimersByTime(1000);
  const ship = updates.mock.contexts.at(-1);

  if (!(ship instanceof Ship)) throw new Error('Missing fitting preview');
  const mount = ship.mounts[0];
  const gun = ship.segmentsAtMount(mount)[0];

  expect(gun.activationProgress).toBe(1);
  const candidate = new Laser();

  preview.update(source, { mount: 0, candidate });
  expect(gun.active).toBe(0);
  expect(gun.activationProgress).toBeGreaterThan(0);
  expect(mount.module).toBeInstanceOf(Autogun);
  vi.advanceTimersByTime(2000);
  expect(mount.module).toBeInstanceOf(Laser);
  const segment = ship.segmentsAtMount(mount)[0];
  const progress = segment.activationProgress;

  expect(progress).toBeGreaterThan(0);
  source.fit(candidate, source.mounts[0]);
  preview.update(source, { mount: 0 });
  source.shades = paintColors[2];
  source.mounts[0].health = 1;
  preview.update(source, { mount: 0 });
  vi.advanceTimersToNextFrame();
  expect(updates.mock.contexts.at(-1)).toBe(ship);
  expect(ship.segmentsAtMount(mount)[0]).toBe(segment);
  expect(segment.activationProgress).toBeGreaterThanOrEqual(progress);
  expect(ship.shades).toBe(source.shades);
  expect(mount.health).toBe(1);
  source.fit(new Autogun(), source.mounts[0]);
  preview.update(source, { mount: 0 });
  vi.advanceTimersToNextFrame();
  expect(updates.mock.contexts.at(-1)).not.toBe(ship);
});

test('preview motors and clicks stop when hidden or destroyed, and plasma previews charge', async () => {
  await userEvent.click(target);
  await unlockAudio();
  const sound = await preloadSound();
  const stop = vi.spyOn(AudioBufferSourceNode.prototype, 'stop');
  const update = vi.spyOn(sound, 'updateAutogunSound');
  const play = vi.spyOn(sound, 'playSound');
  const source = new Ship();

  if (!audio) throw new Error('Missing audio context');
  // A headless audio clock can stand still during simulated animation frames.
  let time = audio.currentTime;

  vi.spyOn(audio, 'currentTime', 'get').mockImplementation(() => time);
  source.fit(new Autogun(), source.mounts[0]);
  preview.update(source, { mount: 0 });
  vi.advanceTimersByTime(1800);

  await expect
    .poll(
      () => {
        time += 0.25;
        vi.advanceTimersToNextFrame();
        return update.mock.results.at(-1)?.value?.clickSource;
      },
      { timeout: 4000 },
    )
    .toBeInstanceOf(AudioBufferSourceNode);

  const motor = update.mock.results.at(-1).value.motor;

  expect(motor.loop).toBe(true);
  target.hidden = true;
  vi.advanceTimersToNextFrame();
  expect(stop.mock.contexts).toContain(motor);
  target.hidden = false;
  preview.update(source, { mount: 0 });
  vi.advanceTimersToNextFrame();
  const resumed = update.mock.results.at(-1).value.motor;

  expect(resumed).not.toBe(motor);
  preview.destroy();
  expect(stop.mock.contexts).toContain(resumed);

  source.fit(0, source.mounts[0]);
  preview = shipPreview.createShipPreview(target);
  preview.update(source, { mount: 0, candidate: PlasmaAccelerator });
  vi.advanceTimersByTime(3600);
  expect(
    play.mock.calls.some(
      ([effect]) => effect === 'railgun-charge' || effect === 'railgun-ready',
    ),
  ).toBe(true);
});

test('an internal fitting shows through its supporting hull while unrelated hulls stay translucent', () => {
  const source = createPlayerShip(createWorld());
  const mount = source.mounts.findIndex(
    ({ module }) => module instanceof PowerPlant2E,
  );
  const hull = source.hullSegments.indexOf(source.mounts[mount].hull.module);
  const pixel = (x: number) =>
    Array.from(target.getContext('2d').getImageData(x, 8, 1, 1).data);

  // Simple overlapping strips isolate the real compositing order from the artwork.
  vi.spyOn(Ship.prototype, 'render').mockImplementation(function (
    this: Ship,
    { zIndex } = {},
  ) {
    const ctx = game.ctx;

    ctx.resetTransform();

    if (
      zIndex === renderingLayers.modulesInsideShipHull &&
      this.segments.some((part) => part.module instanceof PowerPlant2E)
    ) {
      ctx.fillStyle = '#f00';
      ctx.fillRect(0, 0, 20, 16);
    }

    if (zIndex !== renderingLayers.shipHull) return;

    for (const part of this.segments.filter((part) => part.hull)) {
      const selected = part.module === this.hullSegments[hull];

      ctx.fillStyle = selected ? '#0f0' : '#00f';
      ctx.fillRect(selected ? 10 : 30, 0, 20, 16);
    }
  });

  preview.update(source, { hull, mount });
  vi.advanceTimersToNextFrame();
  expect(pixel(14)).toEqual([255, 0, 0, 255]);
  expect(pixel(24)).toEqual([0, 255, 0, 128]);
  expect(pixel(36)).toEqual([0, 0, 255, 128]);

  source.fit(0, source.mounts[mount]);
  preview.update(source, { hull, mount, candidate: PowerPlant2E });
  vi.advanceTimersToNextFrame();
  expect(pixel(14)).toEqual([255, 0, 0, 255]);
  preview.update(source, { hull });
  vi.advanceTimersToNextFrame();
  expect(pixel(14)).toEqual([0, 255, 0, 255]);
});
