import { colors } from '../../specs/colors';
import type { GalacticMap } from '../protocol/network';
import { withAlpha } from '../utilities/color';
import { sinCos } from '../utilities/sin-cos';
import * as Vec from '../utilities/vector';
import { rotateInto } from '../utilities/vector-math';
import { cornerHexagonPath } from './path-outline';
import type { Route } from './sector-map-route';
import type {
  SectorLabelMetrics,
  SectorMapRequest,
  SectorMapResult,
} from './sector-map-worker';
import { projectSectorPositions } from './sector-positions';

const labelFont = '600 20px system-ui, sans-serif';
const radius = 7;
export const ringRadius = radius + 3.5;
const ringWidth = 2;
const selectionExtent = ringRadius + ringWidth / 2;
const linkWidth = 3;
const linkGap = 3;
export const plotWidth = 1784;
export const plotHeight = 848;
const glowColor = (color: string) => withAlpha({ color, alpha: 0.2 });
const labelOutline = withAlpha({ color: colors.black[0], alpha: 0.5 });

export type MapPlot = {
  map: GalacticMap;
  measurements: SectorLabelMetrics[];
  result: SectorMapResult;
  request: (wormholes: GalacticMap['wormholeLinks']) => SectorMapRequest;
};

type NavigationPaint = {
  currentSector: number;
  hoveredSector: number;
  waypoint: number;
  waypointRoute: Route;
  route: Route;
};

const fitPointsToPlot = (
  coordinates: Vec.Value[],
  padding: number,
  stretch = false,
) => {
  const xs = coordinates.map(({ x }) => x);
  const ys = coordinates.map(({ y }) => y);
  const left = Math.min(...xs);
  const top = Math.min(...ys);
  const spanX = Math.max(...xs) - left;
  const spanY = Math.max(...ys) - top;
  const fitX = (plotWidth - padding * 2) / Math.max(spanX, 1);
  const fitY = (plotHeight - padding * 2) / Math.max(spanY, 1);
  const scale = Math.min(fitX, fitY);
  const scaleX = stretch ? fitX : Math.min(fitX, scale * 1.15);
  const scaleY = stretch ? fitY : scale;

  return coordinates.map(({ x, y }): [number, number] => [
    plotWidth / 2 + (x - left - spanX / 2) * scaleX,
    plotHeight / 2 + (y - top - spanY / 2) * scaleY,
  ]);
};

export const preparePlot = ({
  ctx,
  map,
  worldSeed,
}: {
  ctx: CanvasRenderingContext2D;
  map: GalacticMap;
  worldSeed: number;
}): MapPlot => {
  const { sectors, links, enabledCount } = map;
  const cells = sectors.map(({ id, cell }): [string, [number, number]] => [
    id,
    cell,
  ]);

  const positions = projectSectorPositions({
    worldSeed,
    cells,
    links: links.map(([from, to]) => [sectors[from].id, sectors[to].id]),
  });

  const rotate = (degrees: number) => {
    const rotation = sinCos({ sin: 0, cos: 1 }, (degrees * Math.PI) / 180);

    return sectors.map(({ id }) =>
      rotateInto(Vec.create(), rotation, positions.get(id)!),
    );
  };

  // Rotate the full lattice together to keep links off the screen axes.
  const points = fitPointsToPlot(rotate(3), Math.ceil(selectionExtent));
  // A second projection uses both axes of the plot when the diagonal band is crowded.
  const expandedPoints = fitPointsToPlot(
    rotate(-6).map(({ x, y }) => Vec.create(x, y + x * 0.16)),
    32,
    true,
  );

  ctx.font = labelFont;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';

  const measurements = sectors.map(({ name }): SectorLabelMetrics => {
    const text = ctx.measureText(name);

    return [
      text.width,
      [
        -text.actualBoundingBoxLeft,
        -text.actualBoundingBoxAscent,
        text.actualBoundingBoxRight,
        text.actualBoundingBoxDescent,
      ],
    ];
  });

  const key = JSON.stringify([worldSeed, enabledCount, sectors, links]);
  const grid = cells.map(([, cell]) => cell);

  return {
    map,
    measurements,
    result: [points, []],
    request: (wormholes) => [
      key,
      points,
      grid,
      links,
      wormholes,
      enabledCount,
      [plotWidth, plotHeight],
      [radius, selectionExtent, linkWidth],
      measurements,
      expandedPoints,
    ],
  };
};

export const createPlotPainter = (
  ctx: CanvasRenderingContext2D,
  { map, result: [points, labels] }: MapPlot,
  linkColor: string,
  ratio: number,
  {
    currentSector,
    hoveredSector,
    waypoint,
    waypointRoute,
    route,
  }: NavigationPaint,
) => {
  const mutedColor = colors.gray[2];
  const brightColor = colors.white[2];
  const waypointColor = colors.orange[2];
  const waypointLinks = new Set(waypointRoute.map(([link]) => link));
  const waypointSectors = new Set(waypointRoute.map(([, sector]) => sector));
  const linkSteps = new Map(route.map(([link], i) => [link, i + 1]));
  const sectorSteps = new Map(route.map(([, sector], i) => [sector, i + 1]));

  waypointSectors.add(waypoint);

  const path =
    points[waypoint] &&
    cornerHexagonPath({
      center: Vec.create(...points[waypoint]),
      reach: ringRadius,
      cornerLength: Math.sqrt(radius),
    });

  const linkInset = (sector: number) =>
    (sector === currentSector || sector === waypoint
      ? selectionExtent
      : radius) +
    linkGap +
    linkWidth / 2;

  const links = [...map.links, ...map.wormholeLinks].map(([from, to]) => {
    const [x, y] = points[from];
    const dx = points[to][0] - x;
    const dy = points[to][1] - y;
    const length = Math.hypot(dx, dy);
    const inset = linkInset(from);
    const span = length - inset - linkInset(to);

    const along = (fraction: number): [number, number] => {
      const t = (inset + span * fraction) / (length || 1);

      return [x + dx * t, y + dy * t];
    };

    return { from, span, along, start: along(0), end: along(1) };
  });

  const strokeLink = (
    start: [number, number],
    end: [number, number],
    color: string,
    glowing: boolean,
  ) => {
    ctx.strokeStyle = color;
    ctx.shadowColor = glowing ? glowColor(color) : 'transparent';
    ctx.beginPath();
    ctx.moveTo(...start);
    ctx.lineTo(...end);
    ctx.stroke();
  };

  return (progress: number) => {
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, plotWidth, plotHeight);
    ctx.lineWidth = linkWidth;
    ctx.lineCap = 'round';
    ctx.shadowBlur = 8 * ratio;

    const wholeJumps = Math.floor(progress);
    const [activeLink, nextSector] = route[wholeJumps] ?? [];
    const fraction = progress - wholeJumps;
    const isGlowing = (index: number) =>
      (sectorSteps.get(index) ?? Infinity) <= progress ||
      (!route.length && index === hoveredSector);

    links.forEach(({ from, span, along, start, end }, index) => {
      const highlighted = (linkSteps.get(index) ?? Infinity) <= progress;
      const isWaypoint = waypointLinks.has(index);
      const dashed = index >= map.links.length;
      const activeColor = isWaypoint ? waypointColor : brightColor;
      const color = isWaypoint || highlighted ? activeColor : linkColor;

      if (index === map.links.length) {
        ctx.setLineDash([linkWidth * 1.6, linkWidth * 1.7]);
      }

      if (span <= 0) return;
      strokeLink(start, end, color, highlighted);

      if (index !== activeLink || fraction <= 0) return;

      const reverse = nextSector === from;
      const head = along(reverse ? 1 - fraction : fraction);

      // Keep a reversed wormhole's dashes aligned with the underlying stroke.
      if (reverse && dashed) ctx.lineDashOffset = span * (1 - fraction);

      strokeLink(
        reverse ? head : start,
        reverse ? end : head,
        activeColor,
        true,
      );
      ctx.lineDashOffset = 0;
    });

    ctx.setLineDash([]);

    points.forEach(([x, y], i) => {
      const current = i === currentSector;
      const glowing = isGlowing(i);
      let color: string = glowing ? brightColor : mutedColor;

      if (current) {
        color = colors.violet[glowing ? 2 : 1];
      } else if (waypointSectors.has(i)) {
        color = waypointColor;
      }

      ctx.fillStyle = color;
      ctx.shadowColor = glowing ? glowColor(color) : 'transparent';
      ctx.beginPath();
      ctx.arc(x, y, radius, 0, 2 * Math.PI);
      ctx.fill();

      if (current) {
        ctx.beginPath();
        ctx.arc(x, y, ringRadius, 0, 2 * Math.PI);
        ctx.lineWidth = ringWidth;
        ctx.strokeStyle = ctx.fillStyle;
        ctx.stroke();
      }
    });

    if (path) {
      ctx.shadowColor = isGlowing(waypoint)
        ? glowColor(waypointColor)
        : 'transparent';
      ctx.strokeStyle = waypointColor;
      ctx.lineWidth = ringWidth;
      ctx.lineJoin = 'bevel';
      ctx.stroke(path);
    }

    ctx.shadowColor = 'transparent';
    ctx.font = labelFont;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.lineJoin = 'round';
    ctx.lineWidth = 2;
    ctx.strokeStyle = labelOutline;

    labels.forEach(([x, y], index) => {
      const { name } = map.sectors[index];
      const glowing = isGlowing(index);

      ctx.shadowColor = 'transparent';
      ctx.strokeText(name, x, y);
      ctx.fillStyle =
        index === currentSector || glowing || waypointSectors.has(index)
          ? brightColor
          : mutedColor;
      ctx.shadowColor = glowing ? glowColor(brightColor) : 'transparent';
      ctx.fillText(name, x, y);
    });
  };
};
