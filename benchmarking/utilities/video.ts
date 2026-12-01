import { spawn } from 'node:child_process';
import { once } from 'node:events';
import {
  mkdtemp,
  readFile,
  rename,
  rm,
  symlink,
  writeFile,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

function cueTime(frame: number, frameRate: number) {
  return new Date(Math.round((1000 * frame) / frameRate))
    .toISOString()
    .slice(11, 23);
}

export async function writeFrameVideo<Sample extends { file: string }>({
  directory,
  frameRate,
  caption,
  timing,
}: {
  directory: string;
  frameRate: number;
  caption: (sample: Sample) => string;
  timing?: { seconds: (sample: Sample) => number; duration?: number };
}) {
  const file = await readFile(join(directory, 'frames.jsonl'), 'utf8').catch(
    (error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT') return '';
      throw error;
    },
  );

  const samples = file
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line) as Sample);

  if (!samples.length) return;

  // Live capture latency can leave gaps between samples. Hold each captured
  // frame until the next one so a slow renderer does not speed up the video.
  const frames = timing
    ? samples.flatMap((sample, index) => {
        const start =
          index === 0 ? 0 : Math.ceil(timing.seconds(sample) * frameRate);
        const next = samples[index + 1];
        const end = next
          ? Math.ceil(timing.seconds(next) * frameRate)
          : Math.ceil(
              (timing.duration ?? timing.seconds(sample) + 1 / frameRate) *
                frameRate,
            );

        return Array<Sample>(Math.max(0, end - start)).fill(sample);
      })
    : samples;

  const sequence = await mkdtemp(join(tmpdir(), 'benchmark-video-'));
  const temporaryVideo = resolve(directory, '.flight.webm');

  try {
    for (const [index, frame] of frames.entries()) {
      await symlink(
        resolve(directory, frame.file),
        join(sequence, String(index).padStart(6, '0') + '.jpg'),
      );
    }

    const output = spawn(
      'gst-launch-1.0',
      [
        '-q',
        '-e',
        'multifilesrc',
        'location=' + join(sequence, '%06d.jpg'),
        'stop-index=' + (frames.length - 1),
        'caps=image/jpeg,framerate=' + frameRate + '/1',
        '!',
        'jpegdec',
        '!',
        'videoconvert',
        '!',
        'vp8enc',
        'deadline=1',
        'cpu-used=8',
        'threads=4',
        '!',
        'webmmux',
        '!',
        'filesink',
        'location=' + temporaryVideo,
      ],
      { stdio: 'inherit' },
    );
    const [status] = await once(output, 'close');

    if (status !== 0) throw Error(`GStreamer could not encode ${directory}`);

    const captions = frames.map(
      (frame, index) =>
        `${cueTime(index, frameRate)} --> ${cueTime(index + 1, frameRate)}\n${caption(frame)}`,
    );

    await writeFile(
      join(directory, 'flight.vtt'),
      'WEBVTT\n\n' + captions.join('\n\n') + '\n',
    );
    await rename(temporaryVideo, resolve(directory, 'flight.webm'));
    return frameRate;
  } finally {
    await Promise.all([
      rm(sequence, { recursive: true }),
      rm(temporaryVideo, { force: true }),
    ]);
  }
}
