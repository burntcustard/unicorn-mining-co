import { Ship } from '../../objects/ship';
import { moduleTypesById } from '../../objects/modules';
import { shipSpecsById, type ShipId } from '../../../specs/ships';
import { itemIds, itemTypes } from '../../../specs/items';
import { drawMissionAsteroids } from './mission-asteroids';
import shipPreview from './ship-preview';

const showroom = new Map<ShipId, Ship>();

export const showroomShip = (id: ShipId) => {
  let ship = showroom.get(id);

  if (!ship) {
    ship = new Ship({ shipType: id });
    shipSpecsById
      .get(id)
      .initialLoadout.forEach(({ mount, module }) =>
        ship.fit(new (moduleTypesById.get(module))(), ship.mounts[mount]),
      );
    showroom.set(id, ship);
  }

  return ship;
};

export const drawMissionIcon = (canvas: HTMLCanvasElement) => {
  const icon = canvas.getAttribute('data-mission-icon');

  if (shipSpecsById.has(icon as ShipId)) {
    shipPreview.shipThumbnail(canvas, showroomShip(icon as ShipId), {
      zoom: icon === 'courser' ? 1.55 : 1.15,
    });
  } else if (icon === 'survey' || icon === 'clear') {
    drawMissionAsteroids(canvas, icon);
  } else {
    const item = itemTypes[itemIds.findIndex((id) => id === icon)];

    if (item) shipPreview.itemThumbnail(canvas, item);
  }
};
