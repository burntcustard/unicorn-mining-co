import type { StationSpec } from './types';
import { corral5 } from './corral-5';
import { corral6 } from './corral-6';
import { rockHaven } from './rock-haven';
import { meridian6, meridian8, meridian10, meridian12 } from './meridian';

export { corral5, corral6 };
// Keep wire IDs as values so the production property mangler leaves them intact.
const stations = [
  ['corral-5', corral5],
  ['corral-6', corral6],
  ['rock-haven', rockHaven],
  ['meridian-6', meridian6],
  ['meridian-8', meridian8],
  ['meridian-10', meridian10],
  ['meridian-12', meridian12],
] as const;

export type StationId = (typeof stations)[number][0];

export const stationSpecsById = new Map<StationId, StationSpec>(stations);
export const stationSpecs = Object.fromEntries(stationSpecsById);
