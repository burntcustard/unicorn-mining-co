import { drawHullSegment } from './hull-rendering';
import { autogunAmmo } from '../../specs/items';
import { Laser } from './modules/laser';
import { Weapon } from './modules/weapon';
import { Projectile } from './projectile';
import { addEntity, entityId } from '../simulation/world';
import { applyForce } from '../physics/apply-force';
import { movePoint, rotatePoint } from '../utilities/geometry';
import { game } from '../game';
import { shipSpecsById, type ShipId } from '../../specs/ships';
import { type ShipSpec } from '../../specs/ships/types';
import { flight } from '../../specs/control-ship';
import { portalSpec } from '../../specs/portal';
import { easeProgress } from '../utilities/ease';
import * as Vec from '../utilities/vector';
import { Craft, type CraftRenderOptions } from './craft';
import { approach } from '../utilities/approach';
import { type Contact } from '../collision/types';
import { type SimulationEvent } from '../protocol/events';
import { type SimulationWorld } from '../simulation/world';
import { type Mount, type Segment } from '../types';
import { HornDrill } from './modules/horn-drill';
import { CargoHatch } from './modules/cargo-hatch';
import { moduleTypes, moduleTypesById } from './modules/index';
import { stationModuleIds } from '../../specs/modules';
import { Module, moduleMaximumHealth } from './modules/module';
import { Item } from './item';
import { paintColors } from '../../specs/colors';
import { type player as localPlayer } from '../player';
import { type CraftAction, type ReplicatedEntity } from '../protocol/network';
import { simulationStep } from '../../specs/simulation';
import { interpolatePose } from '../utilities/interpolate-pose';

export type PredictedShot = {
  projectile: Projectile;
  weapon: Weapon;
  position: Vec.Value;
  velocity: Vec.Value;
  offset: number;
  deadline: number;
  health: number;
};

export type ShotObserver = (shot: PredictedShot) => void;

const thrusterMountCounts = new WeakMap<object, number>();

const projectileMuzzleDistance = (weapon: Weapon) =>
  weapon.barrelLength + weapon.projectile.radius + 1;

type DockActionRequest =
  | Exclude<CraftAction, { action: 'buy' }>
  | { action: 'buy'; module: number; moduleId?: number; mount?: number };

type ShipRepairState = Pick<ReplicatedEntity, 'hullHealth' | 'modules'>;

export class Ship extends Craft {
  declare name: string;
  declare npcState?: string;
  // Resist collision torque without changing the pilot's steering response.
  static angularInertiaScale = flight.angularInertiaScale;
  kind = 'ship';
  firing = false;
  thrustBoostHeld = false;
  declare targetId?: number;
  declare fuelCapacity: number;
  declare angularThrust: number;
  declare hullMass: number;
  fuel: number;
  storedPower = 0;
  thrusterPower = 1;
  systemsPower = 1;

  triggerThrustBoost(pressed: boolean) {
    const previous = this.thrustBoostHeld;

    this.thrustBoostHeld = pressed;

    if (
      !pressed ||
      previous ||
      this.dead ||
      !this.cockpit ||
      this.dockedTo ||
      this.transitTime ||
      this.launching ||
      this.fuel <= 0 ||
      !this.rawForwardThrust ||
      this.systemsPower <= 0
    ) {
      return;
    }

    const boosters = this.mounts.filter(
      (mount): mount is Mount & { module: Module } =>
        Boolean(mount.module && mount.module.booster),
    );

    if (boosters.some(({ module }) => module.fireCooldown > 1e-9)) return;
    const ready = boosters.filter(
      ({ module, health, hull }) =>
        health >= 1 &&
        hull.health >= 1 &&
        (module.chargeCooldown || 0) <=
          (module.booster.charges - 1) * module.booster.recharge + 1e-9,
    );

    if (!ready.length) return;

    for (const mount of boosters) {
      const module = mount.module;
      const booster = module.booster;
      const active = ready.includes(mount);

      module.fireCooldown = booster.duration + booster.cooldown;

      if (active) {
        module.chargeCooldown = Math.min(
          booster.charges * booster.recharge,
          (module.chargeCooldown || 0) + booster.recharge,
        );
      }

      for (const segment of this.segmentsAtMount(mount)) {
        this.setSegmentActive(segment, Number(active));
      }
    }
  }

  get thrustBoostFactor() {
    return this.thrustBoosterMultiplier(false);
  }

  get thrustBoostSpeedFactor() {
    return this.thrustBoosterMultiplier(true);
  }

  private thrustBoosterMultiplier(speedLimit: boolean) {
    if (this.dead || this.dockedTo || this.transitTime) return 1;

    return this.mounts.reduce((factor, mount) => {
      const module = mount.module;

      if (!module || !module.booster) return factor;
      const booster = module.booster;
      const ramp = booster.rampDuration
        ? Math.max(
            0,
            Math.min(
              1,
              (booster.duration + booster.cooldown - module.fireCooldown) /
                booster.rampDuration,
            ),
          )
        : 1;
      let boost = 1;

      if (!speedLimit) {
        boost = Number(module.fireCooldown > booster.cooldown + 1e-9);
      } else if (booster.cooldown > 0) {
        boost = Math.min(1, module.fireCooldown / booster.cooldown);
      }

      const progress = ramp * boost;

      return mount.health >= 1 &&
        mount.hull.health >= 1 &&
        module.fireCooldown > 1e-9 &&
        this.segmentsAtMount(mount).some((segment) => segment.active === 1)
        ? factor *
            (1 + (booster.multiplier - 1) * progress * this.modulePower(module))
        : factor;
    }, 1);
  }

  updateThrustBoosters(dt: number) {
    for (const mount of this.mounts) {
      const module = mount.module;

      if (!module || !module.booster) continue;

      const segments = this.segmentsAtMount(mount);
      const boostRemaining = segments.some((segment) => segment.active === 1)
        ? Math.max(0, module.fireCooldown - module.booster.cooldown)
        : 0;
      const rechargeTime = Math.max(0, dt - boostRemaining);

      module.fireCooldown = Math.max(0, (module.fireCooldown || 0) - dt);

      if (mount.health >= 1 && mount.hull.health >= 1) {
        module.chargeCooldown = Math.max(
          0,
          (module.chargeCooldown || 0) -
            rechargeTime * this.modulePower(module),
        );
      }

      if (
        module.fireCooldown <= 1e-9 ||
        this.dead ||
        this.dockedTo ||
        this.transitTime ||
        mount.health < 1 ||
        mount.hull.health < 1
      ) {
        for (const segment of segments) {
          this.setSegmentActive(segment, 0);
        }
      }
    }
  }

  override updateModules(dt: number) {
    this.updateThrustBoosters(dt);
    super.updateModules(dt);
  }

  get powerEntries() {
    return this.mounts.flatMap(({ module, health, healthActivated }) => {
      if (!module || health < 1) return [];
      const active =
        module.forwardThrust ||
        ((!module.booster ||
          module.fireCooldown > module.booster.cooldown + 1e-9) &&
          this.segments.some(
            (segment) => segment.module === module && segment.active,
          ));
      const firing =
        module.powerFiring &&
        this.moduleFiring(module) &&
        !this.dead &&
        !this.dockedTo &&
        !this.launching &&
        this.segments.some(
          (segment) =>
            segment.module === module &&
            segment.active === 1 &&
            segment.activationProgress === 1,
        );
      const charging =
        ((active || !module.chargeDuration) && module.chargeCooldown > 1e-9) ||
        (active && module.fireCooldown > 1e-9) ||
        (!active &&
          module.rechargeDuration &&
          healthActivated < module.healthActivated - 1e-9);

      let value: number;

      if (firing) {
        value = module.powerFiring;
      } else if (module.powerCharging && charging) {
        value = module.powerCharging;
      } else {
        value = active ? module.powerActivated : module.power;
      }

      return [{ module, value: value ?? 0 }];
    });
  }

  get powerGeneration() {
    return this.powerEntries.reduce(
      (sum, { module }) => sum + (module.powerGenerated || 0),
      0,
    );
  }

  get powerCapacity() {
    return this.powerEntries.reduce(
      (sum, { module }) => sum + (module.powerCapacity || 0),
      0,
    );
  }

  get powerUsage() {
    return this.powerEntries.reduce((sum, { value }) => sum + value, 0);
  }

  modulePower(module: Module) {
    return module.forwardThrust ? 1 : this.systemsPower;
  }

  /**
   * Supply other modules first, then share spare generation and stored energy
   * among thrusters. MW integrated over seconds gives MJ of stored energy.
   */
  updatePower(dt: number) {
    if (!(dt > 0)) return;
    let generation = 0;
    let capacity = 0;
    let systems = 0;
    let thrusters = 0;

    this.powerEntries.forEach(({ module, value }) => {
      generation += module.powerGenerated || 0;
      capacity += module.powerCapacity || 0;

      if (module.forwardThrust) {
        thrusters += value;
      } else {
        systems += value;
      }
    });

    const stored = Math.max(0, Math.min(capacity, this.storedPower));
    const available = generation + stored / dt;

    this.systemsPower = systems > 0 ? Math.min(1, available / systems) : 1;
    this.thrusterPower =
      thrusters > 0
        ? Math.max(0, Math.min(1, (available - systems) / thrusters))
        : 1;
    const supplied =
      systems * this.systemsPower + thrusters * this.thrusterPower;

    this.storedPower = Math.max(
      0,
      Math.min(capacity, stored + (generation - supplied) * dt),
    );
    this.fly(this.forward || 0, this.turn || 0);
  }

  get lowFuel() {
    return this.fuel < this.fuelCapacity * flight.lowFuelThreshold;
  }

  get fuelThrottle() {
    if (this.fuel <= 0) return 0;
    return this.lowFuel ? flight.lowFuelSpeed : 1;
  }

  get refuelCost() {
    const missing = this.fuelCapacity - this.fuel;

    return missing > 0.5 ? Math.ceil(missing * flight.fuelPrice) : 0;
  }

  refueled({
    previousFuel,
    fuel = this.fuel,
  }: {
    previousFuel?: number;
    fuel?: number;
  }) {
    return (
      previousFuel !== undefined &&
      previousFuel < this.fuelCapacity &&
      fuel === this.fuelCapacity
    );
  }

  repaired({
    previous,
    current,
  }: {
    previous: ShipRepairState;
    current: ShipRepairState;
  }) {
    const { hullHealth, modules } = current;

    if (
      !hullHealth ||
      (hullHealth === previous.hullHealth && modules === previous.modules) ||
      this.hullSegments.some(
        ({ health }, index) =>
          health !== undefined && !(hullHealth[index] >= health),
      )
    ) {
      return false;
    }

    const fittedModules = modules?.filter(({ mount }) => mount >= 0) || [];

    if (
      fittedModules.some(
        ({ type, health }) =>
          (health ?? 0) < (moduleMaximumHealth(moduleTypes[type]) || 0),
      )
    ) {
      return false;
    }

    return (
      this.hullSegments.some(
        ({ health }, index) =>
          health !== undefined &&
          (previous.hullHealth?.[index] ?? health) < health,
      ) ||
      fittedModules.some(
        ({ id, type, mount, health }) =>
          id !== undefined &&
          health !== undefined &&
          previous.modules?.some(
            (before) =>
              before.id === id &&
              before.type === type &&
              before.mount === mount &&
              before.health !== undefined &&
              before.health < health,
          ),
      )
    );
  }

  repairedPart({
    action,
    previous,
    current,
  }: {
    action: CraftAction;
    previous: ShipRepairState;
    current: ShipRepairState;
  }) {
    if (action.action === 'repairHull') {
      const index = action.hullIndex;
      const maximum = this.hullSegments[index]?.health;
      const before = previous.hullHealth?.[index];

      if (
        maximum !== undefined &&
        before !== undefined &&
        before < maximum &&
        current.hullHealth?.[index] === maximum
      ) {
        return `Hull ${String(index + 1).padStart(2, '0')}`;
      }
    } else if (action.action === 'repair' && action.moduleId !== undefined) {
      const module = current.modules?.find(
        ({ id, mount }) => id === action.moduleId && mount === action.mount,
      );

      if (!module) return;
      const Type = moduleTypes[module.type];
      const maximum = moduleMaximumHealth(Type);
      const before = previous.modules?.find(
        ({ id, type, mount }) =>
          id === module.id && type === module.type && mount >= 0,
      )?.health;

      if (
        before !== undefined &&
        before < maximum &&
        module.health === maximum
      ) {
        return Type.name;
      }
    }
  }

  consumeFuel(dt: number) {
    if (!this.cockpit || this.dockedTo || this.dead) return;
    const usage =
      this.thrusterTotal('fuel') *
      this.thrusterPower *
      Math.max(this.forward || 0, Math.abs(this.turn || 0) / 2);
    const reserve = this.fuelCapacity * flight.lowFuelThreshold;
    const normal = Math.min(Math.max(0, this.fuel - reserve), usage * dt);

    this.fuel = Math.max(
      0,
      this.fuel - normal - (usage * dt - normal) * flight.lowFuelUsage,
    );
  }

  /**
   * Apply one dock action to this ship. A local buy action gets its module ID
   * here; the server receives that ID and runs the same rules.
   */
  applyDockAction(
    action: DockActionRequest,
    player: Pick<typeof localPlayer, 'credits'>,
  ): CraftAction | undefined {
    const mount =
      'mount' in action && action.mount !== undefined
        ? this.mounts[action.mount]
        : undefined;

    const station = this.world?.entities.get(this.dockedTo) as
      | Craft
      | undefined;

    if (action.action === 'refuel') {
      const cost = this.refuelCost;

      if (station?.kind !== 'station' || !(cost > 0) || player.credits < cost) {
        return;
      }

      player.credits -= cost;
      this.fuel = this.fuelCapacity;
    } else if (action.action === 'buyStock') {
      const ids = action.objectIds;
      const objects = ids.map((id) =>
        station?.cargoContents.find((object) => object.id === id),
      );
      const cost = objects.reduce(
        (sum, object) => sum + (object?.price || 0),
        0,
      );

      if (
        !station ||
        !ids.length ||
        new Set(ids).size !== ids.length ||
        objects.some(
          (object) =>
            !object ||
            (object instanceof Module &&
              !stationModuleIds.includes(object.definitionId)),
        ) ||
        player.credits < cost ||
        this.cargoContents.length + ids.length > this.cargoSpace
      ) {
        return;
      }

      station.cargoContents = station.cargoContents.filter(
        (object) => !ids.includes(object.id),
      );
      this.cargoContents.push(...objects);
      player.credits -= cost;
    } else if (action.action === 'sell') {
      const ids = action.objectIds;

      if (
        !Array.isArray(ids) ||
        !ids.length ||
        ids.some((id) => !Number.isInteger(id)) ||
        new Set(ids).size !== ids.length
      ) {
        return;
      }

      const inventory = [...this.cargoContents, ...this.modules];
      const objects = ids.map((id) =>
        inventory.find((object) => object.id === id),
      );

      if (
        !objects.every(
          (object) =>
            object instanceof Module ||
            (object instanceof Item && !object.message),
        )
      ) {
        return;
      }

      objects.forEach((object) => {
        if (object instanceof Module && object.mount) {
          this.fit(0, object.mount);
        }
      });

      this.cargoContents = this.cargoContents.filter(
        (object) => !ids.includes(object.id),
      );

      if (station?.cargoContents) {
        objects.forEach((object) => {
          if (
            object instanceof Module &&
            !stationModuleIds.includes(object.definitionId)
          ) {
            return;
          }

          // Keep the ID usable for immediate buyback until the server assigns
          // a station ID and acknowledges the sale.
          station.cargoContents.push(object);
        });
      }

      player.credits += objects.reduce(
        (total, object) => total + (object.price || 0),
        0,
      );
    } else if (action.action === 'buyAmmo') {
      const item = station?.cargoContents.find(
        (object) => object.item === autogunAmmo,
      );

      if (!item) return;
      return (
        this.applyDockAction(
          { action: 'buyStock', objectIds: [item.id] },
          player,
        ) && action
      );
    } else if (action.action === 'buy') {
      const Type = moduleTypes[action.module];
      const objects = [...this.modules, ...this.cargoContents];

      if (
        !Type ||
        !stationModuleIds.includes(Type.definitionId) ||
        player.credits < Type.price ||
        (action.mount !== undefined
          ? !mount || mount.module || !mount.fits.includes(Type)
          : this.cargoContents.length >= this.cargoSpace) ||
        objects.some((object) => object.id === action.moduleId)
      ) {
        return;
      }

      // Restored server IDs share the negative range with local allocations.
      const module = new Type({
        id: action.moduleId ?? Math.min(0, ...objects.map(({ id }) => id)) - 1,
      });

      player.credits -= Type.price;

      if (mount) {
        this.fit(module, mount);
      } else {
        this.cargoContents.push(module);
      }

      return { ...action, moduleId: module.id };
    } else if (action.action === 'equip') {
      const module = this.modules.find(({ id }) => id === action.moduleId);

      if (!mount || !module || !mount.fits.includes(module.constructor)) return;
      this.fit(module, mount);
    } else if (action.action === 'repairHull') {
      const index = action.hullIndex;
      const plan = this.hullSegments[index];
      const health = this.hullHealth;
      const cost = plan?.health - Math.floor(health[index]);

      if (!Number.isInteger(index) || !(cost > 0) || player.credits < cost) {
        return;
      }

      player.credits -= cost;
      health[index] = plan.health;
      this.hullHealth = health;
    } else if (action.action === 'repair') {
      if (action.mount === undefined) {
        if (action.moduleId !== undefined) return;
        const cost = this.repairCost();

        if (!(cost > 0) || player.credits < cost) return;
        player.credits -= cost;
        this.fixHull();
      } else {
        if (!mount?.module || mount.module.id !== action.moduleId) return;
        const cost = this.repairCost(mount);

        if (!(cost > 0) || player.credits < cost) return;
        player.credits -= cost;
        mount.health = mount.module.health || mount.module.healthActivated;

        if (mount.module.health === 0) mount.healthActivated = mount.health;
      }
    } else if (action.action === 'paint') {
      const shades = paintColors[action.paint];
      let module: Module | 0 | undefined;

      if (action.moduleId !== undefined) {
        module =
          action.mount === undefined
            ? this.modules.find(({ id }) => id === action.moduleId)
            : mount?.module;
      }

      if (
        !shades ||
        (action.mount !== undefined &&
          (!mount?.module || mount.module.id !== action.moduleId)) ||
        (action.moduleId !== undefined && !module)
      ) {
        return;
      }

      if (module) {
        module.shades = shades;
      } else {
        this.shades = shades;
      }

      this.segments
        .filter((segment) =>
          module ? segment.module === module : segment.hull,
        )
        .forEach((segment) => (segment.shades = shades));
    } else if (action.action === 'remove') {
      if (!mount) return;
      this.fit(0, mount);
    } else {
      return;
    }

    return action;
  }

  constructor({
    shipType = 'mustang',
    spec = shipSpecsById.get(shipType),
    ...properties
  }: ConstructorParameters<typeof Craft>[0] & {
    shipType?: ShipId;
    spec?: ShipSpec;
  } = {}) {
    if (!spec) throw new Error(`Unknown ship spec: ${shipType}`);

    super({
      ...spec,
      ...properties,
    });

    this.fuel = properties.fuel ?? spec.fuelCapacity;
    this.storedPower = properties.storedPower ?? 0;
    this.updateMass();
    this.definitionId = shipType === 'mustang' ? undefined : shipType;
  }

  updateMass() {
    this.mass = this.mounts.reduce(
      (mass, mount) => mass + (mount.module ? mount.module.mass : 0),
      this.hullMass,
    );
  }

  get hullHealth() {
    return super.hullHealth;
  }

  set hullHealth(values: number[]) {
    super.hullHealth = values;
    this.updateMass();
  }

  fit(module: Module | 0, mount?: Mount) {
    super.fit(module, mount);
    this.updateMass();
  }

  fracture(hulls: Segment[], destroyed: boolean, wreckage?: boolean) {
    const fragments = super.fracture(hulls, destroyed, wreckage);

    if (!wreckage) this.updateMass();
    return fragments;
  }

  movementDrag() {
    return (this.drag ?? 0) / this.mass;
  }

  get stranded() {
    return (
      !this.dead &&
      !this.dockedTo &&
      !this.launching &&
      (!this.thrusterTotal('forward') || this.fuel <= 0) &&
      this.segments.some(
        (segment) => segment.hull && segment.core && !(segment.health < 1),
      )
    );
  }

  get engines(): Module[] {
    return this.modules.filter(
      (module) =>
        module.forwardThrust &&
        module.mount &&
        !(module.mount.health < 1) &&
        !(module.mount.hull.health < 1),
    );
  }

  get engine(): any {
    for (const segment of this.segments) {
      if (!segment.hull || !segment.mounts) continue;

      for (const mount of segment.mounts) {
        const module = mount.module;

        if (
          module &&
          module.forwardThrust &&
          module.mount &&
          !(module.mount.health < 1) &&
          !(mount.hull.health < 1)
        ) {
          return module;
        }
      }
    }

    return {};
  }

  get thrusterMountCount() {
    let count = thrusterMountCounts.get(this.hullSegments);

    if (count !== undefined) return count;
    count = 0;

    for (const segment of this.hullSegments) {
      for (const points of segment.mounts || []) {
        if (
          points.some((point) =>
            point.fits.some((id) => moduleTypesById.get(id).forwardThrust),
          )
        ) {
          count++;
        }
      }
    }

    thrusterMountCounts.set(this.hullSegments, count);
    return count;
  }

  thrusterTotal(kind: 'forward' | 'rotation' | 'fuel') {
    let total = 0;

    for (const segment of this.segments) {
      if (!segment.hull || !segment.mounts || segment.health < 1) continue;

      for (const { module, health } of segment.mounts) {
        if (!module || !module.forwardThrust || health < 1) continue;

        if (kind === 'forward') {
          total += module.forwardThrust;
        } else if (kind === 'rotation') {
          total += module.rotationalThrust || 0;
        } else {
          total += module.fuelUsage || 0;
        }
      }
    }

    return total;
  }

  fly(forward: number, turn: number) {
    this.forward = forward;
    this.turn = turn;

    this.segments.forEach((segment) => {
      if (!segment.module.forwardThrust) return;

      if (!turn) {
        segment.active = forward;
      } else if (segment.thrusterNozzleSide) {
        segment.active =
          turn === -segment.thrusterNozzleSide
            ? 1
            : forward * flight.steeringEase;
      } else {
        segment.active = Math.max(
          forward * (1 - Math.abs(turn) * (1 - flight.steeringEase)),
          Math.abs(turn) * flight.steeringEase,
        );
      }

      segment.active *=
        this.launchThrottle * this.fuelThrottle * this.thrusterPower;
    });
  }

  get rawForwardThrust() {
    return this.thrusterTotal('forward');
  }

  get rawRotationalThrust() {
    return this.thrusterTotal('rotation');
  }

  get forwardThrust() {
    const mountCount = this.thrusterMountCount;

    if (!mountCount) return 0;
    return (
      (this.thrusterTotal('forward') / mountCount) *
      this.launchThrottle ** 2 *
      this.fuelThrottle *
      this.thrusterPower *
      this.flightBoostFactor *
      this.thrustBoostFactor
    );
  }

  handleContacts({
    contacts,
    events,
    world,
    dt,
  }: {
    contacts: Contact[];
    events: SimulationEvent[];
    world: SimulationWorld;
    dt: number;
  }) {
    const drillTips = new Map<
      Segment,
      {
        contact: Contact;
        drillTip: Contact['collider'];
        target: Contact['collider'];
      }
    >();

    contacts.forEach((contact) => {
      const { collider, other } = contact;
      const own = collider.owner === this ? collider : other;

      if (own.owner !== this) return;

      if (own.segment?.module instanceof CargoHatch) {
        own.segment.module.collect({ ship: this, contact, events, world });
      }

      const drillTip = own;

      if (
        !drillTip.segment ||
        !(drillTip.segment.module instanceof HornDrill) ||
        !this.isDrillTip(drillTip)
      ) {
        return;
      }

      const target = drillTip === collider ? other : collider;
      const current = drillTips.get(drillTip.segment);

      if (!current || contact.depth > current.contact.depth) {
        drillTips.set(drillTip.segment, { contact, drillTip, target });
      }
    });

    drillTips.forEach(({ contact, drillTip, target }) => {
      (drillTip.segment!.module as HornDrill).drill({
        ship: this,
        segment: drillTip.segment!,
        target,
        position: contact.point,
        events,
        world,
        dt,
      });
    });
  }

  get hullHealthTotal() {
    return this.segments
      .filter(({ hull }) => hull)
      .reduce((total, segment) => total + segment.health, 0);
  }

  get hullMaxHealth() {
    return this.hullSegments.reduce(
      (total, segment) => total + (segment.health ?? 0),
      0,
    );
  }

  // Half-size nozzles retain the original quarter-thrust launch coast.
  // Return to full power for the last 0.05 seconds of launch.
  get launchThrottle() {
    return this.launching > flight.launchHalfThreshold &&
      this.launching <= flight.launchHalfEnd
      ? flight.launchThrottle
      : 1;
  }

  // Only a crewed ship flies: wreckage and stations have no cockpit to fly from
  get maxSpeed() {
    return (
      (this.cockpit &&
        ((flight.speedPerThrust * this.forwardThrust) /
          this.thrustBoostFactor) *
          this.thrustBoostSpeedFactor) ||
      flight.uncrewedMaxSpeed
    );
  }

  render(options: CraftRenderOptions = {}) {
    const { ctx } = game;
    const pose = options.pose || this;
    const scaleDuration = portalSpec.transitScaleDuration / 1000;
    let scale = 1;

    if (this.transitTime < 0) {
      scale = Math.min(1, -this.transitTime / scaleDuration);
    } else if (this.transitTime > 0) {
      const remaining =
        scaleDuration +
        portalSpec.arrivalHoldDuration / 1000 -
        this.transitTime;

      scale = Math.max(0, Math.min(1, remaining / scaleDuration));
    }

    const eased = easeProgress(scale);

    if (eased < 1e-8) return;
    ctx.save();
    ctx.translate(pose.position.x, pose.position.y);
    ctx.scale(eased, eased);
    ctx.translate(-pose.position.x, -pose.position.y);

    super.render({
      ...options,
      drawHull: (options) => drawHullSegment({ ctx, ...options }),
    });

    ctx.restore();
  }

  repairCost(mount?: Mount) {
    if (!mount) return this.hullMaxHealth - (this.hullHealthTotal | 0);
    return mount.module
      ? (mount.module.health || mount.module.healthActivated) -
          ((mount.health ?? 0) | 0)
      : 0;
  }

  get rotationalThrust() {
    const mountCount = this.thrusterMountCount;

    if (!mountCount) return 0;
    return (
      (this.thrusterTotal('rotation') / mountCount) *
      this.launchThrottle ** 2 *
      this.fuelThrottle *
      this.thrusterPower *
      this.flightBoostFactor *
      this.thrustBoostFactor
    );
  }

  get thrust() {
    return this.forward || 0;
  }

  set thrust(value: number) {
    this.fly(value, this.turn || 0);
  }

  resolveLasers(dt: number, events: SimulationEvent[]) {
    for (const module of this.modules) {
      if (module instanceof Laser) module.resolveHits(this, dt, events);
    }
  }

  updateWeaponAim(dt: number) {
    if (!this.world || this.dead) return;
    const target = this.world.entities.get(this.targetId);
    let targetPosition: Vec.Value | undefined;
    let relativeVelocity: Vec.Value | undefined;

    if (target && target !== this && !target.dead && !target.buried) {
      targetPosition =
        target instanceof Ship ? target.hullTargetPosition() : target.position;
    }

    for (const module of this.modules) {
      if (
        !(module instanceof Weapon || module instanceof Laser) ||
        !module.mount ||
        module.mount.health <= 0
      ) {
        continue;
      }

      const aimLimit = module.aimLimit ?? 0;

      if (!module.turret && aimLimit <= 0) {
        module.aimRotation = 0;
        continue;
      }

      const active = this.segments.some(
        (segment) => segment.module === module && segment.active === 1,
      );

      if (module.turret && !active) continue;
      let angle = 0;

      if (active && targetPosition) {
        const position = Vec.add(
          this.position,
          rotatePoint(module.mount.localPosition, this.rotation),
        );
        const direction = Vec.subtract(targetPosition, position);

        if (module instanceof Weapon && !module.turret) {
          const speed = module.projectile.speed;
          const muzzleDistance = projectileMuzzleDistance(module);
          const distanceSquared =
            Vec.lengthSquared(direction) - muzzleDistance * muzzleDistance;

          if (speed > 0 && distanceSquared > 0) {
            relativeVelocity ??= Vec.subtract(target.velocity, this.velocity);

            // Include the launch offset along the projectile's eventual heading.
            const velocitySquared =
              speed * speed - Vec.lengthSquared(relativeVelocity);
            const along =
              Vec.dot(direction, relativeVelocity) - muzzleDistance * speed;
            const denominator =
              Math.sqrt(along * along + velocitySquared * distanceSquared) -
              along;

            if (denominator > 0) {
              Vec.addScaled(
                direction,
                relativeVelocity,
                distanceSquared / denominator,
                direction,
              );
            }
          }
        }

        if (module.turret || direction.x || direction.y) {
          angle = Math.atan2(direction.y, direction.x) - this.rotation;
        }
      }

      if (!module.turret) {
        const bearing = Math.atan2(Math.sin(angle), Math.cos(angle));
        const desiredAim = Math.abs(bearing) <= aimLimit ? bearing : 0;
        // Match the thruster flare's easing, settling in about 200 ms.
        const offset = (module.aimRotation - desiredAim) * Math.exp(-15 * dt);

        module.aimRotation =
          Math.abs(offset) < 0.001 ? desiredAim : desiredAim + offset;
        continue;
      }

      const difference = angle - module.aimRotation;
      const turn = approach(
        0,
        Math.atan2(Math.sin(difference), Math.cos(difference)),
        module.turretTurnRate * dt,
      );
      const rotation = module.aimRotation + turn;

      module.aimRotation = Math.atan2(Math.sin(rotation), Math.cos(rotation));
    }
  }

  fireWeapons(
    dt: number,
    preview?: {
      onShot: ShotObserver;
      offset: number;
      startPose: {
        position: Vec.Value;
        velocity: Vec.Value;
        rotation: number;
        spin: number;
      };
      ready: Map<Weapon, boolean>;
    },
  ) {
    if (
      !this.world ||
      this.playerNumber === undefined ||
      !this.world.players.has(this.playerNumber) ||
      this.dead ||
      this.dockedTo ||
      this.launching
    ) {
      return;
    }

    for (const module of this.modules) {
      if (!(module instanceof Weapon) || !module.mount) continue;
      module.fireCooldown -= dt;
      const active = this.segments.some(
        (segment) =>
          segment.module === module &&
          segment.active &&
          segment.activationProgress === 1 &&
          segment.mount.health > 0,
      );

      if (
        !this.moduleFiring(module) ||
        !active ||
        module.chargeCooldown > 1e-9
      ) {
        module.fireCooldown = Math.max(0, module.fireCooldown);
        continue;
      }

      while (module.fireCooldown <= 1e-9) {
        if (module.ammo !== undefined) {
          const index = this.cargoContents.findIndex(
            (item) => item.resource === module.ammo.resource && item.rounds > 0,
          );

          if (index < 0) {
            module.fireCooldown = 0;
            break;
          }

          if (!--this.cargoContents[index].rounds) {
            this.cargoContents.splice(index, 1);
          }
        }

        const position = Vec.add(
          this.position,
          rotatePoint(
            module.muzzlePosition({
              distance: projectileMuzzleDistance(module),
            }),
            this.rotation,
          ),
        );

        const velocity = Vec.add(
          this.velocity,
          rotatePoint(
            Vec.create(module.projectile.speed, 0),
            this.rotation + module.aimRotation,
          ),
        );

        const projectile = addEntity(
          this.world,
          new Projectile(module.definitionId, {
            id: entityId(this.world),
            world: this.world,
            position,
            velocity,
            playerNumber: this.playerNumber,
          }),
        );

        if (preview) {
          // Normal mechanics still spawn at the segment endpoint. Only the
          // isolated display trace can reveal an already-ready shot earlier.
          // A deployment or charge completed inside this segment is not exposed
          // until its end; power-dependent readiness is not guessed backward.
          const birth = preview.ready.get(module)
            ? Math.max(0, dt + module.fireCooldown)
            : dt;
          const fraction = dt ? Math.min(1, birth / dt) : 1;

          const pose = interpolatePose({
            from: preview.startPose,
            to: this,
            fraction,
            dt,
          });

          preview.onShot({
            projectile,
            health: projectile.health,
            weapon: module,
            position: Vec.add(
              pose.position,
              rotatePoint(
                Vec.subtract(position, this.position),
                pose.rotation - this.rotation,
              ),
            ),
            velocity: Vec.add(
              Vec.addScaled(
                preview.startPose.velocity,
                Vec.subtract(this.velocity, preview.startPose.velocity),
                fraction,
              ),
              rotatePoint(
                Vec.subtract(velocity, this.velocity),
                pose.rotation - this.rotation,
              ),
            ),
            offset: preview.offset + birth,
            deadline:
              this.world.tick * simulationStep +
              preview.offset +
              dt +
              module.fireCooldown +
              module.fireInterval,
          });
        }

        if (module.recoil) {
          applyForce(
            this,
            rotatePoint(
              Vec.create(-module.recoil, 0),
              this.rotation + module.aimRotation,
            ),
          );
        }

        module.fireCooldown += module.fireInterval;
      }
    }
  }

  update(dt: number, preview?: { onShot: ShotObserver; offset: number }) {
    const shotState = preview && {
      ...preview,
      startPose: {
        position: Vec.clone(this.position),
        velocity: Vec.clone(this.velocity),
        rotation: this.rotation,
        spin: this.spin,
      },
      ready: new Map(
        this.modules
          .filter((module): module is Weapon => module instanceof Weapon)
          .map((module) => [
            module,
            module.chargeCooldown <= 1e-9 &&
              this.segments.some(
                (segment) =>
                  segment.module === module &&
                  segment.active === 1 &&
                  segment.activationProgress === 1,
              ),
          ]),
      ),
    };

    this.updatePower(dt);

    if (this.transitTime) {
      const portal = this.world?.entities.get(this.transitGate);

      if (portal) {
        const remaining =
          -this.transitTime - portalSpec.transitScaleDuration / 1000;
        const ratio =
          this.transitTime < 0 && remaining > dt ? dt / remaining : 1;

        Vec.addScaled(
          this.position,
          Vec.subtract(portal.position, this.position),
          ratio,
          this.position,
        );
      }

      Vec.setXY(this.velocity, 0, 0);
      this.spin = 0;
      this.fly(0, 0);
      this.updateModules(dt);

      if (this.transitTime < 0) {
        this.transitTime = Math.min(-1e-6, this.transitTime + dt);
      } else {
        this.transitTime = Math.max(0, this.transitTime - dt);
      }

      return;
    }

    if (this.launching) {
      this.launching = Math.max(0, this.launching - dt);

      this.fly(this.forward, this.turn);
    }

    if (this.cockpit && !this.dockedTo) {
      const push =
        ((flight.thrustScale * this.forwardThrust) / this.mass) *
        this.forward *
        dt;
      const rotationalThrust = this.rotationalThrust;
      const angularAcceleration =
        (rotationalThrust * this.angularThrust) / this.mass;
      const targetSpin =
        (this.turn *
          this.turnRate *
          angularAcceleration *
          this.launchThrottle ** 2) /
        flight.spinDivisor;

      this.spin = approach(this.spin, targetSpin, angularAcceleration * dt);
      Vec.set(
        this.velocity,
        movePoint(this.velocity, this.rotation + this.spin * dt, push),
      );
    }

    const throttle = this.fuelThrottle;

    this.consumeFuel(dt);

    if (throttle !== this.fuelThrottle) this.fly(this.forward, this.turn);
    super.update(dt);

    // Other players' target choices are private input; retain their replicated
    // aiming angles during remote movement extrapolation.
    if (this.world?.players.has(this.playerNumber)) this.updateWeaponAim(dt);
    this.fireWeapons(dt, shotState);
  }
}
