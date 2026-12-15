import { player } from '../../../player';
import { missionState } from '../../../network/mission-actions';
import type { MissionAction, MissionOffer } from '../../../protocol/network';
import { escapeText } from '../element';
import { missionTime, money } from './format';

export const MissionPanel = ({
  mission,
  preview,
}: {
  mission?: MissionOffer;
  preview?: 'offer' | 'accepted';
}) => {
  const { ship, ships } = player;
  const freeSlots = preview
    ? undefined
    : Math.max(0, ship.cargoSpace - ship.cargoContents.length);
  const { active, busy, error } = missionState;
  const current = preview ? preview === 'accepted' : active.includes(mission);
  const needsShip = !preview && !current && !ships.length;
  const slots = mission?.cargoSlots ?? 0;
  const needsSpace = !current && freeSlots !== undefined && slots > freeSlots;
  const status =
    (!preview && error) ||
    (needsShip ? 'You need a ship to accept a mission.' : mission?.progress);
  const action = (command: MissionAction['command'], label: string) => (
    <button
      commandfor="dock"
      command={`--${command.toLowerCase()}`}
      value={command}
      class="ui-button"
      disabled={!!preview || busy || needsShip || needsSpace}
    >
      {label}
    </button>
  );

  return (
    <>
      {status && (
        <p class="ui-status mt-4" role="status">
          {escapeText(status)}
        </p>
      )}
      {mission && (
        <div class="grid gap-3 mt-6" data-action-group>
          {!current && slots > 0 && !needsShip && (
            <div class="flex justify-between items-center text-sm uppercase">
              <span>Cargo slots</span>
              <span class={needsSpace ? 'text-orange' : ''}>
                {preview
                  ? `${slots} required`
                  : `${slots} required, ${freeSlots} free`}
              </span>
            </div>
          )}
          {mission.minutesLeft && (
            <div class="flex justify-between items-center text-sm uppercase">
              <span>{current ? 'Time remaining' : 'Time limit'}</span>
              <span>{missionTime(mission.minutesLeft)}</span>
            </div>
          )}
          <div class="flex justify-between items-center uppercase">
            <span class="text-sm">Reward</span>
            <span class="text-violet">{money(mission.reward)}</span>
          </div>
          {current && !preview && (
            <>
              {mission.canComplete && action('COMPLETE', 'Complete mission')}
              {mission !== active[0] && action('TRACK', 'Track mission')}
              {action('ABANDON', 'Cancel mission')}
            </>
          )}
          {!current && action('ACCEPT', 'Accept mission')}
        </div>
      )}
    </>
  );
};
