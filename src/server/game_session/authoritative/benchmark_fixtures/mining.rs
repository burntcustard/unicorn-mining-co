//! Fixed-step mining trips in a fresh authoritative session for every case.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::io;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::game_server::{Client, ClientId, Session};
use crate::npc::miner::{Controller, DEMAND_PICKUP_GRACE, SEARCH_LIGHT_IDLE_GRACE};
use crate::objects::craft::{CargoObject, Craft};
use crate::objects::ship::Ship;
use crate::protocol::{Control, SimulationEvent};
use crate::simulation::world::{EntityKind, World};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;
use crate::websocket::FixtureSocket;

use super::AuthoritativeSession;

mod watch;

const TARGET_NET_UNICREDITS_PER_MINUTE: f64 = 100.0;

type RecordSink<'a> = dyn FnMut(u8, u64, &[u8]) -> io::Result<()> + 'a;

fn ship(world: &World, id: i64) -> Option<&Ship> {
    match &world.entity(id)?.model {
        EntityKind::Ship(ship) => Some(ship),
        _ => None,
    }
}

#[derive(serde::Serialize)]
struct MinerContact<'a> {
    by: i64,
    other: i64,
    kind: Option<&'a str>,
    impact: f64,
    damage: f64,
    position: Vector,
    ship_part: Option<serde_json::Value>,
}

impl<'a> MinerContact<'a> {
    fn from_event(
        event: &SimulationEvent,
        ship: i64,
        world: &'a World,
        step_events: &[SimulationEvent],
    ) -> Option<Self> {
        let SimulationEvent::CollisionEvent {
            by,
            a,
            b,
            parts,
            impact,
            damage,
            position,
            ..
        } = *event
        else {
            return None;
        };
        let (other, index) = if a == ship {
            (b, 0)
        } else if b == ship {
            (a, 1)
        } else {
            return None;
        };
        use crate::gameplay::collision_world::ColliderPart;
        let ship_part = parts[index].map(|part| match part {
            ColliderPart::Hull(index) => serde_json::json!({"kind": "hull", "segment": index}),
            ColliderPart::Module { mount, model_part } => {
                let slot = world.entity(ship).and_then(|entity| entity.model.craft())
                    .and_then(|craft| craft.mounts.get(mount));
                serde_json::json!({
                    "kind": "module",
                    "mount": mount,
                    "modelPart": model_part,
                    "segment": slot.map(|mount| mount.hull),
                    "module": slot.and_then(|mount| mount.module.as_ref()).map(|module| &module.definition_id),
                })
            }
            ColliderPart::DrillTip { mount, model_part } => serde_json::json!({
                "kind": "drillTip", "mount": mount, "modelPart": model_part,
            }),
            _ => serde_json::json!({"kind": "body"}),
        });
        Some(Self {
            by,
            other,
            damage: damage[index],
            impact,
            position,
            ship_part,
            kind: world.entity(other).map(|e| e.model.object().kind.as_str()).or_else(|| {
                if step_events.iter().any(|event| matches!(event,
                    SimulationEvent::AsteroidSplit { asteroid_id, .. }
                    | SimulationEvent::AsteroidDestroyed { asteroid_id, .. } if *asteroid_id == other))
                {
                    Some("asteroid")
                } else if step_events.iter().any(|event| matches!(event,
                    SimulationEvent::ItemCollected { item_id, .. } if *item_id == other))
                {
                    Some("item")
                } else {
                    (by != 0).then_some("weapon")
                }
            }),
        })
    }

    fn hits_pickup(&self, target: Option<i64>) -> bool {
        self.kind == Some("item") && target == Some(self.other) && self.impact > 10.0
    }
}

#[derive(Default)]
struct Evidence {
    miner: Option<ShiftMiner>,
    mined: HashMap<i64, i64>,
    pickups: HashSet<i64>,
    early_batch_pickups: u64,
    partial_batch_pickups: u64,
    delivered: HashSet<i64>,
    sold: HashSet<i64>,
    previous_credits: Option<f64>,
    sale_credits: f64,
    unpaid_items: usize,
    home_docks: usize,
    launches: usize,
    launching: bool,
    drill_hits: u64,
    asteroid_damage: f64,
    clearing_pickup_contacts: u64,
    launch_ok: bool,
    first_sale: Option<f64>,
}

#[derive(Clone, Copy)]
struct ShiftMiner {
    ship_id: i64,
    observer_id: i64,
}

impl ShiftMiner {
    fn loss_reason(
        self,
        assigned: Option<i64>,
        world: &World,
        events: &[SimulationEvent],
    ) -> Option<&'static str> {
        if events.iter().any(|event| {
            matches!(event,
                SimulationEvent::ObjectDestroyed { object_id, .. } if *object_id == self.ship_id
            )
        }) {
            return Some("The original miner was destroyed before completing five trips.");
        }
        // A docked ship stays assigned. A missing view alone does not establish a loss.
        if assigned.is_some_and(|id| id != self.ship_id)
            || assigned.is_none()
                && world.entity(self.ship_id).is_none()
                && world.player(self.observer_id).is_none()
        {
            return Some("The original miner was retired before completing five trips.");
        }
        None
    }
}

fn stock_launch(ship: &Ship, station: &Craft, catalog: &Catalog) -> bool {
    let object = &ship.craft.object;
    let expected = &catalog.ship_specs["mustang"].initial_loadout;
    let installed = ship
        .craft
        .mounts
        .iter()
        .filter(|mount| mount.module.is_some())
        .count();
    object.name == "miner"
        && ship.craft.launching > 0.0
        && station.object.position.distance(object.position) < station.object.radius
        && ship.craft.cargo_contents.is_empty()
        && matches!(object.definition_id.as_str(), "" | "mustang")
        && installed == expected.len()
        && expected.iter().all(|spec| {
            ship.craft
                .mounts
                .get(spec.mount)
                .and_then(|mount| mount.module.as_ref())
                .is_some_and(|module| module.definition_id == spec.module)
        })
}

impl Evidence {
    fn observe(
        &mut self,
        world: &World,
        home: i64,
        miner: Option<(&Controller, &Ship)>,
        events: &[SimulationEvent],
        seconds: f64,
    ) {
        let station = world.entity(home).and_then(|entity| entity.model.craft());
        if let Some((_, ship)) = miner {
            let launching = ship.craft.launching > 0.0;
            if launching && !self.launching {
                self.launches += 1;
            }
            self.launching = launching;
        }
        if let Some((controller, miner)) = miner
            && self.miner.is_none()
        {
            self.miner = Some(ShiftMiner {
                ship_id: controller.ship_id,
                observer_id: controller.observer_id,
            });
            self.launch_ok =
                station.is_some_and(|station| stock_launch(miner, station, &world.catalog));
        }
        let Some(original) = self.miner else {
            return;
        };

        for event in events {
            match *event {
                SimulationEvent::CollisionEvent { .. } => {
                    if let Some((pilot, ship)) = miner
                        && let Some(contact) =
                            MinerContact::from_event(event, pilot.ship_id, world, events)
                    {
                        if contact.kind == Some("asteroid") {
                            self.asteroid_damage += contact.damage;
                        }
                        if ship.npc_state == "Clearing"
                            && contact.hits_pickup(pilot.state.target_id)
                        {
                            self.clearing_pickup_contacts += 1;
                        }
                    }
                }
                SimulationEvent::DrillDamage { by, damage, .. }
                    if by == original.observer_id && damage > 0.0 =>
                {
                    self.drill_hits += 1
                }
                SimulationEvent::ItemMined {
                    by,
                    item_id,
                    asteroid_id,
                    source_id,
                } if by == original.observer_id => {
                    // The release is attributed by the fracture code. Verify its
                    // cause was this miner's powered drill on that specific rock.
                    if events.iter().any(|event| matches!(event, SimulationEvent::DrillDamage { by: driller, target_id, damage, .. }
                        if *driller == by && *target_id == asteroid_id && *damage > 0.0)) {
                        self.mined.insert(item_id, source_id);
                    }
                }
                SimulationEvent::ItemCollected { by, item_id, .. }
                    if by == original.observer_id =>
                {
                    if self.pickups.insert(item_id)
                        && let Some(&source) = self.mined.get(&item_id)
                        && let Some((pilot, _)) = miner
                    {
                        if pilot.mining_batch(source) {
                            self.early_batch_pickups += 1;
                        } else if pilot.source_has_ore(
                            source,
                            &world.catalog,
                            world.entities().filter_map(|entity| {
                                if let EntityKind::Asteroid(asteroid) = &entity.model {
                                    Some(asteroid.as_ref())
                                } else {
                                    None
                                }
                            }),
                        ) {
                            self.partial_batch_pickups += 1;
                        }
                    }
                }
                SimulationEvent::Docked {
                    player_number,
                    docked_to,
                } if player_number == original.observer_id && docked_to == home => {
                    self.home_docks += 1;
                    if let Some(miner) = ship(world, original.ship_id) {
                        self.delivered.extend(
                            miner
                                .craft
                                .cargo_contents
                                .iter()
                                .map(CargoObject::id)
                                .filter(|id| self.pickups.contains(id)),
                        );
                    }
                }
                _ => {}
            }
        }
        if let Some((controller, _)) = miner {
            let credits = controller.state.credits
                + controller.state.repair_cost
                + controller.state.fuel_cost;
            let earned = self
                .previous_credits
                .replace(credits)
                .map_or(0.0, |balance| credits - balance);
            if let Some(station) = station {
                self.record_sale(station, earned, seconds);
            }
        }
    }

    fn record_sale(&mut self, station: &Craft, earned: f64, seconds: f64) {
        let mut items = Vec::new();
        let mut price = 0.0;
        for entry in &station.cargo_contents {
            if let CargoObject::Item(item) = entry
                && item.object.price > 0.0
                && self.delivered.remove(&item.object.id)
            {
                items.push(item.object.id);
                price += item.object.price;
            }
        }
        if items.is_empty() {
            return;
        }
        // The actual sale raises the same pilot's balance on the settlement
        // tick. Station servicing on a later launch can spend those credits.
        if earned < price {
            self.unpaid_items += items.len();
        } else {
            self.first_sale.get_or_insert(seconds);
            self.sale_credits += earned;
            self.sold.extend(items);
        }
    }

    fn trace(
        &self,
        world: &World,
        miner: Option<(&Controller, &Ship)>,
        home: Vector,
        seed: u32,
        seconds: f64,
    ) {
        let snapshot = miner.map(|(controller, ship)| {
            let object = &ship.craft.object;
            let target = controller
                .state
                .target_id
                .and_then(|id| world.entity(id))
                .map(|entity| {
                    let target = entity.model.object();
                    let contents = match &entity.model {
                        EntityKind::Asteroid(rock) => Some(rock.contents.len()),
                        _ => None,
                    };
                    json!({
                        "id": target.id,
                        "kind": target.kind,
                        "radius": target.radius,
                        "distance": target.position.distance(object.position),
                        "health": target.health,
                        "contents": contents,
                    })
                });
            json!({
                "state": ship.npc_state,
                "position": object.position - home,
                "rotation": object.rotation,
                "speed": object.velocity.length(),
                "fuel": ship.fuel,
                "target": target,
                "cargo": ship.craft.cargo_contents.len(),
            })
        });
        eprintln!(
            "seed {seed} t={seconds:.1} {} drill={} mined={} pickups={} sold={}",
            snapshot.unwrap_or(Value::Null),
            self.drill_hits,
            self.mined.len(),
            self.pickups.len(),
            self.sold.len()
        );
    }
}

#[derive(Default)]
struct Retreat {
    observer: Option<i64>,
    cargo: Vec<i64>,
    cargo_threshold: Option<u64>,
    dispatch_eligible: Option<u64>,
    demand: Option<u64>,
    full: Option<u64>,
    returning: Option<u64>,
    docked: Option<u64>,
    pickup_grace_ticks: u64,
    interrupted: bool,
}

impl Retreat {
    fn track(&mut self, tick: u64, miner: &Ship, pilot: &Controller, threshold: f64) {
        if self.dispatch_eligible.is_none() && miner.mined_cargo_value() > threshold {
            self.cargo_threshold.get_or_insert(tick);
            if tick >= pilot.state.encounter_after {
                self.dispatch_eligible = Some(tick);
            }
        }
        if pilot.state.cargo_demanded && self.demand.is_none() {
            self.demand = Some(tick);
            self.cargo
                .extend(miner.craft.cargo_contents.iter().map(CargoObject::id));
        }
        if miner.cargo_space > 0 && miner.craft.cargo_contents.len() >= miner.cargo_space {
            self.full.get_or_insert(tick);
        }
        if miner.npc_state == "Returning" {
            if self.returning.is_none() {
                self.returning = Some(tick);
                self.cargo
                    .extend(miner.craft.cargo_contents.iter().map(CargoObject::id));
            }
        } else if self.returning.is_some() && !miner.craft.docked() {
            self.interrupted = true;
        } else if self.demand.is_some() && pilot.finishing_demand_pickup() {
            self.pickup_grace_ticks += 1;
        }
    }

    fn cargo_sold(&self, score: &Evidence) -> bool {
        self.cargo.iter().all(|id| score.sold.contains(id))
    }

    fn reaction_ticks(&self) -> Option<u64> {
        self.returning
            .zip(self.full.into_iter().chain(self.demand).min())
            .and_then(|(returned, triggered)| returned.checked_sub(triggered))
    }

    fn passed(&self, score: &Evidence, step: f64) -> bool {
        !self.interrupted
            && self.pickup_grace_ticks as f64 * step <= DEMAND_PICKUP_GRACE + 1e-9
            && self
                .reaction_ticks()
                .is_some_and(|ticks| ticks <= self.pickup_grace_ticks + 1)
            && self
                .full
                .is_none_or(|full| self.returning.is_some_and(|returned| returned <= full + 1))
            && self.docked.is_some()
            && self.cargo_sold(score)
    }
}

pub struct MiningCase {
    pub seed: u32,
    pub duration: u32,
    pub capture: bool,
    pub trace: bool,
    pub stop_on_repair: bool,
    pub samples_per_second: u32,
}

impl MiningCase {
    pub fn run(
        self,
        catalog: Arc<Catalog>,
        records: Option<&mut RecordSink<'_>>,
    ) -> Result<(Value, bool), Box<dyn Error>> {
        let Self {
            seed,
            duration,
            capture,
            trace,
            stop_on_repair,
            samples_per_second,
        } = self;
        let mut session = AuthoritativeSession::new(f64::from(seed), Arc::clone(&catalog))?;
        let mut socket = FixtureSocket::new();
        let client = Client {
            id: ClientId(1),
            socket: socket.socket(),
        };
        session.receive(&client, Control::Hello { player_id: None });
        let index = session.sectors.start;
        let observer_ship = session.accounts.get(&1).unwrap().ship_id;
        let home = session.sectors[index]
            .regions
            .nearest_station(Vector::ZERO)
            .ok_or("no generated station")?;
        let home_id = session.sectors[index].regions.id_offset + i64::from(home.id);
        let mut score = Evidence {
            launch_ok: true,
            ..Default::default()
        };
        let mut watch =
            records.map(|sink| watch::MiningWatch::new(&catalog, sink, samples_per_second));
        if let Some(watch) = &mut watch {
            session.sectors[index].begin_replication();
            watch.frame(
                0,
                &mut socket,
                &mut session.sectors[index],
                home_id,
                observer_ship,
            )?;
            watch.progress(0, &score, 0.0, 0.0, 0)?;
        } else {
            socket.drain(|_| {});
        }
        let world = &session.sectors[index].running.world;
        let nearest_ore = world
            .entities()
            .filter_map(|e| match &e.model {
                EntityKind::Asteroid(rock) if !rock.contents.is_empty() => {
                    Some(rock.object.position.distance(home.position))
                }
                _ => None,
            })
            .min_by(f64::total_cmp);
        let mut trips = Vec::new();
        let mut last_end = 0.0;
        let mut last_sold = 0;
        let mut last_mined_sales = 0;
        let mut last_collected = 0;
        let mut last_revenue = 0.0;
        let mut repair = 0.0;
        let mut repairs = 0;
        let mut fuel = 0.0;
        let mut retreat = Retreat::default();
        let step = catalog.simulation.simulation_step;
        let limit = (f64::from(duration) / step).round() as u64;
        let mut elapsed = 0;
        let mut pickup_ticks = 0;
        let mut clearing_ticks = 0;
        let mut last_turn: Option<(f64, u64)> = None;
        let mut rapid_reversals = 0;
        let mut unexpected_light_ticks = 0;
        let mut previous_light = false;
        let mut search_light_used_at = None;
        let mut failure_reason = None;
        for tick in 1..=limit {
            // A real-time viewer can outlast the connected player's wall-clock
            // idle timeout. Activity keeps the connection open without flying.
            if watch.is_some() && (tick - 1).is_multiple_of(30) {
                session.receive(&client, Control::Activity);
            }
            session.tick(1);
            elapsed = tick;
            let sector = &session.sectors[index];
            if let Some(original) = score.miner
                && let Some(reason) = original.loss_reason(
                    sector
                        .npcs
                        .benchmark_miner(home_id)
                        .map(|miner| miner.ship_id),
                    &sector.running.world,
                    &session.events,
                )
            {
                failure_reason = Some(reason);
                break;
            }
            if let Some(watch) = &mut watch {
                watch.frame(
                    tick,
                    &mut socket,
                    &mut session.sectors[index],
                    home_id,
                    observer_ship,
                )?;
            } else {
                socket.drain(|_| {});
            }
            let sector = &session.sectors[index];
            let world = &sector.running.world;
            let seconds = tick as f64 * step;
            let miner = sector.npcs.benchmark_miner(home_id).and_then(|controller| {
                ship(world, controller.ship_id).map(|ship| (controller, ship))
            });
            score.observe(world, home_id, miner, &session.events, seconds);
            if let Some(watch) = &mut watch {
                let (current_repair, current_fuel, current_repairs) =
                    miner.map_or((repair, fuel, repairs), |(pilot, _)| {
                        (
                            pilot.state.repair_cost,
                            pilot.state.fuel_cost,
                            pilot.state.repair_count,
                        )
                    });
                watch.progress(
                    tick,
                    &score,
                    score.sale_credits - current_repair - current_fuel,
                    current_repair,
                    current_repairs,
                )?;
                if capture && let Some((pilot, ship)) = miner {
                    watch.sample(
                        tick,
                        pilot,
                        ship,
                        sector,
                        session
                            .inputs
                            .get(&pilot.observer_id)
                            .map(|frame| frame.input),
                        &session.events,
                    )?;
                }
            }
            if trace && (tick == 1 || tick.is_multiple_of((5.0 / step).round() as u64)) {
                score.trace(world, miner, home.position, seed, seconds);
            }
            let Some((pilot, miner)) = miner else {
                continue;
            };
            if pilot.state.activity == crate::npc::miner::Activity::Stranded
                && miner.stranded()
                && miner.craft.object.velocity.length_squared() < 1.0
            {
                failure_reason =
                    Some("The original miner was stranded before completing five trips.");
                break;
            }
            if let Some(frame) = session.inputs.get(&pilot.observer_id) {
                use crate::npc::miner::Activity;

                let light = frame.input.search_light;
                let work = pilot.state.activity == Activity::Scanning
                    || pilot.state.activity == Activity::Mining && frame.input.horn_drill;
                if light && (work || pilot.state.activity == Activity::Clearing && previous_light) {
                    search_light_used_at = Some(seconds);
                }
                let held = previous_light
                    && search_light_used_at.is_some_and(|used| {
                        seconds - used
                            <= SEARCH_LIGHT_IDLE_GRACE
                                + catalog.npc_movement.decision_interval
                                + 1e-9
                    });
                let unexpected = match pilot.state.activity {
                    Activity::Clearing => light != previous_light,
                    Activity::Scanning => false,
                    Activity::Mining | Activity::Collecting => light && !work && !held,
                    _ => light,
                };
                unexpected_light_ticks += u64::from(unexpected);
                previous_light = light;
            }
            if miner.npc_state == "Clearing" {
                clearing_ticks += 1;
            }
            if miner.npc_state == "Collecting" {
                pickup_ticks += 1;
                let spin = miner.craft.object.spin;
                if spin.abs() > 0.35 {
                    if let Some((previous, start)) = last_turn
                        && previous != spin.signum()
                        && (tick - start) as f64 * step < 1.0
                    {
                        rapid_reversals += 1;
                    }
                    if last_turn.is_none_or(|(sign, _)| sign != spin.signum()) {
                        last_turn = Some((spin.signum(), tick));
                    }
                }
            } else {
                last_turn = None;
            }
            if retreat.observer.is_none() && !miner.craft.docked() {
                retreat.observer = Some(pilot.observer_id);
            }
            if retreat.observer == Some(pilot.observer_id) {
                retreat.track(
                    tick,
                    miner,
                    pilot,
                    catalog.pirate_spec.cargo_value_threshold,
                );
                let docked_at_home = session.events.iter().any(|event| match event {
                    SimulationEvent::Docked {
                        player_number,
                        docked_to,
                    } => *player_number == pilot.observer_id && *docked_to == home_id,
                    _ => false,
                });
                if docked_at_home {
                    retreat.docked = Some(tick);
                }
            }
            if pilot.state.services > trips.len() as u64 {
                let sold = score.sold.len() - last_sold;
                let mined_sales = score
                    .sold
                    .iter()
                    .filter(|id| score.mined.contains_key(id))
                    .count();
                let ok = retreat.passed(&score, step)
                    && mined_sales > last_mined_sales
                    && miner.craft.cargo_contents.is_empty();
                last_mined_sales = mined_sales;
                let proceeds = score.sale_credits - last_revenue;
                let trip_net =
                    proceeds - (pilot.state.repair_cost - repair) - (pilot.state.fuel_cost - fuel);
                trips.push(json!({
                    "trip": trips.len() + 1,
                    "seconds": seconds - last_end,
                    "itemsCollected": score.pickups.len() - last_collected,
                    "itemsSold": sold,
                    "creditsEarned": proceeds,
                    "netUnicreditsPerMinute": trip_net * 60.0 / (seconds - last_end),
                    "repairCount": pilot.state.repair_count - repairs,
                    "repairCost": pilot.state.repair_cost - repair,
                    "refuelCost": pilot.state.fuel_cost - fuel,
                    "reactionTicks": retreat.reaction_ticks(),
                    "pickupGraceTicks": retreat.pickup_grace_ticks,
                    "cargoThresholdSeconds": retreat.cargo_threshold.map(|tick| tick as f64 * step),
                    "pirateDispatchEligibleSeconds": retreat.dispatch_eligible.map(|tick| tick as f64 * step),
                    "cargoDemandSeconds": retreat.demand.map(|tick| tick as f64 * step),
                    "cargoFullSeconds": retreat.full.map(|tick| tick as f64 * step),
                    "returningSeconds": retreat.returning.map(|tick| tick as f64 * step),
                    "passed": ok,
                }));
                last_collected = score.pickups.len();
                repair = pilot.state.repair_cost;
                repairs = pilot.state.repair_count;
                fuel = pilot.state.fuel_cost;
                last_end = seconds;
                last_sold = score.sold.len();
                last_revenue = score.sale_credits;
                retreat = Retreat::default();
                if stop_on_repair && (repair > 0.0 || repairs > 0) {
                    failure_reason = Some("The shift incurred a repair charge.");
                    break;
                }
                if trips.len() == 5 {
                    break;
                }
            }
        }
        let seconds = elapsed as f64 * step;
        let net = score.sale_credits - repair - fuel;
        let rate = net * 60.0 / seconds;
        let passed = trips.len() == 5
            && trips.iter().all(|t| t["passed"] == true)
            && score.launches == 5
            && score.home_docks == 5
            && score.miner.is_some()
            && score.launch_ok
            && unexpected_light_ticks == 0
            && score.unpaid_items == 0
            && score.early_batch_pickups == 0
            && score.sold.len() == score.pickups.len()
            && rate > TARGET_NET_UNICREDITS_PER_MINUTE
            && repair == 0.0
            && repairs == 0;
        let mut report = json!({
            "seed": seed,
            "scenario": "mining",
            "trips": trips,
            "repairCount": repairs,
            "repairCost": repair,
            "refuelCost": fuel,
            "netCredits": net,
            "netUnicreditsPerMinute": rate,
            "targetNetUnicreditsPerMinute": TARGET_NET_UNICREDITS_PER_MINUTE,
            "natural": true,
            "nearestOreMeters": nearest_ore,
            "seconds": seconds,
            "launches": score.launches,
            "ships": usize::from(score.miner.is_some()),
            "stockLaunches": score.launch_ok && score.miner.is_some(),
            "drillHits": score.drill_hits,
            "asteroidCollisionDamage": score.asteroid_damage,
            "clearingPickupContacts": score.clearing_pickup_contacts,
            "clearingSeconds": clearing_ticks as f64 * step,
            "pickupSeconds": pickup_ticks as f64 * step,
            "rapidPickupReversals": rapid_reversals,
            "unexpectedSearchLightTicks": unexpected_light_ticks,
            "mined": score.mined.len(),
            "collected": score.pickups.len(),
            "sold": score.sold.len(),
            "saleCredits": score.sale_credits,
            "unpaidItems": score.unpaid_items,
            "earlyBatchPickups": score.early_batch_pickups,
            "partialBatchPickups": score.partial_batch_pickups,
            "soldPerMinute": score.sold.len() as f64 * 60.0 / seconds,
            "firstSaleSeconds": score.first_sale,
            "homeDocks": score.home_docks,
            "passed": passed,
        });
        if let Some(reason) = failure_reason {
            report["failureReason"] = reason.into();
        }
        Ok((report, passed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shift_survives_a_missing_observation_and_ends_on_retirement() {
        let mut world = World::new(18.0, Arc::new(Catalog::load().unwrap()));
        let observer_id = 7;
        let ship_id = world
            .spawn_player_ship(observer_id, "mustang", Default::default())
            .unwrap();
        let original = ShiftMiner {
            ship_id,
            observer_id,
        };
        assert_eq!(original.loss_reason(None, &world, &[]), None);
        world.remove_entity(ship_id);
        assert_eq!(original.loss_reason(None, &world, &[]), None);
        world.remove_player(observer_id);
        assert_eq!(original.loss_reason(Some(ship_id), &world, &[]), None);
        assert!(original.loss_reason(None, &world, &[]).is_some());
        assert!(
            original
                .loss_reason(Some(ship_id + 1), &world, &[])
                .is_some()
        );
    }
}
