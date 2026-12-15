import { missionState } from '../../../network/mission-actions';
import type { MissionOffer } from '../../../protocol/network';
import { escapeText } from '../element';
import { missionKey, missionTime, money } from './format';
import { MissionIcon } from './mission-icon';

export const difficultyColors = new Map([
  ['Easy', 'text-green'],
  ['Medium', 'text-orange'],
  ['Hard', 'dock-hard'],
]);

export const MissionList = ({
  selected,
  board = missionState,
}: {
  selected: string;
  board?: Pick<typeof missionState, 'offers' | 'active' | 'busy'>;
}) => {
  const { offers, active, busy } = board;
  const group = (missions: MissionOffer[], heading: string) => (
    <section>
      <div class="dock-mission-heading dock-mission-grid text-muted uppercase text-sm px-4">
        <h2>{heading}</h2>
        <span>Sector</span>
        <span>Difficulty</span>
        <span class="text-right">Reward</span>
      </div>
      <div class="dock-mission-rows">
        {missions
          .map((mission) => (
            <button
              commandfor="dock"
              command="--select"
              class="ui-button dock-row dock-mission-row dock-mission-grid px-4"
              value={missionKey(mission)}
              aria-pressed={selected === missionKey(mission)}
            >
              <span class="flex items-center gap-3">
                <MissionIcon mission={mission} />
                <span class="grid gap-1">
                  <span class="dock-row-text">{escapeText(mission.title)}</span>
                  <span class="dock-mission-description text-muted">
                    {mission.canComplete
                      ? 'Ready to complete'
                      : escapeText(mission.shortDescription)}
                  </span>
                </span>
              </span>
              <span class="grid gap-1">
                <span>{escapeText(mission.sector)}</span>
                <span class="text-xs text-muted">
                  {mission.jumps
                    ? `${mission.jumps} jump${mission.jumps === 1 ? '' : 's'}`
                    : 'Local'}
                </span>
              </span>
              <span class="grid gap-1">
                <span class={difficultyColors.get(mission.difficulty) || ''}>
                  {escapeText(mission.difficulty)}
                </span>
                {missions === active && mission.minutesLeft && (
                  <span class="text-xs text-muted">
                    {`${missionTime(mission.minutesLeft)} left`}
                  </span>
                )}
              </span>
              <span class="text-violet text-right">
                {money(mission.reward)}
              </span>
            </button>
          ))
          .join('')}
      </div>
    </section>
  );

  return (
    <>
      {active.length > 0 && group(active, 'Current missions')}
      {offers.length > 0 &&
        group(offers, active.length ? 'Available missions' : 'Mission')}
      {!offers.length && !busy && (
        <p class="text-muted mt-4">No missions available.</p>
      )}
    </>
  );
};
