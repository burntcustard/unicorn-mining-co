import type { MissionOffer } from '../../src/client/protocol/network';

export const mission = (
  kind: MissionOffer['kind'],
  overrides: Partial<MissionOffer> = {},
): MissionOffer => ({
  kind,
  id: kind + '-1',
  title: kind,
  shortDescription: kind + ' objective',
  description: kind + ' briefing',
  faction: 'Mining Co.',
  sector: 'Axius',
  jumps: 0,
  difficulty: 'Easy',
  reward: 430,
  minutesLeft: 60,
  progress: '',
  canComplete: false,
  item: '',
  ...overrides,
});

export const delivery = mission('delivery', {
  id: 'deliver-1',
  item: 'supplies',
  cargoSlots: 8,
});

export const courier = mission('delivery', {
  id: 'courier-1',
  title: 'Courier',
  item: 'diamond',
  cargoSlots: 1,
});
