import assert from 'node:assert/strict';
import { Autogun, Laser } from '../../src/client/objects/modules';
import { WeaponStats } from '../../src/client/ui/components/dock/weapon-stats';
import { moduleWeaponDps } from '../../src/client/ui/module-stats';
import { exampleWeapon } from '../../src/specs/modules/offense/example-weapon';

const displayed = (markup: string, label: string) =>
  markup.match(
    new RegExp(
      `${label}(?:</abbr>)?</span><span class="text-color text-lg">([^<]+)`,
    ),
  )?.[1];

const blast = { radius: 18, impulse: 0 };

const weapon = new Autogun({
  damage: 7.123,
  fireInterval: 3,
  projectile: { ...exampleWeapon.projectile, explosion: blast },
});

const details = WeaponStats({ module: weapon });

assert.equal(displayed(details, 'Damage'), '7.12');
assert.equal(displayed(details, 'DPS'), undefined);
assert.equal(moduleWeaponDps(weapon), '2.37');
assert.equal(displayed(details, 'ROF'), '0.33/s');
assert.equal(displayed(details, 'AOE'), '18 m');

const beam = new Laser({ damage: 0.15 });
const beamDetails = WeaponStats({ module: beam });

assert.equal(displayed(beamDetails, 'Damage'), undefined);
assert.equal(displayed(beamDetails, 'DPS'), '4.5');
assert.equal(displayed(beamDetails, 'ROF'), '∞');
assert.equal(displayed(beamDetails, 'AOE'), undefined);
assert.equal(moduleWeaponDps(beam), '4.5');
