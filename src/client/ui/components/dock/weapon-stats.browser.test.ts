import { expect, test } from 'vitest';
import { Autogun, Laser } from '../../../objects/modules';
import { exampleWeapon } from '../../../../specs/modules/offense/example-weapon';
import { moduleWeaponDps } from '../../module-stats';
import { WeaponStats } from './weapon-stats';

test('projectiles show damage and blast radius, beams show continuous DPS', () => {
  const gun = new Autogun({
    damage: 7.123,
    fireInterval: 3,
    projectile: {
      ...exampleWeapon.projectile,
      explosion: { radius: 18, impulse: 0 },
    },
  });

  const beam = new Laser({ damage: 0.15 });
  const stats = document.createElement('div');
  const values = () =>
    Array.from(stats.querySelectorAll('span'), (span) => span.textContent);

  stats.innerHTML = WeaponStats({ module: gun });
  expect(values()).toEqual(['Damage', '7.12', 'ROF', '0.33/s', 'AOE', '18 m']);
  expect(moduleWeaponDps(gun)).toBe('2.37');
  stats.innerHTML = WeaponStats({ module: beam });
  expect(values()).toEqual(['DPS', '4.5', 'ROF', '∞']);
  expect(moduleWeaponDps(beam)).toBe('4.5');
});
