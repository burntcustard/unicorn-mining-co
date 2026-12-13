import type { Module } from '../objects/modules/module';

export type ModuleDetails = { module: Module | typeof Module };

export const weaponNumber = (value: number) => String(Number(value.toFixed(2)));

export const moduleWeaponDps = (module: Module | typeof Module) => {
  const beam = module.behavior === 'beam';

  if (!beam && !module.projectile) return '';
  return weaponNumber(module.damage * (beam ? 30 : 1 / module.fireInterval));
};
