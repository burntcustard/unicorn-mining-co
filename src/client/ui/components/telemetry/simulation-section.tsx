import { simulationStep } from '../../../../specs/simulation';

type SimulationSectionProps = {
  tick: number;
  age?: number;
  rows: string;
};

export const SimulationSection = ({
  tick,
  age,
  rows,
}: SimulationSectionProps) => (
  <div class="telemetry-simulation grid gap-2">
    <strong>Simulation</strong>
    <div class="telemetry-clock">
      <div>Simulation tick {tick}</div>
      <div>Simulation time {Math.round(tick * simulationStep)} s</div>
      <div>
        Snapshot age{' '}
        {age === undefined ? 'unavailable' : `${Math.round(age)} ms`}
      </div>
    </div>
    {rows}
  </div>
);
