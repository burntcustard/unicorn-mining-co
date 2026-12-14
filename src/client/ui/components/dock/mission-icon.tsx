import type { MissionOffer } from '../../../protocol/network';
import { bounty } from '../../../../specs/missions/bounty';

const bountyShips = new Map([
  ['Easy', bounty.ships.easy],
  ['Medium', bounty.ships.medium],
  ['Hard', bounty.ships.hard],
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
      aria-hidden="true"
    />
  );
};
