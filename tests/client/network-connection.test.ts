import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { rolldown } from 'rolldown';
import { buildPrePlugin } from '../../plugins/build-plugins';
import {
  decodeClientMessage,
  encodeServerControl,
} from '../../src/client/protocol/binary-control';
import { snapshotDeltaQuery } from '../../src/client/protocol/binary-snapshot';
import type {
  MissionAction,
  MissionOffer,
  ServerMessage,
} from '../../src/client/protocol/network';
import * as Vec from '../../src/client/utilities/vector';
import { mission } from '../support/mission-board';
import { maxPredictionTicks } from '../../src/specs/prediction';
import { simulationStep } from '../../src/specs/simulation';
import { testBuildPlugin } from '../support/build-plugin.ts';

const status = { hidden: true, textContent: '' };
const sockets: TestWebSocket[] = [];

class TestWebSocket {
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;
  readyState = TestWebSocket.OPEN;
  onclose?: (event: { code: number; reason: string }) => void;
  onopen?: () => void;
  onmessage?: (event: { data: Uint8Array | string }) => void;
  closed: number[] = [];
  sent: Uint8Array[] = [];
  text: string[] = [];

  constructor(readonly url: string) {
    sockets.push(this);
  }

  send(data: Uint8Array | string) {
    if (typeof data === 'string') {
      this.text.push(data);
    } else {
      this.sent.push(data);
    }
  }

  close(code = 1000) {
    assert(code === 1000 || (code >= 3000 && code <= 4999));
    this.readyState = TestWebSocket.CLOSED;
    this.closed.push(code);
    this.onclose?.({ code, reason: '' });
  }
}

class TestDataChannel {
  binaryType = 'blob';
  onopen?: () => void;
  onmessage?: (event: { data: ArrayBuffer | string }) => void;

  constructor(
    readonly label: string,
    readonly options: RTCDataChannelInit,
  ) {}
}

const peers: TestRTCPeerConnection[] = [];

class TestRTCPeerConnection extends EventTarget {
  iceGatheringState: RTCIceGatheringState = 'new';
  connectionState: RTCPeerConnectionState = 'new';
  localDescription?: RTCSessionDescriptionInit;
  remoteDescription?: RTCSessionDescriptionInit;
  channel?: TestDataChannel;
  rejectAnswer = false;
  closes = 0;

  onconnectionstatechange?: () => void;

  constructor() {
    super();
    peers.push(this);
  }

  createDataChannel(label: string, options: RTCDataChannelInit) {
    this.channel = new TestDataChannel(label, options);
    return this.channel;
  }

  async createOffer(): Promise<RTCSessionDescriptionInit> {
    return { type: 'offer', sdp: 'initial offer' };
  }

  async setLocalDescription(description: RTCSessionDescriptionInit) {
    this.localDescription = description;
    this.iceGatheringState = 'gathering';
  }

  async setRemoteDescription(description: RTCSessionDescriptionInit) {
    this.remoteDescription = description;

    if (this.rejectAnswer) throw new Error('Invalid answer');
  }

  finishGathering() {
    this.localDescription = { type: 'offer', sdp: 'offer with candidates' };
    this.iceGatheringState = 'complete';
    this.dispatchEvent(new Event('icegatheringstatechange'));
  }

  close() {
    this.closes++;
    this.connectionState = 'closed';
  }
}

const settleRtc = () => new Promise<void>((resolve) => setImmediate(resolve));

const movementDatagram = (tick: bigint, id: bigint, position = 120) => {
  const data = new ArrayBuffer(40);
  const view = new DataView(data);

  view.setBigUint64(0, tick, true);
  view.setBigUint64(8, id, true);
  [position, -20, 3, -4, 0.5, -0.25].forEach((value, index) =>
    view.setFloat32(16 + index * 4, value, true),
  );
  return data;
};

const originalSetTimeout = globalThis.setTimeout;
const originalClearTimeout = globalThis.clearTimeout;

const timers = new Map<number, { at: number; run: () => void }>();

let nextTimer = 0;
let elapsed = 0;

const advanceTimers = (duration: number) => {
  const end = elapsed + duration;

  for (;;) {
    const next = [...timers].sort(([, a], [, b]) => a.at - b.at)[0];

    if (!next || next[1].at > end) break;
    const [id, { at, run }] = next;

    elapsed = at;
    timers.delete(id);
    run();
  }

  elapsed = end;
};

Object.assign(globalThis, {
  setTimeout: (run: () => void, delay: number) => {
    const id = ++nextTimer;

    timers.set(id, { at: elapsed + delay, run });
    return id;
  },
  clearTimeout: (id: number) => timers.delete(id),
});

Object.assign(globalThis, {
  document: {
    fonts: { check: () => false },
    getElementById: (id: string) =>
      id === 'connection-status' ? status : null,
  },
  location: { protocol: 'http:', host: 'localhost' },
  WebSocket: TestWebSocket,
  localStorage: {
    getItem: (): string | null => null,
    removeItem: () => {},
    setItem: () => {},
  },
  Path2D: class {
    addPath() {}
  },
});

const entry = resolve('src/__connection_test.ts');
const notificationModule = resolve('src/client/ui/dom/notifications.ts');
const bannedMessage =
  'Sorry, you have been banned. Contact john@burnt.io if you think this was a mistake';

const welcomeMessage = {
  type: 'welcome' as const,
  playerNumber: 1,
  shipId: 7,
  playerId: '01234567-89ab-cdef-0123-456789abcdef',
  serverTick: 0,
  worldSeed: 25,
  spawn: { x: 0, y: 0 },
};

const welcome = { data: encodeServerControl(welcomeMessage) };

const loadSnapshot = (tick: number) => ({
  data: Uint8Array.from([0x55, 0x4d, 1, 1, tick, 8, 0]),
});

const bundle = await rolldown({
  input: entry,
  plugins: [
    {
      name: 'connection-test',
      resolveId: (id) => (id === entry ? entry : undefined),
      load: (id) => {
        if (id === notificationModule) {
          return `export const notifications = [];
                  export const showNotification = ({heading, description, type, centered, creditChange}) =>
                    notifications.push([heading, description, type, centered, creditChange]);`;
        }

        return id === entry
          ? `import {NetworkClient, network} from '${resolve('src/client/network/network.ts')}';
             import {missionState, applyMissionAction} from '${resolve('src/client/network/mission-actions.ts')}';
             import {emptyPlayerInput} from '${resolve('src/client/protocol/input.ts')}';
             export {notifications} from '${notificationModule}';
             export {network, applyMissionAction};
             export const gameSocket = () => network.socket;
             export const inspectMissions = () => [
               missionState.busy, missionState.error, missionState.offers.map(offer => offer.id),
               missionState.active.map(mission => [mission.id, mission.progress, mission.waypoint?.x, mission.canComplete]),
             ];
             export const boardListed = () => missionState.listed;
             export const confirmDock = (serverTick = 2, dockedTo = 100, client = network) => client.receive({message: {
               type: 'snapshot', serverTick, nextEntityId: 9,
               fullEntities: [{id: client.shipId, kind: 'ship', dockedTo, position: {x: 0, y: 0},
                 velocity: {x: 0, y: 0}, rotation: 0, spin: 0, radius: 10}],
             }});
             export const applyDock = (client = network, dt = 0) => client.updateFrame({input: emptyPlayerInput(), now: performance.now() + 1, dt});
             export const requestLaunch = client => {
               client.player.launchRequested = {shipId: client.shipId, stationId: 100, sent: false};
             };
             export const launchPending = client => Boolean(client.player.launchRequested);
             export const confirmedDock = client => client.confirmedDock(client.shipId);
             export default (url = 'test', deferred = false) => new NetworkClient({url, deferred});
             export const startPlaying = client => client.enterWorld();
             export const returnToMenu = client => client.leaveWorld();
             export const traversedWormholes = client => [...client.traversedWormholeIds];
             export const currentMapSector = client => client.galacticMap?.currentSector;
             export const inspectSnapshot = client => [
               [...client.entityRecords.keys()],
               [...client.pendingEntities.keys()],
               client.asteroidPositions.map(position => position.x),
             ];
             export const inspectModule = client => {
               const module = client.entityRecords.get(7).modules[0];
               return [module.shades, module.segments[0].active];
             };
             export const receiveStationStock = client => {
               const stationId = 7;
               const receive = (serverTick, fullEntities, stationStock, type = 'snapshot') => {
                 client.receive({message: {type, serverTick, fullEntities, stationStock, entityIds: [stationId], nextEntityId: 104}});
               };
               const read = () => {
                 client.updateFrame({input: emptyPlayerInput(), now: performance.now() + 1, dt: 0});
                 const station = client.world.entities.get(stationId);
                 return [Math.round(station.position.x), station.rotation.toFixed(3), station.cargoContents.map(item => item.id)];
               };

               receive(1, [{id: stationId, kind: 'station', position: {x: 100, y: 0}, velocity: {x: 30, y: 0}, radius: 100, spin: 1, rotation: 0}],
                 {stationId, replace: true, removedIds: [], entries: [{id: 100, resource: 0}, {id: 101, resource: 0}]}, 'load');
               client.connected = true;
               receive(3, [], {stationId, replace: false, removedIds: [100], entries: [{id: 102, resource: 0}]});
               const patched = read();

               receive(4, [{id: stationId, position: {x: 200, y: 0}, rotation: 0.5}],
                 {stationId, replace: false, removedIds: [], entries: [{id: 103, resource: 0}]});
               receive(6, [], {stationId, replace: false, removedIds: [101], entries: []});
               const batched = read();

               receive(8, [], {stationId: 0, replace: false, removedIds: [], entries: []});
               return [patched, batched, read()];
             };
             export const switchDockedShip = client => {
               client.connected = true;
               client.playerNumber = 1;
               client.shipId = 7;
               client.world.players.set(1, {playerNumber: 1, shipId: 7});
               client.world.entities.set(7, {id: 7, dockedTo: 100, dead: false});
               client.receive({message: {type: 'respawn', shipId: 8}});
               const during = client.shipDestroyed;
               client.world.entities.delete(7);
               client.applySnapshot({message: {type: 'load', fullEntities: [], entityIds: [], nextEntityId: 1, serverTick: 1}});
               return [during, client.shipDestroyed];
             };
             export const inspectMovement = client => [
               client.connected,
               client.serverTick,
               [...client.remoteMotion.pendingMovement.values()].map(sample => [
                 sample.id, sample.tick, sample.position.x, sample.position.y,
                 sample.velocity.x, sample.velocity.y, sample.rotation, sample.spin,
               ]),
             ];
             export const setWorldTick = (client, tick) => {
               client.world.tick = tick;
             };`
          : undefined;
      },
    },
    buildPrePlugin(),
    testBuildPlugin(),
  ],
});

const { output } = await bundle.generate({ format: 'esm' });

await bundle.close();
const built = await import(
  `data:text/javascript;base64,${Buffer.from(output[0].code).toString('base64')}`
);
const connect = built.default;

assert.deepEqual(
  built.switchDockedShip(connect()),
  [false, true],
  'a docked ship switch stays available until the replacement snapshot is applied',
);

assert.deepEqual(
  built.receiveStationStock(connect()),
  [
    [102, '0.067', [101, 102]],
    [202, '0.567', [102, 103]],
    [204, '0.633', []],
  ],
  'stock updates and clearing preserve station pose ticks across applied and batched snapshots',
);

for (const [code, reason, expected] of [
  [4003, bannedMessage, bannedMessage],
  [4001, 'Session opened elsewhere', 'GAME OPEN IN ANOTHER TAB'],
] as const) {
  connect();
  let retries = 0;
  const setTimeout = globalThis.setTimeout;

  Object.assign(globalThis, {
    setTimeout: () => {
      retries++;
      return 0;
    },
  });

  try {
    sockets.at(-1)!.onclose!({ code, reason });
    assert.equal(status.hidden, false);
    assert.equal(status.textContent, expected);
    assert.equal(retries, 0);
  } finally {
    globalThis.setTimeout = setTimeout;
  }
}

timers.clear();
connect();
advanceTimers(1000);
assert.equal(status.textContent, 'CONNECTING TO GAME...');
sockets.at(-1)!.close(4002);
assert.equal(status.hidden, true);
assert.deepEqual(built.notifications, [
  ['AWAY TOO LONG', 'Reload to reconnect', 'alert', true, undefined],
]);
const idleSocketCount = sockets.length;

advanceTimers(15_000);
assert.equal(status.hidden, true);
assert.equal(sockets.length, idleSocketCount);

timers.clear();
connect('test', true);
advanceTimers(999);
assert.equal(status.hidden, true);
advanceTimers(1);
assert.equal(status.textContent, 'CONNECTING TO GAME...');
sockets.at(-1)!.onmessage!(welcome);
assert.equal(status.hidden, true);

connect('test', true);
const preparedSocket = sockets.at(-1)!;

preparedSocket.onmessage!(welcome);
advanceTimers(1000);
assert.equal(status.hidden, true);

preparedSocket.onclose!({ code: 1006, reason: '' });
advanceTimers(600);
const retrySocket = sockets.at(-1)!;

assert.notEqual(retrySocket, preparedSocket);
retrySocket.onmessage!(welcome);
advanceTimers(400);
assert.equal(status.hidden, true);

const mapClient = connect();
const mapSocket = sockets.at(-1)!;
const wormholeId = 2 ** 40 + 2 ** 32;

mapSocket.onmessage!({
  data: encodeServerControl({
    ...welcomeMessage,
    unlockedPaints: 0,
    credits: 0,
    displayName: '',
    sectorName: 'Test Sector',
    traversedWormholeIds: [wormholeId],
  }),
});

assert.deepEqual(built.traversedWormholes(mapClient), [wormholeId]);

mapSocket.onmessage!({
  data: encodeServerControl({ type: 'respawn', shipId: 8 }),
});

assert.deepEqual(
  built.traversedWormholes(mapClient),
  [wormholeId],
  'changing ships preserves the player’s traversed wormhole IDs',
);

const chart: Extract<ServerMessage, { type: 'galacticMap' }> = {
  type: 'galacticMap',
  sectors: [
    { id: 'first', name: 'First', cell: [0, 0] },
    { id: 'second', name: 'Second', cell: [1, 0] },
  ],
  links: [[0, 1]],
  wormholeLinks: [],
  enabledCount: 2,
  currentSector: 0,
};

mapSocket.onmessage!({ data: encodeServerControl(chart) });
assert.equal(built.currentMapSector(mapClient), 0);
mapSocket.onmessage!(welcome);
assert.equal(
  built.currentMapSector(mapClient),
  0,
  'transit keeps the chart until its update',
);
assert.deepEqual(
  built.traversedWormholes(mapClient),
  [],
  'a sector welcome replaces the previous sector’s traversed wormhole IDs',
);

mapSocket.onmessage!({
  data: encodeServerControl({ ...chart, currentSector: 1 }),
});

assert.equal(built.currentMapSector(mapClient), 1);

mapSocket.onmessage!({
  data: encodeServerControl({ ...welcomeMessage, worldSeed: 26 }),
});

assert.equal(
  built.currentMapSector(mapClient),
  undefined,
  'a different world clears the chart',
);

const socketUrl = 'ws://localhost/game-socket';

for (const code of [4002, 1006]) {
  timers.clear();
  const client = connect(socketUrl, true);
  const firstSocket = sockets.at(-1)!;
  const load = loadSnapshot(1);

  firstSocket.onopen!();
  firstSocket.onmessage!(welcome);
  const firstReady = built.startPlaying(client);

  firstSocket.onmessage!(load);
  await firstReady;
  built.returnToMenu(client);
  assert.equal(decodeClientMessage(firstSocket.sent.at(-1)!).type, 'leave');
  firstSocket.onmessage!({ data: encodeServerControl({ type: 'leave' }) });
  firstSocket.readyState = TestWebSocket.CLOSED;
  firstSocket.onclose!({ code, reason: '' });
  const socketCount = sockets.length;

  if (code === 4002) {
    advanceTimers(1000);
    assert.equal(sockets.length, socketCount);
    assert.equal(status.textContent, 'AWAY TOO LONG - PRESS PLAY TO RECONNECT');
    assert.equal(built.notifications.length, 1);
  }

  const nextReady = built.startPlaying(client);
  const newSocket = sockets.at(-1)!;

  assert.equal(newSocket.url, firstSocket.url);
  assert.equal(sockets.length, socketCount + 1);
  assert.equal(built.startPlaying(client), nextReady);
  newSocket.onopen!();
  assert.deepEqual(
    newSocket.sent.map((frame) => decodeClientMessage(frame).type),
    ['prepare'],
  );
  newSocket.onmessage!(welcome);
  assert.deepEqual(
    newSocket.sent.map((frame) => decodeClientMessage(frame).type),
    ['prepare', 'play'],
  );
  newSocket.onmessage!(load);
  await nextReady;
  advanceTimers(1000);
  assert.equal(sockets.length, socketCount + 1);
  assert.equal(status.hidden, true);
}

const extended = connect(socketUrl);
const extendedSocket = sockets.at(-1)!;

assert.equal(extendedSocket.url, `${socketUrl}?${snapshotDeltaQuery}`);
extendedSocket.onopen!();

const point = (x: number) => {
  const bytes = Buffer.alloc(16);

  bytes.writeDoubleLE(x);
  return [...bytes];
};

extendedSocket.onmessage!({
  data: Uint8Array.from([
    0x55,
    0x4d,
    1,
    64,
    1,
    10,
    3,
    ...point(0),
    ...point(1),
    ...point(2),
    2,
    7,
    0,
    8,
    0,
  ]),
});

extendedSocket.onmessage!({
  data: Uint8Array.from([
    0x55,
    0x4d,
    1,
    128,
    3,
    2,
    10,
    1,
    1,
    1,
    ...point(9),
    1,
    7,
    1,
    9,
    0,
  ]),
});

assert.deepEqual(built.inspectSnapshot(extended), [
  [8, 9],
  [8, 9],
  [0, 9, 2],
]);

connect(socketUrl);
const rejectedSocket = sockets.at(-1)!;

assert.equal(rejectedSocket.url, `${socketUrl}?${snapshotDeltaQuery}`);
rejectedSocket.onclose!({ code: 1006, reason: '' });
assert.equal(sockets.at(-1)!.url, socketUrl);
assert.notEqual(sockets.at(-1), rejectedSocket);

// Received deltas must be merged before a later render can coalesce them.
timers.clear();
const stream = connect();
const socket = sockets.at(-1)!;

socket.onopen!();
socket.onmessage!(welcome);
const packet = (tick: number, modules: number[]) =>
  Uint8Array.from([0x55, 0x4d, 1, 0, tick, 2, 1, 7, 1, 34, ...modules]);

// A full red module, a repaint to orange, then an animation and an
// unchanged module update all arrive before the game renders.
socket.onmessage!({ data: packet(1, [2, 5, 8, 0, 2, 0, 0]) });
socket.onmessage!({ data: packet(2, [2, 5, 8, 0, 2, 1, 0]) });
socket.onmessage!({ data: packet(3, [3, 1, 129, 8, 0, 2, 1, 1]) });
socket.onmessage!({ data: packet(4, [3, 0]) });
assert.deepEqual(socket.closed, []);

assert.deepEqual(built.inspectModule(stream), [
  ['#c61', '#e82', '#fa3', '#930', '#f80'],
  1,
]);

// Partial updates cannot be applied to a module that was never received.
const previousError = console.error;

try {
  console.error = () => {};

  socket.onmessage!({
    data: Uint8Array.from([0x55, 0x4d, 1, 0, 5, 2, 1, 8, 1, 34, 3, 0]),
  });
} finally {
  console.error = previousError;
}

assert.deepEqual(socket.closed, [4004]);
advanceTimers(600);
const stalledRetry = sockets.at(-1)!;

assert.notEqual(stalledRetry, socket);
assert.equal(stalledRetry.url, socket.url);
stalledRetry.onclose!({ code: 1006, reason: '' });
advanceTimers(399);
assert.equal(status.hidden, true);
advanceTimers(1);
assert.equal(status.textContent, 'CONNECTION LOST - RETRYING...');
advanceTimers(1000);
assert.equal(status.textContent, 'CONNECTION LOST - RETRYING...');
timers.clear();

const originalRtc = globalThis.RTCPeerConnection;

Object.assign(globalThis, { RTCPeerConnection: TestRTCPeerConnection });

try {
  const startMovement = () => {
    const client = connect(socketUrl);
    const socket = sockets.at(-1)!;
    const peerCount = peers.length;

    assert.equal(socket.url, `${socketUrl}?${snapshotDeltaQuery}&movement=1`);
    socket.onopen!();
    socket.onmessage!(welcome);
    socket.onmessage!(loadSnapshot(1));
    socket.onmessage!({ data: 'movement' });
    assert.equal(peers.length, peerCount + 1);
    return { client, socket, peer: peers.at(-1)! };
  };

  const { client, socket: movementSocket, peer } = startMovement();
  const channel = peer.channel!;

  assert.equal(channel.label, 'movement');

  assert.deepEqual(channel.options, {
    ordered: false,
    maxPacketLifeTime: 32,
  });

  assert.equal(channel.binaryType, 'arraybuffer');
  movementSocket.onmessage!({ data: 'movement' });
  assert.equal(peers.at(-1), peer, 'a repeated advertisement keeps one peer');

  await settleRtc();
  assert.deepEqual(movementSocket.text, [], 'ICE gathering must finish first');
  peer.finishGathering();
  await settleRtc();
  assert.deepEqual(movementSocket.text, ['movement\noffer with candidates']);
  movementSocket.onmessage!({ data: 'movement\nanswer from server' });
  await settleRtc();

  assert.deepEqual(peer.remoteDescription, {
    type: 'answer',
    sdp: 'answer from server',
  });

  channel.onopen!();
  advanceTimers(8000);
  assert.equal(
    peer.closes,
    0,
    'an open channel cancels its negotiation timeout',
  );

  for (const data of [
    'not binary',
    new ArrayBuffer(8),
    new ArrayBuffer(41),
    new ArrayBuffer(8 + 7 * 32),
    movementDatagram(2n ** 53n, 7n),
    movementDatagram(2n, 0n),
    movementDatagram(2n, 2n ** 53n),
    movementDatagram(2n, 7n, NaN),
    movementDatagram(2n, 7n, Infinity),
  ]) {
    channel.onmessage!({ data });
    assert.deepEqual(built.inspectMovement(client), [true, 1, []]);
  }

  built.setWorldTick(client, 1 + maxPredictionTicks);

  channel.onmessage!({
    data: movementDatagram(BigInt(2 + maxPredictionTicks), 7n),
  });

  assert.deepEqual(built.inspectMovement(client), [true, 1, []]);

  channel.onmessage!({
    data: movementDatagram(BigInt(maxPredictionTicks), 7n),
  });

  const movement = [
    true,
    1,
    [[7, maxPredictionTicks, 120, -20, 3, -4, 0.5, -0.25]],
  ];

  assert.deepEqual(built.inspectMovement(client), movement);

  peer.connectionState = 'failed';
  peer.onconnectionstatechange!();
  assert.equal(peer.closes, 1);

  channel.onmessage!({
    data: movementDatagram(BigInt(1 + maxPredictionTicks), 7n),
  });

  assert.deepEqual(
    built.inspectMovement(client),
    movement,
    'a closed peer cannot add poses',
  );
  movementSocket.onmessage!(loadSnapshot(3));
  assert.deepEqual(built.inspectMovement(client).slice(0, 2), [true, 3]);
  assert.deepEqual(movementSocket.closed, []);

  const timeout = startMovement();

  await settleRtc();
  advanceTimers(7999);
  assert.equal(timeout.peer.closes, 0);
  advanceTimers(1);
  assert.equal(timeout.peer.closes, 1);
  timeout.peer.finishGathering();
  await settleRtc();
  assert.deepEqual(
    timeout.socket.text,
    [],
    'timed-out ICE cannot send an offer',
  );
  timeout.socket.onmessage!(loadSnapshot(2));
  assert.deepEqual(built.inspectMovement(timeout.client), [true, 2, []]);
  assert.deepEqual(timeout.socket.closed, []);

  const failed = startMovement();

  await settleRtc();
  failed.peer.finishGathering();
  await settleRtc();
  failed.peer.rejectAnswer = true;
  failed.socket.onmessage!({ data: 'movement\ninvalid answer' });
  await settleRtc();
  assert.equal(failed.peer.closes, 1);
  failed.socket.onmessage!(loadSnapshot(2));
  assert.deepEqual(built.inspectMovement(failed.client), [true, 2, []]);
  assert.deepEqual(failed.socket.closed, []);
} finally {
  Object.assign(globalThis, { RTCPeerConnection: originalRtc });
  timers.clear();
}

const missionSocket: TestWebSocket = built.gameSocket();
const { applyMissionAction, confirmDock, boardListed, inspectMissions } = built;

const expectCommand = (command: MissionAction['command'], missionId = '') => {
  assert.deepEqual(decodeClientMessage(missionSocket.sent.at(-1)!), {
    type: 'missions',
    command,
    missionId,
  });
};

const sendBoard = (
  update: Partial<Extract<ServerMessage, { type: 'missions' }>>,
) =>
  missionSocket.onmessage!({
    data: encodeServerControl({
      type: 'missions',
      offers: [],
      active: [],
      error: '',
      ...update,
    }),
  });

const offer: MissionOffer = {
  ...mission,
  kind: 'delivery',
  title: 'Delivery',
  item: 'supplies',
};

const delivery = {
  ...offer,
  progress: 'Deliver the cargo',
  waypoint: Vec.create(-500, 250),
};

const ready = {
  ...offer,
  id: 'dock-200',
  title: 'Mining supplies',
  progress: 'Ready to complete',
  canComplete: true,
};

const pending = [delivery.id, delivery.progress, -500, false];
const complete = [ready.id, ready.progress, undefined, true];

missionSocket.onopen!();
missionSocket.onmessage!(welcome);
const missionReady = built.startPlaying(built.network);

missionSocket.onmessage!(loadSnapshot(1));
await missionReady;

const queuedList = (tick: number) => {
  const before = missionSocket.sent.length;

  applyMissionAction('LIST');
  assert.equal(missionSocket.sent.length, before, 'wait for confirmed docking');
  confirmDock(tick);
  assert.equal(missionSocket.sent.length, before + 1);
  expectCommand('LIST');
  assert(boardListed(), 'a queued list uses the confirmed round');
};

queuedList(2);
sendBoard({ offers: [offer] });
assert.deepEqual(inspectMissions(), [false, '', [offer.id], []]);
const sent = missionSocket.sent.length;

applyMissionAction('ACCEPT', offer.id);
applyMissionAction('ACCEPT', offer.id);
assert.equal(missionSocket.sent.length, sent + 1, 'ignore repeat requests');
expectCommand('ACCEPT', offer.id);

sendBoard({ active: [delivery, ready] });
const nextRound = Math.round(600 / simulationStep);
const beforeRefresh = missionSocket.sent.length;

built.setWorldTick(built.network, nextRound);
confirmDock(nextRound - 1);
assert(boardListed(), 'prediction cannot refresh the board early');
confirmDock(nextRound + 1);
assert(!boardListed(), 'a skipped boundary invalidates the board');
assert.equal(
  missionSocket.sent.length,
  beforeRefresh,
  'wait for the Missions tab',
);
assert.deepEqual(inspectMissions()[3], [pending, complete]);

applyMissionAction('LIST');
expectCommand('LIST');
sendBoard({ active: [delivery, ready] });
confirmDock(nextRound + 2);
built.applyDock();
assert(boardListed(), 'batched snapshots refresh only once');
applyMissionAction('TRACK', ready.id);
expectCommand('TRACK', ready.id);
sendBoard({ active: [ready, delivery] });
assert.deepEqual(inspectMissions(), [false, '', [], [complete, pending]]);

applyMissionAction('COMPLETE', ready.id);
expectCommand('COMPLETE', ready.id);
sendBoard({ active: [delivery], notice: 'Mission complete +3030$' });
assert.deepEqual(built.notifications.at(-1), [
  ready.title,
  undefined,
  'success',
  undefined,
  3030,
]);
assert.deepEqual(inspectMissions()[3], [pending]);
applyMissionAction('ABANDON', offer.id);
expectCommand('ABANDON', offer.id);
assert(inspectMissions()[0]);
sendBoard({ active: [delivery], error: 'Dock at a station first.' });
assert.deepEqual(inspectMissions(), [
  false,
  'Dock at a station first.',
  [],
  [pending],
]);

missionSocket.onmessage!({
  data: encodeServerControl({ type: 'respawn', shipId: 8 }),
});

confirmDock(nextRound + 3);
assert(boardListed(), 'switching ships keeps the station board');
confirmDock(nextRound + 4, 200);
assert(!boardListed(), 'another station needs its own list');
applyMissionAction('LIST');
expectCommand('LIST');
sendBoard({ offers: [offer] });
missionSocket.onmessage!(welcome);
missionSocket.onmessage!(loadSnapshot(1));
assert(!boardListed(), 'a reconnect invalidates the previous board');
queuedList(nextRound);
missionSocket.close(4001);
assert.deepEqual(inspectMissions(), [false, '', [], []]);

{
  const client = connect();
  const socket = sockets.at(-1)!;
  const launchCount = () =>
    socket.sent
      .map((packet) => decodeClientMessage(packet))
      .filter((message) => message.type === 'input' && message.input.launch)
      .length;

  socket.onmessage!(welcome);
  socket.onmessage!(loadSnapshot(1));
  built.requestLaunch(client);
  built.applyDock(client);
  assert.equal(launchCount(), 0, 'wait for the server to confirm the dock');
  confirmDock(2, 100, client);
  assert.equal(
    built.confirmedDock(client),
    undefined,
    'wait for the snapshot to be applied',
  );
  built.applyDock(client);
  assert.equal(built.confirmedDock(client), 100);
  assert.equal(launchCount(), 1);

  for (let tick = 3; tick < 160; tick++) {
    confirmDock(tick, 100, client);
    built.applyDock(client, simulationStep);
  }

  assert(built.launchPending(client));
  assert.equal(launchCount(), 1, 'a long queue sends one launch request');
  confirmDock(160, null, client);
  assert.equal(
    built.confirmedDock(client),
    100,
    'stay docked until departure is applied',
  );
  built.applyDock(client);
  assert.equal(built.confirmedDock(client), undefined);
  assert(!built.launchPending(client), 'departure clears the request');
  confirmDock(161, 100, client);
  built.applyDock(client);
  assert.equal(launchCount(), 1, 'docking again does not relaunch the ship');
  built.requestLaunch(client);
  built.applyDock(client);
  assert.equal(launchCount(), 2);

  socket.onmessage!({
    data: encodeServerControl({ type: 'respawn', shipId: 8 }),
  });

  assert(
    !built.launchPending(client),
    'another ship cannot inherit the request',
  );
  confirmDock(162, 100, client);
  built.applyDock(client);
  built.requestLaunch(client);
  built.applyDock(client);
  assert.equal(launchCount(), 3);
  socket.close(4001);
  assert(
    !built.launchPending(client),
    'a disconnected client leaves the queue',
  );
}

{
  timers.clear();
  const originalFetch = globalThis.fetch;
  let current = '0123456789abcdef';
  let deployed = current;
  let reloads = 0;
  const storage = new Map<string, string>();
  const requests: [string, string][] = [];

  Object.assign(document, {
    documentElement: {
      getAttribute: (name: string) => (name === 'data-build' ? current : null),
    },
  });

  Object.assign(location, { reload: () => reloads++ });

  Object.assign(globalThis, {
    sessionStorage: {
      getItem: (key: string) => storage.get(key),
      setItem: (key: string, value: string) => storage.set(key, value),
    },
    fetch: async (path: string, { cache }: RequestInit) => {
      requests.push([path, cache]);

      if (!deployed) throw new Error('Version check unavailable');
      return Response.json(deployed);
    },
  });

  connect(socketUrl, true);
  const prepared = sockets.at(-1)!;

  await prepared.onopen!();
  assert.equal(decodeClientMessage(prepared.sent[0]).type, 'prepare');
  assert.equal(reloads, 0);
  prepared.onmessage!(welcome);
  deployed = 'fedcba9876543210';
  prepared.onclose!({ code: 1006, reason: '' });
  advanceTimers(600);
  const stale = sockets.at(-1)!;

  assert.notEqual(stale, prepared);
  await stale.onopen!();
  assert.equal(stale.sent.length, 0, 'no greeting with an outdated codec');
  assert.equal(reloads, 1);
  connect(socketUrl);
  const cached = sockets.at(-1)!;

  await cached.onopen!();
  assert.equal(cached.sent.length, 0);
  assert.equal(reloads, 1, 'a cached page cannot cause a reload loop');
  current = deployed;
  connect(socketUrl);
  const updated = sockets.at(-1)!;

  await updated.onopen!();
  assert.equal(decodeClientMessage(updated.sent[0]).type, 'hello');
  deployed = '';
  connect(socketUrl);
  const unavailable = sockets.at(-1)!;

  await unavailable.onopen!();
  assert.equal(decodeClientMessage(unavailable.sent[0]).type, 'hello');
  assert.equal(reloads, 1);

  Object.defineProperty(globalThis, 'sessionStorage', {
    configurable: true,
    get() {
      throw new Error('Storage unavailable');
    },
  });

  deployed = '0123456789abcdef';
  connect(socketUrl);
  const blocked = sockets.at(-1)!;

  await blocked.onopen!();
  assert.deepEqual(blocked.closed, [1000]);
  assert.equal(status.textContent, 'GAME UPDATED - RELOAD TO RECONNECT');
  assert.equal(blocked.sent.length, 0);
  assert.equal(reloads, 1);
  assert.deepEqual(requests, Array(6).fill(['/version.json', 'no-store']));
  globalThis.fetch = originalFetch;
}

Object.assign(globalThis, {
  setTimeout: originalSetTimeout,
  clearTimeout: originalClearTimeout,
});
