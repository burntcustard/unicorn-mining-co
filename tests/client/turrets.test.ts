import { runProductionScenario } from '../support/build-plugin';

const root = process.cwd();
const scenario = `
import assert from 'node:assert/strict';
import { createPlayerShip } from '${root}/src/client/objects/create-ship.ts';
import { createWorld, addEntity } from '${root}/src/client/simulation/world.ts';
import { updateWorld } from '${root}/src/client/simulation/update-world.ts';
import { controlShip } from '${root}/src/client/objects/control-ship.ts';
import { Autogun, AutogunTurret, CannonSm, PlasmaAccelerator, PlasmaAcceleratorTurret, Laser, LaserTurret, ShieldGenerator, moduleTypes } from '${root}/src/client/objects/modules/index.ts';
import { Ship } from '${root}/src/client/objects/ship.ts';
import { Weapon } from '${root}/src/client/objects/modules/weapon.ts';
import { GameObject } from '${root}/src/client/objects/game-object.ts';
import { Asteroid } from '${root}/src/client/objects/asteroid.ts';
import { traceLaser } from '${root}/src/client/objects/modules/trace-laser.ts';
import { Projectile } from '${root}/src/client/objects/projectile.ts';
import { Item } from '${root}/src/client/objects/item.ts';
import { autogunAmmo } from '${root}/src/specs/items/index.ts';
import { exampleWeapon } from '${root}/src/specs/modules/offense/example-weapon.ts';
import { moduleIds, moduleSpecs, stationModuleIds } from '${root}/src/specs/modules/index.ts';
import { fitsOf } from '${root}/src/client/ui/docked-model.ts';
import { moduleRowsOf } from '${root}/src/client/ui/controls.ts';
import { playerInput } from '${root}/src/client/input/input.ts';
import { EntityState } from '${root}/src/client/simulation/entity-state.ts';
import { FramePrediction } from '${root}/src/client/prediction/frame-prediction.ts';
import { emptyPlayerInput } from '${root}/src/client/protocol/input.ts';
import { simulationStep } from '${root}/src/specs/simulation.ts';
import { effects } from '${root}/src/client/effects/effect.ts';
import { game } from '${root}/src/client/game.ts';
import { colors } from '${root}/src/specs/colors.ts';
import { renderingLayers } from '${root}/src/specs/rendering-layers.ts';
import { moduleSpecForSimulation } from '${root}/src/specs/modules/simulation.ts';
import { rotatePoint } from '${root}/src/client/utilities/geometry.ts';
import * as Vec from '${root}/src/client/utilities/vector.ts';

globalThis.Path2D = class {
  moveTo() {}
  lineTo() {}
  closePath() {}
  arc() {}
};
const close = (actual, expected, message) => assert(Math.abs(actual - expected) < 1e-8, message);
const pointClose = (actual, expected, message) => {
  close(actual.x, expected.x, message);
  close(actual.y, expected.y, message);
};
const fixture = (Type, properties = {}, shipProperties = {}) => {
  const world = createWorld();
  const ship = addEntity(world, createPlayerShip(world, { playerNumber: 1, ...shipProperties }));
  world.players.set(1, { playerNumber: 1, shipId: ship.id });
  const mount = ship.mounts.find(mount => mount.fits.includes(Type));
  const gun = new Type(properties);
  ship.fit(gun, mount);
  return { world, ship, gun, mount };
};
const activate = (ship, gun) => {
  ship.setModuleActive({ module: gun.constructor, active: true });
  ship.updateModules(gun.activationDuration + (gun.chargeDuration ?? 0));
};
const projectiles = world => [...world.entities.values()].filter(entity => entity instanceof Projectile);
const exampleAimLimit = Math.PI / 24;

// Fully retracted weapons leave only the ship hull exposed.
for (const Type of [Autogun, Laser, PlasmaAccelerator, AutogunTurret, LaserTurret, PlasmaAcceleratorTurret]) {
  const { ship, gun, mount } = fixture(Type);
  const parts = ship.segmentsAtMount(mount);
  const check = expected => {
    for (const only of [false, true]) {
      const exposed = ship.hitbox(only).filter(c => c.segment?.module === gun);
      assert.deepEqual(exposed.map(c => parts.indexOf(c.segment)), expected.map(part => parts.indexOf(part)));
    }
  };
  check([]);
  ship.setModuleActive({ module: Type, active: true });
  ship.updateModules(gun.activationDuration);
  check(parts);
  ship.setModuleActive({ module: Type, active: false });
  ship.updateModules(10);
  check([]);
  mount.retractionDistance = 0;
  check(gun.turret ? [] : parts);
}

// The receiver clips mounted hitboxes, while detached parts retain their whole posed outline.
for (const aim of [0, 0.7, -Math.PI / 2]) {
  const { ship, gun, mount } = fixture(PlasmaAcceleratorTurret);
  ship.setModuleActive({ module: PlasmaAcceleratorTurret, active: true });
  ship.updateModules(gun.activationDuration * 0.1);
  gun.aimRotation = aim;
  const barrel = ship.segmentsAtMount(mount).filter(part => part.exposedFromX !== undefined);
  const backing = barrel[0];
  const along = ([x, y]) => x * Math.cos(aim) + y * Math.sin(aim);
  const colliders = ship.hitbox().filter(c => barrel.includes(c.segment));
  const visible = colliders.find(c => c.segment === backing).shapeOutline;
  close(Math.min(...visible.map(along)), backing.exposedFromX);
  close(Math.max(...visible.map(along)), Math.max(...backing.points(backing).map(along)));
  assert(colliders.every(c => c.shapeOutline.every(p => along(p) >= backing.exposedFromX - 1e-9)));
  assert(colliders.length < barrel.length, 'fully concealed parts have no collider');
  const full = backing.points(backing);
  close(Math.min(...full.map(along)), -14.25);
  ship.detach(mount);
  const fragment = [...ship.world.entities.values()].find(entity => entity.wreckage);
  assert(fragment.wreckage.some(part => part.shapeOutline?.length === full.length &&
    part.shapeOutline.every(([x, y], i) => x === full[i][0] && y === full[i][1])),
    'detached backing retains its concealed vertices');
}

// A shot crossing the bounds of a collapsed barrel still reaches a target behind it.
{
  const { world, ship, gun, mount } = fixture(AutogunTurret);
  ship.setModuleActive({ module: AutogunTurret, active: true });
  ship.updateModules(simulationStep);
  const start = Vec.add(mount.localPosition, Vec.create(-80, 50));
  const end = Vec.add(start, Vec.create(160, 0));
  const target = addEntity(world, new GameObject({ world, radius: 5, health: 100,
    position: Vec.add(start, Vec.create(145, 0)) }));
  const shooter = new Ship({ world });
  for (const progress of [0.1, 0.41, 0.43, 0.45, 1]) {
    for (const part of ship.segmentsAtMount(mount)) part.activationProgress = progress;
    assert.equal(traceLaser({ craft: shooter, start, end }).first?.owner, target);
    const shot = new Projectile('autogun', { world, position: Vec.clone(start) });
    Vec.set(shot.position, end);
    let hit;
    shot.resolveHits([], world, simulationStep, ({ collider }) => { hit = collider.owner; });
    assert.equal(hit, target);
    assert(ship.hitbox().some(c => c.segment?.module === gun && c.segment.turretBase));
  }
}

// Assisted weapons steer within their configured arc when their pilot changes targets.
{
  const Type = Autogun;
  const limit = exampleAimLimit;
  const { world, ship, gun, mount } = fixture(Type, { aimLimit: limit }, { position: Vec.create(40, -30), rotation: 0.75 });
  const targetAt = (angle) => addEntity(world, new GameObject({ world,
    position: Vec.add(ship.position, rotatePoint(Vec.add(mount.localPosition, rotatePoint(Vec.create(240, 0), angle)), ship.rotation)),
  }));
  const rightAngle = limit * 0.99;
  const right = targetAt(rightAngle);
  const left = targetAt(-limit / 2);
  const outsideRight = targetAt(Math.PI / 2);
  const outsideLeft = targetAt(-limit * 1.01);
  const step = (targetId, active = true) => updateWorld({ world, inputs: new Map([[1, {
    ...emptyPlayerInput(), autogunActive: active, plasmaActive: active, laserActive: active, targetId,
  }]]) });
  const settle = (targetId, active = true) => {
    step(targetId, active);
    ship.updateWeaponAim(1);
  };

  activate(ship, gun);
  settle(left.id);
  close(gun.aimRotation, -limit / 2, 'an assisted weapon tracks the target center from its own mount');
  step(right.id);
  assert(-limit / 2 < gun.aimRotation && gun.aimRotation < rightAngle, 'target swaps pass through an intermediate aim angle');
  settle(right.id);
  close(gun.aimRotation, rightAngle, 'an assisted weapon tracks a target just inside its arc');

  for (const [inside, outside] of [[right, outsideRight], [left, outsideLeft]]) {
    settle(inside.id);
    const aimed = gun.aimRotation;
    step(outside.id);
    assert(
      Math.sign(gun.aimRotation) === Math.sign(aimed) && Math.abs(gun.aimRotation) < Math.abs(aimed),
      'a target outside the arc eases the mount toward forward',
    );
    settle(outside.id);
    close(gun.aimRotation, 0, 'an assisted weapon points forward while the target stays outside its arc');
  }

  settle(left.id);
  step();
  assert(-limit < gun.aimRotation && gun.aimRotation < 0, 'clearing the target eases the mount toward forward');
  settle();
  close(gun.aimRotation, 0, 'clearing the target restores forward aim');
  settle(right.id);
  world.entities.delete(right.id);
  settle(right.id);
  close(gun.aimRotation, 0, 'a target ID that no longer exists cannot hold the last aim');
  settle(left.id);
  settle(left.id, false);
  close(gun.aimRotation, 0, 'retracted weapons face forward');
}

// A crossing target starts on the opposite side of straight ahead from the intercept.
for (const Type of [Autogun, Laser]) {
  const { barrelLength, projectile } = exampleWeapon;
  const limit = exampleAimLimit;
  const options = Type === Laser
    ? { aimLimit: limit }
    : { aimLimit: limit, barrelLength, projectile, recoil: 0 };
  const { world, ship, gun, mount } = fixture(Type, options, {
    position: Vec.create(40, -30), rotation: 0.75, velocity: Vec.create(18, 85),
  });
  const pivot = Vec.add(ship.position, rotatePoint(mount.localPosition, ship.rotation));
  const flight = 0.5;
  const travel = barrelLength + projectile.radius + 1 + projectile.speed * flight;
  const interceptAt = angle => Vec.add(
    pivot,
    rotatePoint(Vec.create(travel, 0), ship.rotation + angle),
  );
  const bearing = limit / 2;
  const relativeVelocity = rotatePoint(Vec.create(40, 62), ship.rotation);
  const target = addEntity(world, new GameObject({ world,
    position: Vec.addScaled(interceptAt(bearing), relativeVelocity, -flight),
    velocity: Vec.add(ship.velocity, relativeVelocity),
  }));
  const center = Vec.subtract(target.position, pivot);
  const centerBearing = Math.atan2(center.y, center.x) - ship.rotation;
  assert(-limit < centerBearing && centerBearing < 0, 'the target center sits within the opposite side of the aim arc');

  activate(ship, gun);
  ship.targetId = target.id;
  ship.updateWeaponAim(1);

  if (Type === Laser) {
    close(gun.aimRotation, centerBearing, 'an assisted beam tracks the moving target’s current center');
    continue;
  }

  close(gun.aimRotation, bearing, 'projectile assist aims at the intercept from the mount');
  ship.cargoContents.push(new Item(autogunAmmo));
  ship.firing = true;
  ship.fireWeapons(0);
  const [shot] = projectiles(world);
  pointClose(
    Vec.addScaled(shot.position, shot.velocity, flight),
    Vec.addScaled(target.position, target.velocity, flight),
    'the shot from the actual muzzle reaches the crossing target',
  );

  target.velocity = Vec.addScaled(
    ship.velocity,
    Vec.subtract(interceptAt(limit * 1.25), target.position),
    1 / flight,
  );
  ship.updateWeaponAim(simulationStep);
  assert(0 < gun.aimRotation && gun.aimRotation < bearing, 'an intercept outside the arc eases the mount toward forward');
  ship.updateWeaponAim(1);
  close(gun.aimRotation, 0, 'an intercept outside the aim arc leaves the mount straight');
}

// Projectiles inherit the firing ship's sideways motion, even when the enemy is still.
for (const Type of [AutogunTurret, PlasmaAcceleratorTurret]) {
  const { world, ship, gun, mount } = fixture(Type, {}, { velocity: Vec.create(0, 80) });
  const target = addEntity(world, new Ship({ world, position: Vec.add(mount.localPosition, Vec.create(400, 0)) }));
  activate(ship, gun);
  ship.targetId = target.id;
  ship.updateWeaponAim(2);
  ship.cargoContents.push(new Item(autogunAmmo));
  ship.firing = true;
  ship.fireWeapons(0);
  const [shot] = projectiles(world);
  const flight = (target.position.x - shot.position.x) / shot.velocity.x;
  assert(flight > 0);
  pointClose(Vec.addScaled(shot.position, shot.velocity, flight), target.position,
    'a turret on a strafing ship hits a stationary enemy');
}

// A fixed cannon with no aim assist points straight at an off-axis target.
{
  const { world, ship, gun, mount } = fixture(CannonSm, { aimLimit: 0 }, { shipType: 'courser' });
  const target = addEntity(world, new GameObject({ world, position: Vec.add(mount.localPosition, Vec.create(240, 15)) }));
  activate(ship, gun);
  updateWorld({ world, inputs: new Map([[1, { ...emptyPlayerInput(), autogunActive: true, targetId: target.id }]]) });
  close(gun.aimRotation, 0, 'the fixed cannon remains aligned with the hull');
}

// Two wing mounts converge on the remaining core when the target has lost the hull at its origin.
for (const Type of [Autogun, Laser]) {
  const options = { aimLimit: exampleAimLimit, recoil: 0 };
  const { world, ship, gun } = fixture(Type, options, { shipType: 'arrow' });
  const other = new Type(options);
  ship.fit(other, ship.mounts.find(mount => mount.fits.includes(Type) && mount.localPosition.y > 0));
  const target = addEntity(world, new Ship({
    world, position: Vec.create(250, 26), rotation: Math.PI / 2,
    hullSegments: [
      { health: 100, core: true, points: [[-30, -4], [-22, -4], [-22, 4], [-30, 4]] },
      { health: 20, points: [[-22, -4], [8, -4], [8, 4], [-22, 4]] },
    ],
  }));
  target.hullHealth = [100, 0];
  const localCenter = Vec.create(-26, 0);
  ship.cargoContents.push(new Item(autogunAmmo));
  activate(ship, gun);
  const input = { ...emptyPlayerInput(), autogunActive: true, laserActive: true, fire: true };
  const step = (targetId) => updateWorld({ world, inputs: new Map([[1, { ...input, targetId }]]) });

  if (Type === Laser) {
    assert.equal(step().filter(event => event.type === 'laserDamage').length, 0, 'straight beams pass on either side of the surviving core');
  }

  ship.targetId = target.id;
  ship.updateWeaponAim(1);

  if (Type === Laser) {
    const hits = step(target.id).filter(event => event.type === 'laserDamage');
    assert.equal(hits.length, 2, 'both beams hit the surviving core when the damaged ship is targeted');
    assert(hits.every(event => event.targetId === target.id));
  } else {
    step(target.id);
    const shots = projectiles(world);
    const center = Vec.add(target.position, rotatePoint(localCenter, target.rotation));
    assert.equal(shots.length, 2, 'both mounted autoguns fire aimed shots');
    for (const shot of shots) {
      const offset = Vec.subtract(center, shot.position);
      assert(Math.abs(Vec.cross(offset, Vec.normalize(shot.velocity))) < 1e-5, 'each projectile travels toward the surviving core center');
    }
  }

  assert(gun.aimRotation * other.aimRotation < 0, 'weapons on opposite wings aim inward independently');
}

// Every turret is a purchasable choice on the Mustang's shield mount.
for (const Type of [AutogunTurret, PlasmaAcceleratorTurret, LaserTurret]) {
  const world = createWorld();
  const ship = createPlayerShip(world, { playerNumber: 1 });
  const mount = ship.mounts.find(mount => mount.fits.includes(ShieldGenerator));
  assert(mount.fits.includes(Type), 'shield mount accepts every turret family');
  assert(fitsOf(ship, mount).includes(Type), 'outfitting offers the turret on its compatible empty mount');
  assert(stationModuleIds.includes(Type.definitionId));
  assert.equal(moduleTypes[moduleIds.indexOf(Type.definitionId)], Type, 'catalog IDs reconstruct the correct runtime class');
  const gun = new Type();
  ship.fit(gun, mount);
  assert.equal(mount.module, gun);
  assert(ship.segmentsAtMount(mount)[0].turretBase, 'the circular support draws before the weapon');
}

// Targeting uses the mount's world position and preserves a disabled bearing.
for (const Type of [AutogunTurret, PlasmaAcceleratorTurret, LaserTurret]) {
  const { world, ship, gun, mount } = fixture(Type, {}, { position: Vec.create(40, -30), rotation: 0.7 });
  const localToWorld = point => Vec.add(ship.position, rotatePoint(point, ship.rotation));
  const asteroid = addEntity(world, new Asteroid({ world, contents: [], radius: 12, position: localToWorld(Vec.add(mount.localPosition, Vec.create(0, 150))) }));
  const enemy = addEntity(world, createPlayerShip(world, { playerNumber: 2, position: localToWorld(Vec.add(mount.localPosition, Vec.create(-150, 0))) }));
  controlShip(ship, { ...playerInput, targetId: asteroid.id, autogunActive: true, plasmaActive: true, laserActive: true }, []);
  ship.updateModules(gun.activationDuration + (gun.chargeDuration ?? 0));
  gun.turretTurnRate = 1;
  ship.updateWeaponAim(0);
  close(gun.aimRotation, 0, 'changing targets cannot rotate a turret without elapsed time');
  ship.updateWeaponAim(0.25);
  close(gun.aimRotation, 0.25, 'a turret turns at its configured maximum rate');
  ship.updateWeaponAim(0.25);
  close(gun.aimRotation, 0.5, 'successive updates continue turning toward the target');
  ship.updateWeaponAim(2);
  close(gun.aimRotation, Math.PI / 2, 'an active turret aims from the mount toward an asteroid');
  const parts = ship.segmentsAtMount(mount);
  const base = parts.find(part => part.turretBase);
  const baseRadius = base.radius(base);
  assert(baseRadius > 0 && !base.points, 'the turret support remains a circle');
  const authored = moduleSpecs[Type.definitionId].model.filter(part => !part.turretBase);
  parts.filter(part => !part.turretBase).forEach((part, index) => {
    part.points(part).forEach(([x, y], point) => {
      const [originalX, originalY] = authored[index].points[point];
      pointClose(Vec.create(x, y), Vec.create(-originalY, originalX), 'the deployed weapon model follows its aiming angle');
    });
  });
  ship.targetId = enemy.id;
  ship.updateWeaponAim(0.25);
  const held = Math.PI / 2 + 0.25;
  close(gun.aimRotation, held, 'switching to a different target turns at the maximum rate');
  ship.setModuleActive({ module: Type, active: false });
  ship.updateWeaponAim(2);
  close(gun.aimRotation, held, 'disabled turrets retain their angle when the target changes');
  ship.targetId = undefined;
  ship.updateWeaponAim(2);
  close(gun.aimRotation, held, 'clearing the target cannot turn a disabled turret');
  activate(ship, gun);
  ship.updateWeaponAim(0.25);
  close(gun.aimRotation, held - 0.25, 'clearing the target returns forward at the maximum rate');
  ship.updateWeaponAim(2);
  close(gun.aimRotation, 0, 'active turrets face forward without a target');
  ship.targetId = enemy.id;
  ship.updateWeaponAim(4);
  close(Math.abs(gun.aimRotation), Math.PI, 'active turrets track enemy ships behind the mount');
  assert.equal(base.radius(base), baseRadius, 'aiming never changes the support circle');
  world.players.clear();
  ship.targetId = undefined;
  ship.update(0);
  close(Math.abs(gun.aimRotation), Math.PI, 'remote movement preserves replicated turret aim without another player target input');
}

// Turning crosses the angle boundary by the shortest path and stops at the target.
{
  const { world, ship, gun, mount } = fixture(AutogunTurret);
  activate(ship, gun);
  gun.turretTurnRate = 1;
  const targetAngle = -Math.PI + 0.1;
  const target = addEntity(world, new GameObject({ world,
    position: Vec.add(mount.localPosition, rotatePoint(Vec.create(150, 0), targetAngle)),
  }));
  ship.targetId = target.id;
  gun.aimRotation = Math.PI - 0.1;
  ship.updateWeaponAim(0.05);
  close(gun.aimRotation, Math.PI - 0.05, 'angle wrapping takes the short turn across the boundary');
  ship.updateWeaponAim(0.2);
  close(gun.aimRotation, targetAngle, 'a turret stops on the target without overshooting');
  gun.aimRotation = 0;
  target.position = Vec.add(mount.localPosition, Vec.create(0, 150));
  ship.targetId = target.id;
  ship.updateWeaponAim(0.3);
  const singleStep = gun.aimRotation;
  gun.aimRotation = 0;
  for (let step = 0; step < 3; step++) ship.updateWeaponAim(0.1);
  close(gun.aimRotation, singleStep, 'turn speed is independent of simulation step size');
}

// Fixed and turret kinetic weapons consume the same cargo rounds.
{
  const { world, ship, gun } = fixture(AutogunTurret);
  const fixed = new Autogun();
  ship.fit(fixed, ship.mounts.find(mount => mount.fits.includes(Autogun)));
  const ammo = new Item(autogunAmmo, { rounds: 3 });
  ship.cargoContents.push(ammo);
  controlShip(ship, { ...playerInput, autogunActive: true, fire: true }, []);
  ship.updateModules(Math.max(gun.activationDuration + (gun.chargeDuration ?? 0), fixed.activationDuration + fixed.chargeDuration));
  ship.fireWeapons(0);
  assert.equal(projectiles(world).length, 2, 'both weapon forms fire from one ammunition pack');
  assert.equal(ammo.rounds, 1);
  const rows = moduleRowsOf(ship).filter(row => row.Type === AutogunTurret || row.Type === Autogun);
  assert.equal(rows.length, 2, 'each weapon type has a HUD control');
  assert(rows.every(row => row.name.endsWith('(1)')), 'fixed and turret HUD rows show the same remaining ammo pool');
  gun.fireCooldown = 0;
  fixed.fireCooldown = 0;
  ship.fireWeapons(0);
  assert.equal(projectiles(world).length, 3, 'the final shared round allows only one more shot');
  assert(!ship.cargoContents.includes(ammo), 'the empty shared ammunition pack is removed');
}

// Muzzle flashes and replay state follow the turret heading.
{
  effects.length = 0;
  const { world, ship, gun, mount } = fixture(AutogunTurret, {
    muzzleFlash: [{ type: 'glow', color: '#ff0', duration: 50, radius: 6 }],
  }, { position: Vec.create(30, 40), rotation: 0.4 });
  ship.cargoContents.push(new Item(autogunAmmo));
  activate(ship, gun);
  gun.aimRotation = 0.8;
  ship.firing = true;
  const worldMuzzle = () => Vec.add(ship.position, rotatePoint(
    Vec.add(mount.localPosition, rotatePoint(Vec.create(gun.barrelLength + gun.projectile.radius + 1, 0), gun.aimRotation)),
    ship.rotation,
  ));
  const localMuzzle = () => Vec.add(mount.localPosition, rotatePoint(Vec.create(gun.barrelLength, 0), gun.aimRotation));
  ship.fireWeapons(0);
  const first = projectiles(world).at(-1);
  pointClose(first.position, worldMuzzle(), 'the first projectile starts at the rotated barrel');
  pointClose(first.velocity, rotatePoint(Vec.create(gun.projectile.speed, 0), ship.rotation + gun.aimRotation), 'projectile velocity follows ship and turret rotation');
  ship.updateVisual(0);
  assert.equal(effects.length, 1);
  pointClose(effects[0].position, localMuzzle(), 'the flash follows the barrel that fired');
  close(effects[0].rotation, gun.aimRotation, 'muzzle effects follow turret heading');
  const checkpoint = new EntityState(ship);
  const states = ship.moduleStates;
  const recorded = states.find(state => state.id === gun.id);
  assert.equal(recorded.aimRotation, gun.aimRotation);
  world.tick += 120;
  ship.fireWeapons(gun.fireInterval);
  assert.equal(projectiles(world).length, 2, 'the turret retains one projectile per firing interval');
  pointClose(projectiles(world).at(-1).position, worldMuzzle(), 'the next shot uses the same aimed muzzle');
  ship.updateVisual(0);
  assert.equal(effects.length, 2);
  pointClose(effects[1].position, localMuzzle(), 'the next flash keeps its aimed muzzle');
  gun.aimRotation = -1;
  checkpoint.restore();
  close(gun.aimRotation, recorded.aimRotation, 'rollback restores turret heading');
  gun.aimRotation = -2;
  ship.moduleStates = states;
  close(gun.aimRotation, recorded.aimRotation, 'snapshot updates restore an existing module heading');
  ship.fit(0, mount);
  ship.moduleStates = states;
  const reconstructed = mount.module;
  assert(reconstructed instanceof AutogunTurret);
  close(reconstructed.aimRotation, recorded.aimRotation, 'snapshot reconstruction restores heading');
  effects.length = 0;
}

// Autogun spin remains in weapon coordinates when its turret turns.
{
  const { ship, gun, mount } = fixture(AutogunTurret);
  activate(ship, gun);
  const parts = ship.segmentsAtMount(mount);
  const barrels = parts.filter(part => !part.turretBase);
  const originalRender = Weapon.prototype.render;
  const rendered = [];
  Weapon.prototype.render = ({ segment, points }) => {
    if (points) rendered.push(points);
  };
  try {
    barrels.forEach(part => { part.phase = 0.3; });
    const draw = angle => {
      rendered.length = 0;
      gun.aimRotation = angle;
      parts.forEach(segment => gun.render({ segment }));
      return rendered.map(points => points.map(([x, y]) => rotatePoint(Vec.create(x, y), -angle)));
    };
    const forward = draw(0);
    const sideways = draw(0.9);
    assert.equal(forward.length, 4, 'the autogun still animates all four spinning barrels');
    sideways.forEach((points, index) => points.forEach((point, at) => pointClose(point, forward[index][at], 'turret aiming preserves barrel spin geometry')));
    const phase = barrels[0].phase;
    gun.updateVisual({ craft: ship, segments: parts, dt: 0.01 });
    assert(barrels[0].phase !== phase, 'charged autogun turret continues spinning');
  } finally {
    Weapon.prototype.render = originalRender;
  }
}

// A synthetic charged indicator tests rotated offsets on the upper glow layer.
{
  const spec = moduleSpecForSimulation({ ...moduleSpecs.plasmaAcceleratorTurret, model: [{
    outline: false,
    points: [[2, 1], [8, 1], [8, 5], [2, 5]],
    glow: { offset: [3, 4], radius: 5, alpha: 0.5, stops: [[0, colors.violet[2]], [1, colors.black[0], 0]] },
  }] });
  const { ship, gun } = fixture(PlasmaAcceleratorTurret, { ...spec, model: PlasmaAcceleratorTurret.createModel(spec) });
  activate(ship, gun);
  gun.aimRotation = Math.PI / 2;
  const gradients = [];
  const context = game.ctx;
  game.ctx = {
    save() {}, restore() {}, translate() {}, rotate() {}, scale() {}, beginPath() {}, arc() {}, fill() {},
    createRadialGradient(...coordinates) { gradients.push(coordinates); return { addColorStop() {} }; },
  };
  try {
    ship.render({ zIndex: renderingLayers.glowAboveShips });
    assert.equal(gradients.length, 1, 'turret indicator glow renders above the hull');
    pointClose(Vec.create(gradients[0][0], gradients[0][1]), Vec.create(-7, 8), 'indicator center and authored glow offset rotate together');
    gun.chargeCooldown = gun.chargeDuration;
    const part = ship.segmentsAtMount(gun.mount)[0];
    part.rechargeDelay = gun.fireInterval;
    ship.render({ zIndex: renderingLayers.glowAboveShips });
    assert.equal(gradients.length, 1, 'an uncharged indicator stays dark');
  } finally {
    game.ctx = context;
  }
}

// Beam traces and damage originate at the turret's rotated muzzle.
{
  const { world, ship, gun, mount } = fixture(LaserTurret, {}, { position: Vec.create(30, 40), rotation: 0.3 });
  const target = addEntity(world, new GameObject({ world, health: 100, radius: 10,
    position: Vec.add(ship.position, rotatePoint(Vec.add(mount.localPosition, Vec.create(0, 150)), ship.rotation)),
  }));
  ship.targetId = target.id;
  activate(ship, gun);
  ship.updateWeaponAim(2);
  ship.firing = true;
  const trace = gun.trace(ship);
  assert.equal(trace.first?.owner, target, 'the aimed beam hits a target off the ship forward axis');
  const events = [];
  ship.resolveLasers(0.1, events);
  assert(target.health < 100, 'the aimed beam deals its regular damage');
  assert.equal(events.length, 1);
  const muzzle = Vec.add(ship.position, rotatePoint(Vec.add(mount.localPosition, Vec.create(0, gun.barrelLength + trace.length)), ship.rotation));
  pointClose(events[0].position, muzzle, 'beam hit effects use the aimed beam endpoint');
}
// Turret bearings share the hull's display-time interpolation while moving.
for (const Type of [AutogunTurret, PlasmaAcceleratorTurret, LaserTurret]) {
  const { world, ship, gun, mount } = fixture(Type);
  const target = addEntity(world, new Asteroid({ world, contents: [], radius: 30,
    position: Vec.create(400, 200),
  }));
  activate(ship, gun);
  ship.targetId = target.id;
  ship.spin = 1;
  ship.velocity = Vec.create(25, -15);
  ship.updateWeaponAim(10);
  const prediction = new FramePrediction();
  const input = { ...emptyPlayerInput(), autogunActive: true, plasmaActive: true, laserActive: true, targetId: target.id };
  const frame = { input, changes: [] };
  for (let tick = 0; tick < 12; tick++) {
    const liveAim = gun.aimRotation;
    const endpoint = prediction.sample({ world, playerNumber: 1, input: frame, elapsed: simulationStep });
    const end = endpoint.entities.get(ship.id).modules.find(module => module.id === gun.id).aimRotation;
    const turn = Math.atan2(Math.sin(end - liveAim), Math.cos(end - liveAim));
    for (const fraction of [0, 0.1, 0.4, 0.8, 1, 0.4, 1]) {
      const sampled = prediction.sample({ world, playerNumber: 1, input: frame, elapsed: simulationStep * fraction });
      const rendered = sampled.entities.get(ship.id);
      const turret = rendered.modules.find(module => module.id === gun.id);
      const position = Vec.add(rendered.position, rotatePoint(mount.localPosition, rendered.rotation));
      const forward = rotatePoint(Vec.create(1, 0), rendered.rotation + turret.aimRotation);
      const muzzle = Vec.addScaled(position, forward, turret.barrelLength + (turret.projectile?.radius ?? 0) + 1);
      const velocity = turret.projectile ? Vec.addScaled(rendered.velocity, forward, turret.projectile.speed) : forward;
      const desired = Math.atan2(target.position.y - muzzle.y, target.position.x - muzzle.x);
      const error = desired - Math.atan2(velocity.y, velocity.x);
      assert(Math.abs(Math.atan2(Math.sin(error), Math.cos(error))) < 0.005,
        'a tracking turret stays near the target throughout a turning hull display tick');
      close(turret.aimRotation, liveAim + turn * fraction,
        'turret motion advances at display rate and resampling never jumps to the tick endpoint');
      close(gun.aimRotation, liveAim, 'sampling turret aim leaves simulation state unchanged');
    }
    updateWorld({ world, inputs: new Map([[1, input]]) });
  }
}
// Display sampling takes the short turn across PI and holds inactive turrets.
for (const active of [false, true]) {
  const { world, ship, gun } = fixture(AutogunTurret);
  activate(ship, gun);
  const target = addEntity(world, new GameObject({ world, position: Vec.create(-300, -100) }));
  gun.aimRotation = Math.PI - 0.02;
  const start = gun.aimRotation;
  const input = { ...emptyPlayerInput(), autogunActive: active, targetId: target.id };
  const prediction = new FramePrediction();
  for (const fraction of [0.1, 0.5, 1, 0.25, 1, 0]) {
    const sampled = prediction.sample({ world, playerNumber: 1, input: { input, changes: [] }, elapsed: simulationStep * fraction });
    const aim = sampled.entities.get(ship.id).modules.find(module => module.id === gun.id).aimRotation;
    const turn = Math.atan2(Math.sin(aim - start), Math.cos(aim - start));
    close(turn, active ? gun.turretTurnRate * simulationStep * fraction : 0,
      'display aim respects the maximum turn rate across angle wrapping and keeps disabled turrets still');
  }
}
console.log('Turret fitting, aiming, models, shared ammo, replay state, animation, glow, flashes, beams, and targeted flight passed');
`;

await runProductionScenario({
  name: 'turrets',
  source: scenario,
  modules: {
    '/src/client/audio/sound-loader.ts':
      'export const unlockAudio=()=>{};export const playSound=()=>{};',
  },
});
