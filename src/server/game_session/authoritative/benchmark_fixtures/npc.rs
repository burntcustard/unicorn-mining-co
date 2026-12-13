use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::npc::roles::collector::{PickupItem, StationDispatch};
use crate::npc::sector::NpcWorld;
use crate::objects::item::Item;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::world::{Entity, EntityKind, World};
use crate::utilities::vector::Vector;

use super::super::sectors::SectorRuntime;
use super::super::{ServerControl, SimulationEvent, send_control};
use super::{AuthoritativeSession, NpcSample};

#[derive(Deserialize)]
pub(super) struct Fixture {
    directory: PathBuf,
    items: usize,
    #[serde(skip)]
    seeds: HashMap<i64, u32>,
    #[serde(skip)]
    encounters: HashMap<usize, Encounter>,
}

impl Fixture {
    pub(super) fn load(path: PathBuf) -> std::io::Result<Self> {
        let fixture: Self = serde_json::from_reader(fs::File::open(path)?)?;
        if !(3..=48).contains(&fixture.items) {
            return Err(std::io::Error::other("NPC fixture needs 3 to 48 items"));
        }
        Ok(fixture)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Event {
    at: u64,
    tick: u64,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_heading: Option<f64>,
    #[serde(rename = "ShipID")]
    ship_id: i64,
    #[serde(rename = "ItemID")]
    item_id: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MinerActivity {
    tick: u64,
    roster: usize,
    airborne: usize,
    pirates: usize,
    collectors: usize,
}

#[derive(Serialize)]
struct CatchupBatch {
    tick: u64,
    ticks: u64,
}

struct MinerLoad {
    homes: Vec<Vector>,
    start_tick: u64,
    activity: Vec<MinerActivity>,
    catchup_batches: Vec<CatchupBatch>,
}

struct Encounter {
    player: i64,
    anchor: i64,
    scenario: &'static str,
    seed: Option<u32>,
    layout: Vec<Vector>,
    item_types: Vec<String>,
    item_ids: HashSet<i64>,
    home: StationDispatch,
    trip: Option<Vec<PickupItem>>,
    started_at: u64,
    prepared_tick: u64,
    launch_request_tick: Option<u64>,
    launch_station_rotation: Option<f64>,
    maximum_active: usize,
    docked_tick: Option<u64>,
    ships: HashSet<i64>,
    events: Vec<Event>,
    miner_load: Option<MinerLoad>,
}

impl MinerLoad {
    fn observe(&mut self, sector: &SectorRuntime, tick: u64, mut launch: impl FnMut(i64)) -> usize {
        let world = &sector.running.world;
        let (_, collectors, pirates) = sector.npcs.benchmark_roster();
        let mut current = MinerActivity {
            tick,
            roster: 0,
            airborne: 0,
            pirates: pirates.count(),
            collectors: collectors.len(),
        };
        for id in sector.npcs.benchmark_miners() {
            let Some(EntityKind::Ship(ship)) = world.entity(id).map(|entity| &entity.model) else {
                continue;
            };
            if ship.craft.object.dead {
                continue;
            }
            current.roster += 1;
            if !ship.craft.docked() {
                current.airborne += 1;
                launch(id);
            }
        }
        let roster = current.roster;
        if self.activity.last().is_none_or(|last| {
            last.roster != current.roster
                || last.airborne != current.airborne
                || last.pirates != current.pirates
                || last.collectors != current.collectors
        }) {
            self.activity.push(current);
        }
        roster
    }
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn scenario(name: &str) -> Option<&'static str> {
    Some(match name {
        "Collect active" => "collector",
        "Collect empty" => "collector-empty",
        "Collect idle" => "collector-idle",
        "Collect crowded" => "collector-crowded",
        "Crowd idle" => "collector-crowded-idle",
        "Gather Courser" => "collection-courser",
        "Gather Finch" => "collection-finch",
        "Gather Mustang" => "collection-mustang",
        "Mine empty" => "miner-empty",
        "Mine active" => "miner-active",
        "Mine empty 4" => "miner-empty-4",
        "Mine active 4" => "miner-active-4",
        "Mine empty 16" => "miner-empty-16",
        "Mine active 16" => "miner-active-16",
        "Mine empty 64" => "miner-empty-64",
        "Mine active 64" => "miner-active-64",
        _ => return None,
    })
}

fn miner_load_size(scenario: &str) -> Option<usize> {
    let (kind, count) = scenario.rsplit_once('-')?;
    matches!(kind, "miner-empty" | "miner-active").then(|| count.parse().unwrap())
}

fn miner_homes(regions: &mut StreamingRegions<Entity>, world: &World, count: usize) -> Vec<Vector> {
    let mut stations: Vec<_> = regions
        .procedural
        .map_stations()
        .iter()
        .map(|station| (station.id, station.position))
        .collect();
    stations.sort_unstable_by(|(a_id, a), (b_id, b)| {
        a.length_squared()
            .total_cmp(&b.length_squared())
            .then_with(|| a_id.cmp(b_id))
    });
    let rules = &world.catalog.miner_spec;
    stations
        .into_iter()
        .map(|(_, position)| position)
        .filter(|&position| {
            regions
                .procedural
                .mining_field(
                    position,
                    rules.operating_radius,
                    rules.item_filter.as_deref(),
                    &world.catalog,
                )
                .is_some()
        })
        .take(count)
        .collect()
}

fn clear(world: &World, position: Vector, margin: f64) -> bool {
    world.entities().all(|entity| {
        let object = entity.model.object();
        !matches!(object.kind.as_str(), "asteroid" | "station" | "ship")
            || position.distance_squared(object.position) >= (object.radius + margin).powi(2)
    })
}

// Match the benchmark's established independent layout and mineral streams.
struct CollectionRandom(u128);

impl CollectionRandom {
    fn new(seed: u32, stream: u64) -> Self {
        Self((u128::from(seed) << 64) | u128::from(stream))
    }

    fn next(&mut self) -> u64 {
        const MULTIPLIER: u128 = (2549297995355413924 << 64) | 4865540595714422341;
        const INCREMENT: u128 = (6364136223846793005 << 64) | 1442695040888963407;
        self.0 = self.0.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
        let mut high = (self.0 >> 64) as u64;
        high = (high ^ (high >> 32)).wrapping_mul(0xda942042e4dd58b5);
        (high ^ (high >> 48)).wrapping_mul(self.0 as u64 | 1)
    }

    fn offset(&mut self) -> f64 {
        ((self.next() & ((1 << 53) - 1)) as f64 / ((1_u64 << 53) as f64)) * 2000.0 - 1000.0
    }

    fn index(&mut self, length: usize) -> usize {
        if length.is_power_of_two() {
            return self.next() as usize & (length - 1);
        }
        let range = length as u64;
        loop {
            let product = u128::from(self.next()) * u128::from(range);
            if product as u64 >= range.wrapping_neg() % range {
                return (product >> 64) as usize;
            }
        }
    }
}

impl AuthoritativeSession {
    pub(in crate::game_session::authoritative) fn benchmark_chat(
        &mut self,
        player: i64,
        text: &str,
    ) -> bool {
        let Some(fixture) = self.fixtures.npc.as_mut() else {
            return false;
        };
        if let Some(seed) = text.strip_prefix("/npc-benchmark-seed ") {
            if let Ok(seed) = seed.parse() {
                fixture.seeds.insert(player, seed);
            }
            return true;
        }
        if text != "/npc-benchmark-start" {
            return false;
        }
        let index = self.accounts.get(&player).unwrap().sector;
        if let Some(encounter) = fixture.encounters.get_mut(&index)
            && let Some(trip) = encounter.trip.take()
        {
            let sector = &mut self.sectors[index];
            encounter.launch_request_tick = Some(sector.running.world.tick);
            if let Some(seed) = encounter.seed
                && let Some(entity) = sector.running.world.entity_mut(encounter.home.home_id)
            {
                // The layout seed also fixes the station phase at launch.
                let mut phase = CollectionRandom::new(seed, 2);
                let rotation = phase.offset() / 1000.0 * std::f64::consts::PI;
                entity.model.object_mut().face(rotation);
                encounter.launch_station_rotation = Some(rotation);
            }
            let world = NpcWorld {
                running: &mut sector.running,
                regions: &mut sector.regions,
                players: &mut [],
                next_observer_id: &mut self.next_player_number,
                inputs: &mut self.inputs,
            };
            let ship = encounter.scenario.strip_prefix("collection-").unwrap();
            sector
                .npcs
                .launch_benchmark_collector(world, ship, &encounter.home, trip);
            self.sectors.commit_ids(index);
        }
        true
    }

    pub(in crate::game_session::authoritative) fn prepare_npc_benchmark(
        &mut self,
        player: i64,
    ) -> io::Result<()> {
        let Some(account) = self.accounts.get(&player) else {
            return Ok(());
        };
        let Some(scenario) = scenario(&account.name) else {
            return Ok(());
        };
        if account.playing
            || self
                .fixtures
                .npc
                .as_ref()
                .unwrap()
                .encounters
                .contains_key(&account.sector)
        {
            return Ok(());
        }
        let anchor = account.ship_id;
        let mining = scenario.starts_with("miner-");
        let miner_count = miner_load_size(scenario);
        // The normal station spacing needs a wide sector for 64 homes. All
        // scaled cases use the same enlarged sector and a prefix of its homes.
        let minimum_radius = if miner_count.is_some() {
            400_000.0
        } else {
            0.0
        };
        let index = self.sectors.benchmark_sector(anchor, minimum_radius);
        self.sectors.update_ids(index);
        let homes = if let Some(count) = miner_count {
            let sector = &mut self.sectors[index];
            let homes = miner_homes(&mut sector.regions, &sector.running.world, count);
            if homes.len() != count {
                self.sectors.discard_new_benchmark_sector(index);
                return Err(io::Error::other(format!(
                    "{scenario} needs {count} station homes near ore, found {}",
                    homes.len()
                )));
            }
            Some(homes)
        } else {
            None
        };
        let fixture = self.fixtures.npc.as_mut().unwrap();
        let collection = scenario.strip_prefix("collection-");
        let seed = collection.map(|_| fixture.seeds.remove(&player).unwrap_or(1));
        let sector = &mut self.sectors[index];
        let world = &mut sector.running.world;
        let miner_load = homes.map(|homes| {
            sector.npcs.set_benchmark_miner_positions(homes.clone());
            MinerLoad {
                homes,
                start_tick: world.tick,
                activity: Vec::new(),
                catchup_batches: Vec::new(),
            }
        });
        let origin = miner_load
            .as_ref()
            .map_or(Vector::ZERO, |load| load.homes[0]);
        let Some(home) = sector.regions.nearest_station(origin) else {
            self.sectors.discard_new_benchmark_sector(index);
            return Err(io::Error::other(format!(
                "{scenario} needs a fixture station"
            )));
        };
        let home_id = sector.regions.id_offset + i64::from(home.id);
        if miner_load.is_some()
            && scenario.starts_with("miner-active")
            && std::env::var_os("NPC_BENCHMARK_WATCH").is_some_and(|value| value == "1")
        {
            sector.miner_watch = Some((home_id, self.catalog.simulation.clone()));
        }
        if let Some(load) = &miner_load {
            sector.regions.sync(world, &load.homes);
        } else {
            sector.regions.sync(world, &[home.position]);
        }

        let account = self.accounts.get_mut(&player).unwrap();
        let mut entity = account.hidden.take().expect("NPC fixture observer");
        let EntityKind::Ship(ship) = &mut entity.model else {
            unreachable!()
        };
        ship.craft.object.position = home.position;
        ship.craft.object.radius = 0.0;
        ship.craft.object.name = format!("Fixture {scenario}");
        ship.craft.object.player_number = (mining && miner_load.is_none()).then_some(player);
        // Docked ships have no colliders. Keep the hull intact so normal
        // damage resolution does not destroy this observer on its first tick.
        ship.craft.docked_to = Some(home_id);
        for mount in 0..ship.craft.mounts.len() {
            ship.craft.fit(mount, None);
        }
        ship.update_mass();
        ship.stored_power = 0.0;
        account.hidden = Some(entity);
        account.sector = index;
        account.position = home.position;
        account.encounter_after = u64::MAX;

        let count = match scenario {
            _ if mining => 0,
            "collector-empty" => 0,
            "collector-crowded" | "collector-crowded-idle" => 48,
            _ => collection.map_or(fixture.items, |ship| {
                world.catalog.ship_specs[ship].cargo_space
            }),
        };
        let mut layout = Vec::new();
        if let Some(seed) = seed {
            let mut random = CollectionRandom::new(seed, 0);
            let capacity = ["courser", "finch", "mustang"]
                .iter()
                .map(|id| world.catalog.ship_specs[*id].cargo_space)
                .max()
                .unwrap();
            for _ in 0..10_000 {
                let offset = Vector::new(random.offset(), random.offset());
                if clear(world, home.position + offset, 100.0)
                    && layout
                        .iter()
                        .all(|prior: &Vector| prior.distance_squared(offset) >= 120.0_f64.powi(2))
                {
                    layout.push(offset);
                    if layout.len() == capacity {
                        break;
                    }
                }
            }
        } else if miner_load.is_none() {
            for distance in (650..=1050).step_by(80) {
                for bearing in -5..=5 {
                    let (sin, cos) = (f64::from(bearing) * 0.13).sin_cos();
                    let offset = Vector::new(cos, sin) * f64::from(distance);
                    if clear(world, home.position + offset, 45.0) {
                        layout.push(offset);
                    }
                }
            }
        }
        assert!(
            layout.len() >= count,
            "NPC fixture needs {count} clear item positions"
        );
        let minerals: Vec<_> = world
            .catalog
            .item_ids
            .iter()
            .filter(|id| (0..4).contains(&world.catalog.item_specs[*id].resource))
            .cloned()
            .collect();
        let mut mineral_random = CollectionRandom::new(seed.unwrap_or_default(), 1);
        let mut item_types = Vec::with_capacity(count);
        let mut items = Vec::with_capacity(count);
        for &offset in layout.iter().take(count) {
            let id = world.ids.entity();
            let definition =
                seed.map_or("gold", |_| &minerals[mineral_random.index(minerals.len())]);
            let item = Item::new(
                id,
                definition,
                ObjectProperties {
                    position: home.position + offset,
                    ..Default::default()
                },
                &world.catalog,
            )
            .expect("fixture item");
            items.push(PickupItem::from(&item.object));
            item_types.push(definition.to_owned());
            world.add_entity(EntityKind::Item(Box::new(item)), false);
        }
        let item_ids: HashSet<_> = items.iter().map(|item| item.id).collect();
        let active = matches!(scenario, "collector" | "collector-crowded");
        let check_at = if seed.is_some() || mining {
            u64::MAX
        } else if active {
            world.tick
        } else {
            world.tick + (180.0 / world.catalog.simulation.simulation_step) as u64
        };
        let home = StationDispatch {
            home,
            home_id,
            check_at,
            seen: if active {
                item_ids.clone()
            } else {
                HashSet::new()
            },
            queue: Default::default(),
            launch_at: world.tick,
        };
        sector.npcs.prepare_benchmark_dispatch(home.clone());
        sector
            .npcs
            .set_benchmark_miners(scenario.starts_with("miner-active"));
        fixture.encounters.insert(
            index,
            Encounter {
                player,
                anchor,
                scenario,
                seed,
                layout,
                item_types,
                item_ids,
                home,
                trip: seed.map(|_| items),
                started_at: now_ms(),
                prepared_tick: world.tick,
                launch_request_tick: None,
                launch_station_rotation: None,
                maximum_active: 0,
                docked_tick: None,
                ships: HashSet::new(),
                events: Vec::new(),
                miner_load,
            },
        );
        self.sectors.commit_ids(index);
        Ok(())
    }

    pub(in crate::game_session::authoritative) fn record_npc_benchmark(
        &mut self,
        index: usize,
        sample: NpcSample,
    ) {
        let Some(encounter) = self
            .fixtures
            .npc
            .as_mut()
            .and_then(|fixture| fixture.encounters.get_mut(&index))
        else {
            return;
        };
        let sector = &self.sectors[index];
        let world = &sector.running.world;
        // Dispatch applies from the first simulated tick. Changes from the
        // world update only become observable on the last tick of the batch.
        let tick = match sample {
            NpcSample::BeforeCatchup if encounter.miner_load.is_none() => return,
            NpcSample::BeforeCatchup => world.tick + 1,
            NpcSample::AfterTick { .. } => world.tick,
        };
        let at = now_ms();
        let client = encounter
            .seed
            .and_then(|_| self.accounts.get(&encounter.player)?.socket.as_ref());
        let notify = |kind, ship_id| {
            if let Some(client) = client {
                let text = format!("/npc-benchmark-{kind} {ship_id} {tick}");
                send_control(
                    &client.socket,
                    ServerControl::Chat {
                        channel: 0,
                        sender: "NPC benchmark",
                        sender_role: "friendly",
                        text: &text,
                        cargo_demand: None,
                    },
                    &self.catalog,
                );
            }
        };
        let mining = encounter.scenario.starts_with("miner-");
        let scaled = encounter.miner_load.is_some();
        let mut launch = |id| {
            if encounter.ships.insert(id) {
                encounter.events.push(Event {
                    at,
                    tick,
                    kind: "launch",
                    launch_heading: world
                        .entity(id)
                        .map(|entity| entity.model.object().rotation),
                    ship_id: id,
                    item_id: 0,
                });
                notify("launched", id);
            }
        };
        let active = if let Some(load) = &mut encounter.miner_load {
            if let NpcSample::AfterTick { ticks } = sample
                && ticks > 1
            {
                load.catchup_batches.push(CatchupBatch { tick, ticks });
            }
            load.observe(sector, tick, launch)
        } else {
            let (_, _, pirates) = sector.npcs.benchmark_roster();
            let miners_and_pirates = sector.npcs.benchmark_miners().chain(pirates);
            sector
                .npcs
                .benchmark_collectors(encounter.home.home_id)
                .chain(miners_and_pirates.filter(|_| mining))
                .inspect(|&id| launch(id))
                .count()
        };
        encounter.maximum_active = encounter.maximum_active.max(active);
        if matches!(sample, NpcSample::BeforeCatchup) {
            return;
        }

        let ship = |by| world.player(by).map_or(0, |player| player.ship_id);
        let mut record = |kind, ship_id, item_id| {
            encounter.events.push(Event {
                at,
                tick: world.tick,
                kind,
                launch_heading: None,
                ship_id,
                item_id,
            })
        };
        for event in &self.events {
            match *event {
                SimulationEvent::ItemMined { by, item_id, .. } if mining => {
                    let id = ship(by);
                    if encounter.ships.contains(&id) {
                        record("mine", id, item_id);
                    }
                }
                SimulationEvent::ItemCollected { by, item_id, .. }
                    if scaled || encounter.item_ids.contains(&item_id) =>
                {
                    let id = ship(by);
                    if encounter.ships.contains(&id) {
                        record("pickup", id, item_id);
                    } else if !scaled {
                        record("external-pickup", id, item_id);
                    }
                }
                SimulationEvent::AsteroidSplit { by, .. } if scaled => {
                    let id = ship(by);
                    if encounter.ships.contains(&id) {
                        record("split", id, 0);
                    }
                }
                SimulationEvent::ObjectDestroyed { object_id, .. }
                    if scaled && encounter.ships.contains(&object_id) =>
                {
                    record("destroyed", object_id, 0)
                }
                SimulationEvent::Docked {
                    player_number,
                    docked_to,
                } if scaled
                    || (encounter.seed.is_some()
                        && encounter.docked_tick.is_none()
                        && docked_to == encounter.home.home_id) =>
                {
                    let id = ship(player_number);
                    if !encounter.ships.contains(&id) {
                        continue;
                    }
                    record("dock", id, 0);
                    if !scaled {
                        encounter.docked_tick = Some(world.tick);
                        notify("docked", id);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn finish_npc_benchmark(&mut self, player: i64) {
        let Some(fixture) = self.fixtures.npc.as_mut() else {
            return;
        };
        fixture.seeds.remove(&player);
        let Some(account) = self.accounts.get(&player) else {
            return;
        };
        let index = account.sector;
        let Some(encounter) = fixture.encounters.remove(&index) else {
            return;
        };
        let mut retained = Vec::new();
        let mut deposited = 0;
        let sector = &self.sectors[index];
        for entity in sector
            .running
            .world
            .entities()
            .chain(sector.regions.sleeping_entities())
        {
            if let Some(craft) = entity.model.craft() {
                for item in &craft.cargo_contents {
                    if encounter.item_ids.contains(&item.id()) {
                        retained.push(item.id());
                        deposited += usize::from(matches!(entity.model, EntityKind::Station(_)));
                    }
                }
            }
        }
        retained.sort_unstable();
        let miner_load = encounter.miner_load.as_ref();
        let report = serde_json::json!({
            "startedAt": encounter.started_at, "endedAt": now_ms(), "scenario": encounter.scenario,
            "seed": encounter.seed, "layout": encounter.layout, "itemTypes": encounter.item_types,
            "simulationStep": sector.running.world.catalog.simulation.simulation_step,
            "launchStationRotation": encounter.launch_station_rotation,
            "prelaunchTicks": encounter.launch_request_tick.map(|tick| tick - encounter.prepared_tick),
            "dockedTick": encounter.docked_tick, "items": encounter.item_ids.len(),
            "maximumActive": encounter.maximum_active, "deposited": deposited,
            "cleanupCargoItems": retained, "events": encounter.events,
            "requestedMiners": miner_load.map(|load| load.homes.len()),
            "minerHomes": miner_load.map(|load| &load.homes),
            "workloadStartTick": miner_load.map(|load| load.start_tick),
            "minerActivity": miner_load.map(|load| &load.activity),
            "catchupBatches": miner_load.map(|load| &load.catchup_batches),
            "agePreparation": if encounter.scenario.starts_with("miner-") { "No loose items at setup." }
                else if encounter.seed.is_some() { "Explicit launch after warmup." }
                else { "Initial station observation is primed once; idle defers the next check by 180 seconds." },
        });
        let path = fixture
            .directory
            .join(format!("npc-{}.json", encounter.anchor));
        if let Err(error) = fs::write(path, report.to_string()) {
            eprintln!("NPC benchmark report: {error}");
        }
        self.player_numbers_by_id.remove(&account.player_id);
        self.accounts.delete(&player);
        self.fixtures.retired_sectors.push(index);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use crate::game_server::Session;
    use crate::specs::Catalog;

    use super::*;

    fn observer(catalog: Catalog, name: &str) -> (AuthoritativeSession, i64) {
        let mut session = AuthoritativeSession::new(25.0, Arc::new(catalog)).unwrap();
        session.fixtures.npc = Some(Fixture {
            directory: PathBuf::new(),
            items: 6,
            seeds: HashMap::new(),
            encounters: HashMap::new(),
        });
        let player = session.create_account(Instant::now()).unwrap();
        session.accounts.get_mut(&player).unwrap().name = name.into();
        session.play(player);
        (session, player)
    }

    #[test]
    fn docked_observer_has_no_fitted_modules_or_collision_geometry() {
        let (session, player) = observer(Catalog::load().unwrap(), "Collect empty");
        let account = session.accounts.get(&player).unwrap();
        let world = &session.sectors[account.sector].running.world;
        let Some(EntityKind::Ship(anchor)) =
            world.entity(account.ship_id).map(|entity| &entity.model)
        else {
            panic!("benchmark creates a docked observer");
        };
        assert_eq!(anchor.craft.object.name, "Fixture collector-empty");
        assert!(anchor.craft.docked());
        assert!(
            anchor
                .craft
                .mounts
                .iter()
                .all(|mount| mount.module.is_none())
        );
        anchor
            .craft
            .with_hitboxes(|colliders| assert!(colliders.is_empty()));
    }

    #[test]
    fn scaled_mining_has_matching_homes_and_dispatches_the_active_roster() {
        let run = |name: &str, expected_roster: usize| {
            let (mut session, player) = observer(Catalog::load().unwrap(), name);
            let index = session.accounts.get(&player).unwrap().sector;
            session.tick(3);
            session.tick(1);
            let encounter = &session.fixtures.npc.as_ref().unwrap().encounters[&index];
            let load = encounter.miner_load.as_ref().unwrap();
            assert_eq!(encounter.maximum_active, expected_roster);
            assert_eq!(encounter.ships.len(), expected_roster);
            assert_eq!(load.activity.len(), 1);
            assert_eq!(load.activity[0].tick, load.start_tick + 1);
            assert_eq!(load.activity[0].roster, expected_roster);
            assert_eq!(load.activity[0].airborne, expected_roster);
            let launches: Vec<_> = encounter
                .events
                .iter()
                .filter(|event| event.kind == "launch")
                .map(|event| event.tick)
                .collect();
            assert_eq!(launches, vec![load.start_tick + 1; expected_roster]);
            assert_eq!(load.catchup_batches.len(), 1);
            assert_eq!(load.catchup_batches[0].tick, load.start_tick + 3);
            assert_eq!(load.catchup_batches[0].ticks, 3);
            load.homes.clone()
        };
        let homes = run("Mine active 4", 4);
        assert_eq!(run("Mine empty 4", 0), homes);
        assert_eq!(run("Mine empty 64", 0)[..homes.len()], homes);
    }

    #[test]
    fn scaled_mining_rejects_a_world_without_eligible_homes() {
        // No ore is worth mining, regardless of the generated station layout.
        let mut catalog = Catalog::load().unwrap();
        for item in catalog.item_specs.values_mut() {
            item.price = None;
        }
        let (session, player) = observer(catalog, "Mine active 64");
        let account = session.accounts.get(&player).unwrap();
        assert!(!account.playing);
        assert!(account.hidden.is_some());
        assert!(session.fixtures.npc.as_ref().unwrap().encounters.is_empty());
    }
}
