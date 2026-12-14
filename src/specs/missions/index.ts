import { bounty } from './bounty';
import { clearance } from './clearance';
import { dispatch } from './dispatch';
import { requisition } from './requisition';
import { survey } from './survey';
import type { MissionSpec } from './types';

export const missionSpecs: MissionSpec[] = [
  requisition,
  bounty,
  dispatch,
  survey,
  clearance,
];
