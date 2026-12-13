import type { Pose } from '../../../types';
import { EntityReadout } from './entity-readout';
import { formatMetric } from './metric';

type RenderedPoseProps = {
  role: string;
  id: number;
  pose: Pose;
  x: number;
  y: number;
};

export const RenderedPose = ({ role, id, pose, x, y }: RenderedPoseProps) => (
  <EntityReadout
    role={role}
    id={id}
    pose={pose}
    details={
      <div>
        Screen pos {formatMetric(x)}/{formatMetric(y)} px
      </div>
    }
  />
);
