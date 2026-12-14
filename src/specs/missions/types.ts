import type { ItemId } from '../items';
import type { ShipId } from '../ships';

type Difficulty = 'easy' | 'medium' | 'hard';

export type CountRange = { min: number; max: number };

export type MissionSpec = {
  title: string;
  shortDescription: string;
  longDescription: string[];
  faction: string;
  difficulties: Difficulty[];
  timeLimitMinutes: number;
  reward: {
    type: 'unicredits';
    amount: number;
    perJump: number;
  };
} & (
  | {
      kind: 'fetch';
      minerals: {
        item: Extract<ItemId, 'diamond' | 'amethyst' | 'gold' | 'opal'>;
        adjacent?: boolean;
        itemCount: Record<Difficulty, CountRange>;
      }[];
    }
  | {
      kind: 'bounty';
      pirates: string[];
      ships: Record<Difficulty, ShipId>;
      patrolDistance: Record<
        Difficulty,
        { min: number; max: number; fallbackMin: number }
      >;
    }
  | {
      kind: 'delivery';
      shipments: {
        item: Extract<ItemId, 'message' | 'diamond'>;
        title: string;
        purpose: string;
        slots: CountRange;
        bonus?: number;
        riskPremium?: number;
      }[];
    }
  | { kind: 'survey'; range: number; asteroidCount: CountRange }
  | { kind: 'clear'; asteroidCount: number }
);
