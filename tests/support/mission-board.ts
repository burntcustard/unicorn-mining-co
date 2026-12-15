import type {
  ClientMessage,
  MissionOffer,
} from '../../src/client/protocol/network';
import * as Vec from '../../src/client/utilities/vector';
import { missionKinds } from '../../src/specs/protocol';

export const mission: MissionOffer = {
  id: '35184372088833-survey',
  kind: 'survey',
  title: 'Survey Axius',
  faction: 'Unicorn Mining Co.',
  shortDescription: 'Scan the field.',
  description: 'Survey the asteroid field in Axius.',
  sector: 'Axius',
  jumps: 1,
  item: '',
  difficulty: 'Medium',
  progress: '',
  canComplete: false,
  reward: 3000,
};

export const missionCommands: ClientMessage[] = [
  { type: 'missions', command: 'LIST', missionId: '' },
  { type: 'missions', command: 'ACCEPT', missionId: mission.id },
  { type: 'missions', command: 'TRACK', missionId: mission.id },
  { type: 'missions', command: 'COMPLETE', missionId: mission.id },
  { type: 'missions', command: 'ABANDON', missionId: mission.id },
];

export const missionBoard = {
  type: 'missions' as const,
  offers: [
    {
      ...mission,
      minutesLeft: 240,
      description: [
        'Survey the asteroid field in Axius. Fly to the marker at the center of the field to start the survey.',
        'Use your searchlight to scan each marked asteroid. The assay office needs a reading from every one.',
        'Return to the issuing station with the results before the survey window closes.',
      ].join('\n\n'),
    },
  ],
  active: missionKinds.map((kind, i) => ({
    ...mission,
    kind,
    id: `${kind}-2`,
    jumps: i,
    item: kind === 'fetch' ? 'gold' : '',
    progress: i ? 'In transit' : 'Ready to complete',
    canComplete: !i,
    ...(i && { waypoint: Vec.create(-1024.5, 128.25) }),
    ...(kind === 'delivery' && {
      item: 'diamond',
      cargoSlots: 1,
      targets: [45],
      minutesLeft: 105,
    }),
    ...(kind === 'survey' && { targets: [2 ** 46, 2 ** 46 + 13] }),
    ...(kind === 'clear' && { targets: [42, -321, Number.MAX_SAFE_INTEGER] }),
    ...(kind === 'escort' && {
      item: 'finch',
      escortRadius: 500,
      escortPilot: 'Nia Marsh',
      targets: [71],
    }),
    ...(kind === 'ambush' && {
      item: 'kestrel',
      route: [Vec.create(-512, 592), Vec.create(123, 0), Vec.create(0, -313)],
    }),
  })),
  error: 'Already accepted this mission.',
};
