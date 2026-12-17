import { expect, onTestFinished, test, vi } from 'vitest';
import { GameObject } from '../../objects/game-object';
import { addEntity, createWorld } from '../../simulation/world';
import * as Vec from '../../utilities/vector';
import { saveHideUi } from './graphics';
import { createHud } from './hud';
import { createTelemetry } from './telemetry';

function setup() {
  const hud = createHud();
  const world = createWorld();
  const ship = addEntity(
    world,
    new GameObject({ id: 1, velocity: Vec.create(1.23456, -2) }),
  );
  const target = addEntity(
    world,
    new GameObject({ id: 2, position: Vec.create(30, 40), radius: 12.5 }),
  );

  const sample = {
    world,
    shipId: ship.id,
    targetId: target.id,
    connected: true,
    snapshotReceivedAt: 100,
  };

  const readSample = vi.fn(() => sample);
  const telemetry = createTelemetry({ element: hud.element, readSample });
  const panel = hud.element.querySelector('.hud-telemetry');

  onTestFinished(() => hud.destroy());
  return { ...telemetry, panel, readSample, sample, world, ship, target };
}

test('samples only while enabled, at 30 Hz, without advancing the simulation clock', () => {
  const { panel, toggle, update, world, readSample } = setup();

  world.tick = 42;
  update({ now: 100 });
  expect(readSample).not.toHaveBeenCalled();
  toggle();

  for (let frame = 0; frame < 60; frame++) {
    update({ now: 1005 + (frame * 1000) / 60 + (frame % 2) });
  }

  expect(readSample).toHaveBeenCalledTimes(30);
  update({ now: 2100 });
  expect(panel.textContent).toContain('Simulation tick 42');
  expect(panel.textContent).toContain('Snapshot age 2000 ms');
  toggle();
  update({ now: 3000 });
  expect(readSample).toHaveBeenCalledTimes(31);
});

test('reports screen coordinates in CSS pixels separately from simulation poses', () => {
  const { panel, toggle, update } = setup();
  const canvas = document.createElement('canvas');

  canvas.width = 640;
  canvas.height = 400;
  canvas.style.cssText =
    'position:fixed;left:30px;top:40px;width:1280px;height:600px';
  document.body.append(canvas);
  onTestFinished(() => canvas.remove());
  toggle();

  update({
    now: 1000,
    readPresentation: () => ({
      canvas,
      transform: new DOMMatrix([3, 0, 0, 4, -60, 80]),
      frameTime: 16.667,
      renderTime: 2.5,
      playerPose: { position: Vec.create(20, 30), rotation: 0.75 },
      targetPose: { position: Vec.create(-10, 50), rotation: -0.75 },
    }),
  });

  const simulation = panel.querySelector('.telemetry-simulation').textContent;
  const rendered = panel.querySelector('.telemetry-rendered').textContent;

  expect(simulation).toContain('Native velocity 1.235/-2.000 m/s');
  expect(simulation).toContain('Pos 30.000/40.000');
  expect(rendered).toContain('Render time (CPU) 2.5 ms');
  expect(rendered).toContain('Scale 6.000000 px/m');
  expect(rendered).toContain('Screen pos 30.000/340.000 px');
  expect(rendered).toContain('Screen pos -150.000/460.000 px');
});

test('deduplicates shared carriers and clears stale positions on death or disconnection', () => {
  const { panel, toggle, update, world, ship, target, sample } = setup();
  const parent = addEntity(
    world,
    new GameObject({ id: 3, position: Vec.create(3, 4) }),
  );

  ship.localMovementParent = target.localMovementParent = parent;
  ship.localMovementRate = target.localMovementRate = 0.54321;
  toggle();
  update({ now: 100 });
  expect(panel.querySelectorAll('.telemetry-parent')).toHaveLength(1);
  expect(panel.textContent).toContain('localMovementRate 0.543');
  expect(panel.querySelector('.telemetry-closest').textContent).toContain(
    'Distance 5.000 m',
  );
  expect(panel.querySelector('.telemetry-target').textContent).toContain(
    'Distance 50.000 m',
  );

  parent.dead = true;
  update({ now: 200 });
  expect(panel.querySelector('.telemetry-parent')).toBeNull();
  expect(panel.querySelector('.telemetry-closest').textContent).toContain(
    'Radius 12.500 m',
  );
  saveHideUi(true);
  onTestFinished(() => saveHideUi(false));
  update({ now: 300 });
  expect(panel.textContent).not.toContain('Distance');
  expect(panel.textContent).toContain('Simulation tick');
  target.dead = true;
  update({ now: 400 });
  expect(panel.querySelector('.telemetry-target').textContent).toBe(
    'Target: unavailable',
  );
  sample.connected = false;
  update({ now: 500 });
  expect(panel.querySelector('.telemetry-player').textContent).toBe(
    'Player: unavailable',
  );
});
