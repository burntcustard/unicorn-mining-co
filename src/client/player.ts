import * as Vec from './utilities/vector';
import { Ship } from './objects/ship';
import { moduleTypesById } from './objects/modules/index';
import { startingCredits } from '../specs/player';
import { mustang } from '../specs/ships/mustang';
import { game } from './game';
import { colors, paintColors } from '../specs/colors';
import { type Shades } from './types';
import { showNotification } from './ui/dom/notifications';

export const player = {
  berth: undefined as Ship | undefined,
  launchRequested: undefined as
    | { shipId: number; stationId: number; sent: boolean }
    | undefined,
  credits: startingCredits,
  ships: [
    new Ship({
      shades: colors.white,
      position: Vec.create(),
      networked: 1,
    }),
  ],
  // The first owned ship is the one the player is currently piloting.
  get ship() {
    return this.ships[0] || this.berth!;
  },
  unlockedPaints: [...paintColors] as Shades[],
  visitedStations: new Set<number>(),
  started: false,
};

/**
 * Restore the server's paint choices after joining or receiving progress.
 */
export const syncPaintUnlocks = (
  mask: number | undefined,
  paints = player.unlockedPaints,
) => {
  if (mask === undefined) return;
  paints.splice(
    0,
    paints.length,
    ...paintColors.filter((_, i) => mask & (1 << i)),
  );
};

const paintUnlocks = new Map<string, Shades>([
  ['RED', colors.red],
  ['ORANGE', colors.orange],
  ['YELLOW', colors.yellow],
  ['GREEN', colors.green],
  ['CYAN', colors.cyan],
]);

export const paintUnlocked = (shades: Shades) =>
  player.unlockedPaints.includes(shades);

export const unlockPaint = (
  color: string,
  reason: string,
  { surtitle, creditChange }: { surtitle?: string; creditChange?: number } = {},
) => {
  const shades = paintUnlocks.get(color);

  if (shades && !paintUnlocked(shades)) {
    player.unlockedPaints.push(shades);

    showNotification({
      heading: `${reason} - ${color} UNLOCKED`,
      surtitle,
      type: 'success',
      creditChange,
    });

    return true;
  }
};

player.ship.destroyed = () => {
  unlockPaint('RED', 'DAMAGED');
};

player.ship.docked = (station: Ship) => {
  player.visitedStations.add(station.id);

  if (player.visitedStations.size > 2) unlockPaint('GREEN', '3 STATION VISITS');
};

mustang.initialLoadout.forEach(({ mount, module }) =>
  player.ship.fit(
    new (moduleTypesById.get(module)!)(),
    player.ship.mounts[mount],
  ),
);

export const readSlate = ({
  message,
  unlock,
}: {
  message: string;
  unlock?: string;
}) => {
  if (unlock) unlockPaint(unlock, 'CARGO FOUND');
  showNotification({ heading: message, type: 'info' });
};

export const adoptPlayerShip = ({
  ship,
  ownedShips,
}: {
  ship: Ship;
  ownedShips?: Ship[];
}) => {
  const previous = player.ship;

  if (previous !== ship) previous.remove();

  ship.destroyed = previous.destroyed;
  ship.docked = previous.docked;

  ship.networked = 1;

  if (ownedShips) {
    const ships = ownedShips.some((owned) => owned.id === ship.id)
      ? [ship, ...ownedShips.filter((owned) => owned.id !== ship.id)]
      : ownedShips;

    player.ships.splice(0, player.ships.length, ...ships);
    player.berth = player.ships.length ? undefined : ship;
  } else {
    player.ships[0] = ship;
  }

  if (!game.sprites.includes(ship)) ship.add();
};
