import { withAlpha } from '../utilities/color';
import { createPolygon } from '../utilities/polygon';
import * as Vec from '../utilities/vector';

export const cornerHexagonPath = ({
  center,
  reach,
  cornerLength,
}: {
  center: Vec.Value;
  reach: number;
  cornerLength: number;
}) => {
  const path = new Path2D();
  const fraction = cornerLength / reach;

  const points = createPolygon({ pointCount: 6, radius: reach }).map(([x, y]) =>
    Vec.create(center.x + x, center.y + y),
  );

  points.forEach((point, index) => {
    const start = Vec.addScaled(
      point,
      Vec.subtract(points[(index + 5) % 6], point),
      fraction,
    );
    const end = Vec.addScaled(
      point,
      Vec.subtract(points[(index + 1) % 6], point),
      fraction,
    );

    path.moveTo(start.x, start.y);
    path.lineTo(point.x, point.y);
    path.lineTo(end.x, end.y);
  });

  return path;
};

export interface PathOutlineOptions {
  ctx: CanvasRenderingContext2D;
  path: Path2D;
  radius?: number;
  strokeStyle?: string;
}

export const pathOutline = ({
  ctx,
  path,
  radius = 1,
  strokeStyle = withAlpha({ color: '#000', alpha: 0.5 }),
}: PathOutlineOptions) => {
  ctx.save();
  ctx.strokeStyle = strokeStyle;
  // A wider round stroke covers the same small halo as translated copies,
  // without sending sixteen overlapping contours through the canvas stroker.
  ctx.lineWidth += radius * 2;
  ctx.lineJoin = ctx.lineCap = 'round';
  ctx.stroke(path);
  ctx.restore();
};
