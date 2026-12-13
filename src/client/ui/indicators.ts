import { cornerHexagonPath } from './path-outline';
import { colors } from '../../specs/colors';
import { replication } from '../../specs/replication';
import * as Vec from '../utilities/vector';

export const mapLabelSize = 14;

let targetCorners: Path2D;

export const renderTargetHexagon = ({
  ctx,
  displayScale,
  outline,
  color,
}: {
  ctx: CanvasRenderingContext2D;
  displayScale: number;
  outline: string;
  color: string;
}) => {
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

const formatIndicatorDistance = (meters: number) =>
  meters >= 1000 ? `${Math.round(meters / 1000)}km` : `${Math.round(meters)}m`;

export const renderIndicator = ({
  ctx,
  offset,
  radius,
  displayScale,
  ship,
  target,
}: {
  ctx: CanvasRenderingContext2D;
  offset: Vec.Value;
  radius: number;
  displayScale: number;
  ship: Vec.Value;
  target: { position: Vec.Value; radius: number; kind?: string };
}) => {
  const station = target.kind === 'station';
  const distance = Vec.distance(ship, target.position) - target.radius;

  if (station && distance > replication.markerUnload) return;

  const color = station ? colors.green[2] : colors.orange[2];
  const direction = Vec.normalize(offset);
  const edge = radius / displayScale - 8;

  ctx.save();
  ctx.scale(displayScale, displayScale);

  const text = formatIndicatorDistance(distance);

  ctx.font = `${mapLabelSize}px Gemetric`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  const inset =
    (Math.abs(direction.x) * ctx.measureText(text).width) / 2 +
    (Math.abs(direction.y) * mapLabelSize) / 2 +
    5;
  const label = Vec.scale(direction, edge - inset);

  ctx.strokeStyle = '#000';
  ctx.lineWidth = 3;
  ctx.strokeText(text, label.x, label.y);
  ctx.fillStyle = color;
  ctx.fillText(text, label.x, label.y);
  ctx.translate(direction.x * edge, direction.y * edge);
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
  ctx.restore();
};
