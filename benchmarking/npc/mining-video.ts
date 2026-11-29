import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const frameRate = 12;

type CaptionSample = {
  activity: string;
  cargo: number;
  seconds: number;
  worldTick: number;
  route?: { kind: string } | null;
  released?: number[];
  collected?: number[];
  pickupPlan?: string | null;
  terrainTurnAction?: string | null;
  target: { kind: string; id: number } | null;
  input: { hornDrill: boolean; cargoHatch: boolean; searchLight: boolean };
};

export function miningCaption(frame: CaptionSample) {
  const modules = [
    frame.input.hornDrill && 'Drill',
    frame.input.cargoHatch && 'Hatch',
    frame.input.searchLight && 'Light',
  ]
    .filter(Boolean)
    .join(', ');
  const objective = frame.target
    ? `${frame.target.kind} #${frame.target.id}`
    : '—';
  const events = [
    frame.released?.length && `Released ${frame.released.length}`,
    frame.collected?.length && `Collected ${frame.collected.length}`,
  ]
    .filter(Boolean)
    .join(' · ');

  const decisions = [frame.pickupPlan, frame.terrainTurnAction].filter(Boolean).join(' · ');

  return `${frame.seconds.toFixed(2)} s · tick ${frame.worldTick} · ${frame.activity} · cargo ${frame.cargo}\nObjective ${objective} · route ${frame.route?.kind ?? '—'}${modules ? ' · ' + modules : ''}${events ? ' · ' + events : ''}${decisions ? '\n' + decisions : ''}`;
}

function cueTime(frame: number) {
  return new Date(Math.round((1000 * frame) / frameRate))
    .toISOString()
    .slice(11, 23);
}

export async function writeMiningVideo(directory: string) {
  const file = await readFile(join(directory, 'frames.jsonl'), 'utf8').catch(
    (error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT') return '';
      throw error;
    },
  );

  const frames = file
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line));

  if (!frames.length) return;
  const sequence = await mkdtemp(join(tmpdir(), 'mining-video-'));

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
        'videorate',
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
        'location=' + resolve(directory, 'flight.webm'),
      ],
      { stdio: 'inherit' },
    );
    const [status] = await once(output, 'close');

    if (status !== 0) throw Error('GStreamer did not encode the mining video');

    const captions = frames.map(
      (frame, index) =>
        `${cueTime(index)} --> ${cueTime(index + 1)}\n${miningCaption(frame)}`,
    );

    await writeFile(
      join(directory, 'flight.vtt'),
      'WEBVTT\n\n' + captions.join('\n\n') + '\n',
    );
    return frameRate;
  } finally {
    await rm(sequence, { recursive: true });
  }
}
