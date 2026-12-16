import * as Vec from '../utilities/vector';
import { type PlayerInput } from './input';
import { type AsteroidSegment } from './entities';
import { type ModuleState } from '../objects/craft';
import { type WreckageSegment } from '../objects/wreckage-segment';
import { type WorldSound } from './sounds';
import { type ShipOffer } from '../../specs/stations/types';
import type { missionKinds } from '../../specs/protocol';

export type NetworkVector = Vec.Value;
export type ReplicatedModule = ModuleState;

export type MissionAction = {
  command: 'LIST' | 'ACCEPT' | 'ABANDON' | 'COMPLETE' | 'TRACK';
  missionId: string;
};

export type MissionOffer = {
  id: string;
  kind: (typeof missionKinds)[number];
  title: string;
  faction: string;
  shortDescription: string;
  description: string;
  sector: string;
  jumps: number;
  item: string;
  difficulty: string;
  progress: string;
  canComplete: boolean;
  reward: number;
  waypoint?: Vec.Value;
  route?: Vec.Value[];
  escortRadius?: number;
  escortPilot?: string;
  // IDs of the assigned cargo, marked asteroids or mission transport.
  targets?: number[];
  cargoSlots?: number;
  // Full allowance on offers, rounded up to whole minutes once accepted.
  minutesLeft?: number;
};

export type HangarAction = {
  command:
    | 'LIST'
    | 'BUY'
    | 'SPECIAL'
    | 'SELL'
    | 'PILOT'
    | 'RENAME'
    | 'REPAIR'
    | 'REFUEL'
    | 'PAINT';
  shipId: number;
  value: string;
};

export type CraftAction =
  | { action: 'buy'; module: number; moduleId: number; mount?: number }
  | { action: 'buyAmmo' | 'refuel' }
  | { action: 'repairHull'; hullIndex: number }
  | { action: 'sell' | 'buyStock'; objectIds: number[] }
  | { action: 'equip'; moduleId: number; mount: number }
  | { action: 'remove'; mount: number }
  | { action: 'paint'; moduleId?: number; mount?: number; paint: number }
  | { action: 'repair'; moduleId?: number; mount?: number };

export type StationStockEntry =
  | ReplicatedEntity
  | { id: number; resource: number }
  | { id: number; module: ReplicatedModule };

export type StationStockUpdate = {
  stationId: number;
  replace: boolean;
  removedIds: number[];
  entries: StationStockEntry[];
};

export type ReplicatedEntity = {
  stationMarker?: boolean;
  stationStockEntries?: StationStockEntry[];
  cargoContents?: (ReplicatedEntity | { moduleIndex: number })[];
  definitionId?: string;
  contents?: number[];
  decay?: number;
  friction?: number;
  dockedTo?: number;
  health?: number;
  hullHealth?: number[];
  id: number;
  kind:
    | 'asteroid'
    | 'item'
    | 'ship'
    | 'station'
    | 'navBeacon'
    | 'object'
    | 'projectile'
    | 'jumpGate'
    | 'wormhole';
  opening?: number;
  openingTarget?: number;
  blockedBeams?: number;
  destinationName?: string;
  name?: string;
  npcState?: string;
  targetLabel?: string;
  launching?: number;
  transitTime?: number;
  transitGate?: number;
  mass?: number;
  message?: string;
  pendingUpdateTime?: number;
  maxSpeed?: number;
  maxHealth?: number;
  modules?: ReplicatedModule[];
  wreckage?: WreckageSegment[];
  shapeOutline?: number[][];
  paint?: number;
  shades?: readonly string[];
  playerNumber?: number;
  pointCount?: number;
  position: NetworkVector;
  radius: number;
  radiusEven?: number;
  resource?: number;
  rounds?: number;
  fuel?: number;
  storedPower?: number;
  firing?: boolean;
  hostile?: boolean;
  rotation: number;
  spin: number;
  segments?: AsteroidSegment[];
  thrust?: number;
  turn?: number;
  velocity?: NetworkVector;
};

export type PlayerInputMessage = {
  input: PlayerInput;
  /**
   * Seconds into the simulation tick; omitted by tick-aligned callers.
   */
  offset?: number;
  sequence: number;
  tick: number;
  type: 'input';
};

export type MapMarker = {
  kind: 'field' | 'station' | 'ship' | 'jumpGate' | 'wormhole';
  id: number;
  position: Vec.Value;
  radius: number;
  name: string;
  definitionId: string;
  color: string;
  senderRole?: string;
};

export type GalacticMap = {
  sectors: { id: string; name: string; cell: [number, number] }[];
  links: [number, number][];
  wormholeLinks: [number, number][];
  currentSector: number;
  enabledCount: number;
};

export type ClientMessage =
  | { type: 'sectorMap'; position: Vec.Value }
  | { type: 'galacticMap' }
  | ({ type: 'missions' } & MissionAction)
  | ({ type: 'hangar' } & HangarAction)
  | { type: 'gateAccess'; gateId: number }
  | { type: 'chat'; channel: number; text: string }
  | { type: 'profile'; displayName: string }
  | {
      playerId: string | null;
      type: 'hello' | 'prepare';
    }
  | ({ type: 'dock'; sequence?: number } & CraftAction)
  | { type: 'respawn' | 'activity' | 'play' | 'leave' }
  | { type: 'snapshotAck'; sequence: number }
  | PlayerInputMessage;

export type ServerMessage =
  | { type: 'leave' }
  | { type: 'sectorMap'; mapMarkers: MapMarker[] }
  | ({ type: 'galacticMap' } & GalacticMap)
  | {
      type: 'missions';
      offers: MissionOffer[];
      active: MissionOffer[];
      error: string;
      notice?: string;
    }
  | {
      type: 'hangar';
      shipId: number;
      credits: number;
      error: string;
      ships: ReplicatedEntity[];
      shipsForSale: ShipOffer[];
    }
  | {
      type: 'chat';
      cargoDemand?: number;
      channel: number;
      sender: string;
      senderRole: string;
      text: string;
    }
  | { type: 'sounds'; sounds: WorldSound[] }
  | { type: 'profile'; displayName: string }
  | { type: 'progress'; unlockedPaints: number; credits?: number }
  | {
      shipId: number;
      type: 'respawn';
    }
  | {
      playerNumber: number;
      playerId: string;
      serverTick: number;
      shipId: number;
      spawn: NetworkVector;
      type: 'welcome';
      displayName?: string;
      worldSeed: number;
      sectorName?: string;
      unlockedPaints?: number;
      credits?: number;
      traversedWormholeIds?: number[];
    }
  | {
      snapshotSequence?: number;
      acknowledgedSequence?: number;
      acknowledgedDockSequence?: number;
      credits?: number;
      dockIds?: [number, number][];
      inputLead?: number;
      fullEntities: ReplicatedEntity[];
      // Runtime spawns out of replication range still consume ids, so the
      // counter has to travel or prediction reuses one that is already taken.
      nextEntityId: number;
      serverTick: number;
      type: 'load' | 'snapshot';
      entityIds?: number[];
      removedEntityIds?: number[];
      stationStock?: StationStockUpdate;
      convoy?: { id: number; position: Vec.Value };
      asteroidPositions?: NetworkVector[];
      asteroidSplice?: [
        start: number,
        deleteCount: number,
        positions: NetworkVector[],
      ];
    };
