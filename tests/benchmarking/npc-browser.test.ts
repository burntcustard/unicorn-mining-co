import assert from 'node:assert/strict';
import { runInNewContext } from 'node:vm';
import { camera, followTarget } from '../../src/client/camera.ts';
import type { GameState } from '../../src/client/game.ts';
import { exposeLatencyBindings } from '../../benchmarking/latency/assets.ts';
import { latencyBrowserPreload } from '../../benchmarking/latency/browser.ts';
import {
  installNPCCamera,
  installNPCMirror,
  npcBrowserCall,
} from '../../benchmarking/npc/browser.ts';

const realFrames = new Map<number, FrameRequestCallback>();
const frameTimers = new Map<number, () => void>();
let nextCallback = 0;

const covered: Record<string, any> = {
  EventTarget,
  performance,
  requestAnimationFrame(callback: FrameRequestCallback) {
    realFrames.set(++nextCallback, callback);
    return nextCallback;
  },
  cancelAnimationFrame(id: number) {
    realFrames.delete(id);
  },
  setTimeout(callback: () => void) {
    frameTimers.set(++nextCallback, callback);
    return nextCallback;
  },
  clearTimeout(id: number) {
    frameTimers.delete(id);
  },
};

covered.window = covered;
runInNewContext(npcBrowserCall(installNPCMirror, false, true), covered);
let framesWhileCovered = 0;
const delayed = covered.requestAnimationFrame(() => framesWhileCovered++);
const watchdog = frameTimers.values().next().value;

assert(watchdog);
watchdog();
assert.equal(framesWhileCovered, 1);
assert(!realFrames.has(delayed));
assert.equal(frameTimers.size, 0);

const original =
  'import {foo} from "./first.js"; const later=()=>import("./later.js"); export{foo,later};';
const exposed = exposeLatencyBindings(original);

assert(exposed.startsWith(original));
assert(exposed.endsWith('__latencyRefs.push(later);\n'));

let openedConnections = 0;

const page = {
  EventTarget,
  Event,
  MessageEvent,
  CloseEvent: class extends Event {
    constructor(type: string, options: Record<string, unknown>) {
      super(type);
      Object.assign(this, options);
    }
  },
  atob,
  performance,
  queueMicrotask,
  addEventListener() {},
  requestAnimationFrame(callback: (now: number) => void) {
    callback(123);
  },
  WebSocket: class {
    constructor() {
      openedConnections++;
    }
  },
} as Record<string, any>;

runInNewContext(latencyBrowserPreload(npcBrowserCall(installNPCMirror)), page);

assert.equal(page.__latencyRefs.length, 0);
assert.equal(page.__latencyErrors.length, 0);

page.requestAnimationFrame(() => {});

assert.equal(page.__latencyFrameNow, 123);

const first = Buffer.from([0, 1, 255, 128]);
const second = Buffer.from([7, 0, 8]);
const third = Buffer.from([9]);

assert.deepEqual(
  { ...page.npcMirror.push([first.toString('base64')]) },
  {
    received: 0,
    queued: 1,
    discarded: 0,
    fault: '',
  },
);

const socket = new page.WebSocket('ws://localhost:3000');
const received: Buffer[] = [];
let listenerCount = 0;
let opened = false;

socket.onopen = () => (opened = true);

socket.onmessage = (event: MessageEvent) => {
  received.push(Buffer.from(event.data));
};

socket.addEventListener('message', () => listenerCount++);
page.npcMirror.push([second.toString('base64')]);

await new Promise<void>((resolve) => queueMicrotask(resolve));

assert.equal(opened, true);
assert.equal(socket.readyState, page.WebSocket.OPEN);
assert.equal(page.__latencySockets.length, 1);
assert.equal(page.__latencySockets[0].opened, true);
assert.deepEqual(received, [first, second]);
socket.send(Buffer.from('discarded input'));
socket.send(Buffer.from('discarded hello'));
const status = page.npcMirror.push([third.toString('base64')]);

assert.equal(status.received, 3);
assert.equal(status.queued, 0);
assert.equal(status.discarded, 2);
assert.equal(listenerCount, 3);
assert.deepEqual(received, [first, second, third]);
assert.equal(openedConnections, 0);

socket.close(1000, 'case finished');
assert.equal(socket.readyState, page.WebSocket.CLOSED);
const closed = page.npcMirror.push([first.toString('base64')]);

assert.equal(closed.fault, 'Mirror closed: 1000 case finished');
assert.equal(closed.received, 3);
assert.equal(closed.queued, 1);
assert.deepEqual(received, [first, second, third]);

const ownShip = { id: 1, position: { x: 0, y: 0 } };

const worker = {
  id: 2,
  name: 'Collection finch',
  npcState: 'collecting',
  position: { x: 4000, y: -2300 },
};

const replacement = {
  id: 3,
  name: 'Collection finch',
  npcState: 'collecting',
  position: { x: -1800, y: 2000 },
};

const background = {
  id: 4,
  name: 'Unrelated collector',
  npcState: 'collecting',
  position: { x: -100, y: -200 },
};

const player = {
  started: true,
  ships: [ownShip],
  get ship() {
    return this.ships[0];
  },
};

const network = {
  shipId: ownShip.id,
  serverTick: 0,
  world: {
    entities: new Map([
      [background.id, background],
      [worker.id, worker],
    ]),
  },
  recordInput() {},
  updateFrame: () => {
    assert.equal(player.ship, ownShip);
    assert.equal(network.shipId, ownShip.id);
    return true;
  },
  predictFrame: () => {
    assert.equal(player.ship, ownShip);
    assert.equal(network.shipId, ownShip.id);
    return network.world;
  },
};

const predictFrame = network.predictFrame;
const updateFrame = network.updateFrame;

const game = {
  width: 1280,
  height: 800,
  camera,
  sprites: [ownShip, background, worker, replacement],
  crafts: [],
} as unknown as GameState & { camera: typeof camera };

let debugPanel: Record<string, any>;
let chatHeight = 112;

Object.assign(page, {
  Map,
  __latencyRefs: [network, player, game],
  document: {
    querySelector(selector: string) {
      if (selector === '.chat-panel') {
        return {
          getBoundingClientRect: () => ({
            left: 20,
            top: 24,
            bottom: 24 + chatHeight,
            width: 384,
          }),
        };
      }
    },
    createElement: () => ({ style: {} }),
    body: {
      append(panel: Record<string, any>) {
        debugPanel = panel;
      },
    },
  },
});

const initial = runInNewContext(
  npcBrowserCall(installNPCCamera, {
    properties: {},
    scenario: 'collection-finch',
    targetName: worker.name,
    repetition: 2,
    repetitions: 9,
    seed: 42,
  }),
  page,
);

assert.equal(
  initial.ready,
  false,
  'a menu/start flag is insufficient without a rendered frame',
);
assert.equal(initial.targetID, worker.id);
assert.equal(initial.renderedTargetFrames, 0);
assert.equal(debugPanel.className, 'ui-surface ui-card');
assert.match(debugPanel.style.cssText, /font:14px\/1.5 .*monospace/);
assert.equal(debugPanel.style.left, '20px');
assert.equal(debugPanel.style.top, '160px');
assert.equal(debugPanel.style.width, '384px');
assert.deepEqual(debugPanel.textContent.split('\n'), [
  'Benchmark: collection-finch',
  'Run: 2/9',
  'Seed: 42',
  'Ship: Collection finch',
  'State: collecting',
  'Visible NPCs: 2',
]);
const progress = 'Ore freed 3 · collected 2 · sold 1';

runInNewContext(
  npcBrowserCall(installNPCCamera, {
    properties: {},
    scenario: 'collection-finch',
    progress,
  }),
  page,
);

assert.equal(debugPanel.textContent.split('\n').at(-1), progress);
chatHeight = 200;
page.npcCamera();
assert.equal(debugPanel.textContent.split('\n').at(-1), progress);
assert.equal(
  debugPanel.style.top,
  '248px',
  'expanded chat retains the same screen-edge-sized gap',
);
assert.equal(initial.workers, 1, 'the earlier background NPC is excluded');
assert.equal(game.viewShip, worker);
assert.equal(player.ship, ownShip);
assert.deepEqual(player.ships, [ownShip]);
assert.deepEqual(
  [camera.x, camera.y],
  [worker.position.x - 640, worker.position.y - 400],
);
assert.equal(
  network.predictFrame,
  predictFrame,
  'watching does not replace prediction',
);
assert.equal(
  network.updateFrame,
  updateFrame,
  'watching does not replace snapshot updates',
);

await new Promise<void>((resolve) => queueMicrotask(resolve));

assert.equal(
  game.viewShip,
  worker,
  'the view target persists through update and render phases',
);
assert.equal(network.updateFrame(), true);
assert.equal(network.predictFrame(), network.world);
assert.equal(player.ship, ownShip);

for (let frame = 1; frame <= 180; frame++) {
  network.serverTick = frame;
  worker.position.x += 8;
  worker.position.y += 2;
  followTarget(game, game.viewShip || player.ship, 1 / 60);
  page.__latencyComplete((frame * 1000) / 60);
}

const moved = page.npcCamera();

assert.equal(moved.ready, true);
assert.equal(moved.frames, 180);
assert.equal(moved.renderedTargetFrames, 180);
assert.equal(moved.lastFrame.targetID, worker.id);
assert.equal(moved.lastFrame.serverTick, 180);
assert.equal(
  moved.lastFrame.onScreen,
  true,
  'the actual camera keeps the moving NPC in the viewport',
);
assert.equal(moved.lastFrame.inScene, true);
assert(
  camera.x > initial.camera.x + 500,
  'the actual world-to-screen camera advances with the NPC',
);
assert.equal(moved.screenPosition.x, worker.position.x - camera.x);
assert.equal(moved.screenPosition.y, worker.position.y - camera.y);
assert.equal(player.ship, ownShip);
assert.equal(network.shipId, ownShip.id);

network.world.entities.set(replacement.id, replacement);
assert.equal(
  game.viewShip,
  worker,
  'a new worker does not steal the current view',
);
network.world.entities.delete(worker.id);
assert.equal(
  game.viewShip,
  replacement,
  'a removed target hands off to a live NPC',
);
assert.deepEqual(
  [camera.x, camera.y],
  [replacement.position.x - 640, replacement.position.y - 400],
);
network.world.entities.delete(replacement.id);
assert.equal(
  game.viewShip,
  replacement,
  'the camera holds its last NPC until the case closes',
);
assert.deepEqual(
  [camera.x, camera.y],
  [replacement.position.x - 640, replacement.position.y - 400],
);
assert.equal(player.ship, ownShip);
game.sprites = game.sprites.filter((ship) => ship.id !== replacement.id);
page.__latencyComplete(4000);
const idle = page.npcCamera();

assert.equal(idle.targetID, replacement.id);
assert.equal(idle.workers, 0);
assert.equal(idle.ready, true, 'idle scenes remain ready without an NPC');
assert.equal(idle.lastFrame.inScene, false);
assert.equal(
  idle.renderedTargetFrames,
  180,
  'a docked or absent NPC retains the evidence it rendered in flight',
);
assert(
  !game.sprites.includes(ownShip as any),
  'the protocol anchor never appears in the scene',
);

network.world.entities.set(replacement.id, replacement);
game.sprites.push(replacement as any);
page.__latencyComplete(4100);
assert.equal(
  page.npcCamera().renderedTargetFrames,
  181,
  'relaunch resumes the view',
);
network.world.entities.delete(replacement.id);

const ordinary = runInNewContext(
  npcBrowserCall(installNPCCamera, {
    properties: {},
    scenario: 'collector',
  }),
  { ...page, npcCamera: undefined, __latencyComplete: undefined },
);

assert.equal(
  ordinary.targetID,
  background.id,
  'ordinary CPU scenes still follow any available NPC',
);
assert.equal(ordinary.workers, 1);

const recordingNetwork = { ...network, presentedPoses: () => new Map() };

const recording: Record<string, any> = {
  ...page,
  window: { requestAnimationFrame: page.requestAnimationFrame },
  npcCamera: undefined,
  __latencyComplete: undefined,
  __latencyRefs: [recordingNetwork, player, game],
};

runInNewContext(
  npcBrowserCall(installNPCCamera, {
    properties: {},
    scenario: 'mining',
    capturing: true,
  }),
  recording,
);

recording.npcCapturePoses(181, background.id, [
  [background.id, 12, 24, 0.5],
  [10, 25, 30, -1],
]);
assert.equal(recordingNetwork.presentedPoses().size, 0);
recording.__latencyComplete(4200);
assert.equal(recording.npcCamera().lastFrame.captureTick, undefined);
recordingNetwork.serverTick = 181;
const sampled = recordingNetwork.presentedPoses();

assert.deepEqual({ ...sampled.get(10).position }, { x: 25, y: 30 });
assert.equal(sampled.get(10).rotation, -1);
recording.__latencyComplete(4250);
const captured = recording.npcHoldFrame(true);

assert.equal(captured.captureTick, 181);
assert.deepEqual({ ...captured.position }, { x: 12, y: 24 });
assert.deepEqual(background.position, { x: -100, y: -200 });

recording.npcHoldFrame(false);

const rock = { id: 10, position: { x: 80, y: 90 }, rotation: 0 };

const playbackNetwork = {
  ...network,
  world: {
    entities: new Map<number, Record<string, unknown>>([
      ...network.world.entities,
      [rock.id, rock],
    ]),
  },
  prediction: { reset() {} },
  step() {
    this.world.entities.delete(rock.id);
  },
  authoritativeEntities: new Map([
    [
      background.id,
      { id: background.id, position: { x: 20, y: 30 }, rotation: 3.1 },
    ],
    [rock.id, rock],
  ]),
  presentedPoses(_options: { now: number }): Map<number, any> {
    throw new Error('Playback must present the authoritative timeline');
  },
};

const playback: Record<string, any> = {
  ...recording,
  npcCamera: undefined,
  __latencyComplete: undefined,
  __latencyRefs: [playbackNetwork, player, game],
};

runInNewContext(
  npcBrowserCall(installNPCCamera, {
    properties: {},
    scenario: 'mining playback',
    capturing: true,
    playbackStepMs: 20,
  }),
  playback,
);

const playbackPose = (now: number) =>
  playbackNetwork.presentedPoses({ now }).get(background.id);

playbackNetwork.step();
assert(
  playbackNetwork.world.entities.has(rock.id),
  'the observer cannot predict a fracture',
);
assert.equal(playbackNetwork.predictFrame(), playbackNetwork.world);
assert.deepEqual({ ...playbackPose(0).position }, { x: 20, y: 30 });
playbackNetwork.serverTick += 1;

playbackNetwork.authoritativeEntities.set(background.id, {
  id: background.id,
  position: { x: 40, y: 50 },
  rotation: -3.1,
});

assert.deepEqual({ ...playbackPose(20).position }, { x: 20, y: 30 });
const between = playbackPose(30);

assert.deepEqual({ ...between.position }, { x: 30, y: 40 });
assert(Math.abs(between.rotation - Math.PI) < 1e-9, 'takes the short rotation');
assert.deepEqual({ ...playbackPose(100).position }, { x: 40, y: 50 });
playback.npcCapturePoses(playbackNetwork.serverTick, background.id, [
  [background.id, 40.123, 50.456, -3.101],
]);
assert.deepEqual({ ...playbackPose(100).position }, { x: 40.123, y: 50.456 });
const exact = recording.npcCaptureExact(182, background.id, [
  [background.id, 31, 42, 1],
]);

recordingNetwork.serverTick = 182;
recordingNetwork.presentedPoses();
recording.__latencyComplete(4300);
const nextFrame = await exact;

assert.equal(nextFrame.captureTick, 182);
assert.deepEqual({ ...nextFrame.position }, { x: 31, y: 42 });
assert.equal(nextFrame.captureRotation, 1);
assert.equal(recording.npcHoldFrame(false), nextFrame);

recording.document = { ...recording.document, hidden: true };
const backgroundCapture = recording.npcCaptureExact(183, background.id, [
  [background.id, 32, 43, 1.1],
]);

recordingNetwork.serverTick = 183;
recordingNetwork.presentedPoses();
const backgroundFrame = await backgroundCapture;

assert.equal(backgroundFrame.captureTick, 183);
assert.equal(backgroundFrame.captureRotation, 1.1);
assert.equal(recording.npcFrameHeld(), true);
recording.npcHoldFrame(false);
