import { ambush } from './ambush';
import { bounty } from './bounty';
import { clearance } from './clearance';
import { dispatch } from './dispatch';
import { escort } from './escort';
import { requisition } from './requisition';
import { survey } from './survey';
import type { MissionSpec } from './types';

export const missionSpecs: MissionSpec[] = [
  requisition,
  bounty,
  dispatch,
  survey,
  clearance,
  escort,
  ambush,
];
