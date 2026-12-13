import type { Pose } from '../../../types';
import { formatMetric } from './metric';

type EntityReadoutProps = {
  role: string;
  id: number;
  pose: Pose;
  details: string;
};

export const EntityReadout = ({
  role,
  id,
  pose,
  details,
}: EntityReadoutProps) => (
  <div class={`telemetry-${role.toLowerCase()}`}>
    <div>
      {role} #{id}
    </div>
    <div>
      Pos {formatMetric(pose.position.x)}/{formatMetric(pose.position.y)}
    </div>
    <div>Rotation {formatMetric(pose.rotation)} rad</div>
    {details}
  </div>
);
