import type { ModuleSpec } from '../../../specs/modules/types';

export type TurretExampleSpec = Extract<
  ModuleSpec,
  { behavior: 'weapon' | 'beam' }
>;

export type TurretExamplePart = TurretExampleSpec['model'][number];
