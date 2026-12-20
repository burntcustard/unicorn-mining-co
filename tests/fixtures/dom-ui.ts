import { onTestFinished } from 'vitest';
import { init } from '../../src/client/core';
import { game } from '../../src/client/game';
import {
  hangarState,
  setHangarActionDispatcher,
} from '../../src/client/network/hangar-actions';
import { createPlayerShip } from '../../src/client/objects/create-ship';
import { Item } from '../../src/client/objects/item';
import { Station } from '../../src/client/objects/station';
import { player } from '../../src/client/player';
import {
  addEntity,
  createWorld,
  entityId,
} from '../../src/client/simulation/world';
import {
  preloadDockedUi,
  syncDockedUi,
} from '../../src/client/ui/dom/docked-loader';
import { clearNotifications } from '../../src/client/ui/dom/notifications';
import { ui } from '../../src/client/ui/dom/ui';
import { autogunAmmo } from '../../src/specs/items';
import type { ShipId } from '../../src/specs/ships';
import { corralShipOffers } from '../../src/specs/stations/market';

export async function dock(shipType: ShipId = 'mustang') {
  onTestFinished(() => {
    ui.clear();
    clearNotifications();
  });

  const { canvas, context } = init();
  const world = createWorld();
  const ship = addEntity(world, createPlayerShip(world, { shipType }));
  const station = addEntity(world, new Station({ world, id: entityId(world) }));

  Object.assign(game, { canvas, ctx: context });
  player.ships = [ship];
  player.berth = undefined;
  player.launchRequested = undefined;
  player.credits = 10000;
  ship.dockedTo = station.id;
  station.cargoContents = Array.from(
    { length: 300 },
    () => new Item(autogunAmmo, { world, id: entityId(world) }),
  );

  hangarState.busy = false;

  setHangarActionDispatcher(() => {
    hangarState.shipsForSale = corralShipOffers;
    hangarState.busy = false;
  });

  syncDockedUi({ ship, available: true, confirmedDock: station.id });
  await preloadDockedUi();
  return station;
}

export const button = (selector: string) =>
  document.querySelector<HTMLButtonElement>(selector);
export const row = (value: string) => button(`.dock-row[value="${value}"]`);
