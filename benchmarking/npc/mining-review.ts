import { writeFrameReview } from '../utilities/frame-review.ts';

type Point = { x: number; y: number };

type Sample = {
  file: string;
  frame: { camera: Point & { width: number; height: number } };
  seconds: number;
  worldTick: number;
  activity: string;
  cargo: number;
  input: { hornDrill: boolean; cargoHatch: boolean; searchLight: boolean };
  target: { id: number; kind: string; position: Point } | null;
  waypoint: Point | null;
  horn?: { position: Point } | null;
  route?: { kind: 'target' | 'detour' | 'hold'; position: Point } | null;
  released?: number[];
  collected?: number[];
  pickupPlan?: string | null;
  terrainTurnAction?: string | null;
};

export function miningCaption(frame: Sample) {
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

  const decisions = [frame.pickupPlan, frame.terrainTurnAction]
    .filter(Boolean)
    .join(' · ');

  return `${frame.seconds.toFixed(2)} s · tick ${frame.worldTick} · ${frame.activity} · cargo ${frame.cargo}\nObjective ${objective} · route ${frame.route?.kind ?? '—'}${modules ? ' · ' + modules : ''}${events ? ' · ' + events : ''}${decisions ? '\n' + decisions : ''}`;
}

export function writeMiningReview(directory: string, videoRate?: number) {
  return writeFrameReview({
    directory,
    videoRate,
    caption: miningCaption,
    markers: (sample) => [
      { label: 'Objective', position: sample.target?.position },
      { label: 'Aim', position: sample.waypoint },
      { label: 'Horn tip', position: sample.horn?.position },
      { label: sample.route?.kind ?? '', position: sample.route?.position },
    ],
  });
}
