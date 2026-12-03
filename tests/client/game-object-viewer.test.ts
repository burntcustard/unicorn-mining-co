import { readFileSync, readdirSync } from 'node:fs';
import { rolldown } from 'rolldown';
import { buildPrePlugin } from '../../plugins/build-plugins';

const root = process.cwd();
const entryId = `${root}/src/__game_object_viewer_test.ts`;
const shipFiles = readdirSync(`${root}/src/specs/ships`).filter(
  (name) => name.endsWith('.ts') && !['index.ts', 'types.ts'].includes(name),
);
const scenario = `
import assert from 'node:assert/strict';
import { Ship } from '${root}/src/client/objects/ship.ts';
import { NavBeacon } from '${root}/src/client/objects/nav-beacon.ts';
import { renderingLayers } from '${root}/src/specs/rendering-layers.ts';
import { Autogun, CannonSm, Laser } from '${root}/src/client/objects/modules/index.ts';
import { colors } from '${root}/src/specs/colors.ts';
import { objectLineWidth } from '${root}/src/client/utilities/drawing.ts';

let frame;
let now = performance.now();
const noop = () => {};
let glowCircles = 0;
let receiverClips = 0;
let recordedVertices;
const glowAlphas = [];
const ctx = new Proxy({ arc: () => { glowCircles++; glowAlphas.push(ctx.globalAlpha); }, clip: () => receiverClips++, createRadialGradient: () => ({ addColorStop: noop }), createLinearGradient: () => ({ addColorStop: noop }), createPattern: () => ({ setTransform: noop }) }, { get: (target, key) => target[key] ?? noop });
class Element {
  children = [];
  dataset = {};
  value = '';
  checked = false;
  clientWidth = 800;
  clientHeight = 600;
  get valueAsNumber() { return Number(this.value); }
  append(...children) { this.children.push(...children); children.forEach(child => { if (typeof child === 'object') child.parent = this; }); }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  replaceWith(child) {
    this.parent.children[this.parent.children.indexOf(this)] = child;
    child.parent = this.parent;
  }
  setAttribute() {}
  setPointerCapture() {}
  getContext() { return ctx; }
}
const elements = new Map();
Object.assign(globalThis, {
  window: {},
  document: {
    querySelector(selector) {
      if (!elements.has(selector)) elements.set(selector, new Element());
      return elements.get(selector);
    },
    createElement: () => new Element(),
  },
  Option: class extends Element {
    constructor(text, value) { super(); this.textContent = text; this.value = value; }
  },
  Path2D: class { moveTo() {} lineTo(x, y) { recordedVertices?.push([x, y]); } quadraticCurveTo() {} closePath() {} arc() {} rect() {} },
  localStorage: { getItem: () => JSON.stringify({ selected: { ship: '../../specs/ships/courser.ts#courser' } }), setItem() {} },
  devicePixelRatio: 1,
  requestAnimationFrame: callback => { frame = callback; return 1; },
  cancelAnimationFrame: noop,
  beams: 0,
});

const viewer = await import('${root}/src/tools/game-object-viewer/main.ts');
const ship = viewer.previewObject;
assert(ship instanceof Ship);
const moduleShades = ship.mounts.map(mount => mount.module?.shades);
const paint = elements.get('#hull-paint');
paint.value = 'cyan';
elements.get('.viewer-controls').onchange({ target: paint });
assert.deepEqual(ship.shades, colors.cyan, 'the hull color control repaints the ship');
assert(ship.segments.filter(segment => segment.hull).every(segment => segment.shades === colors.cyan));
assert.deepEqual(ship.mounts.map(mount => mount.module?.shades), moduleShades, 'hull paint preserves fitted module colors');
const world = ship.world;
const gunMounts = () => ship.mounts.filter(mount => mount.module instanceof CannonSm || mount.module instanceof Laser);
const rows = () => elements.get('#modules').children;
const rowFor = mount => rows()[ship.mounts.indexOf(mount)];
const buttonFor = mount => rowFor(mount).children[2];
const activate = mount => {
  const checkbox = rowFor(mount).children[0].children[0];
  checkbox.checked = true;
  checkbox.onchange();
  ship.updateModules(10);
};
const press = button => button.onpointerdown({ button: 0, pointerId: 1 });
const shots = () => [...world.entities.values()].filter(entity => entity.kind === 'projectile');
const advance = () => { now += 50; frame(now); };
ship.render = noop;
const hitboxes = elements.get('#hitboxes');
assert.equal(viewer.state.hitboxes, false, 'hitboxes start hidden');
let hitboxReads = 0;
const originalHitbox = ship.hitbox.bind(ship);
ship.hitbox = () => { hitboxReads++; return originalHitbox(); };
hitboxes.checked = true;
elements.get('.viewer-controls').onchange({ target: hitboxes });
advance();
assert.equal(viewer.state.hitboxes, true);
assert(hitboxReads > 0, 'the enabled overlay reads the actual collider geometry');
hitboxes.checked = false;
elements.get('.viewer-controls').onchange({ target: hitboxes });
const previousReads = hitboxReads;
advance();
assert.equal(hitboxReads, previousReads, 'hiding the overlay stops drawing hitboxes');
// Rendering is exercised separately below; repeated fire still runs the real frame loop.
const [first, second] = gunMounts();
activate(first);
activate(second);
for (const mount of [first, second]) {
  world.entities.clear();
  mount.module.fireCooldown = 0;
  const button = buttonFor(mount);
  press(button);
  assert.equal(shots().length, 1, 'a fire button produces only its own projectile');
  assert.equal(shots()[0].position.y, mount.localPosition.y);
  button.onpointerup();
  world.entities.clear();
  for (let i = 0; i < 25; i++) advance();
  assert.equal(shots().length, 0, 'release stops repeated fire');
}

for (const mount of [first, second]) mount.module.fireCooldown = 0;
world.entities.clear();
press(buttonFor(first));
press(buttonFor(second));
assert.equal(shots().length, 2, 'two held buttons fire both modules');
buttonFor(first).onpointercancel();
world.entities.clear();
for (let i = 0; i < 25; i++) advance();
assert(shots().length > 0);
assert(shots().every(shot => shot.position.y === second.localPosition.y), 'releasing one button keeps the other firing');
window.onblur();
world.entities.clear();
for (let i = 0; i < 25; i++) advance();
assert.equal(shots().length, 0, 'losing window focus releases every button');

const firstButton = buttonFor(first);
first.module.fireCooldown = 0;
firstButton.onkeydown({ key: 'Enter', repeat: false, preventDefault: noop });
assert.equal(shots().length, 1, 'keyboard fire also selects its own mount');
firstButton.onkeyup({ key: 'Enter', preventDefault: noop });
first.module.fireCooldown = 0;
firstButton.onclick({ detail: 0 });
assert.equal(shots().length, 2, 'an accessible click fires once');
assert(!ship.moduleFiring(first.module));

// Replace the two cannons with identical lasers using the actual dropdown handlers.
elements.get('.viewer-controls').onchange({ target: elements.get('#spec') });
const laserShip = viewer.previewObject;
assert.deepEqual(laserShip.shades, colors.cyan, 'hull color survives preview rebuilding');
const laserMounts = laserShip.mounts.filter(mount => mount.module instanceof CannonSm);
for (const mount of laserMounts) {
  const row = rows()[laserShip.mounts.indexOf(mount)];
  const select = row.children[1];
  select.value = 'laser';
  select.onchange();
  const checkbox = rows()[laserShip.mounts.indexOf(mount)].children[0].children[0];
  checkbox.checked = true;
  checkbox.onchange();
}
laserShip.updateModules(10);
assert(laserMounts.every(mount => mount.module instanceof Laser));
const laserButtons = laserMounts.map(mount => rows()[laserShip.mounts.indexOf(mount)].children[2]);
const visibleBeams = mount => {
  globalThis.beams = 0;
  mount.module.render({ craft: laserShip, segment: laserShip.segmentsAtMount(mount).at(-1) });
  return globalThis.beams;
};
press(laserButtons[1]);
assert.equal(visibleBeams(laserMounts[0]), 0, 'an idle duplicate laser has no beam');
assert.equal(visibleBeams(laserMounts[1]), 1, 'the laser beside the held button shows its beam');
press(laserButtons[0]);
laserButtons[1].onlostpointercapture();
assert.equal(visibleBeams(laserMounts[0]), 1);
assert.equal(visibleBeams(laserMounts[1]), 0);
window.onpagehide();
assert.equal(visibleBeams(laserMounts[0]), 0);

const specSelect = elements.get('#spec');
hitboxes.checked = true;
elements.get('.viewer-controls').onchange({ target: hitboxes });
for (const option of specSelect.children.slice(0, 1)) {
  const name = option.textContent;
  assert(option, name + ' appears in the viewer');
  specSelect.value = option.value;
  elements.get('.viewer-controls').onchange({ target: specSelect });
  const preview = viewer.previewObject;
  assert(preview instanceof Ship);
  let renders = 0;
  let colliderCount = 0;
  const render = preview.render.bind(preview);
  const hitbox = preview.hitbox.bind(preview);
  preview.render = (...args) => { renders++; return render(...args); };
  preview.hitbox = () => { const colliders = hitbox(); colliderCount += colliders.length; return colliders; };
  advance();
  assert(renders > 0, name + ' renders in the viewer');
  assert(colliderCount > 0, name + ' draws its hitboxes');
}
hitboxes.checked = false;
elements.get('.viewer-controls').onchange({ target: hitboxes });

const mustangOption = specSelect.children.find(option => option.textContent === 'Mustang');
assert(mustangOption, 'the turret examples fit the Mustang');
specSelect.value = mustangOption.value;
elements.get('.viewer-controls').onchange({ target: specSelect });
const turretShip = viewer.previewObject;
const fitTurretExample = id => {
  const index = rows().findIndex(row => row.children[1].children.some(option => option.value === id));
  assert(index >= 0, id + ' appears on the compatible mount');
  const select = rows()[index].children[1];
  select.value = id;
  select.onchange();
  const mount = turretShip.mounts[index];
  return { module: mount.module, parts: turretShip.segmentsAtMount(mount), toggle: rows()[index].children[0].children[0] };
};
const counterweight = fitTurretExample('laser-counterweight');
const bearing = counterweight.parts.find(part => part.turretBase);
const laserShades = counterweight.module.shades;
for (const color of ['cyan', 'orange']) {
  paint.value = color;
  elements.get('.viewer-controls').onchange({ target: paint });
  counterweight.module.render({ craft: turretShip, segment: bearing });
  assert.equal(ctx.fillStyle, colors[color][1], 'the fitted bearing uses the current hull fill');
  assert.equal(ctx.strokeStyle, colors[color][2], 'the fitted bearing uses the current hull outline');
  assert.equal(counterweight.module.shades, laserShades, 'hull paint preserves the laser palette');
}
const optic = counterweight.parts.filter(part => part.exposedFromX !== undefined && part.outline === false);
assert(optic.length > 0, 'the optic retracts into its mount');
const extent = (points, axis) => points.map(point => point[axis]);
const midpoint = values => (Math.min(...values) + Math.max(...values)) / 2;
const housing = counterweight.parts.filter(part => !part.turretBase && !optic.includes(part));
const parkedHousing = housing.map(part => part.points(part));
assert(parkedHousing.every(points => midpoint(extent(points, 0)) === 0 && midpoint(extent(points, 1)) === 0),
  'both pieces of the parked receiver are centered over the bearing');
const parked = optic.map(part => part.points(part));
const cap = optic.at(-1);
const capX = parked.at(-1).map(([x]) => x);
const capStart = Math.min(...capX);
const capLength = Math.max(...capX) - capStart;
assert(capLength > 0);
assert.equal(capStart, Math.max(...extent(parkedHousing[0], 0)), 'the native muzzle cap sits flush against the parked housing');
assert(parked.slice(0, -1).every(points => points.every(([x]) => x <= capStart)),
  'the rest of the parked optic is inside the housing');
counterweight.toggle.checked = true;
counterweight.toggle.onchange();
const previousClips = receiverClips;
advance();
assert(receiverClips > previousClips, 'the mount clips the portion of the optic inside it');
for (const dt of [counterweight.module.activationDuration / 2, 10]) {
  turretShip.updateModules(dt);
  const housingTravel = housing[0].points(housing[0])[0][0] - parkedHousing[0][0][0];
  assert(housingTravel < 0, 'the housing moves aft as the optic extends');
  housing.forEach((part, at) => {
    assert.deepEqual(part.points(part), parkedHousing[at].map(([x, y]) => [x + housingTravel, y]),
      'the two pieces of the square move together without deforming');
  });
  const travel = cap.points(cap)[0][0] - parked.at(-1)[0][0];
  assert(travel > 0, 'the optic travels forward');
  optic.forEach((part, at) => {
    part.points(part).forEach(([x, y], vertex) => {
      const [parkedX, parkedY] = parked[at][vertex];
      assert(Math.abs(x - parkedX - travel) < 1e-6 && y === parkedY, 'the entire optic moves with the cap');
    });
  });
}

const assertMuzzle = ({ parts, module }) => {
  const front = Math.max(...parts.filter(part => !part.turretBase).flatMap(part => extent(part.points(part), 0)));
  assert.equal(front, module.barrelLength, module.name + ' fires at the tip of its deployed model');
};
assertMuzzle(counterweight);
counterweight.toggle.checked = false;
counterweight.toggle.onchange();
turretShip.updateModules(10);
assert.deepEqual(optic.map(part => part.points(part)), parked, 'the muzzle cap returns to the same parking position');
assert.deepEqual(housing.map(part => part.points(part)), parkedHousing, 'the housing returns to the center of the bearing');
const span = (points, axis) => Math.max(...extent(points, axis)) - Math.min(...extent(points, axis));
const checkDrum = ({ id, foldAxis }) => {
  const drum = fitTurretExample(id);
  const socket = drum.parts.find(part => !part.turretBase && part.outline !== false);
  const parkedSocket = socket.points(socket);
  const base = drum.parts.find(part => part.turretBase);
  const barrel = drum.parts.find(part => !part.turretBase);
  const mouthX = () => Math.max(...extent(barrel.points(barrel), 0));
  const parkedMouth = mouthX();
  const portFaces = drum.parts.slice(drum.parts.indexOf(socket) + 1);
  const portHidden = () => portFaces.every(face => face.outline === false && span(face.points(face), foldAxis) === 0);
  const openingTime = socket.deployment.start * drum.module.activationDuration;
  const rim = socket.lineWidth ?? objectLineWidth;
  const insetLength = span(parkedSocket, 0) - rim;
  const insetWidth = span(parkedSocket, 1) - rim;
  assert.equal(rim, objectLineWidth, 'the receiver uses the native rim thickness');
  assert(insetLength > 0 && insetWidth > 0 && portFaces.length > 0 && portHidden(), 'the parked receiver has a bare inset');
  assert.equal(midpoint(extent(parkedSocket, 0)), 0, 'the parked receiver is centered over the drum');
  assert.equal(midpoint(extent(parkedSocket, 1)), 0, 'the receiver stays on the barrel axis');
  assert(drum.module.barrelLength < Autogun.barrelLength, 'the turret barrel is shorter than the fixed Autogun');
  const foldedSpan = () => {
    const points = socket.points(socket);
    assert(Math.abs(span(points, 1 - foldAxis) - span(parkedSocket, 1 - foldAxis)) < 1e-6,
      'the receiver changes size along a single axis throughout the cycle');
    return span(points, foldAxis);
  };

  drum.toggle.checked = true;
  drum.toggle.onchange();
  turretShip.updateModules(openingTime / 2);
  const halfSpan = foldedSpan();
  assert(halfSpan > span(parkedSocket, foldAxis), 'the receiver opens first');
  assert.equal(midpoint(extent(socket.points(socket), 0)), 0, 'the receiver opens over the center of the drum');
  assert.equal(mouthX(), parkedMouth, 'the barrel stays inside during opening');
  turretShip.updateModules(openingTime / 2);
  const openSpan = foldedSpan();
  assert(openSpan > halfSpan && Math.abs(mouthX() - parkedMouth) < 1e-6, 'the receiver opens fully before the barrel extends');
  assert(portFaces.every(face => span(face.points(face), foldAxis) > 0), 'the open receiver exposes its port');
  turretShip.updateModules(10);
  assert.equal(foldedSpan(), openSpan);
  assertMuzzle(drum);

  const cover = drum.parts.find(part => part.ejectionHingeX !== undefined);
  const closedCover = cover.points(cover);
  const socketPoints = socket.points(socket);
  const deployed = drum.parts.filter(part => !part.turretBase).map(part => part.points(part));
  assert(Math.min(...extent(socketPoints, 0)) < -base.radius(base), 'the deployed receiver projects past the back of the drum');
  assert.equal(midpoint(extent(closedCover, 0)), drum.module.ejectionOffsetX, 'the casing leaves from the deployed cover');
  for (const axis of [0, 1]) {
    const outer = extent(socketPoints, axis);
    const inner = extent(closedCover, axis);
    assert.equal(midpoint(inner), midpoint(outer), 'the cover stays centered in the receiver');
    assert(Math.min(...inner) - Math.min(...outer) > rim / 2 &&
      Math.max(...outer) - Math.max(...inner) > rim / 2, 'receiver fill separates the cover from the inner edge of the stroke');
  }
  drum.module.fireCooldown = drum.module.fireInterval - 0.05;
  assert.deepEqual(socket.points(socket), socketPoints, 'the receiver stays in place through ejection');
  assert.deepEqual(cover.points(cover), closedCover, 'the ejection animation preserves the cover collider');
  const drawCover = () => {
    recordedVertices = [];
    drum.module.render({ segment: cover, craft: turretShip });
    const points = recordedVertices;
    recordedVertices = undefined;
    return points;
  };
  const openCover = extent(drawCover(), 0);
  assert(Math.min(...openCover) > drum.module.ejectionOffsetX && Math.max(...openCover) === Math.max(...extent(closedCover, 0)),
    'on firing the cover tips clear of the center and remains attached at the forward edge');
  drum.module.fireCooldown = 0;
  assert.deepEqual(drawCover(), closedCover, 'the cover settles back between shots');

  drum.toggle.checked = false;
  drum.toggle.onchange();
  turretShip.updateModules(drum.module.dischargeDuration + (drum.module.activationDuration - openingTime) / 2);
  assert(mouthX() > parkedMouth && mouthX() < drum.module.barrelLength, 'the barrel is partway back');
  assert.equal(foldedSpan(), openSpan, 'the receiver stays open while the barrel retracts');
  turretShip.updateModules((drum.module.activationDuration - openingTime) / 2 + openingTime / 2);
  assert(Math.abs(mouthX() - parkedMouth) < 1e-6 && Math.abs(foldedSpan() - halfSpan) < 1e-6,
    'the receiver folds after the barrel is back inside');
  turretShip.updateModules(10);
  assert.deepEqual(socket.points(socket), parkedSocket, 'the receiver returns to its original folded outline');
  assert(portHidden(), 'closing the receiver fully conceals its port again');
  return { base, insetArea: insetLength * insetWidth, deployed };
};
const widthwise = checkDrum({ id: 'autogun-drum', foldAxis: 1 });
const lengthwise = checkDrum({ id: 'autogun-drum-length', foldAxis: 0 });
assert(lengthwise.insetArea < widthwise.insetArea, 'lengthwise folding leaves a smaller parked inset');
assert.deepEqual(lengthwise.deployed, widthwise.deployed, 'both Drum Cassettes reach the same deployed pose');
const { base } = widthwise;

const assertBearing = (foundation, reference) => {
  assert.equal(foundation.radius(foundation), reference.radius(reference), 'the bearing matches its reference diameter');
  assert.notEqual(foundation.outline, false, 'the bearing uses the native outline');
  assert.equal(foundation.lineWidth ?? objectLineWidth, reference.lineWidth ?? objectLineWidth, 'the bearing matches its reference rim width');
};
assertBearing(base, fitTurretExample('autogunTurret').parts.find(part => part.turretBase));
assert.equal(base.radius(base), 8);
assertBearing(bearing, base);
assert(base.hullPaint && bearing.hullPaint);
const plasmaBearing = fitTurretExample('plasmaAcceleratorTurret').parts.find(part => part.turretBase);
assertBearing(plasmaBearing, base);
const chargeCells = ({ parts, module }) => parts.filter(part => part.rechargeDelay > 0 && part.rechargeDelay < module.fireInterval);
const stockCells = chargeCells(fitTurretExample('plasmaAccelerator'));
assert.equal(stockCells.length, 3);
const plasmaOptions = rows().flatMap(row => row.children[1].children).filter(option => option.value.startsWith('plasma-'));
assert(plasmaOptions.some(option => option.value === 'plasma-coil-carriage'), 'the original Pocket Doors mount is selectable');
for (const { value: id } of plasmaOptions) {
  const plasma = fitTurretExample(id);
  assertBearing(plasma.parts.find(part => part.turretBase), plasmaBearing);
  const cells = chargeCells(plasma);
  assert.deepEqual(cells.map(part => part.rechargeDelay), stockCells.map(part => part.rechargeDelay),
    id + ' uses the three charge stages of the fixed accelerator');
  plasma.toggle.checked = true;
  plasma.toggle.onchange();
  for (const dt of [0, plasma.module.activationDuration / 2, 10]) {
    turretShip.updateModules(dt);
    for (const cell of cells) {
      assert.equal(midpoint(extent(cell.points(cell), 1)), 0, id + ' keeps the charge cells centered throughout deployment');
    }
  }
  assertMuzzle(plasma);
}

const saddle = fitTurretExample('plasma-coil-sled');
const door = saddle.parts.find(part => part.deployment?.hinge);
assert(door, 'the saddle has a hinged door');
const { hinge, start = 0, end = 1 } = door.deployment;
const closed = door.points(door);
saddle.toggle.checked = true;
saddle.toggle.onchange();
turretShip.updateModules(saddle.module.activationDuration * (start + end) / 2);
const halfway = door.points(door);
turretShip.updateModules(10);
const open = door.points(door);
assert.notDeepEqual(halfway, closed);
assert.notDeepEqual(halfway, open);
for (const pose of [halfway, open]) {
  pose.forEach(([x, y], i) => {
    const [closedX, closedY] = closed[i];
    const reach = Math.hypot(closedX - hinge.x, closedY - hinge.y);
    assert(Math.abs(Math.hypot(x - hinge.x, y - hinge.y) - reach) < 1e-6, 'the door swings about its own fixed pivot');
    assert(Math.hypot(x, y) <= door.radius(door) + 1e-6, 'the door stays inside its bounds through the swing');
  });
}
saddle.module.aimRotation = Math.PI / 2;
door.points(door).forEach(([x, y], i) => {
  assert(Math.abs(x + open[i][1]) < 1e-6 && Math.abs(y - open[i][0]) < 1e-6, 'the hinge turns with the turret');
});

const boosterOption = specSelect.children.find(option => option.textContent === 'Booster fixture');
assert(boosterOption, 'the test ship appears in the viewer');
specSelect.value = boosterOption.value;
elements.get('.viewer-controls').onchange({ target: specSelect });
const excel = viewer.previewObject;
const boosterMounts = excel.mounts.filter(mount => mount.module?.behavior === 'thrustBooster');
assert.equal(boosterMounts.length, 2, 'the fixture supplies two boosters');
const boosterRows = boosterMounts.map(mount => rows()[excel.mounts.indexOf(mount)]);
assert(boosterRows.every(row => row.children[0].children[0].hidden), 'boosters have no toggle checkbox');
assert(boosterRows.every(row => row.children[2].textContent === 'Boost' && !row.children[2].hidden));
press(boosterRows[0].children[2]);
assert(boosterMounts.every(mount => mount.module.fireCooldown > 0), 'one Boost button triggers both ready boosters');
const boosterMultiplier = boosterMounts.reduce((factor, mount) => factor * mount.module.booster.multiplier, 1);
assert.equal(excel.thrustBoostFactor, 1, 'boost starts at normal thrust');
excel.updateModules(boosterMounts[0].module.booster.rampDuration);
assert.equal(excel.thrustBoostFactor, boosterMultiplier, 'the viewer uses the multiplicative ship boost');
boosterRows[0].children[2].onpointerup();
const typeSelect = elements.get('#object-type');
typeSelect.value = 'navBeacon';
elements.get('.viewer-controls').onchange({ target: typeSelect });
assert(viewer.previewObject instanceof NavBeacon, 'the nav beacon category uses the game craft model');
assert.equal(elements.get('#spec').children[0].textContent, 'Nav Beacon');
assert.equal(elements.get('#source').textContent, 'src/specs/nav-beacon.ts');
assert.equal(elements.get('#module-controls').hidden, true);
Object.defineProperty(performance, 'now', { value: () => 0, configurable: true });
glowCircles = 0;
glowAlphas.length = 0;
viewer.previewObject.render({ zIndex: renderingLayers.glowAboveShips });
assert.equal(glowCircles, 5, 'the center and four antenna tips glow');
const initialGlow = [...glowAlphas];
assert(new Set(initialGlow).size > 1, 'beacon lights pulse independently');
const antennae = viewer.previewObject.segments.filter(segment => viewer.previewObject.hullSegments.indexOf(segment.module) >= 4);
assert.equal(antennae.length, 8);
assert(antennae.every(segment => segment.zIndex === renderingLayers.modulesBelowShipHull), 'antennae render below the hull');
glowAlphas.length = 0;
new NavBeacon({ id: viewer.previewObject.id + 1 }).render({ zIndex: renderingLayers.glowAboveShips });
assert.notDeepEqual(glowAlphas, initialGlow, 'different beacons have different pulse phases');
Object.defineProperty(performance, 'now', { value: () => 500, configurable: true });
glowAlphas.length = 0;
viewer.previewObject.render({ zIndex: renderingLayers.glowAboveShips });
assert.notDeepEqual(glowAlphas, initialGlow, 'the beacon glows pulse with time');
const tip = viewer.previewObject.segments.find(segment => segment.module === viewer.previewObject.hullSegments[8]);
tip.health = 0;
glowCircles = 0;
viewer.previewObject.render({ zIndex: renderingLayers.glowAboveShips });
assert.equal(glowCircles, 4, 'a damaged antenna tip stops glowing');
advance();
console.log('Viewer controls and nav beacon preview work');
`;

const bundle = await rolldown({
  input: entryId,
  external: ['node:assert/strict'],
  plugins: [
    {
      name: 'game-object-viewer-fixture',
      resolveId: (id) =>
        id === entryId
          ? id
          : id.endsWith('.css')
            ? '\0empty-style.ts'
            : undefined,
      load(id) {
        if (id === entryId) return scenario;

        if (id === '\0empty-style.ts') return '';

        if (id.endsWith('/src/client/audio/sound-loader.ts')) {
          return 'export const unlockAudio=()=>{};export const playSound=()=>{};';
        }

        if (id.endsWith('/src/client/effects/beam-effect.ts')) {
          return 'export const renderBeamEffect=()=>globalThis.beams++;';
        }

        if (id.endsWith('/src/tools/game-object-viewer/main.ts')) {
          return readFileSync(id, 'utf8').replaceAll(
            'import.meta.hot',
            '({data: {}, accept() {}, dispose() {}})',
          );
        }

        if (id.endsWith('/src/tools/game-object-viewer/catalog.ts')) {
          return (
            shipFiles
              .map(
                (file, index) =>
                  `import * as ship${index} from '../../specs/ships/${file}';`,
              )
              .join('\n') +
            "\nimport { boosterShipSpec } from '" +
            process.cwd() +
            "/tests/support/booster-ship.ts';\n" +
            readFileSync(id, 'utf8').replace(
              /const specs = import\.meta\.glob[\s\S]*?\n\);/,
              `const specs = { ${shipFiles
                .map(
                  (file, index) => `'../../specs/ships/${file}': ship${index}`,
                )
                .join(', ')} };
              const courser = specs['../../specs/ships/courser.ts'].courser;
              specs['../../specs/ships/courser.ts'] = { courser: {
                ...courser,
                hullSegments: courser.hullSegments.map(segment => ({
                  ...segment,
                  mounts: segment.mounts?.map(slot => slot.map(mount => ({
                    ...mount,
                    fits: mount.fits.includes('cannonSm') ? ['cannonSm', 'laser'] : mount.fits,
                  }))),
                })),
              } };
              specs['../../specs/ships/booster-fixture.ts'] = { boosterFixture: boosterShipSpec };`,
            )
          );
        }
      },
    },
    buildPrePlugin(),
  ],
});

const { output } = await bundle.generate({
  format: 'esm',
  inlineDynamicImports: true,
});

await bundle.close();
await import(
  'data:text/javascript;base64,' +
    Buffer.from(output[0].code).toString('base64')
);
