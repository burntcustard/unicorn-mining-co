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
          label="DPS"
          value={moduleWeaponDps(module)}
          title="Direct-hit damage per second while firing continuously"
        />
      ) : (
        <Stat
          label="Damage"
          value={weaponNumber(module.damage)}
          title="Direct-hit damage per shot"
        />
      )}
      <Stat
        label="ROF"
        value={beam ? '∞' : `${weaponNumber(1 / module.fireInterval)}/s`}
        title="Fully powered rate of fire"
      />
      {aoe > 0 && (
        <Stat label="AOE" value={`${aoe} m`} title="Explosion radius" />
      )}
    </div>
  );
};
