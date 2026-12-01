import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { PassThrough, type Readable } from 'node:stream';
import { setTimeout as pause } from 'node:timers/promises';
import { stopOwnedChild } from '../utilities/owned-child.ts';
import { miningCaption, writeMiningReview } from './mining-review.ts';
import {
  npcCaptureOptions,
  openNPCRecorder,
  writeNPCFrame,
} from './capture.ts';
import type { openNPCBrowser } from './browser.ts';

const args = process.argv.slice(2);
const captureIndex = args.indexOf('--capture');
const capturedPath =
  captureIndex >= 0 ? args.splice(captureIndex, 2)[1] : undefined;
const videoIndex = args.indexOf('--video');
const samplesIndex = args.indexOf('--samples-per-second');
const samplesPerSecond = samplesIndex < 0 ? 1 : (args[samplesIndex + 1] ?? '');

if (videoIndex >= 0) args.splice(videoIndex, 1);
assert(
  captureIndex < 0 || capturedPath,
  'Expected a fresh directory after --capture',
);

const { capture, video } = npcCaptureOptions({
  capture: capturedPath,
  video: videoIndex >= 0,
  samplesPerSecond,
});

const watch = Boolean(capture || args.includes('--watch'));
const speedIndex = args.indexOf('--speed');
const speed =
  speedIndex < 0
    ? args.includes('--watch')
      ? 1
      : 2
    : Number(args.splice(speedIndex, 2)[1]);

assert(
  speedIndex < 0 || (watch && speed >= 0.25 && speed <= 4),
  'Use --speed between 0.25 and 4 with --watch or --capture',
);
const cargoArgs = [
  'run',
  '--locked',
  '--release',
  '--manifest-path',
  'src/server/Cargo.toml',
  '--features',
  'test-fixtures,benchmark-fixtures',
  '--example',
  'miner_benchmark',
  '--',
  ...args.filter((arg) => arg !== '--watch'),
];

// Each record has a kind, a little-endian u64 simulation tick, and a u32
// payload length. A pipe read may split any field or contain several records.
async function* records(stdout: Readable) {
  let pending = Buffer.alloc(0);

  for await (const chunk of stdout) {
    pending = pending.length ? Buffer.concat([pending, chunk]) : chunk;

    while (pending.length >= 13) {
      const length = pending.readUInt32LE(9);

      assert(length <= 32 * 1024 * 1024, 'Invalid mining watch record length');

      if (pending.length < 13 + length) break;

      yield {
        kind: pending[0],
        tick: Number(pending.readBigUInt64LE(1)),
        payload: pending.subarray(13, 13 + length),
      };

      pending = pending.subarray(13 + length);
    }
  }

  assert.equal(pending.length, 0, 'Incomplete mining watch record');
}

async function showShift(
  stdout: Readable,
  browser: Pick<Awaited<ReturnType<typeof openNPCBrowser>>, 'attachFrames'>,
  signal: AbortSignal,
  recordingDirectory?: string,
) {
  const stream = records(stdout);
  const { value: start } = await stream.next();

  signal.throwIfAborted();
  assert(start && start.kind === 0, 'Missing mining shift header');

  const { seed, stepSeconds } = JSON.parse(start.payload.toString());
  const stepMs = stepSeconds * 1000;

  if (!recordingDirectory) console.error(`Watching miner, seed ${seed}`);

  const view = browser.attachFrames({
    scenario: 'Mining',
    targetName: 'miner',
    capturing: Boolean(recordingDirectory),
    seed,
    playbackStepMs: recordingDirectory ? 0 : stepMs / speed,
  });

  let nextAt: number;
  let displayedTick = 0;
  let lastMirroredTick = 0;
  let lastCapturedTick: number;
  let result: string | undefined;

  for await (const { kind, tick, payload } of stream) {
    signal.throwIfAborted();
    assert(result === undefined, 'Unexpected record after the mining report');

    if (!recordingDirectory && displayedTick === 0 && tick > 0) {
      // Forward the whole first gameplay tick before waiting for a render.
      displayedTick = tick;
    } else if (!recordingDirectory && tick > displayedTick) {
      if (nextAt === undefined) {
        await view.ready();
        nextAt = performance.now();
      }

      const interval = stepMs / speed;
      const due = nextAt + (tick - displayedTick) * interval;
      const now = performance.now();
      const delay = due - now;

      if (delay > 0) await pause(delay, undefined, { signal });
      // A slow simulation step can stall delivery. Resume at the requested
      // cadence instead of dumping the delayed ticks onto one frame.
      nextAt = delay < -interval ? now : due;
      displayedTick = tick;
    }

    if (kind === 1) {
      view.push(payload);
      lastMirroredTick = tick;
    } else if (kind === 4) {
      if (!recordingDirectory) continue;

      const { poses, ...sample } = JSON.parse(payload.toString());
      const { image, frame } = await view.capture(
        sample.worldTick,
        sample.ship,
        poses,
      );

      assert.deepEqual(frame.position, sample.position);
      assert(
        frame.captureRotation === sample.rotation,
        'Capture rotation mismatch',
      );

      await writeNPCFrame({
        directory: recordingDirectory,
        tick,
        image,
        frame,
        sample,
      });

      lastCapturedTick = frame.serverTick;
    } else if (kind === 3) {
      const {
        trip,
        mined,
        collected,
        sold,
        repairCost,
        repairCount,
        netUnicreditsPerMinute,
        targetNetUnicreditsPerMinute,
      } = JSON.parse(payload.toString());

      const elapsed = Math.floor((tick * stepMs) / 1000);
      const clock = `${Math.floor(elapsed / 60)}:${String(elapsed % 60).padStart(2, '0')}`;

      view.setProgress(
        `Time ${clock}   Trip ${Math.max(1, trip)}/5   Mined ${mined}   Collected ${collected}   Sold ${sold}\nNet unicredits/min ${netUnicreditsPerMinute.toFixed(1)} (target >${targetNetUnicreditsPerMinute})   Repairs ${repairCount} · Cost ${repairCost} UC`,
      );
    } else {
      assert.equal(kind, 2, 'Unknown mining watch record');
      result = payload.toString();
    }
  }

  assert(
    result !== undefined,
    'Mining benchmark stopped before the shift ended',
  );
  const report = JSON.parse(result);

  if (recordingDirectory) {
    await writeFile(join(recordingDirectory, 'report.json'), result);
  } else {
    console.log(result);
  }

  if (!report.error && lastCapturedTick !== lastMirroredTick) {
    try {
      await view.finish({
        requireTarget: report.ships > 0,
        lastTick: lastMirroredTick,
      });
    } catch (error) {
      throw new Error(
        `${recordingDirectory ? 'The recorder' : 'The live viewer'} did not finish at tick ${lastMirroredTick}: ${String(error)}`,
        { cause: error },
      );
    }
  }

  if (!report.error && !recordingDirectory) {
    // Leave the docking and sale visible at the end of the shift.
    await pause(1500, undefined, { signal });
  }

  await view.close();
}

async function watchMining() {
  const build = spawnSync('npm', ['run', 'build:client'], { stdio: 'inherit' });

  if (build.error) throw build.error;

  if (build.status !== 0) return build.status ?? 1;
  const { openNPCBrowser } = await import('./browser.ts');
  const controller = new AbortController();
  const { signal } = controller;
  const interrupt = () => controller.abort();

  process.once('SIGINT', interrupt);
  process.once('SIGTERM', interrupt);
  let browser: Awaited<ReturnType<typeof openNPCBrowser>>;
  let recorder: Awaited<ReturnType<typeof openNPCRecorder>>;
  let child: ReturnType<typeof spawn>;

  try {
    // The browser intercepts this origin to load the built game and mirrors
    // the fixture's packets. No frontend or game server needs to be running.
    browser = await openNPCBrowser({
      url: 'http://localhost:3000/',
      signal,
      backgroundRendering: true,
    });

    if (capture) {
      recorder = await openNPCRecorder({
        directory: capture,
        url: 'http://localhost:3000/',
        signal,
      });
    }

    child = spawn(
      'cargo',
      [...cargoArgs, capture ? '--capture-stream' : '--watch-stream'],
      {
        stdio: ['ignore', 'pipe', 'inherit'],
        signal,
      },
    );

    let watching: Promise<void>;
    let recording: Promise<void>;

    if (recorder) {
      // Allow either viewer to run ahead without skipping any delta. Limit
      // the buffer so a stalled renderer cannot accumulate the whole shift.
      const liveInput = new PassThrough({ highWaterMark: 16 * 1024 * 1024 });

      const recordingInput = new PassThrough({
        highWaterMark: 16 * 1024 * 1024,
      });

      const mirror = async (
        input: PassThrough,
        viewer: Pick<
          Awaited<ReturnType<typeof openNPCBrowser>>,
          'attachFrames'
        >,
        directory?: string,
      ) => {
        child.stdout.pipe(input);

        try {
          await showShift(input, viewer, signal, directory);
        } finally {
          child.stdout.unpipe(input);
          input.destroy();
        }
      };

      watching = mirror(liveInput, browser);
      recording = mirror(recordingInput, recorder, capture);
    } else {
      watching = showShift(child.stdout, browser, signal);
    }

    // A stalled viewer should not cut off the other viewer's recording.
    const [result, live, recorded] = await Promise.allSettled([
      once(child, 'close'),
      watching,
      recording,
    ]);

    if (result.status === 'rejected') throw result.reason;

    if (recorded.status === 'rejected') throw recorded.reason;

    if (live.status === 'rejected') throw live.reason;

    const [code] = result.value;

    return code ?? 1;
  } finally {
    try {
      await Promise.all([stopOwnedChild({ child }), browser?.close()]);
    } finally {
      process.off('SIGINT', interrupt);
      process.off('SIGTERM', interrupt);

      await recorder?.finish({
        recordings: [
          { directory: capture, frameRate: 12, caption: miningCaption },
        ],
        video,
        review: writeMiningReview,
      });
    }
  }
}

if (watch) {
  process.exitCode = await watchMining().catch((error: Error) => {
    if (error.name === 'AbortError') return 130;
    console.error(error.message);
    return 1;
  });
} else {
  const result = spawnSync('cargo', cargoArgs, { stdio: 'inherit' });

  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
}
