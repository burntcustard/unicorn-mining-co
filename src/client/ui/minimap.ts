import { renderIndicator, renderTargetHexagon } from './indicators';
import { renderLandmarkIcon } from './landmark-icon';
import { replication } from '../../specs/replication';
import { shipOutlines } from './ship-outline';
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
  traversedWormholeIds,
  displayScale = 300 / (ctx.canvas?.clientWidth || 300),
}: {
  ctx: CanvasRenderingContext2D;
  ship: Ship;
  objects: GameObject[];
  poses: Map<number, Pose>;
  target?: GameObject;
  asteroidPositions?: Vec.Value[];
  stationMarkers?: ReadonlyMap<number, ReplicatedEntity>;
  nextPortal?: MapMarker;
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
  const iconRadius = 7 * displayScale;
  const iconStrokeWidth = 2 * displayScale;
  const outline = withAlpha({ color: colors.black[0], alpha: 0.8 });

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

  const fillMarker = () => {
    ctx.strokeStyle = outline;
    ctx.lineWidth = iconStrokeWidth * 2;
    ctx.stroke();
    ctx.fill();
  };

  const drawAsteroid = (offset: Vec.Value) => {
    ctx.fillStyle = '#fff';
    ctx.beginPath();
    ctx.arc(offset.x, offset.y, asteroidRadius, 0, Math.PI * 2);
    fillMarker();
  };

  asteroidPositions?.forEach((position) => {
    const offset = offsetAt(position);

    if (
      Vec.lengthSquared(offset) <=
      (148 + asteroidRadius + iconStrokeWidth) ** 2
    ) {
      drawAsteroid(offset);
    }
  });

  const drawContact = (object: GameObject | ReplicatedEntity | MapMarker) => {
    if (
      object.id === ship.id ||
      ('dead' in object && object.dead) ||
      ('buried' in object && object.buried) ||
      ('dockedTo' in object && object.dockedTo) ||
      !targetKinds.has(object.kind!)
    ) {
      return;
    }

    const pose = poses.get(object.id) || object;
    const offset = offsetAt(pose.position);

    const waypoint = object === nextPortal;
    const targeted = object.id === target?.id;

    let markerRadius: number;

    if (waypoint) {
      markerRadius = 0;
    } else if (targeted) {
      markerRadius = 14 * displayScale + iconStrokeWidth;
    } else if (object.kind === 'asteroid' || object.kind === 'item') {
      markerRadius = asteroidRadius + iconStrokeWidth;
    } else {
      markerRadius = iconRadius + iconStrokeWidth * 1.5;
    }

    if (Vec.lengthSquared(offset) > (148 + markerRadius) ** 2) {
      if (waypoint || object.kind === 'station') {
        renderIndicator({
          ctx,
          offset,
          radius: 148,
          displayScale,
          ship: center.position,
          target: object,
        });
      }

      return;
    }

    if (object.kind === 'asteroid' && asteroidPositions && !targeted) {
      return;
    }

    ctx.save();
    ctx.translate(offset.x, offset.y);
    ctx.lineWidth = iconStrokeWidth;
    ctx.lineJoin = 'round';

    if (waypoint || targeted) {
      renderTargetHexagon({
        ctx,
        displayScale,
        outline,
        color: waypoint ? colors.orange[2] : '#e6f',
      });
    }

    ctx.strokeStyle = outline;

    if (object.kind === 'item') {
      ctx.fillStyle = colors.cyan[2];
      ctx.beginPath();
      ctx.arc(0, 0, asteroidRadius, 0, Math.PI * 2);
      fillMarker();
    } else if (object.kind === 'asteroid') {
      if (!asteroidPositions) drawAsteroid(Vec.create());
    } else if (
      !renderLandmarkIcon({
        ctx,
        object,
        radius: iconRadius,
        outline: { color: outline, width: iconStrokeWidth * 3 },
        showUnknownWormhole:
          object.kind === 'wormhole' && !traversedWormholeIds?.has(object.id),
      })
    ) {
      ctx.fillStyle = (object as Ship).shades[2];
      ctx.beginPath();

      for (let i = 0; i < 3; i++) {
        const angle = (i * Math.PI * 2) / 3 - Math.PI / 2;

        ctx.lineTo(Math.cos(angle) * iconRadius, Math.sin(angle) * iconRadius);
      }

      ctx.closePath();
      fillMarker();
    }

    ctx.restore();
  };

  objects.forEach((object) => {
    if (object.id !== nextPortal?.id) drawContact(object);
  });

  stationMarkers?.forEach(drawContact);

  // The radar reaches farther than the full gate entity loads.
  if (nextPortal) drawContact(nextPortal);

  if (ship.dockedTo) {
    ctx.restore();
    return;
  }

  ctx.rotate(center.rotation);
  ctx.fillStyle = ship.shades[2];
  ctx.strokeStyle = outline;
  ctx.lineJoin = 'round';
  const outlines = shipOutlines({ ship, hullOnly: true });
  const radius = Math.max(
    1,
    ...outlines.flat().map(([x, y]) => Math.hypot(x, y)),
  );

  const scale = (iconRadius * 2) / radius;

  ctx.scale(scale, scale);
  // The fill covers the inner half; keep the visible outer edge 2px.
  ctx.lineWidth = (iconStrokeWidth * 2) / scale;

  ctx.beginPath();

  outlines.forEach((points) => {
    points.forEach(([x, y], index) =>
      index ? ctx.lineTo(x, y) : ctx.moveTo(x, y),
    );
    ctx.closePath();
  });

  ctx.stroke();
  ctx.fill();

  ctx.restore();
};
