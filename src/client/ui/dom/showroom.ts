import { Ship } from '../../objects/ship';
import { HornDrill, SearchLight, moduleTypesById } from '../../objects/modules';
import { shipSpecsById, type ShipId } from '../../../specs/ships';
import { itemIds, itemTypes } from '../../../specs/items';
import { drawMissionAsteroids } from './mission-asteroids';
import shipPreview from './ship-preview';

const showroom = new Map<ShipId, Ship>();
const missionShips = new Map<ShipId, Ship>();

export const showroomShip = (id: ShipId, missionKind?: string) => {
  const omitMiningEquipment =
    missionKind === 'ambush' ||
    missionKind === 'escort' ||
    missionKind === 'bounty';
  const cache = omitMiningEquipment ? missionShips : showroom;
  let ship = cache.get(id);

  if (!ship) {
    ship = new Ship({ shipType: id });

    for (const { mount, module } of shipSpecsById.get(id).initialLoadout) {
      const Type = moduleTypesById.get(module);

      if (omitMiningEquipment && (Type === HornDrill || Type === SearchLight)) {
        continue;
      }

      ship.fit(new Type(), ship.mounts[mount]);
    }

    cache.set(id, ship);
  }

  return ship;
};

export const drawMissionIcon = (canvas: HTMLCanvasElement) => {
  const icon = canvas.getAttribute('data-mission-icon');

  if (shipSpecsById.has(icon as ShipId)) {
    const kind = canvas.getAttribute('data-mission-kind');

    shipPreview.shipThumbnail(canvas, showroomShip(icon as ShipId, kind), {
      zoom: icon === 'courser' ? 1.55 : 1.15,
    });
  } else if (icon === 'survey' || icon === 'clear') {
    drawMissionAsteroids(canvas, icon);
  } else {
    const item = itemTypes[itemIds.findIndex((id) => id === icon)];

    if (item) shipPreview.itemThumbnail(canvas, item);
  }
};
