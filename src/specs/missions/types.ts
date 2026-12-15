import type { ItemId } from '../items';
import type { ShipId } from '../ships';

type Difficulty = 'easy' | 'medium' | 'hard';

export type CountRange = { min: number; max: number };

type Difficulties<Options> = Record<
  Difficulty,
  Options & {
    jumps: CountRange;
    timeLimitMinutes: number;
    reward: {
      type: 'unicredits';
      amount: number;
      perJump: number;
    };
  }
>;

export type ShipmentSpec = {
  item: Extract<ItemId, 'dispatch' | 'parts' | 'supplies' | 'diamond' | 'opal'>;
  title: string;
  purpose: string;
  slots: CountRange;
  bonus?: number;
  riskPremium?: number;
};

export type MissionSpec = {
  title: string;
  shortDescription: string;
  longDescription: string[];
  faction: string;
} & (
  | {
      kind: 'fetch';
      difficulties: Difficulties<{
        prospectDistance: number;
        minerals: {
          item: Extract<ItemId, 'diamond' | 'amethyst' | 'gold' | 'opal'>;
          itemCount: CountRange;
          jumps?: CountRange;
        }[];
      }>;
    }
  | {
      kind: 'bounty';
      pirates: string[];
      difficulties: Difficulties<{
        ship: ShipId;
        patrolDistance: CountRange & { fallbackMin: number };
      }>;
    }
  | {
      kind: 'delivery';
      difficulties: Difficulties<{
        shipments: ShipmentSpec[];
        destination: 'nearest' | 'any' | 'farthest';
        pirateChance: number;
      }>;
    }
  | {
      kind: 'survey';
      difficulties: Difficulties<{
        range: number;
        distance: CountRange;
        asteroidCount: CountRange;
        pirateChance: number;
        rates: {
          perKm: number;
          perAsteroid: number;
          perSide: number;
          riskPremium: number;
        };
      }>;
    }
  | { kind: 'clear'; difficulties: Difficulties<{ maxAsteroids: number }> }
);
