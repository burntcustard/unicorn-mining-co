import {
  AutogunTurret,
  LaserTurret,
  PlasmaAcceleratorTurret,
} from '../../client/objects/modules';
import type { Module } from '../../client/objects/modules/module';
import { moduleSpecForSimulation } from '../../specs/modules/simulation';
import { autogunExamples } from './turret-specs/autogun';
import { laserExamples } from './turret-specs/laser';
import { plasmaExamples } from './turret-specs/plasma';
import type { TurretExampleSpec } from './turret-specs/types';

const exampleOptions = (
  Type: typeof Module,
  examples: { id: string; spec: TurretExampleSpec }[],
) =>
  examples.map(({ id, spec }) => {
    const runtime = moduleSpecForSimulation(spec);
    const model = Type.createModel(runtime);

    return {
      type: id,
      name: spec.name,
      Type,
      create: () => new Type({ ...runtime, model }),
    };
  });

export const turretExamples = [
  ...exampleOptions(AutogunTurret, autogunExamples),
  ...exampleOptions(PlasmaAcceleratorTurret, plasmaExamples),
  ...exampleOptions(LaserTurret, laserExamples),
];
