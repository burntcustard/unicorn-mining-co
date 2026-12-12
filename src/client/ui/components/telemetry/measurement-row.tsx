import { formatMetric } from './metric';

export const MeasurementRow = ({
  radius,
  distance,
}: {
  radius: number;
  distance?: number;
}) => (
  <>
    <div>
      Distance{' '}
      {distance === undefined ? 'unavailable' : `${formatMetric(distance)} m`}
    </div>
    <div>Radius {formatMetric(radius)} m</div>
  </>
);
