import {
  makeSegment,
  lockedOutlines,
  type HullSegmentPlan,
} from './hull-segments';
import { withAlpha } from '../utilities/color';
import { type Ship } from './ship';
import { type Station } from './station';
import { type SimulationEvent } from '../protocol/events';
import {
  renderingLayers,
  type RenderingLayer,
} from '../../specs/rendering-layers';
import { collectSpectrum, drawInside, traceBeam } from '../utilities/prism';
import { drawSegment, objectLineWidth } from '../utilities/drawing';
import { game } from '../game';

// @ifdef DEBUG
import { lights } from '../utilities/lighting';

// @endif
import {
  defaultFriction,
  defaultHealth,
  hullBounciness,
  wreckageDecay,
  wreckageHealth,
} from '../../specs/craft';
import { flight } from '../../specs/control-ship';
import * as Vec from '../utilities/vector';
import { type WreckageSegment } from './wreckage-segment';
import { cargoHatchOpen, moduleTypes, moduleTypesById } from './modules/index';
import {
  movePoint,
  shapeOutlineExtent,
  rotatePoint,
} from '../utilities/geometry';
import { GameObject, type RenderOptions } from './game-object';
import { colors } from '../../specs/colors';
import { applyForce } from '../physics/apply-force';
import { clipToOpening, outerEdges } from '../utilities/polygon';
import { type Contact, type Collider } from '../collision/types';
import { cargoContactAllowed } from './modules/cargo-hatch';
import { hullColliders } from '../collision/hull-colliders';
import { convexParts } from '../utilities/triangulate';
import { Module } from './modules/module';
import type { ThrusterFlareState } from './modules/thruster';
import {
  type Pose,
  type Mount,
  type ShapeOutline,
  type Shades,
  type Segment,
} from '../types';
import { entityId } from '../simulation/world';

export type ModuleState = {
  id?: number;
  type: number;
  mount: number;
  health?: number;
  healthActivated?: number;
  fireCooldown?: number;
  chargeCooldown?: number;
  aimRotation?: number;
  shades?: readonly string[];
  segments: { active: number; activationProgress: number }[];
};

export interface CraftRenderOptions extends RenderOptions {
  scenery?: GameObject[];
  poses?: ReadonlyMap<number, Pose>;
  zIndex?: RenderingLayer;
  drawHull?: (options: {
    segment: Segment;
    health: number;
    pose: Pose;
  }) => void;
}

type CraftData = {
  [key: string]: any;
  hullSegments: HullSegmentPlan[];
};

type CraftProperties = {
  [key: string]: any;
  cargoContents?: GameObject[];
  position?: Vec.Value;
  segments?: Segment[];
  velocity?: Vec.Value;
};

// Presentation survives mechanics rewinds and segment rebuilds by module ID.
type ModuleVisualState = { phase?: number; flare?: ThrusterFlareState };

const visualPhases = new WeakMap<Craft, Map<number, ModuleVisualState[]>>();

const collisionCaches = new WeakMap<
  Craft,
  { colliders: Collider[]; source: object }
>();

const drillColliders = new WeakMap<Segment, Collider>();

const hullFlightOffsets = new WeakMap<
  HullSegmentPlan[],
  (Vec.Value | undefined)[] | null
>();

const flightStates = new WeakMap<
  Craft,
  { source: Segment[]; controllers: Segment[]; progress?: number }
>();

const flightStateOf = (craft: Craft) => {
  let state = flightStates.get(craft);

  if (!state || state.source !== craft.segments) {
    state = {
      source: craft.segments,
      controllers: craft.segments.filter(
        (segment) => segment.mount && segment.module.behavior === 'flightMode',
      ),
    };

    flightStates.set(craft, state);
  }

  return state;
};

const hasBrokenHull = (segment: Segment) =>
  (segment.hull ? segment : segment.mount.hull).health < 1;

const controllerProgress = (segment: Segment) =>
  segment.mount?.module === segment.module &&
  segment.module.mount === segment.mount &&
  !(segment.mount.health < 1) &&
  !(segment.mount.hull.health < 1)
    ? Math.max(0, Math.min(1, segment.activationProgress || 0))
    : 0;

const flightOffsetsOf = (plans: HullSegmentPlan[]) => {
  const cached = hullFlightOffsets.get(plans);

  if (cached !== undefined) return cached;

  if (!plans.some((plan) => plan.flightOffset)) {
    hullFlightOffsets.set(plans, null);
    return null;
  }

  const resolve = (
    index: number,
    visited: Set<number>,
  ): Vec.Value | undefined => {
    const plan = plans[index];

    if (!plan || visited.has(index)) return;

    if (plan.flightOffset) return Vec.create(...plan.flightOffset);
    visited.add(index);

    for (const connection of plan.connections || []) {
      const offset = resolve(connection, visited);

      if (offset) return offset;
    }
  };

  const offsets = plans.map((_, index) => resolve(index, new Set()));

  hullFlightOffsets.set(plans, offsets);
  return offsets;
};

const collisionOutlines = new WeakMap<
  ShapeOutline,
  { x: number; y: number; shapeOutline: ShapeOutline }
>();

import { approach } from '../utilities/approach';

const centerOf = (segments: Segment[]) =>
  Vec.scale(
    segments.reduce(
      (center, { middle, localPosition }) =>
        Vec.add(
          center,
          Vec.add(Vec.create(middle?.[0], middle?.[1]), localPosition),
        ),
      Vec.create(),
    ),
    1 / segments.length,
  );
const outlinesOf = (segments: Segment[]) =>
  segments
    .map(({ points }) => points)
    .filter((points) => Array.isArray(points));

export class Craft extends GameObject {
  // Negative time counts down departure; positive time counts down arrival, in seconds.
  transitTime = 0;
  transitGate = 0;
  declare cargoContents: GameObject[];
  declare cockpit?: Segment;
  static friction = defaultFriction;
  health = defaultHealth;
  static hullSegments: HullSegmentPlan[] = [];
  declare hullSegments: HullSegmentPlan[];
  kind = 'craft';
  declare mass: number;
  declare playerNumber?: number;
  declare segments: Segment[];
  static shades = colors.white;
  declare shades: Shades;

  addToScene() {
    this.collections = [game.sprites, game.crafts];
    this.add();
    return this;
  }

  handleDockingContacts({
    contacts,
    events,
  }: {
    contacts: Contact[];
    events: SimulationEvent[];
  }) {
    contacts.forEach(({ collider, other }) => {
      const bay = collider.owner === this ? collider : other;

      if (bay.owner !== this || !bay.dockSegment) return;
      const ship = (bay === collider ? other : collider).owner as Ship;

      if (
        ship.kind !== 'ship' ||
        !ship.cockpit ||
        ship.dockedTo ||
        ship.launching
      ) {
        return;
      }

      ship.dockedTo = this.id;
      Vec.set(ship.position, this.position);
      Vec.set(ship.velocity, Vec.create());
      ship.spin = 0;

      ship.segments.forEach((segment) => {
        segment.active = 0;
      });

      if (ship.playerNumber !== undefined) {
        events.push({
          playerNumber: ship.playerNumber,
          dockedTo: this.id,
          type: 'docked',
        });
      }
    });
  }

  constructor(props: CraftProperties = {}, data?: CraftData) {
    super({ name: 'Wreckage', ...props });

    // Debris comes with its pieces already broken off something else. It is
    // worth about the same few seconds however big it was, give or take, so a
    // shipful of it does not all wink out at once
    if (this.segments) {
      this.cargoContents = props.cargoContents || [];

      // Freeze the same inert geometry sent in wreckage snapshots. Keeping
      // module instances here would retain animations, shields, and old mounts
      // that no longer exist after the fragment is replicated or rewound.
      this.hullSegments = this.segments.map((segment) => {
        const points =
          typeof segment.points === 'function'
            ? segment.points(segment)
            : segment.points;
        const radius = segment.radius?.(segment) || 0;

        return {
          points: points?.map(([x, y]) => [x, y]),
          collisionParts: points && convexParts(points),
          shades: segment.shades,
          radius: () => radius,
          localPosition: Vec.clone(segment.localPosition),
          health: (segment.mount || segment).health,
          fillShade: segment.fillShade,
          color: segment.fillShade === undefined ? segment.color : undefined,
          shapeOutline: segment.shapeOutline,
        };
      });

      this.segments = this.hullSegments.map((plan) =>
        makeSegment(this, plan, plan),
      );
      this.decay = wreckageDecay;
      this.health = wreckageHealth + this.random.next();
      this.mass = this.segments.length;

      return;
    }

    Object.assign(this, data, props, {
      cargoContents: props.cargoContents || [],
      forward: 0,
      segments: [],
      turn: 0,
    });

    // Building a hull from nothing is the same job as putting a broken one
    // back together
    this.fixHull();
  }

  // A broken module keeps its shape long enough to tumble away as wreckage,
  // while the original mount is immediately free again for the dock menu.
  detach(mount: Mount) {
    this.updateFlightMode();
    const mountedSegments = this.segmentsAtMount(mount);
    const wreckageSegments = mountedSegments.filter(
      (segment) => segment.wreckage !== false,
    );
    let wreckageMiddle: Vec.Value | undefined;

    const segments = wreckageSegments.map((segment) => {
      const wreckage = segment.wreckage;
      const shape: Segment['points'] =
        wreckage && typeof wreckage === 'object'
          ? (wreckage.points ?? segment.points)
          : segment.points;
      const points = typeof shape === 'function' ? shape(segment) : shape;
      const emptyRadius = points ? -Infinity : 0;
      const { middle, reach: radius } = points?.length
        ? shapeOutlineExtent(points)
        : { middle: [0, 0], reach: emptyRadius };

      if (wreckage && typeof wreckage === 'object') {
        if (wreckageSegments.length === 1) {
          wreckageMiddle = Vec.create(middle[0], middle[1]);
        }

        let fillShade = wreckage.fillShade ?? undefined;

        if (fillShade === undefined && !wreckage.color) {
          const health =
            segment.module.health || segment.module.healthActivated;

          fillShade = (segment.mount || segment).health < health / 2 ? 0 : 1;
        }

        return Object.assign(Object.create(segment), wreckage, {
          points: points?.map(([x, y]) => [x - middle[0], y - middle[1]]),
          fillShade,
          radius: () => radius,
        });
      }

      if (segment.wreckageColor) {
        const shade = colors.white.indexOf(segment.wreckageColor);

        return Object.assign(Object.create(segment), {
          color: segment.wreckageColor,
          fillShade: shade < 0 ? undefined : shade,
        });
      }

      return segment;
    });

    const origin = Vec.add(
      wreckageMiddle ? wreckageSegments[0].localPosition : mount.localPosition,
      wreckageMiddle || Vec.create(),
    );

    // Destroyed instances are removed rather than entering cargo contents.
    this.destroyed?.(mount.module);
    const destroyed = mount.module;

    this.fit(0, mount);

    if (destroyed) {
      this.cargoContents = this.cargoContents.filter(
        (object) => object !== destroyed,
      );
    }

    if (!segments.length) return;

    this.spawn(
      origin,
      segments,
      {
        health: 1,
        mount: { health: 1, localPosition: mount.localPosition },
        shades: (destroyed && destroyed.shades) || this.shades,
        ...(wreckageMiddle && { localPosition: Vec.create() }),
      },
      origin,
    );
  }

  // Fit an owned instance, or pass a falsy module to empty the mount. Replaced
  // instances remain owned and enter cargo contents when their link clears.
  fit(
    craftModule: Module | 0,
    mount = this.mounts.find(
      ({ fits, module }) =>
        !module && fits.includes(craftModule && craftModule.constructor),
    ),
  ) {
    if (!mount) return;

    if (mount.module === craftModule) return;

    if (craftModule && craftModule.mount && craftModule.mount !== mount) {
      this.fit(0, craftModule.mount);
    }

    this.segments = this.segments.filter((segment) => segment.mount !== mount);

    if (mount.module) {
      mount.module.mount = 0;
      this.cargoContents.push(mount.module);
    }

    mount.module = craftModule;
    mount.retractionDistance = this.weaponRetractionDistance;
    // With no exposed inactive body, structural health tracks active integrity.
    mount.health =
      craftModule && (craftModule.health || craftModule.healthActivated);
    mount.healthActivated = craftModule
      ? craftModule.healthActivated
      : undefined;

    if (craftModule) {
      const point = mount.mountPoints.find(({ fits }) =>
        fits.includes(craftModule.constructor as typeof Module),
      );

      mount.localPosition = Vec.add(
        Vec.create(point.x, point.y),
        mount.hull.localPosition,
      );
      this.cargoContents = this.cargoContents.filter(
        (object) => object !== craftModule,
      );
      craftModule.mount = mount;
      // Taken once, so repainting the hull later does not appear to repaint a
      // module that is already built in the color it was fitted in
      craftModule.shades ||= this.shades;
      this.segments.push(
        ...craftModule.model.map((segmentPlan) =>
          makeSegment(this, craftModule, segmentPlan as HullSegmentPlan, mount),
        ),
      );
    }

    this.segments.sort((a, b) => a.zIndex - b.zIndex);
    this.updateFlightMode();
  }

  // Restore the original hull data, including any pieces and mounting points
  // lost when a damaged ship fractured.
  fixHull() {
    const hulls = this.segments.filter(({ hull }) => hull);

    const orderedHulls = this.hullSegments.map((segmentPlan) => {
      const segment = hulls.find(({ module }) => module === segmentPlan);

      if (segment) {
        segment.health = segmentPlan.health;
        return segment;
      } else {
        const rebuilt = makeSegment(this, segmentPlan, segmentPlan);

        rebuilt.mounts = (segmentPlan.mounts || []).map((points) => {
          const mountPoints = points.map((point) => ({
            ...point,
            fits: point.fits.map((id) => moduleTypesById.get(id)),
          }));

          return {
            mountPoints,
            fits: mountPoints.flatMap(({ fits }) => fits),
            localPosition: Vec.create(points[0].x, points[0].y),
            hull: rebuilt,
          };
        });

        hulls.push(rebuilt);
        return rebuilt;
      }
    });

    // Mount indexes travel over the wire. Rebuilt hulls must return to spec
    // order even when prediction and the server lost different segments.
    this.segments = [
      ...orderedHulls,
      ...this.segments.filter((segment) => !segment.hull),
    ];
    this.segments.sort((a, b) => a.zIndex - b.zIndex);
    outerEdges(outlinesOf(hulls));
    // A surviving core anchors flight and the hull kept attached to it.
    this.cockpit = hulls.find(({ core }) => core);
    this.updateFlightMode();
  }

  connectedHullGroups(hulls: Segment[]) {
    const groups = outerEdges(outlinesOf(hulls));

    if (!this.hullSegments.some((plan) => plan.connections)) return groups;
    const neighbors = hulls.map(
      (_segment, index) =>
        new Set(groups.find((group) => group.includes(index)) || [index]),
    );

    hulls.forEach((segment, index) => {
      for (const connection of segment.module.connections || []) {
        const other = hulls.findIndex(
          (hull) => hull.module === this.hullSegments[connection],
        );

        if (other >= 0) {
          neighbors[index].add(other);
          neighbors[other].add(index);
        }
      }
    });

    const left = new Set(hulls.map((_, index) => index));
    const connected: number[][] = [];

    for (let index = hulls.length - 1; index >= 0; index--) {
      if (!left.delete(index)) continue;
      const group = [index];

      for (let at = 0; at < group.length; at++) {
        [...neighbors[group[at]]]
          .sort((a, b) => b - a)
          .forEach((other) => {
            if (left.delete(other)) group.push(other);
          });
      }

      connected.push(group);
    }

    return connected;
  }

  protected hullTargetPosition() {
    const hulls = this.segments.filter(
      ({ hull, health }) => hull && !(health < 1),
    );

    return hulls.length && hulls.length < this.hullSegments.length
      ? Vec.add(this.position, rotatePoint(centerOf(hulls), this.rotation))
      : this.position;
  }

  fracture(hulls: Segment[], destroyed: boolean, wreckage?: boolean) {
    this.updateFlightMode();
    const center = hulls.length && centerOf(hulls);
    const groups = destroyed
      ? hulls.map((_, i) => [i])
      : this.connectedHullGroups(hulls);
    const core =
      !destroyed &&
      groups.find((group) => group.includes(hulls.indexOf(this.cockpit)));

    const fragments = groups
      .filter((group) => group !== core)
      .map((group) => {
        const segments = group.map((i) => hulls[i]);
        const middle = centerOf(segments);

        outerEdges(outlinesOf(segments));

        return this.spawn(
          middle,
          segments,
          wreckage ? { health: 1 } : {},
          Vec.subtract(middle, center),
        );
      });

    // Broken pieces are made into temporary wreckage before the intact hull
    // is fractured, so do not let this pass alter the parent ship.
    if (wreckage) return fragments;
    const kept = (core || []).map((i) => hulls[i]);

    if (core && fragments.length) {
      const away = rotatePoint(
        Vec.subtract(centerOf(kept), center),
        this.rotation,
      );

      applyForce(
        this,
        Vec.scale(Vec.normalize(away), 30),
        this.random.next() - 0.5,
      );
    }

    this.segments = this.segments.filter(
      (segment) => kept.includes(segment) || kept.includes(segment.mount?.hull),
    );

    if (kept.length) {
      outerEdges(outlinesOf(kept));
    } else {
      this.cargoContents.splice(0).forEach((object) => {
        object.world = this.world;

        if (object.id < 0 && this.world) {
          object.id = entityId(this.world);
        }

        Vec.set(object.position, this.position);
        Vec.set(object.velocity, this.velocity);

        applyForce(
          object,
          movePoint(Vec.create(), this.random.next() * Math.PI * 2, 30),
          this.random.next() - 0.5,
        );
        object.add();
      });

      this.remove();
    }

    return fragments;
  }

  // The hitbox pass already visits every changing point. Its token lets physics
  // reuse fixtures without repeating the geometry scan and coordinate conversion.
  get geometrySource() {
    return collisionCaches.get(this)?.source;
  }

  isDrillTip(collider: Collider) {
    return (
      collider.owner === this &&
      collider.segment !== undefined &&
      drillColliders.get(collider.segment) === collider
    );
  }

  insideHangar(position = this.position) {
    if (this.dockedTo) return true;

    if (!this.launching) return false;

    // A snapshot can arrive before local movement has attached the ship.
    const stations = this.localMovementParent
      ? [this.localMovementParent]
      : (this.world?.entities.values() ?? game.crafts);

    for (const station of stations) {
      if (!station.bayBack) continue;

      // Launch points along the bay axis. A wide ship's radius can reach
      // the pad well before its nose does.
      const gap = station.bayBack - Vec.distance(position, station.position);

      if (gap > 0) {
        return !this.segments.some(
          (part) =>
            part.hull &&
            Array.isArray(part.points) &&
            part.points.some(([x]) => x + part.localPosition.x >= gap),
        );
      }
    }

    return false;
  }

  hitbox(collidingOnly = false) {
    this.updateFlightMode();

    if (this.transitTime || this.insideHangar()) {
      // Invalidate the geometry token so physics removes cached fixtures too.
      collisionCaches.delete(this);

      return [];
    }

    let changed = false;

    const sin = Math.sin(this.rotation);
    const cos = Math.cos(this.rotation);
    const colliders: Collider[] = [];
    const segments = this.segments;

    for (let index = 0; index < segments.length; index++) {
      const segment = segments[index];

      if (!segment.radius || (segment.mount || segment).health < 1) continue;

      if (
        segment.activationProgress === 0 &&
        (segment.module.behavior === 'weapon' ||
          segment.module.behavior === 'beam') &&
        (segment.module.turret ||
          (segment.mount?.retractionDistance ??
            segment.module.retractionDistance) > 0)
      ) {
        continue;
      }

      const physics =
        this.physics &&
        !segment.module.disablePhysics &&
        !segment.catches &&
        !(
          segment.module.behavior === 'cargoHatch' &&
          !segment.active &&
          !segment.activationProgress
        ) &&
        !segment.mounts?.some(
          (mount) =>
            mount.module &&
            mount.module.behavior === 'cargoHatch' &&
            this.segmentsAtMount(mount).some(
              (segment) =>
                !((segment.mount || segment).health < 1) &&
                segment.activationProgress > cargoHatchOpen,
            ),
        );
      const collides =
        physics ||
        segment.dockSegment ||
        (segment.catches &&
          segment.active &&
          segment.activationProgress > cargoHatchOpen);

      if (collidingOnly && !collides) continue;

      const { bounciness, friction, collisionMargin } = segment.module;
      let points =
        typeof segment.points === 'function'
          ? segment.points(segment)
          : segment.points;

      if (points?.length && segment.exposedFromX !== undefined) {
        points = clipToOpening(
          points,
          segment.exposedFromX,
          segment.module.aimRotation,
        );

        if (points.length < 3) continue;
      }

      const middle = segment.middle;
      const middleX = middle ? middle[0] : 0;
      const middleY = middle ? middle[1] : 0;
      const x = segment.localPosition.x + middleX;
      const y = segment.localPosition.y + middleY;
      const collider = (segment.collider ||= { owner: this, segment });
      // Colliders are read within the step, so their position is reused.
      const position = Vec.setXY(
        collider.position || Vec.create(),
        this.position.x + (x * cos - y * sin),
        this.position.y + (x * sin + y * cos),
      );
      const radius = segment.radius(segment);

      changed ||=
        collider.localPosition?.x !== x ||
        collider.localPosition?.y !== y ||
        collider.physics !== physics ||
        collider.contactFilter !==
          (segment.catches ? cargoContactAllowed : undefined) ||
        collider.collisionMargin !== collisionMargin ||
        collider.pickupPoint !== undefined ||
        collider.radius !== radius ||
        Boolean(collider.shapeOutline) !== Boolean(points);
      collider.localPosition = Vec.setXY(
        collider.localPosition || Vec.create(),
        x,
        y,
      );
      let shapeOutline = points ? collider.shapeOutline : undefined;

      if (points && lockedOutlines.has(points)) {
        let cached = collisionOutlines.get(points);

        if (!cached || cached.x !== middleX || cached.y !== middleY) {
          const outline = points.map(([x, y]) => [
            x - middleX,
            y - middleY,
          ]) as ShapeOutline;

          outline.edges = points.edges;
          outline.forEach(Object.freeze);
          Object.freeze(outline);
          cached = { x: middleX, y: middleY, shapeOutline: outline };
          collisionOutlines.set(points, cached);
        }

        changed ||= shapeOutline !== cached.shapeOutline;
        shapeOutline = cached.shapeOutline;
      } else if (points) {
        if (!shapeOutline || Object.isFrozen(shapeOutline)) {
          changed = true;
          shapeOutline = [] as ShapeOutline;
        }

        changed ||= shapeOutline.length !== points.length;
        shapeOutline.length = points.length;

        points.forEach(([x, y], index) => {
          const point = (shapeOutline[index] ||= [0, 0]);

          const localX = x - middleX;
          const localY = y - middleY;

          changed ||= point[0] !== localX || point[1] !== localY;
          point[0] = localX;
          point[1] = localY;
        });

        shapeOutline.edges = points.edges;
      }

      collider.bounciness =
        (bounciness?.call ? bounciness(segment) : bounciness) ?? hullBounciness;
      collider.friction =
        (friction?.call ? friction(segment) : friction) ?? this.friction;
      collider.dockSegment = segment.dockSegment;
      collider.shapeOutline = shapeOutline;
      collider.collides = Boolean(collides);
      collider.contactFilter = segment.catches
        ? cargoContactAllowed
        : undefined;
      collider.physics = physics;

      if (collisionMargin !== undefined) {
        collider.collisionMargin = collisionMargin;
      }

      collider.radius = radius;
      collider.rotation = this.rotation;
      collider.speed =
        segment.expandingTick !== undefined &&
        segment.expandingTick === this.world?.tick
          ? 60
          : 0;
      collider.position = position;
      const drillTip = segment.module.drillTip;

      if (collider.radius) {
        if (segment.collisionParts) {
          colliders.push(...hullColliders(collider));
        } else {
          colliders.push(collider);
        }
      }

      if (drillTip?.radius) {
        let tip = drillColliders.get(segment);
        const localX = segment.localPosition.x + drillTip.position.x;
        const localY = segment.localPosition.y + drillTip.position.y;

        if (!tip) {
          tip = {
            owner: this,
            segment,
            physics: false,
            friction: this.friction,
            position: Vec.create(),
            radius: 0,
            rotation: this.rotation,
          };

          drillColliders.set(segment, tip);
        }

        changed ||=
          tip.localPosition?.x !== localX ||
          tip.localPosition?.y !== localY ||
          tip.radius !== drillTip.radius;
        tip.localPosition = Vec.setXY(
          tip.localPosition || Vec.create(),
          localX,
          localY,
        );
        Vec.setXY(
          tip.position,
          this.position.x + (localX * cos - localY * sin),
          this.position.y + (localX * sin + localY * cos),
        );
        tip.radius = drillTip.radius;
        tip.rotation = this.rotation;
        tip.friction = this.friction;
        tip.collides = Boolean(collides);
        colliders.push(tip);
      }
    }

    const cover = colliders.find(
      ({ segment, radius }) => segment.covers && radius >= this.radius,
    );
    const result = cover ? [cover] : colliders;
    let cached = collisionCaches.get(this);

    if (!cached) {
      cached = { colliders: [], source: {} };
      collisionCaches.set(this, cached);
    }

    if (
      changed ||
      result.length !== cached.colliders.length ||
      result.some((collider, index) => collider !== cached.colliders[index])
    ) {
      cached.source = {};
    }

    cached.colliders = result;
    return result;
  }

  get hullHealth() {
    // First hull segment per plan, found in one pass rather than per plan.
    const hulls = new Map<unknown, Segment>();

    for (const segment of this.segments) {
      if (segment.hull && !hulls.has(segment.module)) {
        hulls.set(segment.module, segment);
      }
    }

    return this.hullSegments.map((segmentPlan) =>
      segmentPlan.health === undefined
        ? -1
        : hulls.get(segmentPlan)?.health || 0,
    );
  }

  set hullHealth(values: number[]) {
    const current = this.hullHealth;

    if (
      current.length === values.length &&
      current.every((health, index) => health === values[index]) &&
      !this.segments.some(hasBrokenHull)
    ) {
      return;
    }

    // Restoring a checkpoint changes geometry without spawning another copy
    // of the wreckage already present in the authoritative entity list.
    this.fixHull();

    this.hullSegments.forEach((segmentPlan, index) => {
      const segment = this.segments.find(
        (segment) => segment.hull && segment.module === segmentPlan,
      );

      if (segment && segmentPlan.health !== undefined) {
        segment.health = values[index];
      }
    });

    this.segments = this.segments.filter((segment) => !hasBrokenHull(segment));
    this.cockpit = this.segments.find(
      (segment) => segment.hull && segment.core,
    );
  }

  launch() {
    const station = (
      typeof this.dockedTo === 'number'
        ? this.world?.entities.get(this.dockedTo)
        : this.dockedTo
    ) as Station | undefined;

    if (station?.dockingBays?.length) {
      const bays = station.dockingBays;
      const index =
        bays.length === 1 ? 0 : Math.floor(this.random.next() * bays.length);

      this.face(station.rotation + bays[index]);

      if (station.launchOffset) {
        Vec.set(
          this.position,
          movePoint(station.position, this.rotation, station.launchOffset),
        );
      }

      this.spin = 0;
    }

    this.dockedTo = undefined;
    this.launching = flight.launchDuration;
  }

  moduleActive({ module }: { module: typeof Module }) {
    return this.segments.some(
      (segment) =>
        segment.module instanceof module &&
        !((segment.mount || segment).health < 1) &&
        Boolean(segment.active) &&
        (!segment.module.rechargeDuration || segment.mount.healthActivated > 0),
    );
  }

  get modules(): Module[] {
    const modules: Module[] = [];

    for (const segment of this.segments) {
      if (!segment.mounts) continue;

      for (const mount of segment.mounts) {
        if (mount.module) modules.push(mount.module);
      }
    }

    for (const object of this.cargoContents) {
      if (object instanceof Module) modules.push(object);
    }

    return modules;
  }

  get moduleStates(): ModuleState[] {
    const mounts = this.mounts;

    return this.modules.map((module) => ({
      id: module.id,
      type: moduleTypes.indexOf(module.constructor as typeof Module),
      ...(module.chargeCooldown > 0 && {
        chargeCooldown: module.chargeCooldown,
      }),
      ...(module.fireCooldown > 0 && { fireCooldown: module.fireCooldown }),
      ...(module.aimRotation !== 0 && { aimRotation: module.aimRotation }),
      mount: mounts.indexOf(module.mount),
      health: module.mount ? module.mount.health : module.health,
      ...(module.mount?.healthActivated !== undefined && {
        healthActivated: module.mount.healthActivated,
      }),
      shades: module.shades,
      segments: this.segmentsAtMount(module.mount)
        .filter((segment) => segment.module === module)
        .map((segment) => ({
          active: segment.active,
          activationProgress: segment.activationProgress,
        })),
    }));
  }

  set moduleStates(states: ModuleState[]) {
    const previous = this.modules;
    const mounts = this.mounts;

    const unchanged =
      previous.length === states.length &&
      states.every((state, index) => {
        const module = previous[index];

        return (
          (state.id === undefined || module.id === state.id) &&
          moduleTypes.indexOf(module.constructor as typeof Module) ===
            state.type &&
          mounts.indexOf(module.mount) === state.mount
        );
      });

    if (!unchanged) {
      mounts.forEach((mount) => this.fit(0, mount));
      this.cargoContents = this.cargoContents.filter(
        (object) => !(object instanceof Module),
      );
    }

    states.forEach((state, index) => {
      const Type = moduleTypes[state.type];

      if (!Type) throw new Error('Unknown ship module');
      const module: Module = unchanged ? previous[index] : new Type();

      if (state.id !== undefined) module.id = state.id;
      module.health = state.mount >= 0 ? Type.health : state.health;
      module.fireCooldown = state.fireCooldown ?? 0;
      module.chargeCooldown = state.chargeCooldown ?? 0;

      const aimRotation = state.aimRotation ?? 0;

      module.aimRotation = module.turret
        ? aimRotation
        : approach(0, aimRotation, module.aimLimit ?? 0);

      module.shades = state.shades;

      if (state.mount >= 0) {
        const mount = mounts[state.mount];

        if (mount) {
          if (!unchanged) this.fit(module, mount);
          mount.health =
            (module.health || module.healthActivated) && state.health;
          mount.healthActivated =
            state.healthActivated ?? module.healthActivated;

          this.segmentsAtMount(mount).forEach((segment, index) =>
            Object.assign(segment, state.segments[index], {
              shades: module.shades || this.shades,
            }),
          );
        }
      } else if (!unchanged) {
        this.cargoContents.push(module);
      }
    });

    this.updateFlightMode();
  }

  momentum(position: Vec.Value) {
    const offset = Vec.subtract(position, this.position);

    return Vec.create(-offset.y * this.spin, offset.x * this.spin);
  }

  get mounts() {
    const mounts: Mount[] = [];
    const segments = this.segments;

    for (let index = 0; index < segments.length; index++) {
      const segmentMounts = segments[index].mounts;

      for (let at = 0; segmentMounts && at < segmentMounts.length; at++) {
        mounts.push(segmentMounts[at]);
      }
    }

    return mounts;
  }

  render({
    scenery = [],
    poses,
    zIndex = renderingLayers.shipHull,
    draw,
    drawHull,
    pose = this,
  }: CraftRenderOptions = {}) {
    this.updateFlightMode();
    const { ctx } = game;
    const glow =
      zIndex === renderingLayers.glowBelowShips ||
      zIndex === renderingLayers.glowAboveShips;

    super.render({
      pose,
      draw: () => {
        ctx.lineJoin = 'bevel';
        ctx.lineWidth = objectLineWidth;

        // @ifdef DEBUG
        if (glow || lights) {
          // @endif
          if (
            !this.decay &&
            (zIndex === renderingLayers.stationFloor ||
              zIndex === renderingLayers.modulesBelowShipHull ||
              glow)
          ) {
            this.segments.forEach((segment) => {
              if (
                (glow && segment.zIndex !== zIndex - 1) ||
                !(glow
                  ? segment.module.renderGlow
                  : (segment.beam ?? segment.module.beam)) ||
                (!segment.activationProgress &&
                  !(
                    segment.module.forwardThrust &&
                    (segment.phase || segment.flare?.width)
                  ) &&
                  (!glow || segment.module.forwardThrust)) ||
                (segment.mount || segment).health < 1
              ) {
                return;
              }

              ctx.save();
              ctx.translate(segment.localPosition.x, segment.localPosition.y);

              if (zIndex === renderingLayers.stationFloor) {
                segment.prism = traceBeam(pose, segment, scenery, this, poses);
              }

              if (glow) {
                segment.module.renderGlow({ segment, craft: this });
              } else {
                if (zIndex === renderingLayers.stationFloor) {
                  collectSpectrum(ctx, segment, segment.prism, pose);
                } else {
                  drawInside(ctx, segment, segment.prism);
                }
              }

              ctx.restore();
            });
          }
          // @ifdef DEBUG
        }
        // @endif

        draw?.();

        this.segments.forEach((segment) => {
          const health = (segment.mount || segment).health;

          if (segment.zIndex !== zIndex || health < 1) return;

          ctx.save();
          ctx.translate(segment.localPosition.x, segment.localPosition.y);

          segment.shades ||= segment.module.shades || this.shades;

          if (!this.decay && segment.module instanceof Module) {
            segment.module.render({ segment, craft: this, scenery, pose });
          } else if (drawHull) {
            drawHull({ segment, health, pose });
          } else {
            this.renderHull({ segment, health });
          }

          ctx.restore();
        });
      },
    });
  }

  /*
   * Detached hulls use the bare Craft presentation.
   */
  private renderHull({
    segment,
    health,
  }: {
    segment: Segment;
    health: number;
  }) {
    const { ctx } = game;
    const worn =
      segment.fillShade ??
      (health < (segment.module.health || segment.module.healthActivated) / 2
        ? 0
        : +!!segment.hull);

    const color = segment.fillShade === undefined ? segment.color : undefined;

    ctx.fillStyle =
      segment.fillAlpha !== undefined
        ? withAlpha({
            color: color ?? segment.shades[2],
            alpha: segment.fillAlpha,
          })
        : (color ?? segment.shades[worn]);

    ctx.strokeStyle = segment.shades[2];
    drawSegment({ ctx, segment });
  }

  segmentsAtMount(mount: Mount) {
    return this.segments.filter((segment) => segment.mount === mount);
  }

  setModuleActive({
    module,
    active: enabled,
  }: {
    module: typeof Module;
    active: boolean;
  }) {
    this.segments.forEach((segment) => {
      if (segment.module instanceof module) {
        this.setSegmentActive(segment, Number(enabled));
      }
    });
  }

  get flightBoostFactor() {
    return flightStateOf(this).controllers.reduce(
      (boost, segment) =>
        Math.max(
          boost,
          1 + controllerProgress(segment) * (segment.module.flightBoost - 1),
        ),
      1,
    );
  }

  /*
   * Moving roots carry their directed descendants and fitted modules together.
   * The authored geometry stays immutable; offsets also feed ordinary colliders.
   */
  updateFlightMode() {
    const offsets = flightOffsetsOf(this.hullSegments);

    if (!offsets) return;
    const state = flightStateOf(this);
    const progress = state.controllers.reduce(
      (value, segment) => Math.max(value, controllerProgress(segment)),
      0,
    );

    if (state.progress === progress) return;
    state.progress = progress;

    this.segments.forEach((segment) => {
      if (!segment.hull) return;
      const offset = offsets[this.hullSegments.indexOf(segment.module)];

      if (!offset) return;
      const base = segment.module.localPosition;
      const x = (base?.x || 0) + offset.x * progress;
      const y = (base?.y || 0) + offset.y * progress;

      if (segment.localPosition.x !== x || segment.localPosition.y !== y) {
        // Checkpoints retain vector references, so changed poses need new ones.
        segment.localPosition = Vec.create(x, y);
      }

      segment.mounts?.forEach((mount) => {
        const point =
          mount.mountPoints.find(
            ({ fits }) =>
              mount.module &&
              fits.includes(mount.module.constructor as typeof Module),
          ) || mount.mountPoints[0];

        const position = Vec.create(point.x + x, point.y + y);
        const delta = Vec.subtract(position, mount.localPosition);

        if (!delta.x && !delta.y) return;
        mount.localPosition = position;

        this.segmentsAtMount(mount).forEach((part) => {
          part.localPosition = Vec.add(part.localPosition, delta);
        });
      });
    });
  }

  /**
   * Throw a group of this ship's segments off as a loose body of its own:
   * rebased around `origin`, carrying the motion it had while attached, and
   * shoved clear along `away`.
   *
   * origin: The fragment's own center, in this ship's frame.
   * segments: The segments it takes with it.
   * own: What each copied segment overrides of its original.
   * away: Which way it is pushed, in this ship's frame.
   */
  spawn(
    origin: Vec.Value,
    segments: Segment[],
    own: Partial<Segment>,
    away = origin,
  ) {
    const position = Vec.add(this.position, rotatePoint(origin, this.rotation));
    const velocity = Vec.add(this.velocity, this.momentum(position));

    const fragment = new Craft({
      id: this.world ? entityId(this.world) : undefined,
      world: this.world,
      // World fragments enter the scene after snapshot reconciliation.
      collections: this.world ? [] : this.collections,
      random: this.random,
      shades: own.shades || this.shades,
      velocity,
      rotation: this.rotation,
      segments: segments.map((segment) =>
        Object.assign(Object.create(segment), {
          ...own,
          collider: 0,
          localPosition:
            own.localPosition || Vec.subtract(segment.localPosition, origin),
        }),
      ),
      spin: this.spin,
      position,
    });

    applyForce(
      fragment,
      Vec.scale(Vec.normalize(rotatePoint(away, this.rotation)), 30),
      this.random.next() - 0.5,
    );

    fragment.add();
    return fragment;
  }

  toggle(craftModule: typeof Module) {
    this.segments.forEach((segment) => {
      if (segment.module instanceof craftModule) {
        this.setSegmentActive(segment, 1 - segment.active);
      }
    });
  }

  update(dt: number) {
    this.updateModules(dt);

    super.update(dt);

    // A stale contact can still nudge a ship the same update it docks; keep
    // it pinned in the center while local movement carries its arrival angle.
    if (this.dockedTo) {
      const station =
        typeof this.dockedTo === 'number'
          ? this.world?.entities.get(this.dockedTo)
          : this.dockedTo;

      if (station) {
        Vec.set(this.position, station.position);
      }

      Vec.set(this.velocity, Vec.create());
      this.spin = 0;
    }

    // Hydrated player ships can have lost all cores already.
    if (
      this.cockpit ||
      this.playerNumber !== undefined ||
      this.kind === 'ship'
    ) {
      // Count first; most ticks nothing is broken and nothing is allocated.
      const segments = this.segments;
      let brokenMount = false;
      let brokenHull = false;
      let cores = 0;

      for (let index = 0; index < segments.length; index++) {
        const { hull, health, core, mounts } = segments[index];

        for (let at = 0; mounts && at < mounts.length; at++) {
          brokenMount ||= !!mounts[at].module && mounts[at].health < 1;
        }

        if (hull) {
          if (health < 1) {
            brokenHull = true;
          } else if (core) {
            cores++;
          }
        }
      }

      const missingEssential = this.hullSegments.some(
        (plan) =>
          plan.essential &&
          !segments.some(
            (segment) =>
              segment.hull && segment.module === plan && !(segment.health < 1),
          ),
      );

      if (!brokenMount && cores > 0 && !brokenHull && !missingEssential) return;
      this.mounts
        .filter(({ health, module }) => module && health < 1)
        .forEach((mount) => this.detach(mount));
      const all = this.segments.filter(({ hull }) => hull);
      const hulls = all.filter(({ health }) => !(health < 1));
      // Keep a surviving core section alive when the engine section is lost.
      const lost = missingEssential || !hulls.some(({ core }) => core);

      if (!lost && (!this.cockpit || this.cockpit.health < 1)) {
        this.cockpit = hulls.find(({ core }) => core);
      }

      if (lost || hulls.length < all.length) {
        const broken = all.filter((segment) => !hulls.includes(segment));

        broken.forEach((segment) => this.destroyed?.(segment.module));
        this.fracture(broken, true, true);
        this.fracture(hulls, lost);
      }
    }
  }

  setSegmentActive(segment: Segment, active: number) {
    const module = segment.module;

    if (
      active &&
      module.rechargeDuration &&
      (segment.mount.healthActivated <= 0 ||
        (!segment.active &&
          segment.mount.healthActivated < module.healthActivated - 1e-9))
    ) {
      active = 0;
    }

    const duration = module.dischargeDuration;

    if (duration && segment.active !== active) {
      const ratio = 1 + duration * segment.rate;

      if (active) {
        segment.activationProgress = Math.min(
          1,
          segment.activationProgress * ratio,
        );
      } else if (segment.activationProgress !== 1) {
        segment.activationProgress /= ratio;
      }
    }

    segment.active = active;
  }

  modulePower(_module: Module) {
    return 1;
  }

  moduleFiring(_module: Module) {
    return Boolean(this.firing);
  }

  updateModules(dt: number) {
    if (this.dockedTo) {
      this.segments.forEach((segment) => this.setSegmentActive(segment, 0));
    }

    this.modules.forEach((module) => {
      if (this.dockedTo && module.mount && module.behavior === 'weapon') {
        module.fireCooldown = Math.max(0, (module.fireCooldown || 0) - dt);
      }

      if (
        !module.rechargeDuration ||
        !module.mount ||
        module.mount.health < 1
      ) {
        return;
      }

      const segments = this.segmentsAtMount(module.mount);

      if (module.mount.healthActivated <= 0) {
        segments.forEach((segment) => {
          segment.active = 0;

          if (segment.covers) segment.activationProgress = 0;
        });
      }

      if (segments.every((segment) => !segment.active)) {
        module.mount.healthActivated = Math.min(
          module.healthActivated,
          module.mount.healthActivated +
            (module.healthActivated * dt * this.modulePower(module)) /
              module.rechargeDuration,
        );
      }
    });

    this.segments.forEach((segment) => {
      const target = !((segment.mount || segment).health < 1)
        ? segment.active * this.modulePower(segment.module)
        : 0;

      const previousProgress = segment.activationProgress;

      segment.activationProgress = approach(
        previousProgress,
        target,
        dt *
          (target === 0 && segment.module.dischargeDuration
            ? 1 / (1 / segment.rate + segment.module.dischargeDuration)
            : segment.rate),
      );

      const module = segment.module;

      if (
        module.chargeDuration &&
        this.segments.find((candidate) => candidate.mount === segment.mount) ===
          segment
      ) {
        const readyTime = Math.max(
          0,
          dt - (1 - previousProgress) / segment.rate,
        );

        module.chargeCooldown =
          target === 1 && segment.activationProgress === 1
            ? Math.max(0, module.chargeCooldown - readyTime)
            : module.chargeDuration;
      }

      if (segment.covers && segment.activationProgress > previousProgress) {
        segment.expandingTick = this.world?.tick;
      }
    });

    this.updateFlightMode();
  }

  updateVisual(dt: number) {
    this.updateFlightMode();
    const previous = visualPhases.get(this);
    const phases = new Map<number, ModuleVisualState[]>();

    this.mounts.forEach(({ module }) => {
      if (!module || !module.updateVisual) return;
      const segments = this.segmentsAtMount(module.mount);
      const key = module.id;
      const stored = previous?.get(key);

      segments.forEach((segment, index) => {
        Object.assign(segment, stored?.[index]);
      });

      module.updateVisual({ dt, segments, craft: this });
      phases.set(
        key,
        segments.map(({ phase, flare }) => ({ phase, flare })),
      );
    });

    visualPhases.set(this, phases);
  }

  /*
   * Display prediction reuses solved mechanics between frames. Draw its modules
   * with the source craft's current presentation rather than tick-old copies.
   */
  syncVisualState(source: Craft) {
    const states = visualPhases.get(source);

    if (!states || source === this) return;

    this.mounts.forEach(({ module }) => {
      if (!module) return;
      const stored = states.get(module.id);

      if (!stored) return;

      this.segmentsAtMount(module.mount).forEach((segment, index) => {
        Object.assign(segment, stored[index]);
      });
    });
  }

  get wreckage(): WreckageSegment[] | undefined {
    return this.decay
      ? this.segments.map((segment) => ({
          shapeOutline:
            typeof segment.points === 'function'
              ? segment.points(segment)
              : segment.points,
          radius: segment.radius?.(segment) || 0,
          offset: segment.localPosition,
          health: (segment.mount || segment).health,
          fillShade: segment.fillShade,
          color: segment.fillShade === undefined ? segment.color : undefined,
          stroke: segment.shapeOutline,
        }))
      : undefined;
  }
}
