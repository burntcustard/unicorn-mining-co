import type { MissionSpec, ShipmentSpec } from './types';

const reward = {
  type: 'unicredits',
  amount: 45,
  perJump: 40,
} as const;

// Only shipments with a risk premium can attract pirates.
const shipments: ShipmentSpec[] = [
  {
    item: 'dispatch',
    title: 'Priority dispatch',
    purpose: 'The navigation crew needs fresh charts.',
    slots: { min: 1, max: 2 },
    bonusPercent: 10,
  },
  {
    item: 'parts',
    title: 'Replacement parts',
    purpose: 'A freighter needs drive components.',
    slots: { min: 3, max: 5 },
  },
  {
    item: 'supplies',
    title: 'Mining supplies',
    purpose: 'Restock the mining crew’s drill heads.',
    slots: { min: 6, max: 8 },
  },
  {
    item: 'diamond',
    title: 'Courier diamond',
    purpose: 'The assay office needs this exact diamond.',
    slots: { min: 1, max: 1 },
    riskPremium: 55,
  },
  {
    item: 'opal',
    title: 'Void opals',
    purpose: 'Carry {itemCount} void opals to the gem lab for grading.',
    slots: { min: 2, max: 3 },
    riskPremium: 55,
  },
];

export const dispatch = {
  kind: 'delivery',
  faction: 'Unicorn Mining Co.',
  difficulties: {
    easy: {
      jumps: { min: 0, max: 0 },
      destination: 'nearest',
      pirateChance: 0,
      shipments,
      timeLimitMinutes: 60,
      reward,
    },
    medium: {
      jumps: { min: 1, max: 1 },
      destination: 'any',
      pirateChance: 1,
      shipments,
      timeLimitMinutes: 60,
      reward,
    },
    hard: {
      jumps: { min: 2, max: 2 },
      destination: 'farthest',
      pirateChance: 1,
      shipments,
      timeLimitMinutes: 60,
      reward,
    },
  },
  title: '{shipment}',
  shortDescription: 'Deliver to {station}. {slots}.{risk}',
  longDescription: [
    '{purpose} Deliver to {station} in {sector} ({position}). Requires {slots}.{risk}{bonus}',
    '{purpose} I’ve arranged for the receiving crew at {station} in {sector} ({position}) to meet you at the dock. Set aside {slots} for the shipment.{risk}{bonus}',
  ],
} satisfies MissionSpec;
