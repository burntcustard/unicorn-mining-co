import { cornerHexagonPath } from './path-outline';
import { renderLandmarkIcon } from './landmark-icon';
import { shipOutlines } from './ship-outline';
import { type GameObject } from '../objects/game-object';
import { type Ship } from '../objects/ship';
import { type Pose } from '../types';
import { colors } from '../../specs/colors';
import { replication } from '../../specs/replication';
import { withAlpha } from '../utilities/color';
import * as Vec from '../utilities/vector';

export const mapLabelSize = 14;

type Contact = Pick<GameObject, 'kind' | 'id' | 'position' | 'radius'> & {
  definitionId?: string;
};

let targetCorners: Path2D;

export const formatIndicatorDistance = (meters: number) =>
  meters >= 1000 ? `${Math.round(meters / 1000)}km` : `${Math.round(meters)}m`;

export const shipContactPath = (
  ctx: CanvasRenderingContext2D,
  radius: number,
) => {
  ctx.beginPath();

  for (let i = 0; i < 3; i++) {
    const angle = (i * Math.PI * 2) / 3 - Math.PI / 2;

    ctx.lineTo(Math.cos(angle) * radius, Math.sin(angle) * radius);
  }

  ctx.closePath();
};

/**
 * Both maps use the same contact symbols, drawn in display pixels.
 * Each map projects its own positions relative to the center of the canvas.
 */
export const createMapIndicators = ({
  ctx,
  ship,
  pose,
  radius,
  displayScale,
  traversedWormholeIds,
}: {
  ctx: CanvasRenderingContext2D;
  ship: Ship;
  pose: Pose;
  radius: number;
  displayScale: number;
  traversedWormholeIds?: ReadonlySet<number>;
}) => {
  const iconRadius = 7 * displayScale;
  const outline = withAlpha({ color: '#000', alpha: 0.8 });

  const highlight = (color: string) => {
    targetCorners ??= cornerHexagonPath({
      center: Vec.create(),
      reach: 13,
      cornerLength: Math.sqrt(7),
    });

    ctx.save();
    ctx.scale(displayScale, displayScale);
    ctx.lineCap = 'round';
    ctx.strokeStyle = outline;
    ctx.lineWidth = 6;
    ctx.stroke(targetCorners);
    ctx.strokeStyle = color;
    ctx.lineWidth = 2;
    ctx.stroke(targetCorners);
    ctx.restore();
  };

  const landmark = (object: Contact) => {
    ctx.lineWidth = 2 * displayScale;

    return renderLandmarkIcon({
      ctx,
      object,
      radius: iconRadius,
      outline: { color: outline, width: 6 * displayScale },
      showUnknownWormhole:
        object.kind === 'wormhole' && !traversedWormholeIds?.has(object.id),
    });
  };

  // The fill covers the inner half, leaving a 2px outer edge.
  const fillMarker = (scale = 1) => {
    ctx.strokeStyle = outline;
    ctx.lineWidth = (4 * displayScale) / scale;
    ctx.stroke();
    ctx.fill();
  };

  const contact = (color: string) => {
    ctx.fillStyle = color;
    shipContactPath(ctx, iconRadius);
    fillMarker();
  };

  const route = (
    points: Vec.Value[],
    offset: (point: Vec.Value) => Vec.Value,
  ) => {
    ctx.save();
    ctx.setLineDash([7 * displayScale, 5 * displayScale]);
    ctx.beginPath();

    points.forEach((point, index) => {
      const { x, y } = offset(point);

      if (index) {
        ctx.lineTo(x, y);
      } else {
        ctx.moveTo(x, y);
      }
    });

    ctx.closePath();
    ctx.lineWidth = 4 * displayScale;
    ctx.strokeStyle = outline;
    ctx.stroke();
    ctx.lineWidth = 2 * displayScale;
    ctx.strokeStyle = colors.green[2];
    ctx.stroke();
    ctx.restore();
  };

  const arrow = (offset: Vec.Value, color: string) => {
    ctx.rotate(Math.atan2(offset.y, offset.x));
    ctx.beginPath();
    ctx.moveTo(5, 0);
    ctx.lineTo(0, -5);
    ctx.lineTo(0, 5);
    ctx.closePath();
    ctx.strokeStyle = '#000';
    ctx.lineWidth = 6;
    ctx.stroke();
    ctx.strokeStyle = color;
    ctx.lineWidth = 2;
    ctx.stroke();
  };

  const direction = ({
    offset,
    target,
    targeted,
  }: {
    offset: Vec.Value;
    target: Contact;
    targeted: boolean;
  }) => {
    const station = target.kind === 'station';
    const distance =
      Vec.distance(pose.position, target.position) - target.radius;

    if (station && !targeted && distance > replication.markerUnload) return;

    const normal = station ? colors.green[2] : colors.orange[2];
    const color = targeted ? colors.violet[2] : normal;
    const dir = Vec.normalize(offset);
    const edge = radius / displayScale - 8;
    const text = formatIndicatorDistance(distance);

    ctx.save();
    ctx.scale(displayScale, displayScale);
    ctx.font = `${mapLabelSize}px Gemetric`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    const inset =
      (Math.abs(dir.x) * ctx.measureText(text).width) / 2 +
      (Math.abs(dir.y) * mapLabelSize) / 2 +
      5;
    const label = Vec.scale(dir, edge - inset);

    ctx.strokeStyle = '#000';
    ctx.lineWidth = 3;
    ctx.strokeText(text, label.x, label.y);
    ctx.fillStyle = color;
    ctx.fillText(text, label.x, label.y);
    ctx.translate(dir.x * edge, dir.y * edge);
    arrow(offset, color);
    ctx.restore();

    // Pointer coordinates are in canvas pixels, outside the scaled context.
    return Vec.scale(dir, edge * displayScale, dir);
  };

  const pilot = () => {
    const hulls = shipOutlines({ ship, hullOnly: true });
    const scale =
      (iconRadius * 2) /
      Math.max(1, ...hulls.flat().map(([x, y]) => Math.hypot(x, y)));

    ctx.save();
    ctx.rotate(pose.rotation);
    ctx.scale(scale, scale);
    ctx.fillStyle = ship.shades[2];
    ctx.beginPath();

    for (const points of hulls) {
      points.forEach(([x, y], index) =>
        index ? ctx.lineTo(x, y) : ctx.moveTo(x, y),
      );
      ctx.closePath();
    }

    fillMarker(scale);
    ctx.restore();
  };

  // Draw above the pilot on final approach and at the rim beyond radar range.
  const mission = (offset: Vec.Value) => {
    const limit = radius - 8 * displayScale;
    const point =
      Vec.lengthSquared(offset) > limit * limit
        ? Vec.scale(Vec.normalize(offset), limit)
        : offset;

    ctx.save();
    ctx.translate(point.x, point.y);
    ctx.scale(displayScale, displayScale);
    arrow(offset, colors.orange[2]);
    ctx.restore();
  };

  return {
    iconRadius,
    outline,
    highlight,
    landmark,
    fillMarker,
    contact,
    direction,
    pilot,
    route,
    mission,
  };
};
