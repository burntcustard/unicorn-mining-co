import { Stat } from './stat';
import {
  moduleWeaponDps,
  weaponNumber,
  type ModuleDetails,
} from '../../module-stats';

export const WeaponStats = ({ module }: ModuleDetails) => {
  const beam = module.behavior === 'beam';

  if (!beam && !module.projectile) return '';
  const aoe = module.projectile?.explosion?.radius || 0;

  return (
    <div class="flex items-center gap-12">
      {beam ? (
        <Stat
          label={<abbr title="Damage per second">DPS</abbr>}
          value={moduleWeaponDps(module)}
        />
      ) : (
        <Stat label="Damage" value={weaponNumber(module.damage)} />
      )}
      <Stat
        label={<abbr title="Rate of Fire">ROF</abbr>}
        value={beam ? '∞' : `${weaponNumber(1 / module.fireInterval)}/s`}
      />
      {aoe > 0 && (
        <Stat
          label={<abbr title="Area of Effect">AOE</abbr>}
          value={`${aoe} m`}
        />
      )}
    </div>
  );
};
