import {
  encodeClientMessage,
  encodeServerControl,
} from '../../../src/client/protocol/binary-control';
import { emptyPlayerInput } from '../../../src/client/protocol/input';
import { missionKinds } from '../../../src/specs/protocol';
import * as Vec from '../../../src/client/utilities/vector';
import type {
  ClientMessage,
  GalacticMap,
  MissionOffer,
} from '../../../src/client/protocol/network';

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString('hex');
const playerId = '01234567-89ab-cdef-0123-456789abcdef';

const mission: MissionOffer = {
  id: '35184372088833-survey',
  kind: 'survey',
  title: 'Survey Axius',
  faction: 'Unicorn Mining Co.',
  shortDescription: 'Scan the field.',
  description: 'Survey the asteroid field in Axius.',
  sector: 'Axius',
  jumps: 1,
  item: '',
  difficulty: 'Medium',
  progress: '',
  canComplete: false,
  reward: 3000,
};

const client: ClientMessage[] = [
  { type: 'sectorMap', position: { x: -12500.25, y: 62000.5 } },
  { type: 'galacticMap' },
  { type: 'missions', command: 'LIST', missionId: '' },
  { type: 'missions', command: 'ACCEPT', missionId: mission.id },
  { type: 'missions', command: 'TRACK', missionId: mission.id },
  { type: 'missions', command: 'COMPLETE', missionId: mission.id },
  { type: 'missions', command: 'ABANDON', missionId: mission.id },
  { type: 'hangar', command: 'LIST', shipId: 0, value: '' },
  { type: 'hangar', command: 'BUY', shipId: 0, value: 'kestrel' },
  { type: 'hangar', command: 'RENAME', shipId: 2 ** 48, value: '🦄 <&> ship' },
  { type: 'hangar', command: 'SELL', shipId: 2 ** 48, value: '' },
  { type: 'hangar', command: 'PILOT', shipId: 2 ** 48, value: '' },
  { type: 'hangar', command: 'REPAIR', shipId: 2 ** 48, value: '' },
  { type: 'hangar', command: 'REFUEL', shipId: 2 ** 48, value: '' },
  { type: 'hangar', command: 'PAINT', shipId: 2 ** 48, value: '2' },
  { type: 'gateAccess', gateId: 2 ** 45 },
  { type: 'chat', channel: 0, text: 'Hello 🦄 <&>' },
  { type: 'chat', channel: 1, text: '🦄'.repeat(240) },
  { type: 'hello', playerId: null },
  { type: 'hello', playerId },
  { type: 'prepare', playerId: null },
  { type: 'prepare', playerId },
  { type: 'play' },
  { type: 'profile', displayName: 'aé🦄 <&>\u0000' },
  { type: 'input', tick: 130, sequence: 52, input: emptyPlayerInput() },
  {
    type: 'input',
    tick: 131,
    sequence: 53,
    offset: 0.0125,
    input: {
      ...emptyPlayerInput(),
      hornDrill: true,
      shieldGenerator: true,
      thrust: 1,
      turn: -1,
    },
  },
  {
    type: 'input',
    tick: 132,
    sequence: 54,
    offset: 0.015,
    input: {
      ...emptyPlayerInput(),
      hornDrill: true,
      cargoHatch: true,
      searchLight: true,
      shieldGenerator: true,
      launch: true,
      thrust: 1,
      turn: 1,
      fire: true,
      plasmaActive: true,
      autogunActive: true,
      laserActive: true,
      cargoRelease: true,
      flightMode: true,
      thrustBoost: true,
      targetId: -130,
    },
  },
  { type: 'dock', action: 'buy', module: 7, moduleId: -42 },
  { type: 'dock', action: 'buy', module: 7, moduleId: -43, mount: 0 },
  {
    type: 'dock',
    action: 'buy',
    module: 7,
    moduleId: -44,
    mount: 5,
    sequence: 8,
  },
  { type: 'dock', action: 'buy', module: 7, moduleId: Number.MAX_SAFE_INTEGER },
  {
    type: 'dock',
    action: 'buy',
    module: 7,
    moduleId: -Number.MAX_SAFE_INTEGER,
  },
  { type: 'dock', action: 'sell', objectIds: [-3, 9, 128] },
  { type: 'dock', action: 'buyStock', objectIds: [42] },
  { type: 'dock', action: 'equip', moduleId: -15, mount: 5 },
  { type: 'dock', action: 'remove', mount: 4 },
  { type: 'dock', action: 'paint', paint: 6, moduleId: -22, mount: 2 },
  { type: 'dock', action: 'paint', paint: 8 },
  { type: 'dock', action: 'repair', moduleId: -22 },
  { type: 'dock', action: 'repairHull', hullIndex: 4 },
  { type: 'dock', action: 'refuel' },
  { type: 'respawn' },
  { type: 'snapshotAck', sequence: 16384 },
  { type: 'activity' },
];

const fullWelcome = {
  type: 'welcome' as const,
  playerNumber: 2,
  shipId: 5,
  serverTick: 80,
  playerId,
  worldSeed: 25,
  spawn: { x: -400, y: 250 },
  unlockedPaints: 486,
  credits: 500,
  displayName: 'aé🦄 <&>\u0000',
  sectorName: 'Hippokoon',
};

const server = [
  {
    type: 'missions' as const,
    offers: [
      {
        ...mission,
        minutesLeft: 240,
        description: [
          'Survey the asteroid field in Axius. Fly to the marker at the center of the field to start the survey.',
          'Use your searchlight to scan each marked asteroid. The assay office needs a reading from every one.',
          'Return to the issuing station with the results before the survey window closes.',
        ].join('\n\n'),
      },
    ],
    active: missionKinds.map((kind, i) => ({
      ...mission,
      kind,
      id: `${kind}-2`,
      jumps: i,
      item: kind === 'fetch' ? 'gold' : '',
      progress: i ? 'In transit' : 'Ready to complete',
      canComplete: !i,
      ...(i && { waypoint: Vec.create(-1024.5, 128.25) }),
      ...(kind === 'delivery' && {
        item: 'diamond',
        cargoSlots: 1,
        targets: [45],
        minutesLeft: 105,
      }),
      ...(kind === 'survey' && { targets: [2 ** 46, 2 ** 46 + 13] }),
      ...(kind === 'clear' && { targets: [42, -321, Number.MAX_SAFE_INTEGER] }),
      ...(kind === 'escort' && {
        item: 'finch',
        escortRadius: 500,
        escortPilot: 'Nia Marsh',
        targets: [71],
      }),
      ...(kind === 'ambush' && {
        item: 'kestrel',
        route: [Vec.create(-512, 592), Vec.create(123, 0), Vec.create(0, -313)],
      }),
    })),
    error: 'Already accepted this mission.',
  },
  {
    type: 'missions' as const,
    offers: [] as MissionOffer[],
    active: [] as MissionOffer[],
    error: '',
    notice: 'Mission complete!',
  },
  {
    type: 'sectorMap' as const,
    mapMarkers: (
      ['field', 'station', 'ship', 'jumpGate', 'wormhole'] as const
    ).map((kind, index) => ({
      kind,
      id: 2 ** 45 + index,
      position: { x: -12500.25, y: 62000.5 },
      radius: kind === 'field' ? 3500 : 0,
      name: kind === 'ship' ? 'Pilot 🦄' : '',
      definitionId: kind === 'station' ? 'corral-6' : '',
      color: kind === 'ship' ? '#4df' : '',
      ...(kind === 'ship' ? { senderRole: 'admin' } : {}),
    })),
  },
  {
    type: 'galacticMap',
    sectors: [
      { id: 'patroclus', name: 'Axius', cell: [0, 0] },
      { id: 'acamas', name: 'Méntor', cell: [-1, 1] },
      { id: 'amphios', name: 'Dares', cell: [1, -1] },
    ],
    links: [[0, 2]],
    wormholeLinks: [[0, 1]],
    currentSector: 1,
    enabledCount: 2,
  } satisfies { type: 'galacticMap' } & GalacticMap,
  ...['user', 'owner', 'friendly', 'admin', 'hostile'].map((senderRole) => ({
    type: 'chat' as const,
    channel: 1,
    senderRole,
    sender: 'Pilot 🦄',
    text: 'Hello sectors',
  })),
  {
    type: 'sounds' as const,
    sounds: [0, 1, 2, 3, 4, 5, 6, 7, 9].map((effect) => ({
      effect,
      id: -130,
      by: 2,
      position: { x: -400.25, y: 250.5 },
    })),
  },
  ...[0, 281474976710999].map((cargoDemand) => ({
    type: 'chat' as const,
    channel: 0,
    sender: 'Pirate',
    senderRole: 'hostile',
    text: '',
    cargoDemand,
  })),
  { type: 'profile' as const, displayName: 'aé🦄 <&>\u0000' },
  fullWelcome,
  {
    ...fullWelcome,
    traversedWormholeIds: [2 ** 32 + 3, 2 ** 45 + 1],
  },
  {
    type: 'welcome' as const,
    playerNumber: 2,
    shipId: 5,
    serverTick: 80,
    playerId,
    worldSeed: 25,
    spawn: { x: -400, y: 250 },
  },
  { type: 'respawn' as const, shipId: 22 },
  { type: 'progress' as const, unlockedPaints: 511, credits: 1234 },
];

export default {
  client: client.map((message) => ({
    message,
    hex: hex(encodeClientMessage(message)),
  })),
  server: server.map((message) => ({
    message,
    hex: hex(encodeServerControl(message)),
  })),
};
