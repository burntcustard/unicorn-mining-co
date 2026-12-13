import assert from 'node:assert/strict';
import { setTimeout as pause } from 'node:timers/promises';
import type { RawData } from 'ws';
import { loadLatencyAssets } from '../latency/assets.ts';
import { openLatencyBrowser } from '../latency/browser.ts';
import { parseLatencyOptions } from '../latency/options.ts';
import type { ProtocolClient } from '../server/client.ts';
import { npcTripEvent } from './observations.ts';

type Value = Record<string, any>;
type CapturePose = [id: number, x: number, y: number, rotation: number];

export type NPCFrame = {
  serverTick?: number;
  captureTick?: number;
  captureRotation?: number;
  activity?: string;
  targetID: number | null;
  position: { x: number; y: number };
  camera: { x: number; y: number; width: number; height: number };
  screenPosition: { x: number; y: number };
  onScreen: boolean;
  inScene: boolean;
};

export type NPCCameraStatus = NPCFrame & {
  ready: boolean;
  workers: number;
  frames: number;
  renderedTargetFrames: number;
  lastFrame?: NPCFrame;
  errors: unknown[];
};

type WatchCase = {
  scenario: string;
  targetName?: string;
  capturing?: boolean;
  stopOnDock?: boolean;
  index?: number;
  repetition?: number;
  repetitions?: number;
  seed?: number | null;
  playbackStepMs?: number;
};

export const npcBrowserCall = (
  callback: (...args: any[]) => unknown,
  ...args: unknown[]
) =>
  `(${callback.toString()})(${args.map((value) => JSON.stringify(value)).join(',')})`;

/*
 * The browser receives the existing observer's bytes but cannot send controls
 * or open another game connection. Nothing here creates a second fixture.
 */
export function installNPCMirror(
  captureFrames = false,
  renderInBackground = captureFrames,
) {
  const page = globalThis as unknown as Value;
  const frames: string[] = [];
  let socket: Value;
  let received = 0;
  let discarded = 0;
  let fault = '';

  if (renderInBackground) {
    // Chromium can stop dispatching animation callbacks for an occluded
    // window even during the menu's initial loading animation.
    const requestFrame = requestAnimationFrame.bind(window);
    const cancelFrame = cancelAnimationFrame.bind(window);
    const scheduled = new Map<number, number>();

    const cancel = (id: number) => {
      const timer = scheduled.get(id);

      if (timer === undefined) return;
      scheduled.delete(id);
      window.clearTimeout(timer);
      cancelFrame(id);
    };

    window.requestAnimationFrame = (callback) => {
      const finish = (now: number) => {
        if (!scheduled.has(id)) return;
        cancel(id);
        callback(now);
      };

      const id = requestFrame(finish);

      scheduled.set(
        id,
        window.setTimeout(() => finish(performance.now()), 100),
      );
      return id;
    };

    window.cancelAnimationFrame = cancel;
  }

  // The game keeps rendering on an interval when the tab is hidden.
  // Hold those frames during a screenshot as well as animation frames.
  if (captureFrames && page.setInterval) {
    const interval = page.setInterval.bind(page);

    page.setInterval = (
      callback: (...args: any[]) => void,
      delay?: number,
      ...args: any[]
    ) =>
      interval(
        (...values: any[]) => {
          if (!page.npcFrameHeld?.()) callback(...values);
        },
        delay,
        ...args,
      );
  }

  const drain = () => {
    if (!socket || socket.readyState !== 1 || !socket.onmessage) return;

    for (const frame of frames.splice(0)) {
      const data = Uint8Array.from(atob(frame), (value) =>
        value.charCodeAt(0),
      ).buffer;
      const event = new MessageEvent('message', { data });

      socket.onmessage(event);
      socket.dispatchEvent(event);
      received++;
    }
  };

  page.WebSocket = class extends EventTarget {
    static CONNECTING = 0;
    static OPEN = 1;
    static CLOSING = 2;
    static CLOSED = 3;
    readyState = 0;
    bufferedAmount = 0;
    binaryType = 'arraybuffer';
    url: string;
    onopen: (event: Event) => void;
    onmessage: (event: MessageEvent) => void;
    onclose: (event: CloseEvent) => void;

    constructor(url: string) {
      super();
      this.url = url;
      // The external mirror delivers frames to the active fake socket.
      // oxlint-disable-next-line typescript/no-this-alias
      socket = this;

      queueMicrotask(() => {
        this.readyState = 1;
        const event = new Event('open');

        this.onopen?.(event);
        this.dispatchEvent(event);
        drain();
      });
    }

    send() {
      discarded++;
    }

    close(code = 1000, reason = '') {
      this.readyState = 3;
      fault = `Mirror closed: ${code} ${reason}`;
      const event = new CloseEvent('close', { code, reason, wasClean: true });

      this.onclose?.(event);
      this.dispatchEvent(event);
    }
  };

  page.npcMirror = {
    push(batch: string[]) {
      frames.push(...batch);
      drain();
      return { received, queued: frames.length, discarded, fault };
    },
  };
}

/*
 * Follow an actual replicated NPC through the existing renderer. Changing the
 * browser's presentation target has no path back to the authoritative server.
 */
export function installNPCCamera({
  properties,
  capturing,
  scenario,
  targetName,
  repetition,
  repetitions,
  seed,
  progress,
  playbackStepMs,
}: {
  properties: Record<string, string>;
  capturing?: boolean;
  scenario: string;
  targetName?: string;
  repetition?: number;
  repetitions?: number;
  seed?: number | null;
  progress?: string;
  playbackStepMs?: number;
}) {
  const page = globalThis as unknown as Value;

  if (page.npcCamera) return page.npcCamera(progress);
  const refs = [...new Set(page.__latencyRefs || [])] as Value[];
  const key = (name: string) => properties[name] || name;
  const get = (object: Value | undefined, name: string): any =>
    object?.[key(name)];
  const network = refs.find(
    (value) =>
      value &&
      get(get(value, 'world'), 'entities') instanceof Map &&
      typeof get(value, 'recordInput') === 'function',
  );
  const player = refs.find(
    (value) =>
      value && typeof get(value, 'started') === 'boolean' && get(value, 'ship'),
  );

  document
    .querySelector<HTMLButtonElement>('[data-action="play"]')
    ?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        isPrimary: true,
        button: 0,
      }),
    );

  const game = refs.find(
    (value) =>
      value &&
      Array.isArray(get(value, 'sprites')) &&
      Array.isArray(get(value, 'crafts')) &&
      get(value, 'camera'),
  );

  if (!network || !player || !game || !get(player, 'started')) {
    if (page.__latencyErrors?.length) {
      throw Error(
        `NPC browser errors: ${JSON.stringify(page.__latencyErrors)}`,
      );
    }

    return false;
  }

  let targetID = 0;
  let lastTarget: Value;
  let frames = 0;
  let lastFrame: NPCFrame;
  let renderedTargetFrames = 0;
  let captureTick: number;
  let captureRotation: number;
  let capturedPosition: NPCFrame['position'];

  type Pose = { position: NPCFrame['position']; rotation: number };

  let shownPoses = new Map<number, Pose>();

  let completeCapture: ((frame: NPCFrame) => void) | undefined;

  const label = document.createElement('div');

  label.className = 'ui-surface ui-card';
  label.id = 'npc-benchmark-debug';
  label.style.cssText =
    'position:fixed;z-index:29;white-space:pre-line;font:14px/1.5 ui-monospace,SFMono-Regular,Consolas,monospace;pointer-events:none';

  if (!capturing) document.body.append(label);

  const visibleNPCs = () =>
    [
      ...(
        get(get(network, 'world'), 'entities') as Map<number, Value>
      ).values(),
    ].filter((ship) => get(ship, 'npcState') && !get(ship, 'dead'));
  const workers = (ships: Value[]) =>
    targetName
      ? ships.filter((ship) => get(ship, 'name') === targetName)
      : ships;

  const select = (ships = workers(visibleNPCs())) => {
    // The docked observer anchors the view. Keep it out of the scene and
    // radar, including after snapshot reconstruction.
    const observerID = get(get(player, 'ship'), 'id');

    for (const name of ['sprites', 'crafts']) {
      const objects = get(game, name) as Value[];
      const index = objects.findIndex(
        (object) => get(object, 'id') === observerID,
      );

      if (index >= 0) objects.splice(index, 1);
    }

    const target =
      ships.find((ship) => get(ship, 'id') === (page.npcFocusID ?? targetID)) ||
      ships[0];

    if (!target && targetName && lastTarget) return lastTarget;
    const id = target ? get(target, 'id') : 0;

    if (id !== targetID) {
      const position = get(target || get(player, 'ship'), 'position');
      const camera = get(game, 'camera');

      camera.x = position.x - get(game, 'width') / 2;
      camera.y = position.y - get(game, 'height') / 2;
      targetID = id;
    }

    lastTarget = target;
    return target;
  };

  // Gameplay reads this only for presentation and scene culling. Ownership,
  // snapshot adoption, prediction and controls continue using the real player.
  Object.defineProperty(game, key('viewShip'), {
    configurable: true,
    get: select,
  });

  const frame = (target = select()) => {
    const camera = get(game, 'camera');
    const position =
      capturedPosition ||
      shownPoses.get(targetID)?.position ||
      get(target || get(player, 'ship'), 'position');
    const width = get(game, 'width');
    const height = get(game, 'height');

    const screenPosition = {
      x: position.x - camera.x,
      y: position.y - camera.y,
    };

    return {
      serverTick: get(network, 'serverTick'),
      captureTick,
      captureRotation,
      ...(capturing && { activity: get(target, 'npcState') }),
      targetID: target ? targetID : null,
      position: { x: position.x, y: position.y },
      camera: { x: camera.x, y: camera.y, width, height },
      screenPosition,
      onScreen:
        screenPosition.x >= 0 &&
        screenPosition.x <= width &&
        screenPosition.y >= 0 &&
        screenPosition.y <= height,
      inScene:
        !target ||
        (get(game, 'sprites') as Value[]).some(
          (ship) => get(ship, 'id') === targetID,
        ),
    };
  };

  let requestedTick: number;
  let samplePoses: CapturePose[];
  const playback = playbackStepMs !== undefined;

  if (playback) {
    const prediction = get(network, 'prediction');
    const world = get(network, 'world');

    get(prediction, 'reset').call(prediction);
    world[key('tick')] = get(network, 'serverTick');

    // Reuse snapshot decoding and reconciliation without speculative flight
    // or fractures. The mirror has no locally controlled craft in flight.
    network[key('step')] = () => {};

    network[key('predictFrame')] = () => world;
  }

  if (capturing || playback) {
    const present = get(network, 'presentedPoses').bind(network);
    let previous = new Map<number, Pose>();
    let current = new Map<number, Pose>();
    let sceneTick: number;
    let sceneStartedAt = 0;

    network[key('presentedPoses')] = (options: Value) => {
      const tick = get(network, 'serverTick');
      const poses = playback ? new Map<number, Value>() : present(options);

      if (playback) {
        // The production player predicts against a real-time clock. For the
        // paced benchmark, interpolate only poses adopted from the server so
        // the browser cannot advance and then rewind an accelerated scene.
        if (sceneTick !== tick) {
          const entities = get(network, 'authoritativeEntities') as Map<
            number,
            Value
          >;
          const next = new Map<number, Pose>();

          for (const [id, body] of entities) {
            const { x, y } = get(body, 'position');

            next.set(id, {
              position: { x, y },
              rotation: get(body, 'rotation'),
            });
          }

          previous = captureTick === sceneTick ? shownPoses : current;
          current = next;
          sceneTick = tick;
          sceneStartedAt = options.now;
        }

        const mix =
          playbackStepMs > 0
            ? Math.max(
                0,
                Math.min(1, (options.now - sceneStartedAt) / playbackStepMs),
              )
            : 1;

        shownPoses = new Map();

        for (const [id, target] of current) {
          const from = previous.get(id) || target;
          const angle = target.rotation - from.rotation;

          const position = {
            x: from.position.x + (target.position.x - from.position.x) * mix,
            y: from.position.y + (target.position.y - from.position.y) * mix,
          };

          const rotation =
            from.rotation + Math.atan2(Math.sin(angle), Math.cos(angle)) * mix;

          shownPoses.set(id, { position, rotation });

          poses.set(id, {
            [key('position')]: position,
            [key('rotation')]: rotation,
          });
        }
      }

      if (document.hidden) queueMicrotask(finishFrame);
      capturedPosition = undefined;
      captureTick = undefined;
      captureRotation = undefined;

      if (requestedTick === tick && samplePoses) {
        for (const [id, x, y, rotation] of samplePoses) {
          const position = { x, y };

          poses.set(id, {
            [key('position')]: position,
            [key('rotation')]: rotation,
          });

          if (playback) shownPoses.set(id, { position, rotation });

          if (id === page.npcFocusID) {
            capturedPosition = position;
            captureRotation = rotation;
          }
        }

        if (capturedPosition) captureTick = requestedTick;
      }

      return poses;
    };
  }

  if (capturing) {
    page.npcCapturePoses = (
      tick: number,
      ship: number,
      poses: CapturePose[],
    ) => {
      page.npcFocusID = ship;
      requestedTick = tick;
      samplePoses = poses;
    };

    // Hold the composited HUD and canvas while Chromium saves the frame.
    const raf = window.requestAnimationFrame.bind(window);
    const queued: FrameRequestCallback[] = [];
    let held = false;
    let lastAnimation = performance.now();
    const hidden = Object.getOwnPropertyDescriptor(
      Object.getPrototypeOf(document),
      'hidden',
    )?.get;

    if (hidden) {
      // An occluded window can stop receiving animation frames before its
      // visibility changes. Let the existing interval render in that case.
      Object.defineProperty(document, 'hidden', {
        configurable: true,
        get: () =>
          hidden.call(document) || performance.now() - lastAnimation > 250,
      });
    }

    page.npcFrameHeld = () => held;

    window.requestAnimationFrame = (callback) =>
      raf((now) => {
        lastAnimation = performance.now();

        if (held) {
          queued.push(callback);
        } else {
          callback(now);
        }
      });

    page.npcHoldFrame = (hold: boolean) => {
      held = hold;

      if (!held) queued.splice(0).forEach((callback) => raf(callback));
      return lastFrame;
    };

    page.npcCaptureExact = (
      tick: number,
      ship: number,
      poses: CapturePose[],
    ) => {
      page.npcCapturePoses(tick, ship, poses);

      return new Promise<NPCFrame>((resolve) => {
        completeCapture = (frame) => {
          if (frame.captureTick !== tick || frame.targetID !== ship) return;

          held = true;
          completeCapture = undefined;
          resolve(frame);
        };
      });
    };
  }

  function finishFrame() {
    frames++;
    lastFrame = frame();
    completeCapture?.(lastFrame);

    if (
      lastFrame.targetID !== null &&
      lastFrame.inScene &&
      lastFrame.onScreen
    ) {
      renderedTargetFrames++;
    }
  }

  const complete = page.__latencyComplete;

  page.__latencyComplete = (now: number) => {
    complete?.(now);
    finishFrame();
  };

  const inspect = (text?: string) => {
    const visible = visibleNPCs();
    const ships = workers(visible);
    const target = select(ships);
    const chat = document
      .querySelector<HTMLElement>('.chat-panel')
      ?.getBoundingClientRect();

    label.style.left = `${chat?.left ?? 20}px`;
    label.style.top = `${chat ? chat.bottom + chat.top : 24}px`;
    label.style.width = `${chat?.width ?? 384}px`;
    progress = text ?? progress;
    label.textContent = [
      `Benchmark: ${scenario}`,
      repetition ? `Run: ${repetition}/${repetitions}` : null,
      seed !== undefined && seed !== null ? `Seed: ${seed}` : null,
      `Ship: ${target ? get(target, 'name') : 'Waiting for NPCs'}`,
      `State: ${target ? get(target, 'npcState') : 'Waiting'}`,
      `Visible NPCs: ${visible.length}`,
      progress || null,
    ]
      .filter((line) => line !== null)
      .join('\n');

    return {
      ready: frames > 0,
      ...frame(target),
      workers: ships.length,
      frames,
      renderedTargetFrames,
      lastFrame,
      errors: page.__latencyErrors || [],
    };
  };

  page.npcCamera = inspect;
  return inspect();
}

/* Each watched case needs the full stream, including the initial welcome/load. */
export async function openNPCBrowser({
  url,
  browser = 'chrome',
  signal,
  pageCount = 1,
  captureFrames = false,
  backgroundRendering = false,
  headless = false,
}: {
  url: string;
  browser?: string;
  signal: AbortSignal;
  pageCount?: number;
  captureFrames?: boolean;
  backgroundRendering?: boolean;
  headless?: boolean;
}) {
  assert.equal(browser, 'chrome', 'NPC watching currently supports Chrome');
  const production = await loadLatencyAssets();

  const options = {
    ...parseLatencyOptions([
      '--resolution',
      pageCount > 1 ? '1256x960' : '1280x800',
    ]),
    url,
  };

  let closeBrowser: () => Promise<void>;
  const detaches = new Map<number, () => Promise<void>>();
  let closing: Promise<void>;

  const close = () =>
    (closing ??= (async () => {
      try {
        await Promise.all([...detaches.values()].map((detach) => detach()));
      } finally {
        await closeBrowser?.();
      }
    })());

  const renderInBackground =
    backgroundRendering || pageCount > 1 || captureFrames;

  const owned = await openLatencyBrowser({
    options,
    production,
    signal,
    registerClose: (callback) => (closeBrowser = callback),
    pageCount,
    columns: pageCount > 2 ? 3 : pageCount,
    backgroundRendering: renderInBackground,
    headless,
    preloadSource: npcBrowserCall(
      installNPCMirror,
      captureFrames,
      renderInBackground,
    ),
  });

  let caseID = 0;

  function watch(
    {
      scenario,
      targetName,
      capturing,
      stopOnDock = Boolean(targetName),
      index = 0,
      repetition,
      repetitions,
      seed,
      playbackStepMs,
    }: WatchCase,
    client?: ProtocolClient,
  ) {
    const page = owned.pages[index];

    assert(page, `NPC browser page ${index} is unavailable`);
    assert(
      !detaches.has(index),
      'Detach the previous NPC case before reusing its page',
    );
    const frames: Buffer[] = [];
    let bytes = 0;
    let submitted = 0;
    let received = 0;
    let stopped = false;
    let failure: Error;
    let ready = false;
    let status: NPCCameraStatus;
    let finishReason = 'Capture ended';
    let progress: string;
    let wake: (() => void) | undefined;

    const push = (data: Buffer) => {
      if (failure) throw failure;

      if (stopped) return;
      submitted++;
      frames.push(data);
      wake?.();
      bytes += data.length;

      if (bytes > 32 * 1024 * 1024) {
        failure = Error('NPC mirror fell more than 32MiB behind');
        stopped = true;
      }
    };

    const receive = (raw: RawData, binary: boolean) => {
      if (!client || !binary || stopped) return;
      const data = Buffer.isBuffer(raw)
        ? raw
        : Array.isArray(raw)
          ? Buffer.concat(raw)
          : Buffer.from(raw);

      let timingControl = false;
      let docked = false;

      try {
        if (data[1] === 0x43) {
          const message = client.options.runtime.decodeServerControl(data);

          const trip = npcTripEvent(message);

          docked = trip?.kind === 'docked';
          timingControl = Boolean(trip);
        }
      } catch (error) {
        failure = error as Error;
        stopped = true;
        return;
      }

      if (docked && stopOnDock) {
        finishReason = 'Docked';

        // The docking control precedes its snapshots. Stop mirroring now so
        // neither the despawn nor the docking screen can move the camera.
        void end().catch((error: Error) => {
          failure = error;
        });

        return;
      }

      if (!timingControl) push(data);
    };

    client?.socket.on('message', receive);

    const pump = (async () => {
      const target = new URL(url);

      target.searchParams.set('npc-watch', String(++caseID));
      await page.navigate(target.href);
      await page.activate();

      // Page.navigate returns before document replacement. Do not deliver
      // the initial welcome/load into the previous case's disappearing page.
      while (
        !stopped &&
        !(await page.evaluate(
          `location.href === ${JSON.stringify(target.href)} && document.readyState !== 'loading' && Boolean(globalThis.npcMirror)`,
          { timeoutMs: 5000 },
        ))
      ) {
        await pause(50, undefined, { signal });
      }

      while (!stopped) {
        signal.throwIfAborted();
        const batch = frames.splice(0, 64);
        const mirrored = await page.evaluate(
          `globalThis.npcMirror?.push(${JSON.stringify(batch.map((frame) => frame.toString('base64')))})`,
          { timeoutMs: 5000 },
        );

        if (!mirrored) {
          frames.unshift(...batch);
        } else {
          bytes -= batch.reduce((sum, frame) => sum + frame.length, 0);
          assert(!mirrored.fault, mirrored.fault);

          const next = await page.evaluate(
            npcBrowserCall(installNPCCamera, {
              properties: production.properties,
              capturing,
              scenario,
              targetName,
              repetition,
              repetitions,
              seed,
              progress,
              playbackStepMs,
            }),
            { timeoutMs: 5000 },
          );

          status = next || undefined;
          ready ||= Boolean(status?.ready);
          received = mirrored.received;

          if (status) {
            assert.equal(
              status.errors.length,
              0,
              `NPC browser errors: ${JSON.stringify(status.errors)}`,
            );
          }
        }

        // Forward the next simulation packet as it arrives. The timeout also
        // refreshes the camera when a docked scene has no incoming packets.
        if (!frames.length) {
          await new Promise<void>((resolve) => {
            const timer = setTimeout(resolve, capturing ? 10 : 50);

            wake = () => {
              clearTimeout(timer);
              resolve();
            };
          });

          wake = undefined;
        }
      }
    })().catch((error: Error) => {
      failure = error;
      stopped = true;
    });

    let ending: Promise<void>;

    const end = () =>
      (ending ??= (async () => {
        stopped = true;
        client?.socket.off('message', receive);
        await pump;
        frames.length = 0;

        try {
          const details = [
            scenario,
            repetition ? `Run: ${repetition}/${repetitions}` : null,
            seed !== undefined && seed !== null ? `Seed: ${seed}` : null,
            finishReason,
          ]
            .filter((line) => line !== null)
            .join('\n');
          const finished = `<title>NPC benchmark</title><body style="margin:0;display:grid;place-content:center;min-height:100vh;background:#07101d;color:white;font:18px monospace"><pre>${details}</pre>`;

          await page.navigate(
            'data:text/html;charset=utf-8,' + encodeURIComponent(finished),
            {
              timeoutMs: 5000,
              duringShutdown: true,
            },
          );
        } finally {
          detaches.delete(index);
        }

        if (failure) throw failure;
      })());

    detaches.set(index, end);

    const waitFor = async (done: () => boolean, message: string) => {
      const deadline = performance.now() + 20000;

      while (!done()) {
        signal.throwIfAborted();

        if (failure) throw failure;
        assert(!stopped, 'NPC watch ended before the scene was ready');
        assert(performance.now() < deadline, message);
        await pause(capturing ? 10 : 50, undefined, { signal });
      }

      if (failure) throw failure;
      return status;
    };

    const screenshot = async (render: () => Promise<NPCFrame>) => {
      if (failure) throw failure;
      assert(!stopped, 'NPC watch ended before the screenshot');

      try {
        const frame = await render();

        assert(frame, 'NPC browser has not rendered a frame to capture');
        return { frame, image: await page.screenshot() };
      } finally {
        await page.evaluate('npcHoldFrame(false)');
      }
    };

    return {
      close: end,
      push,
      setProgress(text: string) {
        progress = text;
      },
      status() {
        if (failure) throw failure;
        return status;
      },
      ready: () =>
        waitFor(
          () => ready,
          'NPC browser did not enter the mirrored scene within 20 seconds',
        ),
      screenshot: () => screenshot(() => page.evaluate('npcHoldFrame(true)')),
      async capture(serverTick: number, ship: number, poses: CapturePose[]) {
        await waitFor(
          () => received === submitted && ready,
          `NPC browser did not receive the snapshot for tick ${serverTick}`,
        );

        try {
          return await screenshot(async () => {
            const frame = await page.evaluate(
              `npcCaptureExact(${serverTick},${ship},${JSON.stringify(poses)})`,
              { timeoutMs: 20000 },
            );

            assert.equal(frame.serverTick, serverTick);
            assert.equal(frame.captureTick, serverTick);
            return frame;
          });
        } catch (error) {
          if (failure) throw failure;

          const state = await page
            .evaluate('npcCamera().lastFrame', { timeoutMs: 1000 })
            .catch((): undefined => undefined);

          throw Error(
            `Could not capture NPC tick ${serverTick}. Last rendered tick ${state?.serverTick ?? 'unavailable'}, last exact tick ${state?.captureTick ?? 'unavailable'}.`,
            { cause: error },
          );
        }
      },
      async finish({
        requireTarget = Boolean(targetName),
        lastTick,
      }: {
        requireTarget?: boolean;
        lastTick?: number;
      } = {}) {
        await waitFor(
          () => received === submitted && ready,
          'NPC browser did not finish delivering the mirrored frames within 20 seconds',
        );
        const last = status.frames;

        return waitFor(
          () => {
            const rendered =
              lastTick === undefined
                ? status.frames > last
                : (status.lastFrame?.serverTick ?? -1) >= lastTick;

            return (
              rendered && (!requireTarget || status.renderedTargetFrames > 0)
            );
          },
          `NPC browser did not render ${targetName || 'the scene'} after receiving the mirrored frames`,
        );
      },
    };
  }

  return {
    close,
    metadata: {
      browser: owned.metadata,
      mode: 'passive-binary-mirror',
      views: pageCount,
      columns: pageCount > 2 ? 3 : pageCount,
      additionalServerConnections: 0,
      production: production.metadata,
      note: 'Watching adds local rendering and mirroring work. Compare server CPU with watching disabled.',
    },
    attach(client: ProtocolClient, options: WatchCase) {
      return watch(options, client);
    },
    attachFrames(options: WatchCase) {
      return watch(options);
    },
  };
}
