import { MeasurementRow } from './measurement-row';

export const ClosestObject = ({
  id,
  radius,
  distance,
}: {
  id: number;
  radius: number;
  distance: number;
}) => (
  <div class="telemetry-closest">
    <div>Closest object #{id}</div>
    <MeasurementRow distance={distance} radius={radius} />
  </div>
);
