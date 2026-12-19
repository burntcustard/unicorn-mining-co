import { type GameObject } from '../objects/game-object';
import { colors } from '../../specs/colors';

const portalRingColors = [
  colors.red[2],
  colors.orange[2],
  colors.yellow[2],
  colors.green[2],
  colors.cyan[2],
  colors.violet[2],
];

const rockOutline = [1, 0.81, 0.95, 0.92, 0.83, 1, 0.79, 0.98, 0.86];

/**
 * Draw the same landmark symbol at map and target-panel sizes.
 */
export const renderLandmarkIcon = ({
  ctx,
  object,
  radius,
  outline,
  showUnknownWormhole,
}: {
  ctx: CanvasRenderingContext2D;
  object: { kind?: GameObject['kind']; definitionId?: string };
  radius: number;
  outline?: { color: string; width: number };
  showUnknownWormhole?: boolean;
}) => {
  const { kind, definitionId } = object;

  if (kind !== 'station' && kind !== 'jumpGate' && kind !== 'wormhole') {
    return false;
  }

  const rock = definitionId === 'rock-haven';
  const meridian = kind === 'station' && definitionId?.startsWith('meridian-');
  let sides = definitionId === 'corral-6' ? 6 : 5;

  if (kind === 'jumpGate') {
    sides = 8;
  } else if (rock) {
    sides = rockOutline.length;
  } else if (meridian) {
    sides = Math.min(12, Number(definitionId.slice(9)));
  }

  const ringRadius = radius * (kind === 'jumpGate' ? 0.45 : 0.75);

  const ring = (color: string, start: number, end: number) => {
    ctx.beginPath();
    ctx.strokeStyle = color;
    ctx.arc(0, 0, ringRadius, start, end);
    ctx.stroke();
  };

  const draw = (edge?: string) => {
    if (kind !== 'wormhole') {
      ctx.strokeStyle = edge || (kind === 'station' ? colors.green[2] : '#fff');
      ctx.beginPath();

      for (let i = 0; i < sides; i++) {
        const angle = (i * Math.PI * 2) / sides - Math.PI / 2;

        const reach = radius * (rock ? rockOutline[i] : 1);

        ctx.lineTo(Math.cos(angle) * reach, Math.sin(angle) * reach);
      }

      ctx.closePath();
      ctx.stroke();

      if (meridian) {
        ctx.beginPath();
        ctx.arc(0, 0, radius * 0.35, 0, Math.PI * 2);
        ctx.stroke();
      }
    }

    if (kind === 'station') return;

    if (edge) {
      ring(edge, 0, Math.PI * 2);
    } else {
      portalRingColors.forEach((color, index) =>
        ring(color, (index * Math.PI) / 3, ((index + 1) * Math.PI) / 3),
      );
    }
  };

  if (outline) {
    const width = ctx.lineWidth;

    ctx.lineWidth = outline.width;
    draw(outline.color);
    ctx.lineWidth = width;
  }

  draw();

  if (kind === 'wormhole' && showUnknownWormhole) {
    ctx.font = `${radius}px Gemetric`;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'alphabetic';
    ctx.fillStyle = colors.white[2];
    const bounds = ctx.measureText('?');

    ctx.fillText(
      '?',
      (bounds.actualBoundingBoxLeft - bounds.actualBoundingBoxRight) / 2,
      (bounds.actualBoundingBoxAscent - bounds.actualBoundingBoxDescent) / 2,
    );
  }

  return true;
};
