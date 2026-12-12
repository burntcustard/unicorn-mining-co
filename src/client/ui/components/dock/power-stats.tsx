import { Stat } from './stat';
import { StatRow } from './stat-row';
import { weaponNumber, type ModuleDetails } from '../../module-stats';

export const PowerStats = ({ module }: ModuleDetails) => {
  if (module.forwardThrust) return '';

  if (module.powerGenerated) {
    return (
      <div class="flex items-center gap-12 mt-6">
        <Stat
          label="Generation"
          value={`${module.powerGenerated.toFixed(1)} MW`}
        />
        <Stat label="Storage" value={`${module.powerCapacity ?? 0} MJ`} />
      </div>
    );
  }

  const { booster, powerActivated = 0, powerCharging } = module;
  const power = (value: number) => `${value.toFixed(1)} MW`;

  return (
    <>
      {booster && (
        <StatRow
          label="Thrust boost"
          value={`+${weaponNumber((booster.multiplier - 1) * 100)}%`}
        />
      )}
      <StatRow label="Idle power" value={power(module.power ?? 0)} />
      {powerCharging !== powerActivated && (
        <StatRow label="Active power" value={power(powerActivated)} />
      )}
      {module.powerFiring && (
        <StatRow label="Firing power" value={power(module.powerFiring)} />
      )}
      {powerCharging !== undefined && (
        <StatRow
          label={
            booster || module.rechargeDuration
              ? 'Recharge power'
              : 'Charging power'
          }
          value={power(powerCharging)}
        />
      )}
    </>
  );
};
