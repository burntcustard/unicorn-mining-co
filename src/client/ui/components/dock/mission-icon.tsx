import type { MissionOffer } from '../../../protocol/network';
import { bounty } from '../../../../specs/missions/bounty';

const bountyShips = new Map([
  ['Easy', bounty.difficulties.easy.ship],
  ['Medium', bounty.difficulties.medium.ship],
  ['Hard', bounty.difficulties.hard.ship],
]);

export const MissionIcon = ({ mission }: { mission: MissionOffer }) => {
  const icon =
    mission.kind === 'bounty'
      ? bountyShips.get(mission.difficulty)
      : mission.item || mission.kind;

  return (
    <canvas
      class="block flex-none"
      data-mission-icon={encodeURIComponent(icon)}
      data-mission-kind={mission.kind}
      aria-hidden="true"
    />
  );
};
