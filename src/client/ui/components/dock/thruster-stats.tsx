import { Stat } from './stat';
import { StatRow } from './stat-row';
import type { ModuleDetails } from '../../module-stats';
import { flight } from '../../../../specs/control-ship';

export const ThrusterStats = ({
  module,
  turnRate,
}: ModuleDetails & { turnRate?: number }) => {
  if (!module.forwardThrust) return '';
  const turning = turnRate !== undefined;

  return (
    <>
      <div class="flex items-center gap-6 mt-6">
        <Stat
          label="Max speed"
          title="Full-power max speed if every thruster mount has this thruster"
          value={`${module.forwardThrust * flight.speedPerThrust} m/s`}
        />
        <Stat
          label={turning ? 'Turn rate' : 'Turn thrust'}
          title={
            turning
              ? 'Full-power turn rate on the current ship if every thruster mount has this thruster'
              : 'Turning strength; actual turn rate depends on the ship'
          }
          value={
            turning
              ? `${((((turnRate * module.rotationalThrust) / flight.spinDivisor) * 180) / Math.PI).toFixed(0)} °/s`
              : String(module.rotationalThrust)
          }
        />
      </div>
      <StatRow
        label="Power use"
        value={`${(module.powerActivated ?? module.power ?? 0).toFixed(1)} MW`}
        title="Power used by this thruster"
      />
      <StatRow
        label="Fuel usage"
        value={`${(module.fuelUsage * 60).toFixed(1)} L/min`}
        title="Fuel used at full forward thrust"
      />
    </>
  );
};
