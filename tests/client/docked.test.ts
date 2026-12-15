import { runProductionScenario } from '../support/build-plugin';
import '../support/audio-context.ts';

// Exercise the mechanics and assertions together under production transforms.
// The browser UI suite checks the HTML docking loader across production chunks.
const scenario = `
import assert from 'node:assert/strict';
import { installExampleModules } from '${process.cwd()}/tests/support/example-modules.ts';
installExampleModules();
import * as Vec from '${process.cwd()}/src/client/utilities/vector.ts';
import { damage } from '${process.cwd()}/src/client/objects/damage.ts';
import { Ship } from '${process.cwd()}/src/client/objects/ship.ts';
import { PredictionManager } from '${process.cwd()}/src/client/prediction/prediction.ts';
import { cloneEntity } from '${process.cwd()}/src/client/simulation/world-state.ts';
import { createWorld, addEntity } from '${process.cwd()}/src/client/simulation/world.ts';
import { diamond as diamondSpec, itemTypes, message as messageSpec } from '${process.cwd()}/src/specs/items/index.ts';
import { Autogun, CargoHatch, HornDrill, PowerPlant, PowerPlant2E, ShieldGenerator, ShieldGeneratorMd, ThrusterSingleMd, thrusters, moduleTypes } from '${process.cwd()}/src/client/objects/modules/index.ts';
import { Item } from '${process.cwd()}/src/client/objects/item.ts';

import { setCraftActionDispatcher } from '${process.cwd()}/src/client/network/craft-actions.ts';
import { player, adoptPlayerShip, paintUnlocked, readSlate, syncPaintUnlocks, unlockPaint } from '${process.cwd()}/src/client/player.ts';
import { game } from '${process.cwd()}/src/client/game.ts';
import { presentEvents } from '${process.cwd()}/src/client/effects/present-events.ts';
import { sparks } from '${process.cwd()}/src/client/effects/shrapnel.ts';
import { colors, paintColors } from '${process.cwd()}/src/specs/colors.ts';
import { mustang } from '${process.cwd()}/src/specs/ships/mustang.ts';
import { flight } from '${process.cwd()}/src/specs/control-ship.ts';
import { fitsOf, cargoMenuEntriesOf, readyDelivery, tradeName, tradePrice } from '${process.cwd()}/src/client/ui/docked-model.ts';
import { tradeKey, missionTime } from '${process.cwd()}/src/client/ui/components/dock/format.ts';
import { MissionPanel } from '${process.cwd()}/src/client/ui/components/dock/mission-panel.tsx';
import { MissionIcon } from '${process.cwd()}/src/client/ui/components/dock/mission-icon.tsx';
import { showroomShip } from '${process.cwd()}/src/client/ui/dom/showroom.ts';
import { missionState } from '${process.cwd()}/src/client/network/mission-actions.ts';
import { applyCraftAction } from '${process.cwd()}/src/client/network/craft-actions.ts';

// Reward lookup must not depend on the palette object's enumeration order.
const redShades = colors.red;
delete colors.red;
colors.red = redShades;
const paintsBeforeUnknownReward = [...player.unlockedPaints];
assert(unlockPaint('UNKNOWN', 'TEST') === undefined);
assert.deepEqual(player.unlockedPaints, paintsBeforeUnknownReward);

sparks.length = 0;
presentEvents({ events: [
  { type: 'drillDamage', targetId: 1, by: 1, damage: 1,
    color: '#f0a', position: Vec.create() },
  { type: 'collision', a: 1, b: 2, impact: 80,
    colors: ['#f00', '#0af'], damage: [1, 1], position: Vec.create() },
] });
assert.deepEqual(new Set(sparks.map(({ color }) => color)),
  new Set(['#f0a', '#f00', '#0af']),
  'damage sparks use the contacted outlines');
sparks.length = 0;

// A hull segment destroyed by an impact also breaks off as short-lived,
// physical wreckage instead of disappearing with the surviving hull's split.
const battered = new Ship({shades: colors.white}).addToScene();
const corner = battered.segments.find(({ hull, core, health }) => hull && !core && health > 0);
corner.health = 0;
battered.update(0);
const hullWreckage = game.crafts.at(-1);
assert(hullWreckage !== battered && hullWreckage.decay && hullWreckage.hitbox().length,
  'destroyed hull remains as physical wreckage');

player.credits = 10000;
// A server-restored negative ID can coincide with the next local allocation.
const purchaseShip = new Ship();
const restoredHatch = new CargoHatch();
restoredHatch.id--;
purchaseShip.fit(restoredHatch, purchaseShip.mounts[0]);
const purchase = purchaseShip.applyDockAction({ action: 'buy', module: moduleTypes.indexOf(Autogun) }, player);
assert(purchase && purchase.moduleId !== restoredHatch.id,
  'buy allocates an ID distinct from restored equipment');
assert.equal(new Set(purchaseShip.modules.map(module => module.id)).size, 2,
  'purchase keeps module identities unique');
assert(purchaseShip.applyDockAction({ action: 'equip', moduleId: purchase.moduleId, mount: 0 }, player),
  'purchased autogun replaces the starter hatch');
assert(purchaseShip.mounts[0].module instanceof Autogun && purchaseShip.cargoContents[0] === restoredHatch,
  'equip addresses the purchased instance and stows the hatch');
assert.equal(purchaseShip.applyDockAction({ action: 'buy', module: moduleTypes.indexOf(Autogun), moduleId: purchase.moduleId }, player), undefined,
  'duplicate purchase IDs are rejected');
const ship = new Ship({ shades: colors.white }).addToScene();
const engineMount=ship.mounts.find(mount=>mount.fits.includes(ThrusterSingleMd));
assert.deepEqual(fitsOf(ship,engineMount),thrusters.filter(type=>engineMount.fits.includes(type)),
  'the dock list preserves thruster display order and only offers compatible types');
const excel = new Ship({ shipType: 'excel15' });
const powerMount = excel.mounts.find(mount => mount.fits.includes(PowerPlant2E));
const ownedPlant = new PowerPlant2E();
excel.cargoContents.push(ownedPlant);
const powerRows = fitsOf(excel, powerMount);
assert.deepEqual(
  powerRows.map(type => type.definitionId),
  ['powerPlant3A', 'powerPlant3L', 'powerPlant3H', 'powerPlant3E',
    'powerPlant2A', 'powerPlant2L', 'powerPlant2H', 'powerPlant2E'],
  'the dock lists larger compatible power plants first in the fixed model order',
);
assert(powerRows.includes(ownedPlant), 'the dock offers the owned power plant');
// Exercise every thruster independently of the production ships' loadouts.
const thrusterHull=[
  {health:100,core:true,points:[[-16,-20],[8,0],[-16,20]],
    mounts:[[{x:-16,y:0,fits:thrusters.map(type=>type.definitionId)}], [{x:0,y:0,fits:['powerPlant2E']}]]},
  {health:100,core:true,points:[[8,0],[20,0],[-16,20]]}
];
const sentActions = [];
setCraftActionDispatcher((ship, action) => {
  const applied = ship.applyDockAction(action, player);
  if (applied) sentActions.push(applied);
  return applied;
});
const fullSeller = new Ship({shades: colors.white});
const saleGun = new Autogun();
fullSeller.fit(saleGun, fullSeller.mounts[0]);
fullSeller.cargoContents = Array.from({length: fullSeller.cargoSpace}, () => new Item(itemTypes.find(item => item.rounds)));
fullSeller.cargoContents[0].rounds = 150;
const fullContents = [...fullSeller.cargoContents];
const saleBalance = player.credits;
assert.equal(applyCraftAction(fullSeller, {action: 'sell', objectIds: [saleGun.id, 123456789]}), undefined);
assert.equal(fullSeller.mounts[0].module, saleGun, 'invalid batch leaves the fitted gun alone');
assert(applyCraftAction(fullSeller, {action: 'sell', objectIds: [saleGun.id]}), 'full cargo allows selling an equipped gun');
assert(!fullSeller.mounts[0].module && !saleGun.mount, 'selling clears the mount');
assert.deepEqual(fullSeller.cargoContents, fullContents, 'selling does not need a cargo slot or unload ammo');
assert.equal(fullSeller.cargoContents[0].rounds, 150, 'cargo ammo remains unchanged');
assert.equal(player.credits, saleBalance + saleGun.price, 'selling pays once');
assert.equal(applyCraftAction(fullSeller, {action: 'sell', objectIds: [saleGun.id]}), undefined, 'sold equipment cannot be sold again');

const wreck = new Ship({ shades: colors.white, velocity: Vec.create(12, -7), spin: 0.2 }).addToScene();
const contents = [diamondSpec, messageSpec, messageSpec].map(itemData =>
  new Item(itemData).addToScene());
contents.forEach(item => item.remove());
wreck.cargoContents.push(...contents);
wreck.segments.filter(segment=>segment.hull && segment.core).forEach(segment=>{segment.health=0;});
wreck.update(0);
assert(wreck.dead, 'destroyed ship is removed');
for (const item of contents) {
  assert(!item.dead && game.sprites.includes(item), 'cargo and every message are released');
  assert(Math.abs(Vec.length(Vec.subtract(item.velocity, wreck.velocity)) * item.mass - 30) < 1e-9,
    'released contents receive an outward impulse scaled by their mass');
  assert(Math.abs(item.spin) <= 0.5 / item.mass,
    'released contents receive a small random impulse without inheriting ship spin');
}
assert(new Set(contents.map(item => item.spin)).size > 1, 'contents tumble independently');
let second = new CargoHatch();
let first = new CargoHatch();
first.shades = colors.red;
second.shades = colors.orange;
ship.cargoContents.push(first, second);
const mount = ship.mounts[0];
const equip = module => applyCraftAction(ship, {action:'equip',moduleId:module.id,mount:0});
const stableRows = () => assert.deepEqual(fitsOf(ship,mount).slice(0,2).map(module=>module.id),
  [first.id,second.id], 'equip and remove preserve module acquisition order');
stableRows();
equip(second);
assert(mount.module === second, 'equip second instance');
stableRows();
applyCraftAction(ship,{action:'remove',mount:0});
assert(!mount.module && ship.cargoContents.includes(second), 'remove second instance');
stableRows();
equip(first);
assert(mount.module === first, 'equip first instance');
stableRows();
equip(second);
assert(mount.module === second && ship.cargoContents.includes(first), 'swap fitted instances');
stableRows();
// Snapshots replace module objects while preserving acquisition order and paint.
const dockWorld = createWorld();
addEntity(dockWorld,ship);
new PredictionManager({world:dockWorld}).reconcile({tick:0,entities:[cloneEntity({entity:ship})]});
first = ship.modules.find(module=>module.id===first.id);
second = ship.modules.find(module=>module.id===second.id);
stableRows();
assert(first.shades === colors.red && second.shades === colors.orange, 'paint identity');
assert(ship.segments.filter(segment=>segment.mount===mount).every(segment=>segment.shades===colors.orange),
  'equipped paint');
applyCraftAction(ship,{action:'remove',mount:0});
applyCraftAction(ship,{action:'sell',objectIds:[second.id]});
assert(!ship.cargoContents.includes(second) && ship.cargoContents.includes(first), 'sell exact selected instance');
assert.deepEqual(sentActions.at(-1),{action:'sell',objectIds:[second.id]}, 'sale sends exact cargo IDs');
assert(fitsOf(ship,mount)[0]===first, 'remaining owned module replaces sold row');
const lowerMount = ship.mounts[6];
ship.fit(first,lowerMount);
assert(fitsOf(ship,mount)[0]===CargoHatch, 'module fitted elsewhere is not offered');
assert(!ship.cargoContents.length && ship.modules[0]===first, 'fitting preserves ownership');

const beforeBuy = player.credits;
const purchaseAction = applyCraftAction(ship,{action:'buy',module:moduleTypes.indexOf(CargoHatch)});
const bought = ship.modules.find(module=>module.id===purchaseAction.moduleId);
assert(bought.constructor===CargoHatch && bought!==first, 'purchase appends a fresh instance');
assert(player.credits===beforeBuy-CargoHatch.price, 'purchase debits once');
equip(bought);
assert(mount.module===bought && !ship.cargoContents.length, 'new purchase fits');
for (const shades of paintColors) {
  assert(paintUnlocked(shades), 'every paint starts unlocked');
  const paint = paintColors.indexOf(shades);
  applyCraftAction(ship,{action:'paint',paint,moduleId:bought.id,mount:0});
  assert(bought.shades===shades, 'default paint applies to modules');
  applyCraftAction(ship,{action:'paint',paint});
  assert(ship.shades===shades, 'default paint applies to the hull');
}
applyCraftAction(ship,{action:'paint',paint:2,moduleId:bought.id,mount:0});
assert(bought.shades===colors.yellow, 'paint purchased module yellow');
applyCraftAction(ship,{action:'paint',paint:5,moduleId:bought.id,mount:0});
assert(bought.shades===colors.violet && first.shades===colors.red, 'painting preserves other modules');

// Keep exercising unlock rewards with a restricted paint selection.
syncPaintUnlocks(486);
assert(unlockPaint('RED', 'DAMAGED'), 'RED unlocks its paint');
assert(!('unlock' in messageSpec), 'wreckage messages do not reward paint');
const slatePickup = {type:'itemCollected',itemId:999,resource:4,message:'GOLD ORE 100/200'};
const messages = [];
const onMessage = (slate) => {
  messages.push(slate.message);
  readSlate(slate);
};
presentEvents({playerNumber:1,events:[{...slatePickup,by:2}],onMessage});
assert.deepEqual(messages, [], 'message items are presented only to the player who collected them');
presentEvents({playerNumber:1,events:[{...slatePickup,by:1}],onMessage});
presentEvents({playerNumber:1,events:[{...slatePickup,by:1,message:'AMETHYST CLUSTER 300/400'}],onMessage});
assert.deepEqual(messages, ['GOLD ORE 100/200', 'AMETHYST CLUSTER 300/400'],
  'message items deliver their coordinates without a paint reward');
applyCraftAction(ship,{action:'paint',paint:0,moduleId:bought.id,mount:0});
assert(bought.shades===colors.red && first.shades===colors.red, 'paint purchased instance');
applyCraftAction(ship,{action:'paint',paint:1,moduleId:bought.id,mount:0});
assert(bought.shades===colors.orange && first.shades===colors.red, 'independent paint');
mount.health=3.11111;
const repairCredits=player.credits;
player.credits=0;
assert.equal(applyCraftAction(ship,{action:'repair',moduleId:bought.id,mount:0}),undefined,
  'unaffordable module repair is rejected');
assert.equal(mount.health,3.11111, 'rejected repair preserves health');
player.credits=repairCredits;
applyCraftAction(ship,{action:'repair',moduleId:bought.id,mount:0});
assert(mount.health===CargoHatch.healthActivated && player.credits===repairCredits-1,
  'module repair charges for displayed missing HP');
assert.deepEqual(sentActions.at(-1),{action:'repair',moduleId:bought.id,mount:0},
  'module repair sends its mounted instance');
applyCraftAction(ship,{action:'remove',mount:0});
assert(!bought.mount && ship.cargoContents[0]===bought, 'removed instance becomes cargo');

const ore={...diamondSpec,name:'Ore',resource:2,price:7};
const gem={...diamondSpec,name:'Diamond',price:11};
for(const [Type,name] of [[ShieldGenerator,'Example Shield'],[ShieldGeneratorMd,'Example Large Shield']]) {
  assert.equal(new Type().name,name, 'shield names preserve their stored case');
}
ship.cargoContents.push(...Array.from({length:11},()=>new Item(ore)));
assert(ship.cargoContents.length>=ship.cargoSpace, 'loose module fills twelfth cargo space');
ship.fit(bought,mount);
assert(ship.cargoContents.length<ship.cargoSpace, 'equipping frees cargo space');
ship.fit(0,mount);
assert(ship.cargoContents.length>=ship.cargoSpace, 'removing consumes cargo space');
const fullCredits=player.credits;
assert.equal(applyCraftAction(ship,{action:'buy',module:moduleTypes.indexOf(CargoHatch)}),undefined,
  'full cargo rejects purchases');
assert(player.credits===fullCredits && ship.modules.length===2, 'rejected buy preserves credits and ownership');
ship.cargoContents=[bought,new Item(ore),new Item(gem),new Item(ore)];
assert.deepEqual(cargoMenuEntriesOf(ship),[[gem,1],[bought,1],[ore,2]],
  'cargo groups resources alphabetically while keeping individual module instances');
ship.cargoContents.reverse();
assert.deepEqual(cargoMenuEntriesOf(ship),[[gem,1],[bought,1],[ore,2]], 'inventory reordering does not move trade rows');
const away = {kind:'delivery',id:'away',title:'Ore shipment',canComplete:false,cargoSlots:2,targets:[81,82],reward:100};
const local = {...away,id:'local',canComplete:true,targets:[83,84]};
missionState.active = [{kind:'fetch',canComplete:true}, away, local];
const shipment = [81,83,82,84,85].map(id=>new Item(ore,{id}));
const entries = cargoMenuEntriesOf({kind:'ship',cargoContents:shipment});
const awayEntry = entries.find(entry => entry[2]===away);
const localEntry = entries.find(entry => entry[2]===local);
assert.equal(entries.length, 3, 'unmatched cargo and each delivery have their own row');
assert.equal(awayEntry[1], 2);
assert.notEqual(tradeKey(awayEntry),tradeKey(localEntry), 'identical titles have distinct trade keys');
assert.equal(readyDelivery(entries.find(entry => !entry[2])), undefined, 'unmatched cargo sells normally');
assert.equal(readyDelivery(awayEntry), undefined, 'a sale elsewhere does not complete a delivery');
assert.equal(tradePrice(awayEntry), ore.price, 'selling away from the destination pays the normal unit price');
assert.equal(readyDelivery(localEntry), local, 'a full consignment can be delivered in one transaction');
assert.equal(tradePrice(localEntry), 2 * ore.price + local.reward);
assert.deepEqual(cargoMenuEntriesOf({kind:'station',cargoContents:shipment}), [[ore,5]],
  'sold shipments join station stock immediately, even before the mission log updates');
const partial = cargoMenuEntriesOf({kind:'ship',cargoContents:shipment.slice(0,3)}).find(entry=>entry[2]===local);
assert.equal(readyDelivery(partial), undefined, 'even a stale ready flag cannot submit a partial delivery');
const courier = {...local,item:'diamond',title:'Courier diamond',cargoSlots:1,targets:[91]};
missionState.active = [courier,{kind:'survey',targets:[92]}];
const carrier = new Ship();
carrier.cargoContents = [91,92,93].map(id=>new Item(diamondSpec,{id}));
const diamonds = cargoMenuEntriesOf(carrier);
assert.deepEqual(diamonds.map(row=>[tradeName(row),row[1],!!row[2]]),
  [['Courier diamond',1,true],['Diamond',2,false]], 'only the assigned diamond belongs to the contract');
assert.equal(readyDelivery(diamonds[0]), courier);
assert(applyCraftAction(carrier,{action:'sell',objectIds:[92]}), 'unassigned diamonds sell normally');
assert.deepEqual(carrier.cargoContents.map(item=>item.id), [91,93]);
const courierBalance = player.credits;
assert(applyCraftAction(carrier,{action:'sell',objectIds:[93,91]}), 'a courier diamond can be sold with ordinary cargo');
assert.deepEqual(sentActions.at(-1),{action:'sell',objectIds:[93,91]});
assert.equal(player.credits, courierBalance + 2 * diamondSpec.price, 'prediction credits the sale and leaves mission rewards to the server');
assert.deepEqual(carrier.cargoContents, []);
assert.deepEqual([1,60,105].map(missionTime), ['1 min','1h','1h 45min']);
const kestrelModules = kind => showroomShip('kestrel', kind).modules.map(module => module.behavior);
const stockModules = kestrelModules();
assert(stockModules.includes('hornDrill') && stockModules.includes('searchLight'));
const transportModules = stockModules.filter(behavior => behavior !== 'hornDrill' && behavior !== 'searchLight');
for (const kind of ['ambush', 'escort']) {
  const icon = MissionIcon({mission: {kind, item: 'kestrel'}});
  assert(icon.includes('data-mission-kind="' + kind + '"'));
  assert.deepEqual(kestrelModules(kind), transportModules, kind);
}
assert.deepEqual(kestrelModules(), stockModules, 'the hangar keeps the stock equipment');
missionState.active = [];
const mission = {cargoSlots: 2, minutesLeft: 45, reward: 180};
const preview = MissionPanel({mission, preview: 'offer'});
assert.match(preview, /<button[^>]* disabled[^>]*>Accept mission</);
assert.match(preview, />2 required</);
assert.match(preview, />Time limit</);
assert.match(preview, />180[$]</);
const accepted = MissionPanel({mission, preview: 'accepted'});
assert.match(accepted, />Time remaining</);
assert.doesNotMatch(accepted, /<button/);
carrier.cargoContents = [new Item(diamondSpec,{id:91})];
assert.deepEqual(cargoMenuEntriesOf(carrier),[[diamondSpec,1]], 'a recovered diamond from another pilot is ordinary cargo');
const beforeSale=player.credits;
applyCraftAction(ship,{action:'sell',objectIds:[bought.id]});
assert(ship.modules.length===1 && ship.modules[0]===first, 'cargo sale preserves equipped module');
const oreIds=ship.cargoContents.filter(object=>object.item===ore).map(object=>object.id);
applyCraftAction(ship,{action:'sell',objectIds:oreIds});
assert(ship.cargoContents.length===1 && ship.cargoContents[0].item===gem, 'ore stack sale');
syncPaintUnlocks(486);
assert(!paintUnlocked(colors.cyan), 'cyan is locked before selling a diamond');
applyCraftAction(ship,{action:'sell',objectIds:[ship.cargoContents[0].id]});
assert(!ship.cargoContents.length && player.credits===beforeSale+CargoHatch.price+25, 'last cargo sale');
assert(unlockPaint('CYAN', 'DIAMOND SOLD') && paintUnlocked(colors.cyan), 'diamond sale unlocks cyan paint');
assert.equal(unlockPaint('CYAN', 'DIAMOND SOLD'), undefined, 'cyan only unlocks once');
syncPaintUnlocks(undefined);
assert(paintUnlocked(colors.cyan), 'no authoritative mask preserves the optimistic unlock');
syncPaintUnlocks(486);
assert(!paintUnlocked(colors.cyan), 'unchanged authoritative mask rolls back a rejected diamond-sale unlock');
unlockPaint('CYAN', 'DIAMOND SOLD');
syncPaintUnlocks(502);
assert(paintUnlocked(colors.cyan), 'updated authoritative mask preserves an accepted unlock');

// Repair one synthetic hull without changing an adjacent damaged piece.
const repairing = new Ship({
  hullSegments: [
    { health: 100, core: true, points: [[-4, -4], [4, -4], [0, 0]] },
    { health: 60, points: [[-4, -4], [0, 0], [-4, 4]] },
  ],
});
const repairAccount = { credits: 100 };
repairing.hullHealth = [92.5, 10];
const repairOne = { action: 'repairHull', hullIndex: 0 };
assert(repairing.applyDockAction(repairOne, repairAccount));
assert.equal(repairAccount.credits, 92);
assert.deepEqual(repairing.hullHealth, [100, 10]);
assert.equal(repairing.applyDockAction(repairOne, repairAccount), undefined);

// Rebuild hulls without duplicating mounts or resurrecting destroyed cargo.
lowerMount.hull.health=1.11111;
const hullRepairCost=ship.repairCost();
const hullRepairCredits=player.credits;
applyCraftAction(ship,{action:'repair'});
assert(lowerMount.hull.health===lowerMount.hull.module.health, 'hull repair');
assert.equal(player.credits,hullRepairCredits-hullRepairCost, 'hull repair charges for missing HP');
assert.deepEqual(sentActions.at(-1),{action:'repair'}, 'hull repair sends its own dock action');
const damaged = new Ship({shades: colors.white}).addToScene();
const spare = new CargoHatch();
const lost = new CargoHatch();
damaged.cargoContents.push(spare, lost);
const lostMount = damaged.mounts[0];
damaged.fit(lost, lostMount);
const oldMountCount = damaged.mounts.length;
lostMount.hull.health = 0;
damaged.update(0);
assert(!damaged.modules.includes(lost) && damaged.modules[0] === spare, 'lost hull removes equipped ownership');
assert(damaged.mounts.length === oldMountCount - 1, 'lost hull removes its mount');
damaged.fixHull(); damaged.fixHull();
assert(damaged.mounts.length === oldMountCount, 'repair restores mounts exactly once');
assert(damaged.cargoContents.length === 1 && damaged.cargoContents[0] === spare, 'repair does not restore lost modules');

// A destroyed module becomes wreckage, not a free module in the hold.
const brokenMount = damaged.mounts.find(slot => slot.fits.includes(CargoHatch));
damaged.fit(spare, brokenMount);
const segment = damaged.segmentsAtMount(brokenMount)[0];
segment.active = 1;
const attachedDoor = segment.points(segment).map(([x,y]) => Vec.add(segment.localPosition, Vec.create(x,y)));
damage(segment, CargoHatch.healthActivated);
damaged.update(0);
assert(!damaged.modules.length && !damaged.cargoContents.length && !brokenMount.module, 'destroyed module removed');
assert(!damaged.segmentsAtMount(brokenMount).length, 'destroyed geometry detached');
const wreckage = game.crafts.at(-1);
assert(wreckage !== damaged && wreckage.decay && wreckage.hitbox().length, 'detached cargo hatch remains physical wreckage');
assert.equal(wreckage.segments.length, 1, 'detached cargo hatch leaves only its physical door');
assert(!wreckage.segments[0].catches, 'detached cargo hatch omits its cargo contact point');
assert.deepEqual(wreckage.shades, colors.violet, 'detached cargo hatch retains its pink module color');
assert.equal(wreckage.segments[0].fillShade, 2, 'detached cargo hatch keeps its light fill shade');
const hatchShapeOutline = wreckage.segments[0].points;
assert.deepEqual(hatchShapeOutline.map(([x,y]) => Vec.add(wreckage.position, Vec.create(x,y))), attachedDoor,
  'detached cargo hatch starts at its mounted door geometry');
const hatchMiddle = hatchShapeOutline
  .reduce(([sumX,sumY],[x,y]) => [sumX+x,sumY+y],[0,0])
  .map(sum => sum/hatchShapeOutline.length);
assert(Math.hypot(wreckage.segments[0].localPosition.x+hatchMiddle[0],wreckage.segments[0].localPosition.y+hatchMiddle[1]) < 1e-9,
  'detached cargo hatch is centered on its existing door shapeOutline');
assert(wreckage.hitbox()[0].radius < 9, 'detached cargo hatch collision fits the narrow strip');

// Scoop doors still suppress their hull collision only while sufficiently open.
const hatchShip = new Ship({shades: colors.white}).addToScene();
const hatchModule = new CargoHatch();
hatchShip.cargoContents.push(hatchModule); hatchShip.fit(hatchModule);
const hatchMount = hatchModule.mount;
const hatchDoor = hatchShip.segmentsAtMount(hatchMount).find(segment => !segment.catches);
assert(hatchShip.hitbox().find(box => box.segment === hatchMount.hull).physics, 'closed cargo hatch hull blocks');
assert.equal(hatchShip.hitbox().find(box => box.segment === hatchDoor).collides, false,
  'closed cargo hatch door does not collide');
hatchShip.segmentsAtMount(hatchMount).forEach(segment => { segment.active = 1; segment.activationProgress = 1; });
assert(!hatchShip.hitbox().find(box => box.segment === hatchMount.hull).physics, 'open cargo hatch hull admits cargo');
assert.equal(hatchShip.hitbox().find(box => box.segment === hatchDoor).collides, true,
  'open cargo hatch door collides');
hatchShip.segmentsAtMount(hatchMount).forEach(segment => { segment.active = 0; segment.activationProgress = 0; });
assert.equal(hatchShip.hitbox().find(box => box.segment === hatchDoor).collides, false,
  'closing the cargo hatch removes door contacts again');
// The starter loadout is owned once and completely fitted by player setup.
assert(player.ship.modules.length === mustang.initialLoadout.length && !player.ship.cargoContents.length, 'starter cargo contents');
assert(new Set(player.ship.modules).size === mustang.initialLoadout.length, 'starter modules are distinct instances');
assert(player.ship.modules.every(module => module.mount.module === module), 'starter mount links');
// Exercise launch power transitions on one synthetic engine.
const departing = new Ship({
  hullSegments: thrusterHull,
  position: Vec.create(100000, 100000),
}).addToScene();
const engine = new ThrusterSingleMd();
departing.fit(engine);
departing.fit(new PowerPlant2E());
departing.storedPower = departing.powerCapacity;
departing.launch();
const dt = 1 / 60;
for (let frame = 0; frame < Math.ceil(flight.launchDuration / dt); frame++) {
  const launching = departing.launching > 0;
  const timer = Math.max(0, departing.launching - dt);
  const fraction = timer > flight.launchHalfThreshold && timer <= flight.launchHalfEnd
    ? flight.launchThrottle ** 2 : 1;
  departing.fly(launching ? 1 : 0, 0);
  departing.update(dt);
  assert.equal(departing.maxSpeed, flight.speedPerThrust * engine.forwardThrust * fraction);
  assert(departing.segmentsAtMount(engine.mount).every(part =>
    part.active === (launching ? Math.sqrt(fraction) : 0)));
}
assert(departing.position.x > 100000, 'a launched ship moves under its own thrust');
departing.remove();

// Check paint rewards under production minification too.
assert(paintUnlocked(colors.yellow), 'YELLOW starts unlocked');
assert(!paintUnlocked(colors.green), 'GREEN starts locked');
unlockPaint('GREEN', '3 STATION VISITS');
assert(paintUnlocked(colors.green), 'GREEN unlocks its paint');
assert.equal(unlockPaint('GREEN', '3 STATION VISITS'), undefined, 'GREEN only unlocks once');
const replacement = new Ship({shades:colors.white}).addToScene();
const spareShip = new Ship({shades:colors.yellow});
const ownedShips = player.ships;
player.ships.push(spareShip);
player.ship.docked(new Ship({id:700}));
player.ship.docked(new Ship({id:700}));
assert(player.visitedStations.size === 1, 'recreated station objects count as the same visit');
player.started = true;
const creditsBefore = player.credits;
const paintsBefore = [...player.unlockedPaints];
const updateBefore = replacement.update;
adoptPlayerShip({ship:replacement});
assert(player.ship === replacement, 'presentation adopts the canonical simulation object');
assert(player.ships === ownedShips, 'ship adoption preserves the owned-ships array');
assert.deepEqual(player.ships, [replacement, spareShip], 'replacing the active ship retains other owned ships');
assert(player.credits === creditsBefore, 'credits survive ship replacement');
assert.deepEqual(player.unlockedPaints, paintsBefore, 'paint unlocks survive ship replacement');
assert(player.started, 'started state survives ship replacement');
replacement.docked(new Ship({id:701}));
assert(player.visitedStations.size === 2, 'new ship retains the docking reward callback and visit history');
assert(player.ship.update === updateBefore, 'decoration does not replace shared physics');
adoptPlayerShip({ship:replacement});
assert(!replacement.dead && game.sprites.includes(replacement), 'adopting the current ship does not remove it');
assert(player.ships.length === 2 && player.ships[1] === spareShip,
  'adopting the current ship does not duplicate it or remove other owned ships');
adoptPlayerShip({ship:replacement,ownedShips:[]});
assert.equal(player.ships, ownedShips, 'fleet reconciliation preserves the owned array');
assert.equal(player.ships.length, 0, 'a sold last ship is not retained as owned');
assert.equal(player.ship, replacement, 'an empty hangar retains its docked berth');
adoptPlayerShip({ship:replacement,ownedShips:[spareShip,replacement]});
assert.deepEqual(player.ships,[replacement,spareShip], 'fleet reconciliation puts the piloted ship first');
assert.equal(player.berth,undefined, 'owning a ship clears the empty berth');
console.log('Cargo contents, dock actions, damage, repairs, cargo hatch physics and flight tests passed');
`;

Object.assign(globalThis, { canvas: { getContext: () => ({}) } });
Object.assign(globalThis, { location: { search: '' } });

Object.assign(globalThis, {
  Path2D: class {
    arc() {}

    closePath() {}

    lineTo() {}

    moveTo() {}
  },
});

await runProductionScenario({
  name: 'docked',
  source: scenario,
});
