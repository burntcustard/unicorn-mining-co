import type { GameObject } from '../../../objects/game-object';
import { formatMetric } from './metric';
import { MeasurementRow } from './measurement-row';
import { EntityReadout } from './entity-readout';

type SimulationReadoutProps = {
  role: string;
  object?: GameObject;
  distance?: number;
  showDistance: boolean;
  parent?: GameObject;
};

export const SimulationReadout = ({
  role,
  object,
  distance,
  showDistance,
  parent,
}: SimulationReadoutProps) => {
  if (!object) {
    return (
      <div class={`telemetry-${role.toLowerCase()}`}>{role}: unavailable</div>
    );
  }

  const { velocity, spin } = object;
  const details = (
    <>
      <div>
        Native velocity {formatMetric(velocity.x)}/{formatMetric(velocity.y)}{' '}
        m/s
      </div>
      <div>Native spin {formatMetric(spin)} rad/s</div>
      {showDistance && (
        <MeasurementRow distance={distance} radius={object.radius} />
      )}
      {parent && (
        <>
          <div>Carrier #{parent.id}</div>
          <div>localMovementRate {formatMetric(object.localMovementRate)}</div>
        </>
      )}
    </>
  );

  return (
    <EntityReadout role={role} id={object.id} pose={object} details={details} />
  );
};
