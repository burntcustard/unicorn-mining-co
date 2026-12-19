import { afterEach, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { button, dock, row } from '../../../../tests/fixtures/dom-ui';
import {
  courier,
  delivery,
  mission,
} from '../../../../tests/fixtures/ui-mission-offers';
import {
  autogunAmmo,
  diamond,
  gold,
  opal,
  amethyst,
} from '../../../specs/items';
import { corralShipOffers } from '../../../specs/stations/market';
import {
  hangarState,
  setHangarActionDispatcher,
} from '../../network/hangar-actions';
import {
  missionState,
  resetMissions,
  setMissionActionDispatcher,
} from '../../network/mission-actions';
import { createPlayerShip } from '../../objects/create-ship';
import { Item } from '../../objects/item';
import { Laser } from '../../objects/modules';
import { player } from '../../player';
import { cloneEntity } from '../../simulation/world-state';
import { ui } from './ui';

afterEach(resetMissions);

test('trading one bundle at a time preserves the stack and returns to the tab on the last sale', async () => {
  const station = await dock();
  const { ship, credits } = player;

  button('[value="trade"]').click();
  await userEvent.keyboard('{ArrowDown}{Enter} ');
  expect(station.cargoContents).toHaveLength(298);
  expect(player.credits).toBe(credits - 2 * autogunAmmo.price);
  expect(ship.cargoContents).toHaveLength(2);
  expect(row('shop:item-5')).toHaveFocus();
  await userEvent.keyboard('{ArrowLeft}{Enter}');
  expect(row('cargo:item-5')).toHaveFocus();
  expect(
    row('cargo:item-5').querySelector('.dock-trade-supply').textContent,
  ).toBe('1');
  await userEvent.keyboard(' ');
  expect(button('[value="trade"]')).toHaveFocus();
  expect(player.credits).toBe(credits);
  expect(ship.cargoContents).toHaveLength(0);
  player.credits = 0;
  ui.current.update();
  expect(row('shop:item-5').ariaDisabled).toBe('true');
  const price = row('shop:item-5').querySelector('.dock-trade-price');

  expect(getComputedStyle(price).color).toBe('rgb(255, 119, 119)');
  expect(getComputedStyle(price).opacity).toBe('1');
  await userEvent.keyboard('{ArrowDown}');
  expect(button('[command="--launch"]')).toHaveFocus();
  // Unaffordable stock is skipped by arrow navigation but can still be inspected.
  await userEvent.click(row('shop:item-5'), { force: true });
  expect(document.querySelector('[data-trade-value]')).toHaveClass('text-red');
  await userEvent.keyboard('{Enter} ');
  expect(row('shop:item-5')).toHaveFocus();
  expect(ship.cargoContents).toHaveLength(0);
});

test('trade matches rows by visible position across mismatched group headings', async () => {
  const station = await dock();

  player.ship.cargoContents = [
    new Item(gold),
    new Item(opal),
    new Laser(),
    new Item(autogunAmmo),
  ];
  station.cargoContents = [amethyst, diamond, gold, opal, autogunAmmo].map(
    (spec) => new Item(spec),
  );
  button('[value="trade"]').click();
  await userEvent.keyboard('{ArrowDown}{ArrowDown}{ArrowDown}{ArrowRight}');
  expect(row('shop:item-3')).toHaveFocus();
  await userEvent.keyboard('{ArrowLeft}{ArrowDown}{ArrowRight}');
  expect(row('shop:item-5')).toHaveFocus();
  await userEvent.keyboard('{ArrowLeft}');
  expect(row('cargo:item-5')).toHaveFocus();
  expect(player.ship.cargoContents).toHaveLength(4);
});

test('a refreshed market trades only the clicked module and clears a removed row’s preview', async () => {
  const station = await dock();
  const { ship, credits } = player;
  const first = new Laser();
  const second = new Laser();

  station.cargoContents.push(first, second);
  button('[value="trade"]').click();
  const offer = row(`shop:module-${second.id}`);

  station.cargoContents = station.cargoContents.map((entity) =>
    cloneEntity({ entity }),
  );
  ui.current.update();
  await userEvent.click(offer.querySelector('.dock-trade-price'));
  expect(ship.cargoContents.map((item) => item.id)).toEqual([second.id]);
  expect(station.cargoContents.some((item) => item.id === first.id)).toBe(true);
  expect(player.credits).toBe(credits - second.price);
  expect(document.querySelector('[data-title]').textContent).toBe('Trade');
  expect(document.querySelector('.dock-screen :focus')).toBeNull();
  row(`cargo:module-${second.id}`).click();
  expect(ship.cargoContents).toHaveLength(0);
  expect(player.credits).toBe(credits);
});

test('hangar locks a pending purchase and selects the newly confirmed ship even for a duplicate model', async () => {
  const station = await dock();
  const send = vi.fn();

  setHangarActionDispatcher(send);
  button('.ui-tab[value="hangar"]').click();
  expect(
    document.querySelectorAll('[data-ships-for-sale] button'),
  ).toHaveLength(corralShipOffers.length);
  await userEvent.hover(row('offer:finch'));
  expect(document.querySelector('[data-title]').textContent).toBe('Hangar');

  const buy = button('[command="--ship"][value="BUY"]');

  for (let i = 0; i < 2; i++) {
    row('offer:finch').click();
    buy.click();

    expect(send).toHaveBeenLastCalledWith({
      command: 'BUY',
      shipId: 0,
      value: 'finch',
    });

    expect(buy.disabled).toBe(true);
    const purchased = createPlayerShip(station.world, { shipType: 'finch' });

    purchased.dockedTo = station.id;
    player.ships.unshift(purchased);
    hangarState.busy = false;
    ui.current.update();
    expect(row(`owned:${purchased.id}`).ariaPressed).toBe('true');
    expect(document.querySelector('[data-description]').textContent).toBe(
      'Currently piloting this ship.',
    );
  }

  const previous = player.ships[1];

  row(`owned:${previous.id}`).click();
  button('[value="PILOT"]').click();

  expect(send).toHaveBeenLastCalledWith({
    command: 'PILOT',
    shipId: previous.id,
    value: '',
  });

  hangarState.busy = false;
  hangarState.error = 'Pilot change rejected';
  ui.current.update();
  expect(document.querySelector('[data-hangar-status]').textContent).toBe(
    hangarState.error,
  );
});

test('renaming and selling address the selected ship and show service deductions before confirmation', async () => {
  await dock();
  const { ship } = player;
  const send = vi.fn();

  setHangarActionDispatcher(send);
  ship.fuel = 1;
  ship.mounts[0].health = 1;
  button('.ui-tab[value="hangar"]').click();
  row(`owned:${ship.id}`).click();
  button('[value="RENAME"]').click();
  const name = document.querySelector<HTMLInputElement>('#ship-name');

  name.value = 'Blue Finch-42';
  name.form.requestSubmit();

  expect(send).toHaveBeenCalledWith({
    command: 'RENAME',
    shipId: ship.id,
    value: name.value,
  });

  ship.name = name.value;
  hangarState.busy = false;
  ui.current.update();
  expect(row(`owned:${ship.id}`).textContent).toContain(ship.name);

  const sell = button('[commandfor="ship-sale-dialog"]');

  sell.click();
  expect(
    document.querySelector('[data-ship-sale-description]').textContent,
  ).toContain(ship.name);
  const prices = Array.from(
    document.querySelectorAll('[data-ship-sale-values] dd'),
    (value) => Number(value.textContent.replace(/[^0-9-]/g, '')),
  );

  expect(prices.slice(3, 5)).toEqual([
    -ship.repairCost(ship.mounts[0]),
    -ship.refuelCost,
  ]);
  expect(prices.at(-1)).toBe(
    prices.slice(0, -1).reduce((sum, price) => sum + price),
  );
  button('#ship-sale-dialog [command="close"]').click();
  expect(send).toHaveBeenCalledTimes(1);
  sell.click();
  button('#ship-sale-dialog [type="submit"]').click();

  expect(send).toHaveBeenLastCalledWith({
    command: 'SELL',
    shipId: ship.id,
    value: '',
  });

  player.berth = player.ships.pop();
  hangarState.busy = false;
  ui.current.update();
  expect(button('[command="--launch"]').disabled).toBe(true);
  expect(document.querySelector('[data-launch-unavailable]')).toBeVisible();
  button('[value="trade"]').click();
  ui.current.escape();
  expect(document.querySelector('#launch-dialog[open]')).toBeTruthy();
  button('#launch-dialog [command="--tab"]').click();
  expect(button('.ui-tab[value="hangar"]').ariaCurrent).toBe('page');
  expect(player.launchRequested).toBeUndefined();
});

test('a stranded pilot can choose a special offer when regular purchase is unaffordable', async () => {
  await dock();
  const send = vi.fn();

  setHangarActionDispatcher(send);
  player.credits = 123;
  player.berth = player.ships.pop();
  button('.ui-tab[value="hangar"]').click();
  row('offer:mustang').click();
  expect(button('[command="--ship"][value="BUY"]').disabled).toBe(true);
  expect(document.querySelector('[data-special-offer]').textContent).toContain(
    '(123)',
  );
  expect(button('[value="SPECIAL"]')).toBeVisible();
  button('[value="SPECIAL"]').click();

  expect(send).toHaveBeenCalledWith({
    command: 'SPECIAL',
    shipId: 0,
    value: 'mustang',
  });
});

test('mission acceptance respects cargo space, pending requests and changes to available offers', async () => {
  await dock();
  const send = vi.fn();
  const bounty = mission('bounty');

  setMissionActionDispatcher(send);
  button('[value="missions"]').click();
  expect(send).toHaveBeenCalledWith({ command: 'LIST', missionId: '' });
  missionState.offers = [delivery, bounty, mission('survey')];
  missionState.busy = false;
  player.ship.cargoContents = Array.from(
    { length: player.ship.cargoSpace },
    () => new Item(diamond),
  );
  ui.current.update();
  row('mission:deliver-1').click();
  expect(button('[command="--accept"]').disabled).toBe(true);
  player.ship.cargoContents = [];
  ui.current.update();
  button('[command="--accept"]').click();

  expect(send).toHaveBeenLastCalledWith({
    command: 'ACCEPT',
    missionId: delivery.id,
  });

  expect(button('[command="--accept"]').disabled).toBe(true);

  missionState.active = [delivery];
  missionState.offers.shift();
  missionState.busy = false;
  ui.current.update();
  await document.activeViewTransition?.finished;
  expect(button('[data-missions] button').value).toBe('mission:deliver-1');
  ui.current.escape();
  expect(row('mission:deliver-1')).toHaveFocus();
  await userEvent.keyboard('{ArrowDown}{Enter}');
  expect(button('[command="--accept"]')).toHaveFocus();
  missionState.offers.shift();
  ui.current.update();
  expect(button('[command="--accept"]')).toBeNull();
  expect(row('mission:survey-1')).toHaveFocus();
  row('mission:deliver-1').click();
  button('[command="--abandon"]').click();

  expect(send).toHaveBeenLastCalledWith({
    command: 'ABANDON',
    missionId: delivery.id,
  });
});

test('the mission board tracks a second job and completes an untracked job', async () => {
  await dock();
  const send = vi.fn();
  const survey = mission('survey', { canComplete: true });

  setMissionActionDispatcher(send);
  button('[value="missions"]').click();
  missionState.active = [survey, delivery];
  missionState.busy = false;
  ui.current.update();
  row('mission:deliver-1').click();
  expect(button('[command="--complete"]')).toBeNull();
  await userEvent.click(button('[command="--track"]'));

  expect(send).toHaveBeenLastCalledWith({
    command: 'TRACK',
    missionId: delivery.id,
  });

  // The server sends the tracked mission first.
  missionState.active = [delivery, survey];
  missionState.busy = false;
  ui.current.update();
  expect(button('[data-missions] button')).toBe(row('mission:deliver-1'));
  expect(row('mission:deliver-1').ariaPressed).toBe('true');
  expect(button('[command="--track"]')).toBeNull();
  row('mission:survey-1').click();
  await userEvent.click(button('[command="--complete"]'));

  expect(send).toHaveBeenLastCalledWith({
    command: 'COMPLETE',
    missionId: survey.id,
  });
});

test('delivery cargo prevents selling the ship and is separate from ordinary goods in Trade', async () => {
  await dock();
  const send = vi.fn();
  const assigned = new Item(diamond);
  const job = { ...courier, targets: [assigned.id] };

  setMissionActionDispatcher(send);
  missionState.active = [job];
  player.ship.cargoContents = [assigned, new Item(diamond)];
  button('.ui-tab[value="hangar"]').click();
  button('[data-owned-ships] button').click();
  expect(button('[commandfor="ship-sale-dialog"]').disabled).toBe(true);
  button('[value="trade"]').click();
  row('cargo:item-0').click();
  expect(player.ship.cargoContents).toEqual([assigned]);
  const shipment = 'cargo:delivery-courier-1';

  expect(
    row(shipment).querySelector('[data-trade-action="SELL"]'),
  ).toBeTruthy();
  job.canComplete = true;
  ui.current.update();
  expect(
    row(shipment).querySelector('[data-trade-action="COMPLETE"]'),
  ).toBeTruthy();
  row(shipment).click();

  expect(send).toHaveBeenCalledWith({
    command: 'COMPLETE',
    missionId: courier.id,
  });
});
