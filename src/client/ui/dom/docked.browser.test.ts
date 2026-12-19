import { expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { button, dock, row } from '../../../../tests/fixtures/dom-ui';
import { paintColors } from '../../../specs/colors';
import { autogunAmmo, diamond } from '../../../specs/items';
import { Item } from '../../objects/item';
import { Laser } from '../../objects/modules';
import { player } from '../../player';
import { updateWorld } from '../../simulation/update-world';
import { syncDockedUi } from './docked-loader';
import { ui } from './ui';

test('station navigation skips unavailable services, wraps at the footer and returns to the opener', async () => {
  await dock();
  const overview = button('.ui-tab[value="overview"]');

  overview.click();
  await userEvent.tab({ shift: true });
  expect(button('[command="--launch"]')).toHaveFocus();
  await userEvent.tab();
  expect(overview).toHaveFocus();
  await userEvent.keyboard('{ArrowDown}');
  expect(button('[command="--hull-paint"]')).toHaveFocus();
  await userEvent.keyboard('{Enter}{ArrowRight}{Enter}');
  expect(button('[command="--paint"][aria-pressed="true"]')).toHaveFocus();
  expect(player.ship.shades).toBe(paintColors[1]);
  ui.current.escape();
  expect(button('[command="--hull-paint"]')).toHaveFocus();

  await userEvent.keyboard('{ArrowUp}{ArrowRight}');
  expect(overview.ariaCurrent).toBe('page');
  await userEvent.keyboard('{Enter}{ArrowDown}');
  expect(row('hull:0')).toHaveFocus();
  await userEvent.keyboard('{Enter}{Tab}');
  expect(button('[command="--launch"]')).toHaveFocus();
  await userEvent.keyboard(' ');
  expect(row('hull:0')).toHaveFocus();
  expect(player.launchRequested).toBeUndefined();
});

test('refueling and repairs charge their quotes once, then disable the services', async () => {
  await dock();
  const { ship, credits } = player;
  const refuel = button('[command="--refuel"]');
  const repair = button('[command="--repair-all"]');

  ship.fuel = 0;
  ship.mounts[0].health = 1;
  const hull = ship.hullHealth;

  hull[0] = 2;
  ship.hullHealth = hull;
  const cost =
    ship.refuelCost + ship.repairCost() + ship.repairCost(ship.mounts[0]);

  player.credits = 0;
  ui.current.update();
  expect(refuel.disabled).toBe(true);
  expect(repair.disabled).toBe(true);
  player.credits = credits;
  ui.current.update();
  await userEvent.click(refuel);
  expect(ship.fuel).toBe(ship.fuelCapacity);
  expect(repair).toHaveFocus();
  await userEvent.keyboard('{Enter}');
  expect(ship.repairCost()).toBe(0);
  expect(ship.repairCost(ship.mounts[0])).toBe(0);
  expect(player.credits).toBe(credits - cost);
  expect(refuel.disabled).toBe(true);
  expect(repair.disabled).toBe(true);
  expect(button('[command="--hull-paint"]')).toHaveFocus();
});

test('a predicted bay contact corrected on the next frame never opens the station', async () => {
  const station = await dock();
  const { ship } = player;

  ui.clear();
  ship.dockedTo = undefined;
  ship.position.x = 150;
  updateWorld({ world: ship.world, inputs: new Map() });
  expect(ship.dockedTo).toBe(station.id);
  syncDockedUi({ ship, available: true, confirmedDock: undefined });
  expect(ui.current).toBeUndefined();
  ship.dockedTo = undefined;
  syncDockedUi({ ship, available: true, confirmedDock: undefined });
  expect(ui.current).toBeUndefined();
  ship.dockedTo = station.id;
  syncDockedUi({ ship, available: true, confirmedDock: station.id });
  expect(document.querySelector('#dock')).toBeVisible();
});

test('launch locks docking until the departure is confirmed', async () => {
  const station = await dock();
  const { ship } = player;
  const now = vi.spyOn(performance, 'now').mockReturnValue(1000);
  const footer = document.querySelector('.dock-footer');
  const label = footer.querySelector('[data-back-label]');
  const hints = footer.querySelector('div:last-child');
  const showHints = hints.checkVisibility();
  const fontSize = getComputedStyle(label).fontSize;
  const borderTopColor = getComputedStyle(footer).borderTopColor;

  ui.current.escape();

  expect(label).toHaveTextContent('Requesting launch');
  expect(footer.querySelector('button kbd')).toBeVisible();
  expect(footer.querySelector('[data-queue-notice]')).not.toBeVisible();

  expect(player.launchRequested).toEqual({
    shipId: ship.id,
    stationId: station.id,
    sent: false,
  });

  expect(button('[command="--launch"]').disabled).toBe(true);
  expect(document.querySelector<HTMLElement>('.dock-workspace').inert).toBe(
    true,
  );
  now.mockReturnValue(1400);
  ui.current.update();
  ui.current.escape();
  expect(label).toHaveTextContent('Launch queued');
  expect(label).toHaveStyle({ fontSize });
  expect(footer).toHaveStyle({ borderTopColor });
  expect(footer.querySelector('button kbd')).toBeVisible();
  expect(footer.querySelector('[data-queue-notice]')).toBeVisible();
  expect(footer.querySelector('.dock-launch-icon')).not.toBeVisible();
  expect(hints.checkVisibility()).toBe(showHints);

  ship.dockedTo = undefined;
  syncDockedUi({ ship, available: true, confirmedDock: undefined });
  expect(document.querySelector('#dock')).toBeNull();
});

test('replicated damage updates a focused row in place and reveals Repair', async () => {
  await dock();
  button('[value="outfitting"]').click();
  await userEvent.keyboard('{ArrowDown}');
  const hull = row('hull:0');
  const image = hull.querySelector('canvas');
  const health = player.ship.hullHealth;

  health[0] = 2;
  player.ship.hullHealth = health;
  ui.current.update();
  expect(hull).toHaveFocus();
  expect(hull.querySelector('canvas')).toBe(image);
  expect(hull.textContent).toContain(`2/${player.ship.hullSegments[0].health}`);
  await userEvent.keyboard('{Enter}');
  expect(button('[value="FIX"]')).toHaveFocus();
  await userEvent.keyboard('{Enter}');
  expect(hull).toHaveFocus();
  expect(player.ship.repairCost()).toBe(0);
});

test('removing a module previews candidates without buying and refits the original instance', async () => {
  await dock();
  const { ship, credits } = player;
  const mount = ship.mounts[0];
  const original = mount.module;

  button('[value="outfitting"]').click();
  row('mount:0').click();
  expect(button('[value="REMOVE"]')).toHaveFocus();
  await userEvent.keyboard('{Enter>2/}');
  expect(button('[data-candidates] button')).toHaveFocus();
  expect(document.querySelector<HTMLElement>('.dock-detail').hidden).toBe(true);
  expect(ship.cargoContents).toEqual([original]);
  await userEvent.keyboard('{ArrowDown}{ArrowUp}{Enter}');
  expect(button('[value="EQUIP"]')).toHaveFocus();
  expect(mount.module).toBeFalsy();
  expect(player.credits).toBe(credits);
  await userEvent.keyboard(' ');
  expect(mount.module).toBe(original);
  expect(ship.cargoContents).toHaveLength(0);
  expect(button('[value="REMOVE"]')).toHaveFocus();
  ui.current.escape();
  expect(row('mount:0')).toHaveFocus();
});

test('choosing a laser shows beam statistics and buying fits it without using cargo space', async () => {
  await dock();
  const { ship, credits } = player;

  button('[value="outfitting"]').click();
  row('mount:0').click();
  button('[value="REMOVE"]').click();
  const cargo = [...ship.cargoContents];
  const laser = row('shop-laser');

  await userEvent.hover(laser);
  expect(document.querySelector('[data-fitting-preview]')).toBeVisible();
  expect(
    document.querySelector('[data-candidates] [aria-pressed="true"]'),
  ).toBeNull();
  await userEvent.click(laser);
  expect(laser).toHaveFocus();
  const stats = document.querySelector('[data-weapon-stats]');

  expect(stats.textContent).toMatch(/DPS[\d.]+ROF∞/);

  for (const label of stats.querySelectorAll('abbr')) {
    await userEvent.hover(label);

    expect(label).toHaveStyle({
      textDecorationLine: 'underline',
      textDecorationStyle: 'solid',
    });

    expect(getComputedStyle(label, '::after').content).toBe(
      `"${label.ariaLabel}"`,
    );
  }

  expect(stats.getBoundingClientRect().bottom).toBeLessThanOrEqual(
    document.querySelector('[data-module-power]').getBoundingClientRect().top,
  );
  const price = Number(
    document.querySelector('[data-price]').textContent.replace(/\D/g, ''),
  );

  button('[command="--item"][value="BUY"]').click();
  expect(player.credits).toBe(credits - price);
  expect(ship.mounts[0].module).toBeInstanceOf(Laser);
  expect(ship.cargoContents).toEqual(cargo);
  expect(button('[value="REMOVE"]')).toHaveFocus();
  const receipt = document.querySelector(
    '.toast-notifications .notification:last-child',
  );

  expect(receipt.querySelector('h3').textContent).toBe('Beam Laser');
  expect(receipt.querySelector('.hud-notification-surtitle').textContent).toBe(
    'Purchased & Equipped:',
  );
});

test('full cargo blocks removal but permits selling, then equipping a specific duplicate', async () => {
  await dock();
  const { ship } = player;
  const first = new Laser();
  const second = new Laser();

  ship.cargoContents = [first, second];

  while (ship.cargoContents.length < ship.cargoSpace) {
    ship.cargoContents.push(new Item(diamond));
  }

  button('[value="outfitting"]').click();
  row('mount:0').click();
  expect(button('[value="REMOVE"]').disabled).toBe(true);
  button('[command="--item"][value="SELL"]').click();
  expect(ship.cargoContents).toHaveLength(ship.cargoSpace);
  row(`owned-${second.id}`).click();
  button('[value="EQUIP"]').click();
  expect(ship.mounts[0].module).toBe(second);
  expect(ship.cargoContents).toContain(first);
  expect(ship.cargoContents).not.toContain(second);
});

test('a power plant preview changes the instruments without changing the loadout', async () => {
  await dock();
  const { ship } = player;
  const mount = ship.mounts.findIndex(
    ({ module }) => module && module.behavior === 'powerPlant',
  );
  const instruments = () =>
    ['mass', 'acceleration', 'turn', 'storage'].map((name) =>
      Number(
        document
          .querySelector(`[data-instrument-${name}]`)
          .textContent.replaceAll(',', '')
          .match(/[\d.]+/)[0],
      ),
    );

  button('[value="outfitting"]').click();
  const fitted = instruments();

  ship.fit(0, ship.mounts[mount]);
  ui.current.update();
  const [mass, acceleration, turn, storage] = instruments();

  expect(mass).toBeLessThan(fitted[0]);
  expect(acceleration).toBeGreaterThan(fitted[1]);
  expect(turn).toBeGreaterThan(fitted[2]);
  expect(storage).toBeLessThan(fitted[3]);
  row(`mount:${mount}`).click();
  const preview = document
    .querySelector('.dock-preview')
    .getBoundingClientRect();

  await userEvent.hover(row('shop-powerPlant2H'));
  expect(instruments()[0]).toBeGreaterThan(mass);
  expect(ship.mounts[mount].module).toBeFalsy();
  const label = document
    .querySelector('[data-fitting-preview]')
    .getBoundingClientRect();

  expect(label.width).toBeGreaterThan(0);
  expect(label.left + label.width / 2).toBeCloseTo(
    preview.left + preview.width / 2,
    0,
  );
  expect(label.bottom).toBeLessThanOrEqual(
    document.querySelector('.dock-energy').getBoundingClientRect().top,
  );
});

test('the ammunition shortcut buys the selected weapon’s resource at its own price', async () => {
  const station = await dock('courser');
  const { ship, credits } = player;
  const cannon = ship.mounts[0].module;

  if (!cannon) throw new Error('Cannon not fitted');
  button('[value="outfitting"]').click();
  row('mount:0').click();
  const buy = button('[value="BUY_AMMO"]');

  buy.click();
  expect(player.credits).toBe(credits - autogunAmmo.price);
  cannon.ammo = { ...autogunAmmo, resource: 999, price: 7 };
  station.cargoContents.push(new Item(cannon.ammo));
  ui.current.update();
  expect(document.querySelector('[data-ammo-price]').textContent).toBe('7$');
  buy.click();
  expect(player.credits).toBe(credits - autogunAmmo.price - 7);
  expect(ship.cargoContents.map((item) => item.resource)).toContain(999);
});
