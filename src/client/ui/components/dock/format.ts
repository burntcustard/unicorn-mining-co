import { player } from '../../../player';
import { Module } from '../../../objects/modules/module';
import type { MissionOffer } from '../../../protocol/network';
import type { TradeEntry } from '../../docked-model';

export const buyLabel = (price = 0, label = 'Buy') =>
  player.credits < price ? `${label} (insufficient funds)` : label;

export const money = (value: number) => `${value.toLocaleString('en-US')}$`;
export const formatHealth = (value: number, maximum: number) =>
  `${Math.floor(value)}/${maximum}`;
export const hullNumber = (value: number) => String(value + 1).padStart(2, '0');
export const itemKey = (item: Module | typeof Module) =>
  item instanceof Module ? `owned-${item.id}` : `shop-${item.definitionId}`;

export const tradeKey = ([item, , delivery]: TradeEntry) => {
  if (delivery) return `delivery-${encodeURIComponent(delivery.id)}`;
  return item instanceof Module ? `module-${item.id}` : `item-${item.resource}`;
};

export const missionKey = ({ id }: MissionOffer) =>
  `mission:${encodeURIComponent(id)}`;

export const missionTime = (minutes: number) => {
  if (minutes < 60) return `${minutes} min`;
  const hours = `${Math.floor(minutes / 60)}h`;

  return minutes % 60 ? `${hours} ${minutes % 60}min` : hours;
};
