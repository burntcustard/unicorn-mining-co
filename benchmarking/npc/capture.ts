import assert from 'node:assert/strict';
import { appendFile, mkdir, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import type { openNPCBrowser, NPCFrame } from './browser.ts';
import { writeFrameVideo } from '../utilities/video.ts';

export function npcCaptureOptions({
  capture,
  video = false,
  samplesPerSecond,
}: {
  capture?: string;
  video?: boolean;
  samplesPerSecond: string | number;
}) {
  assert(
    capture === undefined || (capture.trim() && !capture.startsWith('--')),
    'Expected a fresh directory after --capture',
  );
  assert(!video || capture, 'Pass --capture with --video');
  const rate = Number(samplesPerSecond);

  assert(
    Number.isInteger(rate) && rate >= 1 && rate <= 30,
    'Use --samples-per-second between 1 and 30',
  );

  return { capture, video, samplesPerSecond: rate };
}

type Recording<Sample extends { file: string }> = Parameters<
  typeof writeFrameVideo<Sample>
>[0];

export async function openNPCRecorder({
  directory,
  ...options
}: Parameters<typeof openNPCBrowser>[0] & { directory: string }) {
  await mkdir(dirname(directory), { recursive: true });
  await mkdir(directory);
  const { openNPCBrowser } = await import('./browser.ts');

  const recorder = await openNPCBrowser({
    ...options,
    captureFrames: true,
    headless: true,
  });

  return {
    attach: recorder.attach,
    attachFrames: recorder.attachFrames,
    async finish<Sample extends { file: string }>({
      recordings,
      video,
      review,
    }: {
      recordings: Recording<Sample>[];
      video: boolean;
      review?: (directory: string, videoRate?: number) => Promise<void>;
    }) {
      const errors: unknown[] = [];

      try {
        await recorder.close();
      } catch (error) {
        errors.push(error);
      }

      for (const recording of recordings) {
        let rate: number | undefined;

        try {
          if (video) rate = await writeFrameVideo(recording);
        } catch (error) {
          errors.push(error);
        }

        try {
          await review?.(recording.directory, rate);
        } catch (error) {
          errors.push(error);
        }
      }

      if (errors.length === 1) throw errors[0];

      if (errors.length > 1) {
        throw new AggregateError(errors, errors.map(String).join('\n'));
      }
    },
  };
}

export async function writeNPCFrame({
  directory,
  tick,
  index,
  image,
  frame,
  sample,
}: {
  directory: string;
  tick: number;
  index?: number;
  image: Buffer;
  frame: NPCFrame;
  sample: object;
}) {
  const sequence = String(index ?? tick).padStart(6, '0');
  const file = `${index === undefined ? 'tick' : 'frame'}-${sequence}.jpg`;

  await writeFile(join(directory, file), image);
  await appendFile(
    join(directory, 'frames.jsonl'),
    JSON.stringify({ tick, file, ...sample, frame }) + '\n',
  );
}

type NPCSceneSample = {
  file: string;
  tick: number;
  seconds: number;
  frame: NPCFrame;
};

export function npcSceneCaption({ seconds, tick, frame }: NPCSceneSample) {
  const target =
    frame.targetID === null ? 'No NPC in view' : `NPC #${frame.targetID}`;
  const activity = frame.activity ? ` · ${frame.activity}` : '';

  return `${seconds.toFixed(2)} s · tick ${tick} · ${target}${activity}`;
}

export function recordNPCScene({
  directory,
  screenshot,
  started,
  samplesPerSecond,
}: {
  directory: string;
  screenshot: () => Promise<{ image: Buffer; frame: NPCFrame }>;
  started: number;
  samplesPerSecond: number;
}) {
  const capture = new AbortController();
  const interval = 1000 / samplesPerSecond;
  let failure: unknown;

  const recorded = (async () => {
    let index = 0;
    let next = started;

    while (!capture.signal.aborted) {
      const seconds = (performance.now() - started) / 1000;
      const { image, frame } = await screenshot();

      assert(
        frame.serverTick !== undefined,
        'NPC screenshot has no server tick',
      );

      await writeNPCFrame({
        directory,
        tick: frame.serverTick,
        index: index++,
        image,
        frame,
        sample: { seconds },
      });

      const now = performance.now();

      next = Math.max(next + interval, now);

      await pause(next - now, undefined, {
        signal: capture.signal,
      });
    }
  })().catch((error: Error) => {
    if (!capture.signal.aborted || error.name !== 'AbortError') failure = error;
  });

  return {
    stop: () => capture.abort(),
    async finish() {
      capture.abort();
      await recorded;

      if (failure) throw failure;
    },
  };
}
