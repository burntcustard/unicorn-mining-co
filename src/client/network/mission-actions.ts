import type { MissionAction, MissionOffer } from '../protocol/network';

const emptyMissions = () => ({
  busy: false,
  listed: false,
  error: '',
  offers: [] as MissionOffer[],
  // The server puts the tracked mission first.
  active: [] as MissionOffer[],
});

export const missionState = emptyMissions();

// Only this pilot's assigned item IDs are reserved, including courier diamonds.
export const deliveryFor = (id: number) =>
  missionState.active.find(
    (mission) => mission.kind === 'delivery' && mission.targets?.includes(id),
  );

export const resetMissions = () => {
  Object.assign(missionState, emptyMissions());
};

let dispatch: (action: MissionAction) => void = () => {
  missionState.busy = false;
  missionState.error = 'Connect to the server to use the mission board.';
};

export const setMissionActionDispatcher = (next: typeof dispatch) => {
  dispatch = next;
};

export const applyMissionAction = (
  command: MissionAction['command'],
  missionId = '',
) => {
  if (missionState.busy) return;
  missionState.busy = true;
  missionState.error = '';

  if (command === 'LIST') {
    missionState.listed = true;
    missionState.offers = [];
  }

  dispatch({ command, missionId });
};
