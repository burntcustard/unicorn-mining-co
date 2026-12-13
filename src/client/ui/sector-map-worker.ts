import { fitSectorMap } from './sector-map-layout';
import * as Vec from '../utilities/vector';

type Pair = [number, number];
export type SectorLabelMetrics = [
  width: number,
  bounds: [left: number, top: number, right: number, bottom: number],
];

// Vite bundles the worker separately from the client's property mangling.
export type SectorMapRequest = [
  geometryKey: string,
  points: Pair[],
  cells: Pair[],
  gates: Pair[],
  wormholes: Pair[],
  enabledCount: number,
  viewport: Pair,
  markers: [radius: number, selectionExtent: number, linkWidth: number],
  measurements: SectorLabelMetrics[],
  expandedPoints: Pair[],
];

export type SectorMapResult = [points: Pair[], labels: Pair[]];

let cachedGeometry:
  | {
      key: string;
      geometry: ReturnType<typeof fitSectorMap>['geometry'];
    }
  | undefined;

onmessage = ({
  data: [
    key,
    points,
    cells,
    gates,
    wormholes,
    enabledCount,
    [width, height],
    [radius, selectionExtent, linkWidth],
    measurements,
    expandedPoints,
  ],
}: MessageEvent<SectorMapRequest>) => {
  const options = {
    points: points.map(([x, y]) => Vec.create(x, y)),
    cells,
    gates,
    wormholes,
    enabledCount,
    width,
    height,
    radius,
    selectionExtent,
    linkWidth,
    measureLabel: (index: number) => measurements[index][0],
    labelBounds: (index: number) => measurements[index][1],
  };

  const fit = fitSectorMap(
    options,
    cachedGeometry?.key === key ? cachedGeometry.geometry : undefined,
    expandedPoints.map(([x, y]) => Vec.create(x, y)),
  );

  cachedGeometry = { key, geometry: fit.geometry };

  const labels: Pair[] = [];

  for (const { index, position } of fit.labels) {
    labels[index] = [position.x, position.y];
  }

  postMessage([
    fit.points.map(({ x, y }) => [x, y]),
    labels,
  ] satisfies SectorMapResult);
};
