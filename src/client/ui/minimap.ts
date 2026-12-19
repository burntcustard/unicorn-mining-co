import { createMapIndicators } from './indicators';
import { replication } from '../../specs/replication';
import { type Ship } from '../objects/ship';
import { colors } from '../../specs/colors';
import { targetKinds } from './target-kinds';
import { withAlpha } from '../utilities/color';
import { type GameObject } from '../objects/game-object';
import { type Pose } from '../types';
import { type MapMarker, type ReplicatedEntity } from '../protocol/network';
import * as Vec from '../utilities/vector';

// Position-only asteroid contacts fill the radar beyond full entity loading.
export const minimapRange = replication.entityUnload;

/**
 * A north-up radar centered on the rendered ship, using the same smoothed poses
 * as the world. Hidden resources and transient effects never become contacts.
 */
export const renderMinimap = ({
  ctx,
  ship,
  objects,
  poses,
  target,
  asteroidPositions,
  stationMarkers,
  nextPortal,
  waypoint: missionWaypoint,
  route,
  targets,
  traversedWormholeIds,
  displayScale = 300 / (ctx.canvas?.clientWidth || 300),
}: {
  ctx: CanvasRenderingContext2D;
  ship: Ship;
  objects: GameObject[];
  poses: Map<number, Pose>;
  target?: GameObject | MapMarker;
  asteroidPositions?: Vec.Value[];
  stationMarkers?: ReadonlyMap<number, ReplicatedEntity>;
  nextPortal?: MapMarker;
  waypoint?: Vec.Value;
  route?: Vec.Value[];
  targets?: number[];
  traversedWormholeIds?: ReadonlySet<number>;
  displayScale?: number;
}) => {
  const center = poses.get(ship.id) || ship;
  const offsetAt = (position: Vec.Value) =>
    Vec.scale(Vec.subtract(position, center.position), 148 / minimapRange);

  ctx.clearRect(0, 0, 300, 300);
  ctx.save();
  ctx.translate(150, 150);
  ctx.beginPath();
  ctx.arc(0, 0, 148, 0, Math.PI * 2);
  ctx.clip();
  ctx.strokeStyle = withAlpha({ color: '#eef', alpha: 0.12 });
  const asteroidRadius = 4 * displayScale;
  const iconStrokeWidth = 2 * displayScale;

  const markers = createMapIndicators({
    ctx,
    ship,
    pose: center,
    radius: 148,
    displayScale,
    traversedWormholeIds,
  });

  ctx.lineWidth = iconStrokeWidth;
  ctx.beginPath();

  [49, 98].forEach((radius) => {
    ctx.moveTo(radius, 0);
    ctx.arc(0, 0, radius, 0, Math.PI * 2);
  });

  ctx.moveTo(-148, 0);
  ctx.lineTo(148, 0);
  ctx.moveTo(0, -148);
  ctx.lineTo(0, 148);
  ctx.stroke();
  ctx.lineJoin = 'round';

  if (route) markers.route(route, offsetAt);

  const dot = (color: string, offset = Vec.create()) => {
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(offset.x, offset.y, asteroidRadius, 0, Math.PI * 2);
    markers.fillMarker();
  };

  asteroidPositions?.forEach((position) => {
    const offset = offsetAt(position);

    if (
      Vec.lengthSquared(offset) <=
      (148 + asteroidRadius + iconStrokeWidth) ** 2
    ) {
      dot('#fff', offset);
    }
  });

  let targetDrawn = false;

  const drawContact = (object: GameObject | ReplicatedEntity | MapMarker) => {
    if (
      object.id === ship.id ||
      ('dead' in object && object.dead) ||
      ('buried' in object && object.buried) ||
      ('dockedTo' in object && object.dockedTo) ||
      !targetKinds.has(object.kind)
    ) {
      return;
    }

    const pose = poses.get(object.id) || object;
    const offset = offsetAt(pose.position);

    const waypoint = object === nextPortal;
    const targeted = object.id === target?.id;
    const item = object.kind === 'item';
    const rock = object.kind === 'asteroid';

    targetDrawn ||= targeted;

    let markerRadius: number;

    if (waypoint) {
      markerRadius = 0;
    } else if (targeted) {
      markerRadius = 14 * displayScale + iconStrokeWidth;
    } else if (rock || item) {
      markerRadius = asteroidRadius + iconStrokeWidth;
    } else {
      markerRadius = markers.iconRadius + iconStrokeWidth * 1.5;
    }

    if (Vec.lengthSquared(offset) > (148 + markerRadius) ** 2) {
      if (waypoint || targeted || object.kind === 'station') {
        markers.direction({
          offset,
          target: object,
          targeted: targeted && !waypoint,
        });
      }

      return;
    }

    const marked = rock && targets?.includes(object.id);

    if (rock && asteroidPositions && !targeted && !marked) return;

    ctx.save();
    ctx.translate(offset.x, offset.y);

    if (waypoint || targeted) {
      markers.highlight(waypoint ? colors.orange[2] : colors.violet[2]);
    }

    ctx.strokeStyle = markers.outline;

    if (item) {
      dot(colors.cyan[2]);
    } else if (rock) {
      if (!asteroidPositions || marked) dot(marked ? colors.orange[2] : '#fff');
    } else if (!markers.landmark(object)) {
      const color =
        'color' in object ? object.color : (object as Ship).shades[2];

      markers.contact(
        'hostile' in object && object.hostile ? colors.red[2] : color,
      );
    }

    ctx.restore();
  };

  objects.forEach((object) => {
    if (object.id !== nextPortal?.id) drawContact(object);
  });

  stationMarkers?.forEach(drawContact);

  // The radar reaches farther than the full gate entity loads.
  if (nextPortal) drawContact(nextPortal);

  if (target && !targetDrawn) drawContact(target);

  if (!ship.dockedTo) markers.pilot();

  if (missionWaypoint) markers.mission(offsetAt(missionWaypoint));

  ctx.restore();
};
