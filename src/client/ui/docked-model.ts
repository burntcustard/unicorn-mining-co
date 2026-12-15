import { Module } from '../objects/modules/module';
import { type Ship } from '../objects/ship';
import { type Mount } from '../types';
import { stationModuleIds, type ModuleId } from '../../specs/modules';
import { moduleTypesById } from '../objects/modules';
import { deliveryFor } from '../network/mission-actions';
import type { MissionOffer } from '../protocol/network';
import type { ItemSpec } from '../../specs/items/types';

export type TradeEntry = [Module | ItemSpec, number, MissionOffer?];

export const tradeName = ([item, , delivery]: TradeEntry) =>
  delivery?.title || item.name;

export const readyDelivery = ([, count, delivery]: TradeEntry) =>
  delivery?.canComplete && delivery.cargoSlots === count ? delivery : undefined;

export const tradePrice = (entry: TradeEntry) => {
  const [item, count] = entry;
  const price = item.price ?? 0;
  const delivery = readyDelivery(entry);

  return delivery ? price * count + delivery.reward : price;
};

const powerPlantDisplayOrder: readonly ModuleId[] = [
  'powerPlant4A',
  'powerPlant4L',
  'powerPlant4H',
  'powerPlant4E',
  'powerPlant3A',
  'powerPlant3L',
  'powerPlant3H',
  'powerPlant3E',
  'powerPlant2A',
  'powerPlant2L',
  'powerPlant2H',
  'powerPlant2E',
  'powerPlant1A',
  'powerPlant1L',
  'powerPlant1H',
  'powerPlant1E',
];

const outfittingModuleTypes = [
  ...new Set([...powerPlantDisplayOrder, ...moduleTypesById.keys()]),
].map((id) => moduleTypesById.get(id)!);

export const cargoMenuEntriesOf = (
  craft: Pick<Ship, 'kind' | 'cargoContents'>,
) => {
  const groups = new Map<Module | ItemSpec | MissionOffer, TradeEntry>();

  for (const object of craft.cargoContents) {
    const item: Module | ItemSpec = object.item || object;
    const delivery =
      craft.kind === 'station' ? undefined : deliveryFor(object.id);
    const key = delivery ?? item;
    const entry = groups.get(key);

    if (entry) {
      entry[1]++;
    } else {
      groups.set(key, delivery ? [item, 1, delivery] : [item, 1]);
    }
  }

  return [...groups.values()].sort((a, b) =>
    tradeName(a).localeCompare(tradeName(b), 'en-US'),
  );
};

const moduleRows = new WeakMap<Ship, number[]>();

export const fitsOf = (ship: Ship, mount: Mount) => {
  const modulesById = new Map(
    ship.modules.map((module) => [module.id, module]),
  );
  const ids = (moduleRows.get(ship) || []).filter((id) => modulesById.has(id));

  modulesById.forEach((_module, id) => {
    if (!ids.includes(id)) ids.push(id);
  });

  moduleRows.set(ship, ids);
  const rows = ids.map((id) => modulesById.get(id)!);

  return outfittingModuleTypes
    .filter((type) => mount.fits.includes(type))
    .flatMap<Module | typeof Module>((type) => {
      const owned = rows.filter(
        (module) =>
          module.constructor === type &&
          (!module.mount || module.mount === mount),
      );

      if (owned.length) return owned;
      return stationModuleIds.includes(type.definitionId) ? [type] : [];
    });
};
