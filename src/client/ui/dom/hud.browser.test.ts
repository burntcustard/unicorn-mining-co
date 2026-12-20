import { expect, onTestFinished, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { mission } from '../../../../tests/fixtures/ui-mission-offers';
import { diamond } from '../../../specs/items';
import { jumpGateSpec } from '../../../specs/jump-gate';
import { moduleBinding } from '../../input/keybindings';
import { missionState, resetMissions } from '../../network/mission-actions';
import { createPlayerShip } from '../../objects/create-ship';
import { Item } from '../../objects/item';
import { JumpGate } from '../../objects/jump-gate';
import { SearchLight } from '../../objects/modules';
import { createWorld } from '../../simulation/world';
import * as Vec from '../../utilities/vector';
import { renderSectorMap, mapRange } from '../sector-map';
import { createHud } from './hud';

vi.mock(import('../sector-map'), { spy: true });

function setup() {
  const ship = createPlayerShip(createWorld());
  let now = 0;
  const onMapView = vi.fn();
  const onMapTarget = vi.fn();

  const hud = createHud({
    now: () => now,
    onToggle: (Type) => ship.toggle(Type),
    onMapView,
    onMapTarget,
  });

  onTestFinished(() => {
    hud.destroy();
    resetMissions();
  });

  type Update = Partial<Parameters<typeof hud.update>[0]> & { time?: number };

  const update = ({ time = now + 50, ...changes }: Update = {}) => {
    now = time;

    hud.update({
      ship,
      credits: 1998,
      displayName: 'Pilot',
      sectorName: 'Patroclus',
      objects: [ship],
      poses: new Map(),
      shown: true,
      ...changes,
    });
  };

  return { ship, update, element: hud.element, onMapView, onMapTarget };
}

test('refreshes instruments and radar at 30 Hz, immediately when shown or entering a sector', () => {
  const { element, update } = setup();
  const credits = element.querySelector('[data-credits]');
  const canvas = element.querySelector('canvas');
  const draws = vi.spyOn(canvas.getContext('2d'), 'clearRect');

  update({ time: 0 });
  expect(credits.textContent).toBe('1,998$');

  for (const [time, balance] of [
    [33, '1,998$'],
    [34, '34$'],
    [66, '34$'],
    [67, '67$'],
  ] as const) {
    update({ time, credits: time });
    expect(credits.textContent).toBe(balance);
  }

  expect(draws).toHaveBeenCalledTimes(3);
  update({ time: 68, shown: false });
  update({ time: 69, credits: 10 });
  expect(credits.textContent).toBe('10$');
  expect(draws).toHaveBeenCalledTimes(4);
  update({ time: 70, sectorName: 'Acamas' });
  expect(element.querySelector('[data-sector]').textContent).toBe('Acamas');
});

test('shows full cargo and low fuel at their thresholds and clears both after refueling and selling', () => {
  const { ship, element, update } = setup();
  const full = element.querySelector<HTMLElement>('[data-cargo-full]');
  const fuel = element.querySelector('.hud-fuel-track');

  ship.cargoSpace = 1;
  ship.cargoContents.push(new Item(diamond));
  ship.fuel = ship.fuelCapacity / 8;
  update();
  expect(element.querySelector('#hud-cargo-tooltip').textContent).toBe(
    'Cargo: 1 / 1 slots',
  );
  expect(full.hidden).toBe(false);
  expect(fuel.querySelectorAll('.filled')).toHaveLength(1);
  expect(fuel.classList.contains('hud-fuel-low')).toBe(true);
  ship.cargoContents.pop();
  ship.fuel += 0.01;
  update();
  expect(full.hidden).toBe(true);
  expect(fuel.querySelectorAll('.filled')).toHaveLength(2);
  expect(fuel.classList.contains('hud-fuel-low')).toBe(false);
});

test('updates the bound control and power draw without replacing the meter segments', async () => {
  const { ship, update, element } = setup();
  const binding = moduleBinding('searchLight');
  const previous = binding.keys;

  onTestFinished(() => {
    binding.keys = previous;
  });

  ship.storedPower = ship.powerCapacity / 2;
  update();
  const bar = element.querySelector('[data-power-usage-bar]');
  const parts = [...bar.children];
  const initial = ship.powerUsage;

  expect(
    element.querySelector<HTMLElement>('[data-power-storage] > span').style
      .width,
  ).toBe('50%');
  binding.keys = ['ArrowUp'];
  update();
  const key = [...element.querySelectorAll('.hud-modules kbd')].find(
    (key) => key.textContent === '↑',
  );

  await userEvent.click(key);
  update();
  expect(ship.moduleActive({ module: SearchLight })).toBe(true);
  expect(key.parentElement.ariaPressed).toBe('true');
  expect(ship.powerUsage).toBeGreaterThan(initial);
  expect(element.querySelector('[data-power-usage]').textContent).toBe(
    ship.powerUsage.toFixed(1),
  );
  expect(element.querySelector('[data-power-generation]').textContent).toBe(
    ship.powerGeneration.toFixed(1),
  );
  expect(parts.every((part, i) => part === bar.children[i])).toBe(true);
});

test('shows distance, delivery identity and gate approach advice for the current target', () => {
  const { element, update } = setup();
  const assigned = new Item(diamond, { position: Vec.create(300, 400) });
  const badge = element.querySelector<HTMLElement>('[data-target-mission]');
  const description = element.querySelector('[data-description]');

  missionState.active = [
    mission('delivery', { title: 'Courier', targets: [assigned.id] }),
  ];
  update({ target: assigned });
  expect(element.querySelector('[data-distance]').textContent).toBe(
    '500\u2009m',
  );
  expect(badge.hidden).toBe(false);
  expect(badge.textContent).toContain('Courier');
  update({ target: new Item(diamond) });
  expect(badge.hidden).toBe(true);

  const gate = new JumpGate({ targetLabel: 'Jump Gate\nPatroclus → Acamas' });

  gate.position.x = jumpGateSpec.approachRadius + 1;
  update({ target: gate });
  expect(description.textContent).toBe('Move closer to request access');
  gate.position.x = 0;
  update({ target: gate });
  expect(description.textContent).toBe('Patroclus → Acamas');
  update();
  expect(element.querySelector<HTMLElement>('.hud-target').hidden).toBe(true);
});

test('warns outside escort range and hides the price of mission transports', () => {
  const { element, update } = setup();
  const target = createPlayerShip(createWorld(), { id: 985 });
  const progress = element.querySelector('[data-mission-progress]');
  const value = element.querySelector<HTMLElement>('[data-value-row]');

  missionState.active = [
    mission('escort', {
      escortPilot: 'Rae',
      escortRadius: 500,
      targets: [target.id],
      progress: 'En route',
    }),
  ];

  update({ target, convoyPosition: Vec.create(501, 0) });
  expect(progress.textContent).toContain('Return to Rae');
  update({ target, convoyPosition: Vec.create(500, 0) });
  expect(progress.textContent).toBe('En route');
  expect(value.hidden).toBe(true);
  resetMissions();
  update({ target });
  expect(value.hidden).toBe(false);
  expect(element.querySelector<HTMLElement>('.hud-mission').hidden).toBe(true);
});

test('retries missing map data and refreshes distant pilot targets once a second while compact', () => {
  const { element, update, onMapView } = setup();
  const toggle = element.querySelector<HTMLButtonElement>(
    '[command="--toggle"]',
  );
  const canvas = element.querySelector('canvas');

  update({ time: 0, mapReady: false });
  toggle.click();
  update({ time: 999, mapReady: false });
  expect(onMapView).toHaveBeenCalledTimes(1);
  update({ time: 1000, mapReady: false });
  expect(onMapView).toHaveBeenCalledTimes(2);
  expect(canvas.width).toBe(300);
  update({ time: 1001 });
  expect(canvas.width).toBe(600);
  update({ time: 1067 });
  expect(onMapView).toHaveBeenCalledTimes(3);
  update({ time: 1068 });
  expect(onMapView).toHaveBeenCalledTimes(4);
  toggle.click();
  update({ time: 3000 });
  expect(onMapView).toHaveBeenCalledTimes(4);

  const target = {
    kind: 'ship' as const,
    id: 9,
    name: 'Pax',
    definitionId: '',
    position: Vec.create(6000, 0),
    radius: 0,
    color: '#3f7',
  };

  update({ time: 3100, target: { ...target, kind: 'station' } });
  expect(onMapView).toHaveBeenCalledTimes(4);
  update({ time: 3200, target });
  expect(onMapView).toHaveBeenCalledTimes(5);
  update({ time: 4199, target });
  expect(onMapView).toHaveBeenCalledTimes(5);
  update({ time: 4200, target });
  expect(onMapView).toHaveBeenCalledTimes(6);
});

const stationMarker = (position: Vec.Value) => ({
  id: 87,
  kind: 'station' as const,
  position,
  definitionId: 'corral-6',
  radius: 0,
  name: '',
  color: '',
});

test('selects a station by clicking its arrow at maximum zoom', async () => {
  const { ship, element, update, onMapTarget } = setup();
  const station = stationMarker(Vec.add(ship.position, Vec.create(-8000)));

  update({ mapMarkers: [station] });
  const panel = element.querySelector('.hud-map');
  const canvas = panel.querySelector('canvas');
  const zoom = panel.querySelector<HTMLButtonElement>('[command="--zoom-in"]');

  await userEvent.click(panel.querySelector('[command="--toggle"]'));
  await userEvent.click(zoom);
  await userEvent.click(zoom);

  await userEvent.click(canvas, {
    position: Vec.create(9, canvas.clientHeight / 2),
  });

  expect(onMapTarget).toHaveBeenCalledWith(station);
});

test('expands from the same HUD corner and redraws immediately on zoom and drag', async () => {
  const { element, update, onMapTarget } = setup();

  update();
  const panel = element.querySelector('.hud-map');
  const canvas = panel.querySelector('canvas');
  const compact = panel.getBoundingClientRect();
  const stores = element.querySelector('.hud-stores').getBoundingClientRect();

  await userEvent.click(panel.querySelector('[command="--toggle"]'));
  await expect
    .poll(() => panel.getBoundingClientRect().width)
    .toBeCloseTo(compact.width * 2, 0);
  const expanded = panel.getBoundingClientRect();

  expect(expanded.bottom).toBeCloseTo(compact.bottom, 0);
  expect(expanded.right).toBeCloseTo(compact.right, 0);
  expect(expanded.left).toBeGreaterThan(stores.right);
  const draws = vi.mocked(renderSectorMap).mock;
  const view = () => draws.lastCall[0];

  panel.querySelector<HTMLButtonElement>('[command="--zoom-in"]').click();
  expect(view().range).toBe(mapRange / 2);
  panel.querySelector<HTMLButtonElement>('[command="--zoom-out"]').click();
  expect(view().range).toBe(mapRange);

  // Check the same pointer event so a late ResizeObserver redraw can't pass.
  const center = Vec.clone(view().mapCenter);
  let beforeMove: number;
  let redrawn = false;

  canvas.addEventListener(
    'pointermove',
    () => {
      beforeMove = draws.calls.length;
    },
    { capture: true },
  );

  canvas.addEventListener('pointermove', () => {
    redrawn ||=
      draws.calls.length > beforeMove &&
      Vec.distance(center, view().mapCenter) > 0;
  });

  await userEvent.pointer([
    { target: canvas, keys: '[MouseLeft>]' },
    { target: canvas, coords: { x: 80, y: 100 }, keys: '[/MouseLeft]' },
  ]);
  expect(redrawn).toBe(true);
  expect(panel.classList.contains('hud-map-dragging')).toBe(false);
  expect(onMapTarget).not.toHaveBeenCalled();

  const station = stationMarker(Vec.clone(view().mapCenter));

  update({ mapMarkers: [station] });
  await userEvent.click(canvas);
  expect(onMapTarget).toHaveBeenCalledWith(station);
  update({ target: station, mapMarkers: [station] });
  expect(element.querySelector('.hud-target [data-name]').textContent).toBe(
    'Corral-6',
  );
  expect(element.querySelector('.hud-target [data-kind]').textContent).toBe(
    'Station',
  );
  expect(element.querySelector<HTMLElement>('[data-value-row]').hidden).toBe(
    true,
  );
  update();
  await userEvent.click(canvas);
  expect(onMapTarget).toHaveBeenLastCalledWith(undefined);
});
