import assert from 'node:assert/strict';
import {
  clearAutogunShells,
  ejectAutogunShell,
  renderAutogunShells,
  updateAutogunShells,
} from '../../src/client/effects/autogun-shells';
import { turretEjectionDelay } from '../../src/specs/effects/autogun-ejection';
import { createShip } from '../../src/client/objects/create-ship';
import { GameObject } from '../../src/client/objects/game-object';
import {
  Autogun,
  AutogunTurret,
} from '../../src/client/objects/modules/weapon';
import { createWorld } from '../../src/client/simulation/world';
import { type Pose } from '../../src/client/types';
import { rotatePoint } from '../../src/client/utilities/geometry';
import * as Vec from '../../src/client/utilities/vector';
import { renderingLayers } from '../../src/specs/rendering-layers';

Object.assign(globalThis, {
  Path2D: class {
    closePath() {}
    lineTo() {}
    moveTo() {}
    rect() {}
  },
});

const view = { position: Vec.create(-500, -500), width: 1000, height: 1000 };

const draw = (zIndex: Parameters<typeof renderAutogunShells>[0]['zIndex']) => {
  const positions: Vec.Value[] = [];
  let position: Vec.Value;

  const ctx = {
    globalAlpha: 1,
    fill() {
      positions.push(position);
    },
    restore() {},
    rotate() {},
    save() {},
    translate(x: number, y: number) {
      position = Vec.create(x, y);
    },
  } as unknown as CanvasRenderingContext2D;

  renderAutogunShells({ ctx, view, zIndex });

  return positions;
};

const frame = (
  dt: number,
  objects: GameObject[] = [],
  poses?: Map<number, Pose>,
) => {
  updateAutogunShells({ dt, objects, poses });

  return draw(renderingLayers.modulesInsideShipHull);
};

const random = Math.random;

Math.random = () => 0.75;

try {
  const world = createWorld();
  const craft = createShip(world);
  const mounts = craft.mounts.filter(({ fits }) => fits.includes(Autogun));

  assert.equal(mounts.length, 2);

  for (const mount of mounts) {
    const weapon = new Autogun();

    craft.fit(weapon, mount);
    weapon.presentShot({ craft, deadline: 1 });
    weapon.presentShot({ craft, deadline: 1 });
  }

  const pose = { position: Vec.create(100, 200), rotation: Math.PI / 2 };
  const poses = new Map([[craft.id, pose]]);
  const spawned = frame(0, [], poses).sort((a, b) => a.x - b.x);
  const moved = frame(16, [], poses).sort((a, b) => a.x - b.x);

  assert.equal(spawned.length, 2, 'each gun ejects one shell per shot');
  const fixedPorts = mounts
    .map(({ localPosition }) =>
      Vec.add(
        pose.position,
        rotatePoint(
          Vec.add(localPosition, Vec.create(4, Math.sign(localPosition.y) * 5)),
          pose.rotation,
        ),
      ),
    )
    .sort((a, b) => a.x - b.x);

  assert.deepEqual(
    spawned,
    fixedPorts,
    'fixed guns eject beside the rear collar',
  );
  assert(spawned[0].x < pose.position.x && spawned[1].x > pose.position.x);
  assert(moved[0].x < spawned[0].x && moved[1].x > spawned[1].x);
  assert.equal(world.entities.size, 0, 'shells stay out of simulation state');

  const turretMount = craft.mounts.find(({ fits }) =>
    fits.includes(AutogunTurret),
  )!;
  const turret = new AutogunTurret();

  craft.fit(turret, turretMount);
  turret.aimRotation = Math.PI / 3;
  turret.presentShot({ craft, deadline: 1 });
  assert.equal(
    frame(0, [], poses).length,
    2,
    'fixed casings draw below the hull',
  );
  const upperLayer = renderingLayers.modulesAboveShipHull;

  assert.equal(
    draw(upperLayer).length,
    0,
    'the casing waits for the cover to open',
  );
  const releasePose = { position: Vec.create(105, 203), rotation: 0.7 };

  poses.set(craft.id, releasePose);
  updateAutogunShells({ dt: turretEjectionDelay, objects: [], poses });
  const turretCasings = draw(upperLayer);

  assert.equal(
    turretCasings.length,
    1,
    'the turret casing draws above the hull',
  );
  const pivot = Vec.add(
    releasePose.position,
    rotatePoint(turretMount.localPosition, releasePose.rotation),
  );
  const port = Vec.add(
    pivot,
    rotatePoint(
      Vec.create(turret.ejectionOffsetX, 0),
      releasePose.rotation + turret.aimRotation,
    ),
  );

  assert(
    Vec.distance(turretCasings[0], port) < 1e-9,
    'the first visible casing is at the rotated receiver port',
  );
  assert.deepEqual(
    draw(upperLayer),
    turretCasings,
    'drawing does not advance the shell',
  );
  updateAutogunShells({ dt: 16, objects: [], poses });
  const travel = Vec.subtract(draw(upperLayer)[0], port);
  const localTravel = rotatePoint(
    travel,
    -releasePose.rotation - turret.aimRotation,
  );

  assert(
    localTravel.x < 0 && Math.abs(localTravel.y) < -localTravel.x * 0.3,
    'the case tumbles aft along the aimed turret',
  );

  clearAutogunShells();
  turret.ejectionOffsetX = undefined;
  turret.presentShot({ craft, deadline: 2 });
  updateAutogunShells({ dt: turretEjectionDelay, objects: [], poses });
  assert.deepEqual(
    draw(upperLayer)[0],
    pivot,
    'a turret without an offset ejects from the mount center',
  );

  // Snapshots report the cooldown at the end of the display frame.
  const observe = (age: number, dt: number) => {
    clearAutogunShells();
    const observed = new AutogunTurret();

    craft.fit(observed, turretMount);
    observed.fireCooldown = observed.fireInterval - age / 1000;

    observed.updateVisual({
      dt: dt / 1000,
      craft,
      segments: craft.segmentsAtMount(turretMount),
    });

    updateAutogunShells({ dt, objects: [], poses });
    return draw(upperLayer);
  };

  observe(0, 0);
  updateAutogunShells({ dt: 50, objects: [], poses });
  const onTime = draw(upperLayer);

  assert.equal(onTime.length, 1);
  assert(Vec.distance(observe(50, 16)[0], onTime[0]) < 1e-9);
  assert.equal(observe(25, 16).length, 0);
  updateAutogunShells({ dt: 11, objects: [], poses });
  assert.equal(draw(upperLayer).length, 1);

  const upperTrajectory = (objects: GameObject[]) => {
    clearAutogunShells();

    ejectAutogunShell({
      craft,
      position: Vec.create(),
      rotation: 0,
      side: 1,
      turret: true,
    });

    updateAutogunShells({ dt: turretEjectionDelay, objects });

    return Array.from({ length: 12 }, () => {
      updateAutogunShells({ dt: 16, objects });

      return draw(upperLayer)[0];
    });
  };

  assert.deepEqual(
    upperTrajectory([craft]),
    upperTrajectory([]),
    'turret casings can cross the source hull',
  );

  const collapsedBarrel = new GameObject({
    radius: 30,
    shapeOutline: [
      [0, -2],
      [0, -2],
      [0, 2],
      [0, 2],
    ],
  });

  assert.deepEqual(
    upperTrajectory([collapsedBarrel]),
    upperTrajectory([]),
    'a collapsed barrel on another body does not deflect a casing',
  );

  const releasedAt = (steps: number[]) => {
    clearAutogunShells();

    ejectAutogunShell({
      craft,
      position: Vec.create(-4, 0),
      rotation: 0,
      side: 1,
      turret: true,
    });

    let time = 0;

    for (const dt of steps) {
      time += dt / 1000;

      const pose = {
        position: Vec.scale(craft.velocity, time),
        rotation: craft.spin * time,
      };

      updateAutogunShells({
        dt,
        objects: [craft],
        poses: new Map([[craft.id, pose]]),
      });
    }

    return draw(upperLayer);
  };

  Vec.setXY(craft.velocity, 30, -10);
  craft.spin = 2;
  const split = releasedAt([turretEjectionDelay, 100 - turretEjectionDelay]);

  assert(Vec.distance(split[0], releasedAt([100])[0]) < 1e-9);
  assert(Vec.distance(split[0], releasedAt([10, 90])[0]) < 1e-9);
  assert.deepEqual(
    releasedAt([1100]),
    [],
    'a casing can expire on its release frame',
  );
  Vec.setXY(craft.velocity, 0, 0);
  craft.spin = 0;

  const eject = () => {
    clearAutogunShells();
    ejectAutogunShell({ craft, position: Vec.create(), rotation: 0, side: 1 });

    return frame(0)[0];
  };

  const start = eject();
  const direction = Vec.normalize(Vec.subtract(frame(16)[0], start));

  const obstacle = new GameObject({
    position: Vec.addScaled(start, direction, 15),
    radius: 5,
    health: 10,
  });

  const position = Vec.clone(obstacle.position);
  let previous = eject();
  let reflected = false;

  for (let i = 0; i < 16; i++) {
    const [next] = frame(16, [obstacle]);

    reflected ||= Vec.dot(Vec.subtract(next, previous), direction) < 0;
    previous = next;
  }

  assert(reflected, 'a physical collider deflects the shell');
  assert.deepEqual(obstacle.position, position);
  assert.deepEqual(obstacle.velocity, Vec.create());
  assert.equal(obstacle.spin, 0);
  assert.equal(obstacle.health, 10);

  eject();

  for (let i = 0; i < 31; i++) assert.equal(frame(16).length, 1);

  for (let i = 0; i < 31; i++) frame(16);

  assert.equal(frame(16).length, 0, 'a shell expires within one second');
} finally {
  clearAutogunShells();
  Math.random = random;
}
