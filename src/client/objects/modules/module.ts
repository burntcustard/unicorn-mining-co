import { moduleSpecForSimulation } from '../../../specs/modules/simulation';
import { withAlpha } from '../../utilities/color';
import { game } from '../../game';
import { drawSegment } from '../../utilities/drawing';
import { createPath } from '../../utilities/drawing-path';
import { GameObject } from '../game-object';
import {
  moduleSpecList,
  moduleIds,
  type ModuleId,
} from '../../../specs/modules';
import type { ModuleCategory } from '../../../specs/modules/categories';
import { type ModuleSpec } from '../../../specs/modules/types';
import { colors } from '../../../specs/colors';
import * as Vec from '../../utilities/vector';

import { type Craft } from '../craft';
import { type Pose, type Segment, type ShapeOutline } from '../../types';

export interface ModuleRenderOptions {
  segment: Segment;
  points?: ShapeOutline;
  draw?: () => void;
  craft?: Craft;
  scenery?: GameObject[];
  pose?: Pose;
  markingsRotation?: number;
}

export class Module extends GameObject {
  aimRotation = 0;
  declare aimLimit?: number;
  static [key: string]: any;
  static definitionId: ModuleId;
  static mass = 0;
  static health = 0;
  static price = 0;
  static category: ModuleCategory = 'utility';
  declare health: number;
  declare name: string;
  declare category: ModuleCategory;
  static model: any[] = [];
  declare model: any[];
  declare mount: any;

  muzzlePosition({ distance }: { distance: number }) {
    const angle = this.aimRotation;

    return Vec.add(
      this.mount.localPosition,
      Vec.create(Math.cos(angle) * distance, Math.sin(angle) * distance),
    );
  }

  static define<T extends typeof Module>(this: T, id: ModuleId): T {
    // Use the wire-ordered catalog; spec object keys are mangled separately.
    const spec = moduleSpecForSimulation(moduleSpecList[moduleIds.indexOf(id)]);

    class DefinedModule extends (this as typeof Module) {
      static definitionId = id;
      static name = spec.name;
    }

    return Object.assign(DefinedModule, spec, {
      model: this.createModel(spec),
    }) as unknown as T;
  }

  static createModel(spec: ModuleSpec): any[] {
    return spec.model.map((part) => {
      const shade = (spec.shades ?? colors.violet).indexOf(part.color);

      return {
        ...part,
        fillShade: shade < 0 ? undefined : shade,
        shapeOutline: part.outline === false ? ([] as ShapeOutline) : undefined,
      };
    });
  }

  paintShade(color: string) {
    const palette = (this.constructor as typeof Module).shades ?? colors.violet;

    return palette.indexOf(color);
  }

  paintedColor(color: string, shades: readonly string[]) {
    const shade = this.paintShade(color);

    return shade < 0 ? color : shades[shade];
  }

  render(options: ModuleRenderOptions) {
    super.render({
      draw: () => {
        const { segment, draw } = options;
        const { exposedFromX } = segment;

        if (exposedFromX !== undefined) {
          const { ctx } = game;
          const extent =
            segment.radius(segment) +
            (this.reach ?? 0) +
            Math.abs(exposedFromX) +
            ctx.lineWidth;
          const opening = createPath();

          opening.rect(exposedFromX, -extent, extent * 2, extent * 2);
          ctx.rotate(this.aimRotation);
          ctx.clip(opening);
          ctx.rotate(-this.aimRotation);
        }

        if (draw) {
          draw();
        } else {
          this.drawModel(options);
        }
      },
    });
  }

  protected drawModel({
    segment,
    points,
    markingsRotation,
  }: ModuleRenderOptions) {
    const { ctx } = game;

    if (segment.lineWidth !== undefined) {
      ctx.lineWidth = segment.lineWidth;
    }

    const hull = segment.hullPaint && segment.mount?.hull;
    const shades = hull?.shades || this.shades || segment.shades;
    const color = hull
      ? shades[1]
      : segment.fillShade === undefined
        ? segment.color
        : shades[segment.fillShade];

    // Modules default to their darkest shade, a step below the hull's.
    ctx.fillStyle =
      segment.fillAlpha !== undefined
        ? withAlpha({
            color: color ?? shades[2],
            alpha: segment.fillAlpha,
          })
        : (color ?? shades[0]);

    ctx.strokeStyle = shades[2];

    drawSegment({
      ctx,
      segment,
      points,
      markingsRotation: segment.turretBase
        ? this.aimRotation
        : (markingsRotation ?? null),
    });
  }
}

export const moduleMaximumHealth = (module: Module | typeof Module) => {
  const Type =
    typeof module === 'function'
      ? module
      : (module.constructor as typeof Module);

  return Type.health || Type.healthActivated;
};
