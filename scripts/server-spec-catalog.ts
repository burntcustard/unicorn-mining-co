import { navBeaconSpec } from '../src/specs/nav-beacon';
import { jumpGateSpec, jumpGateHull } from '../src/specs/jump-gate';
import { wormholeSpec } from '../src/specs/wormhole';
import { portalSpec } from '../src/specs/portal';
import {
  sectorNames,
  sectorNameShuffleCount,
  sectorGeneration,
  startingSectorId,
} from '../src/specs/sectors';
import { moduleSpecForServer } from '../src/specs/modules/simulation';
import { renderingLayers } from '../src/specs/rendering-layers';
import {
  defaultMass,
  defaultFriction as gameObjectFriction,
  defaultAngularInertiaScale,
} from '../src/specs/game-object';
import {
  defaultFriction as craftFriction,
  defaultHealth,
  hullBounciness,
  defaultActivationDuration,
  wreckageDecay,
  wreckageHealth,
} from '../src/specs/craft';
import { colors, paintColors } from '../src/specs/colors';
import { pirateDialog } from '../src/specs/dialog/pirate';
import { marauderSpec } from '../src/specs/npcs/marauder';
import { minerSpec } from '../src/specs/npcs/miner';
import { pirateSpec } from '../src/specs/npcs/pirate';
import { collectorSpec } from '../src/specs/npcs/collector';
import { collectorDialog } from '../src/specs/dialog/collector';
import { minerDialog } from '../src/specs/dialog/miner';
import { npcMovement } from '../src/specs/npc-movement';
import { jumpGateDialog } from '../src/specs/dialog/jump-gate';
import { itemSilhouettes } from '../src/specs/items/silhouettes';
import { itemIds, itemSpecs } from '../src/specs/items/index';
import { missionSpecs } from '../src/specs/missions/index';
import type { CountRange } from '../src/specs/missions/types';
import {
  moduleIds,
  moduleSpecs,
  stationModuleIds,
} from '../src/specs/modules/index';
import type { ModuleSpec } from '../src/specs/modules/types';
import { shipSpecs, type ShipId } from '../src/specs/ships/index';
import type { ShipSpec } from '../src/specs/ships/types';
import type { StationSpec } from '../src/specs/stations/types';
import { stationSpecs } from '../src/specs/stations/index';
import {
  corralInitialCargoContents,
  corralShipOffers,
} from '../src/specs/stations/market';
import {
  binaryFieldIds,
  controlMessageIds,
  dockActionIds,
  entityKindIds,
} from '../src/specs/protocol';
import { itemDefaults } from '../src/specs/items/defaults';
import {
  physics,
  linearSlop,
  contactSpeedThreshold,
} from '../src/specs/physics';
import { motion } from '../src/specs/local-movement';
import { flight } from '../src/specs/control-ship';
import { simulationStep } from '../src/specs/simulation';
import {
  asteroidDebris,
  minimumAsteroidLightFacing,
  searchLightIntervals,
  asteroidRefractiveIndex,
  searchLightInset,
} from '../src/specs/asteroid';
import { startingCredits } from '../src/specs/player';
import { updateTiers } from '../src/specs/update-tier';
import { maxCatchUpTicks } from '../src/specs/game-session';
import { maxPredictionTicks } from '../src/specs/prediction';
import {
  visibleRange,
  ballisticReplicateEvery,
  replication,
} from '../src/specs/replication';
import {
  regionSize,
  worldRanges,
  serverRegionRanges,
} from '../src/specs/region-manager';
import {
  preGeneratedRadius,
  regionGeneration,
} from '../src/specs/region-generation';

const simulation = {
  asteroidDebris,
  minimumAsteroidLightFacing,
  searchLightIntervals,
  asteroidRefractiveIndex,
  searchLightInset,
  physics,
  linearSlop,
  contactSpeedThreshold,
  motion,
  flight,
  simulationStep,
  updateTiers,
  maxCatchUpTicks,
  maxPredictionTicks,
  visibleRange,
  ballisticReplicateEvery,
  replication,
  regionSize,
  worldRanges,
  serverRegionRanges,
  preGeneratedRadius,
};

const missionDifficulties = ['easy', 'medium', 'hard'] as const;

const catalog = {
  npcMovement,
  marauderSpec,
  minerSpec,
  pirateSpec,
  collectorSpec,
  collectorDialog,
  minerDialog,
  jumpGateDialog,
  pirateDialog,
  jumpGateSpec,
  wormholeSpec,
  portalSpec,
  jumpGateHull,
  navBeaconSpec,
  sectorNames,
  sectorNameShuffleCount,
  sectorGeneration,
  startingSectorId,
  startingCredits,
  colors,
  paintColors,
  itemDefaults,
  itemSilhouettes,
  itemIds,
  itemSpecs,
  // Each server entry is a complete set of terms for one kind and difficulty.
  // Keep this order stable so rearranging the authored keys cannot change a board.
  missionSpecs: missionSpecs.flatMap(({ difficulties, ...spec }) =>
    missionDifficulties.map((difficulty) => ({
      ...spec,
      difficulty,
      ...difficulties[difficulty],
    })),
  ),
  moduleIds,
  stationModuleIds,
  moduleSpecs: Object.fromEntries(
    Object.entries(moduleSpecs).map(([id, spec]) => [
      id,
      moduleSpecForServer(spec as ModuleSpec),
    ]),
  ),
  shipSpecs,
  stationSpecs: Object.fromEntries(
    Object.entries(stationSpecs).map(([id, spec]) => [
      id,
      {
        ...spec,
        shipsForSale: corralShipOffers,
        initialCargoContents: corralInitialCargoContents,
      },
    ]),
  ),
  protocol: {
    binaryFieldIds,
    controlMessageIds,
    dockActionIds,
    entityKindIds,
    palettes: Object.values(colors),
  },
  simulation,
  regionGeneration,
};

const unique = (values: readonly (number | string)[]) =>
  new Set(values).size === values.length;

const positiveCount = (value: number) =>
  Number.isSafeInteger(value) && value > 0;

const validCountRange = ({ min, max }: CountRange) =>
  positiveCount(min) && positiveCount(max) && min <= max;

const validOptionalCount = ({ min, max }: CountRange) =>
  Number.isSafeInteger(min) &&
  Number.isSafeInteger(max) &&
  min >= 0 &&
  min <= max;

const validJumps = ({ min, max }: CountRange) =>
  Number.isInteger(min) &&
  Number.isInteger(max) &&
  0 <= min &&
  min <= max &&
  max < sectorNames.length;

const validChance = (chance: number) => chance >= 0 && chance <= 1;

if (
  missionSpecs.length !== 7 ||
  !unique(missionSpecs.map(({ kind }) => kind)) ||
  !missionSpecs.every((spec) => {
    if (
      !spec.longDescription.length ||
      !spec.longDescription.every((text) => text.trim()) ||
      !Object.values(spec.difficulties).every(
        ({ jumps, timeLimitMinutes, reward: { amount, perJump } }) =>
          validJumps(jumps) &&
          positiveCount(timeLimitMinutes) &&
          Number.isInteger(amount) &&
          Number.isInteger(perJump) &&
          amount >= 0 &&
          perJump >= 0 &&
          amount + perJump * sectorNames.length <= 0xffffffff,
      )
    ) {
      return false;
    }

    switch (spec.kind) {
      case 'escort':
      case 'ambush':
        return (
          spec.pilots.length > 0 &&
          spec.pilots.every((name) => name.trim()) &&
          missionDifficulties.every((difficulty) => {
            const tier = spec.difficulties[difficulty];
            const { ship, gold, jumps, reward } = tier;

            if (
              !(ship in shipSpecs) ||
              !positiveCount(gold) ||
              gold > shipSpecs[ship].cargoSpace ||
              gold * itemSpecs.gold.price >= reward.amount
            ) {
              return false;
            }

            if ('raids' in tier) {
              return (
                positiveCount(tier.radius) &&
                validOptionalCount(tier.raids) &&
                validOptionalCount(tier.raiders) &&
                (tier.raids.max === 0 || tier.raiders.min > 0)
              );
            }

            return (
              tier.jumpWeights.length === jumps.max - jumps.min + 1 &&
              tier.jumpWeights.every(positiveCount) &&
              validCountRange(tier.stations) &&
              tier.stations.min >= 3 &&
              validCountRange(tier.guards) &&
              validOptionalCount(tier.turrets)
            );
          })
        );

      case 'fetch':
        return Object.values(spec.difficulties).every(
          ({ minerals, prospectDistance }) =>
            positiveCount(prospectDistance) &&
            minerals.length > 0 &&
            unique(minerals.map(({ item }) => item)) &&
            minerals.every(
              ({ item, itemCount, jumps }) =>
                item in itemSpecs &&
                validCountRange(itemCount) &&
                (!jumps || validJumps(jumps)),
            ),
        );

      case 'bounty':
        return (
          spec.pirates.length > 0 &&
          spec.pirates.every((name) => name.trim()) &&
          Object.values(spec.difficulties).every(
            ({ ship, patrolDistance: { min, max, fallbackMin } }) =>
              ship in shipSpecs &&
              0 < fallbackMin &&
              fallbackMin <= min &&
              min <= max &&
              Number.isFinite(max),
          )
        );

      case 'clear':
        return Object.values(spec.difficulties).every(({ maxAsteroids }) =>
          positiveCount(maxAsteroids),
        );

      case 'survey':
        return Object.values(spec.difficulties).every(
          ({ range, distance, asteroidCount, pirateChance, rates }) =>
            positiveCount(range) &&
            validCountRange(distance) &&
            validCountRange(asteroidCount) &&
            validChance(pirateChance) &&
            Object.values(rates).every(
              (rate) => Number.isSafeInteger(rate) && rate >= 0,
            ),
        );

      case 'delivery':
        return Object.values(spec.difficulties).every(
          ({ shipments, pirateChance }) =>
            validChance(pirateChance) &&
            shipments.length > 0 &&
            shipments.every(
              ({ item, title, purpose, slots, bonusPercent, riskPremium }) =>
                item in itemSpecs &&
                title.trim() &&
                purpose.trim() &&
                validCountRange(slots) &&
                (bonusPercent === undefined || positiveCount(bonusPercent)) &&
                (riskPremium === undefined || positiveCount(riskPremium)),
            ),
        );
    }
  })
) {
  throw new Error('Invalid mission specs');
}

function validLoadout(
  ship: ShipSpec,
  loadout: Readonly<ShipSpec['initialLoadout']> = ship.initialLoadout,
) {
  const mounts = ship.hullSegments.flatMap((segment) => segment.mounts ?? []);

  return (
    unique(loadout.map((entry) => entry.mount)) &&
    loadout.every(
      ({ mount, module }) =>
        Number.isInteger(mount) &&
        mounts[mount]?.some((point) => point.fits.includes(module)),
    )
  );
}

if (
  !unique(moduleIds) ||
  !unique(itemIds) ||
  !itemIds.every((id, index) => itemSpecs[id].resource === index) ||
  !moduleIds.every((id) => id in moduleSpecs) ||
  !Object.values(shipSpecs).every((ship) => validLoadout(ship)) ||
  !Object.entries(pirateSpec.bountyLoadouts).every(
    ([id, options]) =>
      options.length > 0 &&
      options.every(
        (loadout) =>
          loadout.length > 0 && validLoadout(shipSpecs[id as ShipId], loadout),
      ),
  ) ||
  ![...Object.values(shipSpecs), ...Object.values(stationSpecs)].every(
    (craft: ShipSpec | StationSpec) =>
      craft.hullSegments.every(
        (segment) =>
          !('mounts' in segment) ||
          segment.mounts?.every((mount) =>
            mount.every((point) => point.fits.every((id) => id in moduleSpecs)),
          ),
      ),
  ) ||
  !unique(Object.values(binaryFieldIds)) ||
  Object.values(binaryFieldIds).some(
    (value) => !Number.isInteger(value) || value < 1,
  ) ||
  ![controlMessageIds, dockActionIds, entityKindIds].every((ids) =>
    unique(Object.values(ids)),
  )
) {
  throw new Error('Invalid spec IDs or mount references');
}

export const catalogJson = JSON.stringify(catalog);

export const numericConstants = {
  GameObjectMass: defaultMass,
  GameObjectFriction: gameObjectFriction,
  GameObjectAngularInertiaScale: defaultAngularInertiaScale,
  CraftFriction: craftFriction,
  CraftHealth: defaultHealth,
  HullZIndex: renderingLayers.shipHull,
  HullBounciness: hullBounciness,
  DefaultActivationDuration: defaultActivationDuration,
  WreckageDecay: wreckageDecay,
  WreckageHealth: wreckageHealth,
  LinearSlop: linearSlop,
  ContactSpeedThreshold: contactSpeedThreshold,
  AabbExtension: physics.aabbExtension,
  AabbMultiplier: physics.aabbMultiplier,
  MaxTranslation: physics.maxTranslation,
  MaxRotation: physics.maxRotation,
  MaxLinearCorrection: physics.maxLinearCorrection,
  PositionBaumgarte: physics.positionBaumgarte,
};
