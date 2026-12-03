import type { EffectSpec } from '../../client/effects/effect';
import type { BeamEffectSpec } from '../../client/effects/beam-effect';
import type { RenderingLayer } from '../rendering-layers';
import type { ItemSpec } from '../items/types';

type ModuleModelPart = {
  // Draw the normal edge outline; false draws only the fill and any markings.
  outline?: boolean;
  catches?: boolean;
  flareSize?: number;
  thrusterNozzleSide?: number;
  // Reflect local Y for a mount on the craft's negative Y side.
  mirrorWithMount?: boolean;
  points?: number[][];
  radius?: number;
  // Circular support below the barrels, fixed in place during deployment.
  turretBase?: boolean;
  // Draw this fitting in the paint of the hull segment carrying its mount.
  hullPaint?: boolean;
  // The receiver conceals everything behind this plane in weapon coordinates.
  exposedFromX?: number;
  // A case ejection cover tips away from the viewer around this local X.
  ejectionHingeX?: number;
  deployment?: {
    // Offset and scale from deployed coordinates to the parked position.
    offsetX?: number;
    offsetY?: number;
    scaleX?: number;
    // Unfold about the mount center before the slide starts.
    fold?: { axis: 'length' | 'width'; scale: number };
    // Fraction of the deployment cycle during which this part slides.
    start?: number;
    end?: number;
    // Fixed pivot in weapon coordinates and angle from deployed to parked.
    hinge?: { x: number; y: number; angle: number };
  };
  lines?: number[][][];
  // Width of this part's lines in game units; defaults to the outline width.
  lineWidth?: number;
  lineJoin?: CanvasLineJoin;
  covers?: boolean;
  fillAlpha?: number;
  color?: string;
  // Detached paint tones use the neutral white palette.
  wreckageColor?: string;
  wreckage?: false;
  // Milliseconds after a shot before this part lights again.
  rechargeDelay?: number;
  rechargeColor?: string;
  glow?: {
    offset?: [number, number];
    radius: number;
    alpha: number;
    stops: [number, string, number?][];
  };
};

type ModuleValues = {
  name: string;
  icon: string;
  description: string;
  // Idle draw and total activated draw, in MW.
  power?: number;
  powerActivated?: number;
  // Total draw while charging or recharging, in MW.
  powerCharging?: number;
  // Total draw while a fully deployed beam weapon fires, in MW.
  powerFiring?: number;
  // Generation is MW (MJ/s); storage capacity is MJ.
  powerGenerated?: number;
  powerCapacity?: number;
  mass?: number;
  // Zero without activated health means the module has no damageable body.
  health?: number;
  // Optional separate health pool for the exposed active module or shield bubble.
  healthActivated?: number;
  // Milliseconds to restore the active pool while inactive; blocks activation until full.
  rechargeDuration?: number;
  price?: number;
  zIndex?: RenderingLayer;
  shades?: readonly string[];
  // Milliseconds spent moving between retracted and extended positions.
  activationDuration?: number;
  bounciness?: number;
  friction?: number;
  damage?: number;
  // Milliseconds between shots.
  fireInterval?: number;
  // Milliseconds spent becoming ready after extension.
  chargeDuration?: number;
  // Milliseconds spent shutting down before retraction begins.
  dischargeDuration?: number;
  retractionDistance?: number;
  telescoping?: boolean;
  muzzleFlash?: EffectSpec;
  // Backwards impulse per shot, scaled by the firing ship's mass.
  recoil?: number;
  projectile?: {
    color: string;
    effect?: EffectSpec;
    explosion?: {
      damage?: number;
      effect?: EffectSpec;
      impulse: number;
      // Cap the velocity added by the blast, before distance falloff.
      maxSpeed?: number;
      radius: number;
    };
    glow?: {
      alpha: number;
      color: string;
      radius: number;
    };
    // Milliseconds to fade before expiry, replacing expiry explosions and sparks.
    fadeOut?: number;
    // Milliseconds before expiry.
    lifetime: number;
    radius: number;
    speed: number;
  };

  ammo?: ItemSpec;
  barrelLength?: number;
  // Maximum offset from forward for an assisted mount, in radians.
  aimLimit?: number;
  turret?: boolean;
  // Maximum aiming speed relative to the craft, in radians per second.
  turretTurnRate?: number;
  model: ModuleModelPart[];
  activationThreshold?: number;
  gripDecay?: number;
  gripScale?: number;
  disablePhysics?: boolean;
  collisionMargin?: number;
  forwardThrust?: number;
  rotationalThrust?: number;
  // Full flight-mode multiplier; deployment interpolates from 1.
  flightBoost?: number;
  booster?: {
    multiplier: number;
    // Milliseconds of thrust increase, followed by an activation lockout.
    duration: number;
    cooldown: number;
    // Milliseconds to reach the full thrust increase.
    rampDuration?: number;
    // Milliseconds to restore each spent charge.
    recharge: number;
    charges: number;
  };
  offset?: number;
  grinds?: boolean;
  beam?: boolean;
  reach?: number;
  spread?: number;
  corner?: number;
  shieldRadius?: number;
  // Milliseconds to expand the shield cover.
  coverDuration?: number;
  drillTip?: { position: { x: number; y: number }; radius: number };
  cargoGeometry?: {
    paired?: boolean;
    length: number;
    openAngle: number;
    doorWidth: number;
    doorRadius: number;
    openingThreshold: number;
    throatRadius: number;
  };
};

export type ModuleSpec = ModuleValues &
  (
    | {
        behavior: 'flightMode';
        flightBoost: number;
      }
    | {
        behavior: 'powerPlant';
        powerGenerated: number;
        model: (ModuleModelPart & { points: number[][] })[];
      }
    | {
        behavior: 'thrustBooster';
        booster: NonNullable<ModuleValues['booster']>;
      }
    | {
        behavior: 'thruster';
        fuelUsage: number;
        forwardThrust: number;
        rotationalThrust: number;
        model: (ModuleModelPart & {
          thrusterNozzleSide: number;
        } & ({ flareSize: number } | { points: number[][] }))[];
      }
    | {
        behavior: 'cargoHatch';
        cargoGeometry: NonNullable<ModuleValues['cargoGeometry']>;
      }
    | {
        behavior: 'searchLight';
        model: (ModuleModelPart & { points: number[][] })[];
        reach: number;
        spread: number;
        corner: number;
      }
    | {
        behavior: 'hornDrill';
        damageStepsPerSecond?: number;
        damage: number;
        drillTip: NonNullable<ModuleValues['drillTip']>;
        model: (ModuleModelPart & { points: number[][] })[];
      }
    | {
        behavior: 'beam';
        beamEffect: BeamEffectSpec;
        damage: number;
        barrelLength: number;
        reach: number;
        model: (ModuleModelPart &
          ({ points: number[][] } | { radius: number; turretBase: true }))[];
      }
    | {
        behavior: 'weapon';
        // Fore/aft casing origin on a fully extended turret, measured from its pivot.
        ejectionOffsetX?: number;
        damage: number;
        fireInterval: number;
        projectile: NonNullable<ModuleValues['projectile']>;
        barrelLength: number;
        model: (ModuleModelPart &
          ({ points: number[][] } | { radius: number; turretBase: true }))[];
      }
    | {
        behavior: 'shieldGenerator';
        model: (ModuleModelPart &
          ({ radius: number; covers?: false } | { covers: true }))[];
        shieldRadius: number;
        coverDuration: number;
      }
  );
