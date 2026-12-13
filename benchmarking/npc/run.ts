import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import {
  mkdir,
  mkdtemp,
  readFile,
  readlink,
  realpath,
  rm,
  writeFile,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { monitorEventLoopDelay } from 'node:perf_hooks';
import { setTimeout as pause } from 'node:timers/promises';
import { minerWorkload, npcLanes, parseNPCOptions } from './options.ts';
import { ProtocolClient } from '../server/client.ts';
import { limitServerCores } from '../server/cores.ts';
import { localServerPid, observeServerCpu } from '../server/observer.ts';
import { loadProtocolRuntime } from '../utilities/protocol-runtime.ts';
import {
  formatNPCCollection,
  readNPCReport,
  retryEarlyCollection,
  serializeNPCReport,
  summarizeNPCCollection,
} from './report.ts';
import { npcObservations, npcTripEvent } from './observations.ts';
import { simulationStep } from '../../src/specs/simulation.ts';
import { openNPCBrowser, type NPCFrame } from './browser.ts';
import { npcSceneCaption, openNPCRecorder, recordNPCScene } from './capture.ts';

const options = parseNPCOptions({ args: process.argv.slice(2) });

if (options.help) {
  console.log(
    'Usage: npm run benchmark:npc -- [--scenario all|NAME[,NAME]] [--cores 2] [--warmup 15] [--seconds 30] [--repetitions 3] [--concurrency 1] [--seed 1] [--watch] [--capture DIRECTORY [--video] [--samples-per-second 12]] [--browser chrome] [--output PATH]',
  );
  console.log(
    'Scenarios: collector-empty, collector-idle, collector, collector-crowded-idle, collector-crowded, collection-courser, collection-finch, and collection-mustang. Default: all, without a browser.',
  );
  console.log(
    'Miner CPU scenarios: miner-empty and miner-active, or add -4, -16, or -64 to both names for a larger workload. Use --gameplay-time to time scaled miner cases in simulation ticks.',
  );
  process.exit(0);
}

const { seconds, warmup, repetitions, scenarios } = options;
const observerActivityIntervalMs = 240_000;

const displayNames: Record<string, string> = {
  'collector-empty': 'Collect empty',
  'collector-idle': 'Collect idle',
  collector: 'Collect active',
  'collector-crowded-idle': 'Crowd idle',
  'collector-crowded': 'Collect crowded',
  'collection-courser': 'Gather Courser',
  'collection-finch': 'Gather Finch',
  'collection-mustang': 'Gather Mustang',
  'miner-empty': 'Mine empty',
  'miner-active': 'Mine active',
};

const scaledMinersOnly = scenarios.every(minerWorkload);
const direct = !options.watch && scaledMinersOnly;
const url = direct ? 'http://127.0.0.1:3001/' : 'http://localhost:3000/';
const output = resolve(options.output);
const captureRoot = options.capture && resolve(options.capture);
const directory = await mkdtemp(join(tmpdir(), 'unicorn-npc-protocol-'));
const cancellation = new AbortController();
const interrupt = () =>
  cancellation.abort(new Error('NPC benchmark interrupted'));

process.once('SIGINT', interrupt);
process.once('SIGTERM', interrupt);

type NPCResult = {
  scenario: string;
  repetition: number;
  seed: number | null;
  captureDirectory?: string;
  authoritativeCollection: Awaited<ReturnType<typeof readNPCReport>> | null;
};

const report = {
  benchmark: 'npc-behavior',
  startedAt: new Date().toISOString(),
  url,
  seconds,
  warmup,
  timeBasis: options.gameplayTime ? 'simulation' : 'wall-clock',
  repetitions,
  concurrency: options.concurrency,
  measurement: null as null | {
    runs: number;
    serverCpu: Awaited<
      ReturnType<Awaited<ReturnType<typeof observeServerCpu>>['finish']>
    >;
    generator: {
      cpuPercentOfOneCore: number;
      rssBytes: number;
      eventLoopP99Ms: number;
      eventLoopMaxMs: number;
    };
  },
  seed: options.seed,
  scenarios,
  watch: options.watch,
  ...(captureRoot && {
    capture: {
      directory: captureRoot,
      samplesPerSecond: options.samplesPerSecond,
      video: options.video,
    },
  }),
  browser: null as
    | Awaited<ReturnType<typeof openNPCBrowser>>['metadata']
    | null,
  protocolRuntimeSha256: null as string | null,
  fixture: null as { directory: string; items: number } | null,
  setup: [
    'A docked observer with an empty loadout anchors the normal server snapshot stream.',
    scenarios.some(minerWorkload) &&
      'Scaled miner cases keep the same station homes and terrain awake in a shared procedural sector. The active case dispatches stock miners from those homes. The empty case disables dispatch.',
    options.gameplayTime &&
      'Long gameplay-time captures send an observer activity message every four wall-clock minutes.',
    !scaledMinersOnly &&
      'Collection scenes use seeded layouts and stock hulls with the production collector policy and pickup planner. They end on docking or the capture limit. The five collector CPU scenes retain fixed windows. Concurrent collection cases use separate copies of the same sector. Single-lane collector cases allow up to three attempts if all pickups occur before capture. Concurrent cases remain strict.',
    'CPU and generator counters cover the continuous suite, including between-run preparation and finalization. Serial cases also report CPU for their capture window. Watch mode mirrors each stream without another connection.',
  ]
    .filter(Boolean)
    .join(' '),
  serverCores: null as
    | Awaited<ReturnType<typeof limitServerCores>>['metadata']
    | null,
  results: [] as NPCResult[],
  rejectedAttempts: [] as NPCResult[],
  pendingResults: [] as NPCResult[],
  summary: [] as ReturnType<typeof summarizeNPCCollection>,
  complete: false,
  error: null as string | null,
};

let writes = Promise.resolve();

const save = () =>
  (writes = writes.then(async () => {
    report.summary = summarizeNPCCollection({
      scenarios,
      repetitions,
      results: report.results,
    });

    await mkdir(dirname(output), { recursive: true });
    await writeFile(output, serializeNPCReport(report, 2) + '\n');
  }));

let limits: Awaited<ReturnType<typeof limitServerCores>>;
const clients = new Set<ProtocolClient>();
let browser: Awaited<ReturnType<typeof openNPCBrowser>>;
let recorder: Awaited<ReturnType<typeof openNPCRecorder>>;
const captureDurations = new Map<string, number | undefined>();

try {
  let manifest: string;

  try {
    manifest = await realpath(
      process.env.NPC_BENCHMARK_FIXTURE ||
        'benchmarking/_local/npc-fixture.json',
    );
    report.fixture = JSON.parse(await readFile(manifest, 'utf8'));
    assert(report.fixture && typeof report.fixture.directory === 'string');
  } catch (error) {
    throw new Error(
      'The NPC benchmark fixture is missing or invalid. Run npm run benchmark:npc:prepare -- /tmp/unicorn-npc-benchmark first.\n' +
        (error instanceof Error ? error.message : JSON.stringify(error)),
    );
  }

  let pid: number;

  const serverCommand = scaledMinersOnly
    ? './bin/benchmark/server'
    : 'npm run dev:server';
  const restart = `SERVER_BENCHMARK_FIXTURES=1 NPC_BENCHMARK_FIXTURE="${manifest}" ${serverCommand}`;

  try {
    pid = await localServerPid();
  } catch {
    const service = scaledMinersOnly
      ? 'release server with benchmark fixtures'
      : 'NPC fixture watcher';

    throw new Error(
      `No local game server is listening on port 3001. Start the ${service}:\n${restart}`,
    );
  }

  const environment = (await readFile(`/proc/${pid}/environ`, 'utf8')).split(
    '\0',
  );
  const fixtureArgument = environment
    .find((entry) => entry.startsWith('NPC_BENCHMARK_FIXTURE='))
    ?.slice('NPC_BENCHMARK_FIXTURE='.length);
  const runningManifest = fixtureArgument
    ? await realpath(
        resolve(await readlink(`/proc/${pid}/cwd`), fixtureArgument),
      ).catch((): null => null)
    : null;

  if (
    !environment.includes('SERVER_BENCHMARK_FIXTURES=1') ||
    runningManifest !== manifest
  ) {
    throw new Error(
      `Game server PID ${pid} on port 3001 is missing the requested NPC fixture manifest. Stop the server before replacing it. Then run:\n${restart}`,
    );
  }

  if (
    scenarios.some((name) => minerWorkload(name)?.active) &&
    environment.includes('NPC_BENCHMARK_WATCH=1') !== options.watch
  ) {
    throw new Error(
      `Miner replication must match watch mode. Restart the fixture server with NPC_BENCHMARK_WATCH=${Number(options.watch)}.`,
    );
  }

  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(3000) });

    await response.body?.cancel();
    assert(response.ok);
  } catch {
    throw new Error(
      direct
        ? 'The release server is not serving the game frontend on port 3001. Build the client before starting it.'
        : 'The game frontend is unavailable on port 3000. Start npm run dev -- --strictPort in another terminal, keeping the NPC fixture server running.',
    );
  }

  limits = await limitServerCores({ pid, count: options.cores });
  report.serverCores = limits.metadata;
  const { runtime, runtimePath } = await loadProtocolRuntime(directory);

  report.protocolRuntimeSha256 = createHash('sha256')
    .update(await readFile(runtimePath))
    .digest('hex');

  const pageCount = Math.min(
    options.concurrency,
    scenarios.length * repetitions,
  );

  if (options.watch) {
    browser = await openNPCBrowser({
      url,
      browser: options.browser,
      signal: cancellation.signal,
      pageCount,
    });

    report.browser = browser.metadata;
  }

  if (captureRoot) {
    recorder = await openNPCRecorder({
      directory: captureRoot,
      url,
      browser: options.browser,
      signal: cancellation.signal,
      pageCount,
    });
  }

  await save();

  const lanes = npcLanes(options);

  const barrier = Promise.withResolvers<void>();

  void barrier.promise.catch(() => {});

  let prepared = 0;
  let observer: Awaited<ReturnType<typeof observeServerCpu>>;
  let started: number;
  let cpuBefore: NodeJS.CpuUsage;
  const loop = monitorEventLoopDelay({ resolution: 10 });

  const startCapture = async () => {
    if (prepared < lanes.length && ++prepared === lanes.length) {
      observer = await observeServerCpu({
        url,
        pid: limits.metadata.pid,
        cpuIds: limits.metadata.logicalCpuIds,
      });

      started = performance.now();
      cpuBefore = process.cpuUsage();
      loop.enable();
      barrier.resolve();
    }

    await barrier.promise;
  };

  // Only the first cases synchronize their launch. Later cases start as soon as their window is free.
  const runCase = async (
    { scenario, repetition, seed }: (typeof lanes)[number]['queue'][number],
    lane: number,
    attempt: number,
  ) => {
    cancellation.signal.throwIfAborted();
    const collection = scenario.startsWith('collection-');
    const mining = minerWorkload(scenario);

    console.error(
      `Preparing ${scenario}, repetition ${repetition}/${repetitions}${collection ? `, seed ${seed}` : ''}`,
    );

    const client = new ProtocolClient({
      url,
      index: lane,
      players: lanes.length,
      runtime,
      preparationTimeoutMs: 20000,
      displayName: mining
        ? `Mine ${mining.active ? 'active' : 'empty'} ${mining.count}`
        : displayNames[scenario],
    });

    clients.add(client);
    // A saturated server can take over five wall-clock minutes to run a
    // two-minute gameplay window. Keep the passive observer connected.
    const observerActivity = options.gameplayTime
      ? setInterval(() => client.activity(), observerActivityIntervalMs)
      : undefined;
    let watched: ReturnType<
      Awaited<ReturnType<typeof openNPCBrowser>>['attach']
    >;
    let captured: typeof watched;
    let recording: ReturnType<typeof recordNPCScene>;
    let captureDirectory: string;

    try {
      let launch: { id: number; tick: number };

      let docked: typeof launch;
      let tripEndTick = Infinity;

      const receiveTripEvent = (data: Buffer, binary: boolean) => {
        if (!collection || !binary || data[1] !== 0x43) return;

        try {
          const event = npcTripEvent(runtime.decodeServerControl(data));

          if (!event) return;
          const { kind, ...trip } = event;

          if (kind === 'launched' && !launch) {
            launch = trip;
            tripEndTick = trip.tick + Math.ceil(seconds / simulationStep);
          } else if (
            kind === 'docked' &&
            trip.id === launch?.id &&
            trip.tick <= tripEndTick
          ) {
            docked = trip;
            tripEndTick = trip.tick;
          }
        } catch (error) {
          client.errors.push(
            error instanceof Error ? error.message : JSON.stringify(error),
          );
        }
      };

      client.socket.on('message', receiveTripEvent);

      if (collection) {
        // The client's existing open handler sends Prepare first. Supply the
        // fixture seed before Welcome causes it to send Profile and Play.
        client.socket.once('open', () => {
          client.send({
            type: 'chat',
            channel: 0,
            text: `/npc-benchmark-seed ${seed}`,
          });
        });
      }

      const view = {
        index: lane,
        scenario,
        repetition,
        repetitions,
        seed,
        targetName: collection
          ? `Collection ${scenario.slice('collection-'.length)}`
          : undefined,
      };

      watched = browser?.attach(client, view);

      captured = recorder?.attach(client, {
        ...view,
        capturing: true,
        stopOnDock: false,
        playbackStepMs: 0,
      });

      await client.ready();
      await client.until(
        () => client.ship.name === `Fixture ${scenario}`,
        'Waiting for NPC benchmark fixture',
      );
      await Promise.all([watched?.ready(), captured?.ready()]);

      if (options.gameplayTime) {
        const endTick = client.tick + Math.ceil(warmup / simulationStep);
        const deadline = performance.now() + Math.max(warmup * 10000, 20000);

        while (client.tick < endTick) {
          client.assertHealthy();
          assert(
            performance.now() < deadline,
            'Miner warmup stopped advancing',
          );
          await pause(50, undefined, { signal: cancellation.signal });
        }
      } else {
        await pause(warmup * 1000, undefined, { signal: cancellation.signal });
      }

      if (captured) {
        const run = String(repetition).padStart(3, '0');
        const retry = attempt > 1 ? `-attempt-${attempt}` : '';

        captureDirectory = join(captureRoot, `${scenario}-run-${run}${retry}`);
        await mkdir(captureDirectory);
        captureDurations.set(captureDirectory, undefined);
      }

      await startCapture();

      const caseObserver =
        options.concurrency === 1
          ? await observeServerCpu({
              url,
              pid: limits.metadata.pid,
              cpuIds: limits.metadata.logicalCpuIds,
            })
          : null;

      client.start();
      const observations = npcObservations();

      const cameraFollow = watched
        ? {
            targetIDs: [] as number[],
            samples: 0,
            distance: 0,
            firstFrame: null as NPCFrame | null,
            lastFrame: null as NPCFrame | null,
          }
        : null;

      let lastWatchedFrame = 0;
      let lastViewAt = performance.now();

      let missingSince: number;

      let previousCamera: { x: number; y: number };

      const started = performance.now();
      const captureStart = Date.now();
      const captureStartTick = client.tick;
      const minerEndTick = options.gameplayTime
        ? captureStartTick + Math.ceil(seconds / simulationStep)
        : null;
      let lastSimulationTick = captureStartTick;
      let lastSimulationAdvance = started;

      if (collection) {
        client.send({
          type: 'chat',
          channel: 0,
          text: '/npc-benchmark-start',
        });
      }

      if (captured) {
        recording = recordNPCScene({
          directory: captureDirectory,
          screenshot: captured.screenshot,
          samplesPerSecond: options.samplesPerSecond,
          started,
        });
      }

      while (
        collection
          ? !docked && client.tick < tripEndTick
          : minerEndTick === null
            ? performance.now() - started < seconds * 1000
            : client.tick < minerEndTick
      ) {
        client.assertHealthy();
        const view = watched?.status();
        const frame = view?.lastFrame;
        const now = performance.now();

        if (minerEndTick !== null) {
          assert(
            now - started < seconds * 10000,
            'The miners did not finish the simulation-time window',
          );
        }

        if (collection) {
          if (client.tick > lastSimulationTick) {
            lastSimulationTick = client.tick;
            lastSimulationAdvance = now;
          }

          if (launch) {
            assert(
              now - lastSimulationAdvance < 20000,
              'The collector simulation stopped advancing',
            );
          } else {
            assert(
              now - started < 20000,
              'The fixture did not confirm a launch',
            );
          }
        }

        const advanced = view && view.frames !== lastWatchedFrame;

        if (advanced) {
          lastWatchedFrame = view.frames;
          lastViewAt = now;
        }

        if (watched) {
          assert(
            now - lastViewAt < 5000,
            'The NPC browser stopped rendering frames for five seconds',
          );
        }

        if (frame?.targetID && (!frame.onScreen || !frame.inScene)) {
          missingSince ??= now;
          assert(
            now - missingSince < 1000,
            `NPC ${frame.targetID} is missing from the watched scene or camera viewport`,
          );
        } else {
          missingSince = undefined;
        }

        if (advanced && frame?.targetID && frame.onScreen && frame.inScene) {
          if (!cameraFollow.targetIDs.includes(frame.targetID)) {
            cameraFollow.targetIDs.push(frame.targetID);
            console.error(`Watching ${scenario}: NPC ${frame.targetID}`);
            previousCamera = undefined;
          }

          if (previousCamera) {
            cameraFollow.distance += Math.hypot(
              frame.camera.x - previousCamera.x,
              frame.camera.y - previousCamera.y,
            );
          }

          previousCamera = frame.camera;
          cameraFollow.firstFrame ||= frame;
          cameraFollow.lastFrame = frame;
          cameraFollow.samples++;
        }

        observations.observe({
          ships: [...client.entities.values()]
            .filter((ship) => ship.kind === 'ship' && ship.npcState)
            .map((ship) => ({
              id: ship.id,
              position: ship.position,
              cargo: ship.cargoContents?.length || 0,
              state: ship.npcState,
              visible: true,
            })),
        });

        await pause(100, undefined, { signal: cancellation.signal });
      }

      const ended = performance.now();

      recording?.stop();

      if (captureDirectory) {
        captureDurations.set(captureDirectory, (ended - started) / 1000);
      }

      const captureEnd = Date.now();
      const captureTick = client.tick;
      const endedBecause = docked
        ? 'docked'
        : minerEndTick !== null
          ? 'simulation-window'
          : 'timeout';
      const serverCpu = await caseObserver?.finish();
      const simulationTicks = captureTick - captureStartTick;
      const elapsedSeconds = (ended - started) / 1000;
      const processCpu =
        serverCpu && 'process' in serverCpu ? serverCpu.process : null;

      client.socket.off('message', receiveTripEvent);
      client.measuring = false;
      await watched?.close();
      watched = undefined;
      await recording?.finish();
      await captured?.close();
      captured = undefined;

      if (collection) {
        // Let normal docking sales/removal and snapshot receipts finish. This
        // is outside the measured trip and never keeps the watch page open.
        await client.until(
          () => client.tick > captureTick,
          'Waiting for the final NPC snapshot',
        );
      } else {
        await pause(1000, undefined, { signal: cancellation.signal });
      }

      const traffic = client.report(started, ended);
      const shipId = client.shipId;
      const worldSeed = client.worldSeed;

      if (
        cameraFollow &&
        (mining?.active ||
          scenario.startsWith('collection-') ||
          scenario === 'collector' ||
          scenario === 'collector-crowded')
      ) {
        assert(
          cameraFollow.samples > 0,
          `Watch mode did not render an NPC during ${scenario}`,
        );
      }

      await client.close();
      clients.delete(client);

      const result = {
        scenario,
        repetition,
        seed,
        worldSeed,
        endedBecause,
        elapsedSeconds,
        docked: docked || null,
        captureStart,
        captureStartTick,
        captureEnd,
        captureEndTick: collection ? tripEndTick : captureTick,
        lane: lane + 1,
        ...(captureDirectory && { captureDirectory }),
        serverCpu: serverCpu || null,
        ...(mining && {
          simulationTicks,
          simulationTicksPerSecond: simulationTicks / elapsedSeconds,
          serverCpuMsPerTick:
            processCpu && simulationTicks > 0
              ? processCpu.cpuMs / simulationTicks
              : null,
          serverUptimeAtCaptureSeconds:
            caseObserver?.processStartedBy == null
              ? null
              : (captureStart - caseObserver.processStartedBy) / 1000,
        }),
        cameraFollow,
        npcs: observations.summary(),
        authoritativeCollection: null as Awaited<
          ReturnType<typeof readNPCReport>
        > | null,
        client: traffic,
      };

      report.pendingResults.push(result);
      await save();
      assert(
        traffic.snapshots > 0 &&
          traffic.errors.length === 0 &&
          !traffic.closedUnexpectedly,
        'The observer must stay healthy and receive snapshots',
      );
      assert.equal(
        traffic.receiptFailures + traffic.receiptWritesPending,
        0,
        'Snapshot receipts must finish successfully',
      );

      if (mining) {
        assert(
          processCpu &&
            Number.isFinite(processCpu.cpuMs) &&
            processCpu.cpuMs > 0 &&
            simulationTicks > 0,
          'Expected server process CPU and positive simulation progress',
        );
      }

      result.authoritativeCollection = await readNPCReport({
        shipId,
        scenario,
        start: captureStart,
        end: captureEnd,
        seed: collection ? seed : undefined,
        trip: launch && {
          id: launch.id,
          startTick: launch.tick,
          endTick: tripEndTick,
        },
        captureTicks: mining
          ? { start: captureStartTick, end: captureTick }
          : undefined,
        allowEarlyCompletion: options.concurrency === 1,
      });

      if (result.authoritativeCollection.completedBeforeCapture) return result;

      if (docked) {
        assert(
          result.authoritativeCollection.captureEvents.some(
            (event) => event.kind === 'dock' && event.shipId === docked.id,
          ),
          'The trip must end on an authoritative docking event',
        );
      }

      report.pendingResults.splice(report.pendingResults.indexOf(result), 1);
      report.results.push(result);
      await save();

      console.log(
        serializeNPCReport({
          scenario,
          repetition,
          seed,
          endedBecause,
          elapsedSeconds: result.elapsedSeconds,
        }),
      );
    } finally {
      clearInterval(observerActivity);

      try {
        try {
          await recording?.finish();
        } finally {
          await Promise.all([watched?.close(), captured?.close()]);
        }
      } finally {
        await client.close();
        clients.delete(client);
      }
    }
  };

  const outcomes = await Promise.allSettled(
    lanes.map(async ({ queue }, lane) => {
      try {
        for (let job = queue.shift(); job; job = queue.shift()) {
          let attempt = 0;

          await retryEarlyCollection({
            run: () => runCase(job, lane, ++attempt),
            record: async (rejected) => {
              report.pendingResults.splice(
                report.pendingResults.indexOf(rejected),
                1,
              );
              report.rejectedAttempts.push(rejected);
              await save();
            },
          });
        }
      } catch (error) {
        barrier.reject(error);
        cancellation.abort(error);

        for (const client of clients) client.socket.terminate();
        throw error;
      }
    }),
  );

  loop.disable();

  if (observer) {
    const ended = performance.now();
    const cpu = process.cpuUsage(cpuBefore);
    const serverCpu = await observer.finish();

    report.measurement = {
      runs: report.results.length,
      serverCpu,
      generator: {
        cpuPercentOfOneCore: (cpu.user + cpu.system) / 10 / (ended - started),
        rssBytes: process.memoryUsage().rss,
        eventLoopP99Ms: loop.percentile(99) / 1e6,
        eventLoopMaxMs: loop.max / 1e6,
      },
    };

    assert(
      serverCpu.available,
      'The local server CPU counter must be available',
    );
  }

  await save();

  for (const outcome of outcomes) {
    if (outcome.status === 'rejected') throw outcome.reason;
  }

  report.complete = true;
} catch (error) {
  const failure = cancellation.signal.aborted
    ? cancellation.signal.reason
    : error;

  report.error =
    failure instanceof Error ? failure.message : JSON.stringify(failure);
  process.exitCode = /interrupted/.test(report.error) ? 130 : 1;
} finally {
  const cleanup = await Promise.allSettled([
    browser?.close(),
    ...[...clients].map((client) => client.close()),
    limits?.restore(),
  ]);

  for (const result of cleanup) {
    if (result.status === 'rejected') {
      report.complete = false;
      report.error ||= String(result.reason);
      process.exitCode ||= 1;
    }
  }

  try {
    await recorder?.finish<Parameters<typeof npcSceneCaption>[0]>({
      recordings: [...captureDurations].map(([directory, duration]) => ({
        directory,
        frameRate: options.samplesPerSecond,
        caption: npcSceneCaption,
        timing: { seconds: (frame) => frame.seconds, duration },
      })),
      video: options.video,
    });
  } catch (error) {
    report.complete = false;
    report.error ||= String(error);
    process.exitCode ||= 1;
  }

  if (report.error) {
    console.error(`NPC benchmark failed: ${report.error}`);
    console.error(`Report: ${output}`);
  }

  await save();
  await rm(directory, { recursive: true, force: true });
  process.removeListener('SIGINT', interrupt);
  process.removeListener('SIGTERM', interrupt);
}

if (report.summary.length) {
  console.log(
    `${report.complete ? 'Collection' : 'Partial collection'} summary; pickup times require all items, full-trip times also require docking:`,
  );

  console.log(formatNPCCollection(report.summary));
}

console.log(`Report: ${output}`);
