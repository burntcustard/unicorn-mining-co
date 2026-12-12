import { playSound } from '../../audio/sound-loader';
import { withAlpha } from '../../utilities/color';
import { game } from '../../game';
import {
  pointBetween,
  rotatePoint,
  rotatePoints,
  shapeOutlineExtent,
} from '../../utilities/geometry';
import * as Vec from '../../utilities/vector';
import { addEffect } from '../../effects/effect';
import { ejectAutogunShell } from '../../effects/autogun-shells';
import { type Craft } from '../craft';
import { radiusOf } from '../../utilities/polygon';
import { prepareDeployment } from '../../../specs/modules/prepare-deployment';
import { type WeaponId } from '../../../specs/modules';
import { type ModuleSpec } from '../../../specs/modules/types';
import { simulationStep } from '../../../specs/simulation';
import { ejectionCoverScale } from '../../../specs/effects/autogun-ejection';
import { Module, type ModuleRenderOptions } from './module';
import { type Segment, type ShapeOutline } from '../../types';

// Presentation history survives snapshot-driven module reconstruction.
// Entries retain the firing deadline, tick, ready cue, and charged indicator count.
const shownShots = new WeakMap<
  Craft,
  Map<number, [number, number, boolean, number]>
>();

export class Weapon extends Module {
  static category = 'offense' as const;

  declare definitionId: WeaponId;
  fireCooldown = 0;
  chargeCooldown = this.chargeDuration ?? 0;

  updateVisual({
    dt,
    craft,
    segments,
    effects = true,
  }: {
    dt: number;
    segments: Segment[];
    craft: Craft;
    effects?: boolean;
  }) {
    if (!effects) return;

    this.presentShot({
      craft,
      segments,
      // The shell update advances this frame's dt after observing its end-of-frame cooldown.
      age: (this.fireInterval - this.fireCooldown - dt) * 1000,
      ready:
        Math.max(this.fireCooldown, this.chargeCooldown) <= 1e-9 &&
        segments.some(
          (segment) => segment.active === 1 && segment.activationProgress === 1,
        ),
      deadline:
        this.fireCooldown > 0
          ? (craft.world?.tick ?? 0) * simulationStep + this.fireCooldown
          : undefined,
    });
  }

  presentShot({
    craft,
    deadline,
    age = 0,
    ready = false,
    segments,
  }: {
    craft: Craft;
    deadline?: number;
    age?: number;
    ready?: boolean;
    segments?: Segment[];
  }) {
    let shots = shownShots.get(craft);

    if (!shots) {
      shots = new Map();
      shownShots.set(craft, shots);
    }

    const tick = craft.world?.tick ?? 0;
    const previous = shots.get(this.id) ?? [-Infinity, tick, false, 0];
    const rewound = tick < previous[1];

    // Cooldown counts down against simulation time, leaving the deadline fixed
    // until another shot. This also observes server shots after prediction is
    // corrected, without depending on a local marker absent from snapshots.
    if (rewound) {
      previous[0] = -Infinity;
      previous[2] = false;
    }

    const shot = !!(
      this.muzzleFlash &&
      this.mount?.health > 0 &&
      deadline !== undefined &&
      deadline - previous[0] > this.fireInterval / 2
    );
    const plasma =
      this.definitionId === 'plasmaAccelerator' ||
      this.definitionId === 'plasmaAcceleratorTurret';

    if (plasma && segments) {
      const charged = new Set(
        segments
          .filter(
            (segment) =>
              segment.rechargeDelay !== undefined &&
              segment.rechargeDelay < this.fireInterval &&
              this.charged(segment),
          )
          .map((segment) => segment.rechargeDelay),
      ).size;

      if (
        this.mount?.health > 0 &&
        charged > previous[3] &&
        !rewound &&
        !ready &&
        !shot
      ) {
        playSound('railgun-charge', { id: this.id });
      }

      previous[3] = charged;
    }

    // Held fire can complete charging and shoot between presented frames.
    if (plasma && this.mount?.health > 0 && (ready || shot) && !previous[2]) {
      playSound('railgun-ready', { id: this.id });
    }

    previous[2] = ready && !shot;

    if (shot) {
      previous[3] = 0;

      if (
        this.definitionId === 'autogun' ||
        this.definitionId === 'autogunTurret'
      ) {
        playSound('autogun-fire', { id: this.id });
        const side = this.mount.localPosition.y < 0 ? -1 : 1;
        const port = this.turret
          ? Vec.create(this.ejectionOffsetX ?? 0, 0)
          : Vec.create(4, side * 5);
        const position = Vec.add(
          this.mount.localPosition,
          rotatePoint(port, this.aimRotation),
        );

        ejectAutogunShell({
          craft,
          position,
          rotation: this.aimRotation,
          side,
          turret: this.turret,
          age: this.turret ? age : 0,
        });
      } else if (plasma) {
        playSound('plasma-accelerator-fire', { id: this.id });
      }

      addEffect({
        effect: this.muzzleFlash,
        parent: craft,
        position: this.muzzlePosition({
          distance: this.barrelLength,
        }),
        rotation: this.aimRotation,
      });

      previous[0] = deadline!;
    }

    previous[1] = tick;
    shots.set(this.id, previous);
  }

  static createModel(
    spec: Extract<ModuleSpec, { behavior: 'weapon' | 'beam' }>,
  ) {
    const shutdown = spec.dischargeDuration
      ? 1 + spec.dischargeDuration / spec.activationDuration
      : 1;
    const progressOf = (segment: Segment) =>
      Math.min(
        1,
        segment.activationProgress * (segment.active === 1 ? 1 : shutdown),
      );

    return super.createModel(spec).map((part) => {
      if (part.turretBase) return { ...part, radius: () => part.radius };

      if (part.deployment) {
        const { frames, pivot, radius } = prepareDeployment(
          part.points,
          part.deployment,
        );

        return {
          ...part,
          radius: () => radius,
          points: (segment: Segment) => {
            const progress = progressOf(segment);
            let next = 1;

            while (next < frames.length - 1 && progress > frames[next].at) {
              next++;
            }

            const from = frames[next - 1];
            const to = frames[next];
            const t = Math.max(
              0,
              Math.min(1, (progress - from.at) / (to.at - from.at)),
            );
            const blend = t * t * (3 - 2 * t);
            const aim = segment.module?.aimRotation ?? 0;
            const angle = from.angle + (to.angle - from.angle) * blend;

            return rotatePoints(
              from.points.map((p, i) => pointBetween(p, to.points[i], blend)),
              aim + angle,
              rotatePoint(pivot, aim),
            );
          },
        };
      }

      const radius = radiusOf(part.points);
      const defaultRadius = Math.max(
        radius,
        radiusOf(part.points, [spec.retractionDistance ?? 0, 0]),
      );
      const retractionDistance = (segment: Segment) =>
        segment.mount?.retractionDistance ?? spec.retractionDistance ?? 0;

      return {
        ...part,
        // Function-based points have no automatic bounds. Cover both ends of
        // the deployment slide; mirroring preserves distance from the mount.
        radius: (segment: Segment) => {
          if (spec.telescoping) return radius;

          if (segment.mount?.retractionDistance === undefined) {
            return defaultRadius;
          }

          return Math.max(
            radius,
            radiusOf(part.points, [retractionDistance(segment), 0]),
          );
        },
        points: (segment: Segment) => {
          const distance =
            retractionDistance(segment) * (1 - progressOf(segment));
          const rotation = segment.module?.aimRotation ?? 0;
          const sin = rotation && Math.sin(rotation);
          const cos = rotation ? Math.cos(rotation) : 1;

          return (part.points as ShapeOutline).map(([x, y]) => {
            x = spec.telescoping
              ? x * Math.max(0, 1 - distance / spec.barrelLength)
              : x - distance;
            y *= !spec.turret && segment.mount.localPosition.y < 0 ? -1 : 1;

            return rotation ? [x * cos - y * sin, x * sin + y * cos] : [x, y];
          });
        },
      };
    });
  }

  private charged(segment: Segment) {
    return (
      segment.active === 1 &&
      segment.activationProgress === 1 &&
      (segment.rechargeDelay === undefined ||
        Math.max(this.fireCooldown, this.chargeCooldown) <=
          this.fireInterval - segment.rechargeDelay + 1e-9)
    );
  }

  render(options: ModuleRenderOptions) {
    const { segment } = options;

    if (segment.rechargeDelay !== undefined) {
      const color = this.charged(segment)
        ? segment.color
        : segment.rechargeColor;
      const shade = this.paintShade(color);

      segment.fillShade = shade < 0 ? undefined : shade;

      super.render({
        ...options,
        segment: {
          ...segment,
          color: this.paintedColor(color, segment.shades),
          fillShade: undefined,
        },
      });

      return;
    }

    super.render(options);
  }

  renderGlow({ segment }: ModuleRenderOptions) {
    const { glow } = segment;

    if (!glow || !this.charged(segment)) return;

    const { ctx } = game;
    const points =
      typeof segment.points === 'function'
        ? segment.points(segment)
        : segment.points;
    const [middleX, middleY] = shapeOutlineExtent(points).middle;
    const offset = rotatePoint(
      Vec.create(
        glow.offset?.[0] ?? 0,
        (glow.offset?.[1] ?? 0) *
          (!this.turret && segment.mount.localPosition.y < 0 ? -1 : 1),
      ),
      this.aimRotation,
    );
    const x = middleX + offset.x;
    const y = middleY + offset.y;
    const gradient = ctx.createRadialGradient(x, y, 0, x, y, glow.radius);

    glow.stops.forEach(
      ([offset, color, alpha = 1]: [number, string, number?]) =>
        gradient.addColorStop(
          offset,
          withAlpha({
            color: this.paintedColor(color, segment.shades),
            alpha,
          }),
        ),
    );

    ctx.save();
    ctx.globalCompositeOperation = 'lighter';
    ctx.globalAlpha = glow.alpha;
    ctx.fillStyle = gradient;
    ctx.beginPath();
    ctx.arc(x, y, glow.radius, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }
}

export const PlasmaAccelerator = Weapon.define('plasmaAccelerator');

export class KineticWeapon extends Weapon {}

export const CannonSm = KineticWeapon.define('cannonSm');

class AutogunModule extends KineticWeapon {
  private firingPhase(segment: Segment) {
    return segment.active === 1 &&
      segment.activationProgress === 1 &&
      this.chargeCooldown <= 1e-9 &&
      this.fireCooldown > 0
      ? 0.5 - this.fireCooldown / this.fireInterval
      : undefined;
  }

  updateVisual(options: Parameters<Weapon['updateVisual']>[0]) {
    super.updateVisual(options);
    const { dt, segments } = options;

    segments.forEach((segment) => {
      if (segment.active !== 1) {
        const phase = segment.phase || 0;
        const remaining = Math.max(
          0,
          segment.activationProgress *
            (this.activationDuration + (this.dischargeDuration ?? 0)) -
            this.activationDuration,
        );

        // Finish at the next stacked position before the deployment slide.
        segment.phase =
          phase +
          (Math.ceil(phase) - phase) *
            (1 - (remaining / (remaining + dt || 1)) ** 2);
        return;
      }

      segment.phase =
        this.firingPhase(segment) ??
        ((segment.phase || 0) +
          (dt *
            (segment.active === 1 && segment.activationProgress === 1
              ? Math.max(0, 1 - this.chargeCooldown / this.chargeDuration)
              : 0)) /
            this.fireInterval) %
          4;
    });
  }

  render(options: ModuleRenderOptions) {
    const { segment } = options;

    const hinge = segment.ejectionHingeX;

    if (
      hinge !== undefined &&
      this.fireCooldown > 0 &&
      typeof segment.points === 'function'
    ) {
      const elapsed = (this.fireInterval - this.fireCooldown) * 1000;
      const scale = ejectionCoverScale(elapsed);
      const cover = rotatePoints(segment.points(segment), -this.aimRotation);

      super.render({
        ...options,
        points: rotatePoints(
          cover.map(([x, y]) => [hinge + (x - hinge) * scale, y]),
          this.aimRotation,
        ),
      });

      return;
    }

    // Keep the authored barrel shapes for collision and detached wreckage.
    // Draw the rear pair first and the front pair second, before the collars.
    const barrels = this.model.filter((part) => !part.turretBase);
    const pair = barrels.findIndex((part) => part.points === segment.points);

    if (
      barrels.length < 3 ||
      pair < 0 ||
      pair > 1 ||
      typeof segment.points !== 'function'
    ) {
      super.render(options);
      return;
    }

    const points = rotatePoints(barrels[0].points(segment), -this.aimRotation);

    const { middle } = shapeOutlineExtent(points);
    const radius = Math.abs(middle[1]) * Math.SQRT2;
    // A quarter turn per shot puts a barrel on the center line whenever the
    // cooldown wraps. At rest the 45-degree start stacks four into two.
    const phase = this.firingPhase(segment) ?? (segment.phase || 0);
    const angle = Math.PI / 4 + (phase * Math.PI) / 2;

    const rotating = Array.from({ length: 4 }, (_, index) => {
      const rotation = angle + (index * Math.PI) / 2;

      return [Math.sin(rotation) * radius, Math.cos(rotation)];
    }).sort((a, b) => a[1] - b[1]);

    rotating.slice(pair * 2, pair * 2 + 2).forEach(([offset, depth]) => {
      super.render({
        ...options,
        segment: {
          ...segment,
          fillShade: depth > 0 ? 2 : 0,
        },
        points: rotatePoints(
          points.map(([x, y]) => [x, y - middle[1] + offset]),
          this.aimRotation,
        ),
      });
    });
  }
}

export const Autogun = AutogunModule.define('autogun');
export const AutogunTurret = Autogun.define('autogunTurret');
export const PlasmaAcceleratorTurret = PlasmaAccelerator.define(
  'plasmaAcceleratorTurret',
);
