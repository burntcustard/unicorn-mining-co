import { player } from '../../../player';
import { Module } from '../../../objects/modules/module';
import type { ItemSpec } from '../../../../specs/items/types';

export const buyLabel = (price = 0, label = 'Buy') =>
  player.credits < price ? `${label} (insufficient funds)` : label;

export const money = (value: number) => `${value.toLocaleString('en-US')}$`;
export const formatHealth = (value: number, maximum: number) =>
  `${Math.floor(value)}/${maximum}`;
export const hullNumber = (value: number) => String(value + 1).padStart(2, '0');
export const itemKey = (item: Module | typeof Module) =>
  item instanceof Module ? `owned-${item.id}` : `shop-${item.definitionId}`;
export const tradeKey = (item: Module | ItemSpec) =>
  item instanceof Module ? `module-${item.id}` : `item-${item.resource}`;
