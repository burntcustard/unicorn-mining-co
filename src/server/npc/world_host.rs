//! Connect sector NPCs to live entities, regional streaming, and held controls.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde::Serialize;
use smallvec::SmallVec;

use crate::objects::craft::{CargoObject, InstalledModule};
use crate::objects::item::Item;
use crate::objects::projectile::Projectile;
use crate::objects::ship::Ship;
use crate::objects::station::Station;
use crate::persistence::{SavedNpc, SectorState};
use crate::protocol::{
    DockAction, Input, InputFrame, SimulationEvent, StationDescription, WorldRanges,
};
use crate::simulation::game_object::{GameObject, ObjectProperties};
use crate::simulation::running_world::RunningWorld;
use crate::simulation::saved_entity::SavedModel;
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::world::{Entity, EntityKind, Player, World};
use crate::specs::Catalog;
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;
use crate::utilities::vector_math::RotValue;

use super::collection::{COLLECTION_APPROACH_TIME, collection_hatch};
use super::collector::{
    CollectorDispatch, CollectorDispatchEnvironment, PickupItem, StationDispatch,
};
use super::collector_control::{self, CollectorEnvironment, CollectorShip, Controller};
use super::contact_forecast::{
    ContactForecast, ForecastKind, ForecastOptions, ForecastSource, HeldControls,
    MAX_PROJECTILE_FORECASTS,
};
use super::flight::{
    AttackOptions, AttackWeapon, FlightContext, FlightTarget, Movement, Pilot, ProjectileDodge,
};
use super::marauder::{self, MarauderEnvironment, MarauderSpawn};
use super::miner;
use super::navigation::{DockingGuide, DockingStation, Search};
use super::perception::{
    CaptureOptions, ObstacleSnapshot, SIGHT_RANGE, can_see, clear_sight, physical_bounds,
};
use super::pirate::{
    self, LootView, PilotId, PirateEnvironment, ShipView, SpawnRequest, SpawnedPirate,
};
use super::prediction::ShipMotion;

mod miners;

pub struct NpcPlayer {
    pub account: String,
    pub display_name: String,
    pub observer_id: i64,
    pub ship_id: i64,
    pub ship_dead: bool,
    pub connected: bool,
    pub encounter_after: u64,
    pub in_sector: bool,
}

pub struct NpcMessage {
    pub recipient: Option<String>,
    pub sender: String,
    pub role: &'static str,
    pub text: String,
    pub cargo_demand: Option<i64>,
}

pub struct NpcWorld<'a> {
    pub running: &'a mut RunningWorld,
    pub regions: &'a mut StreamingRegions<Entity>,
    pub players: &'a mut [NpcPlayer],
    pub next_observer_id: &'a mut i64,
    pub inputs: &'a mut HashMap<i64, InputFrame>,
}

pub struct SectorNpcs {
    pirates: pirate::Manager,
    collector_dispatch: CollectorDispatch,
    collectors: Vec<Controller>,
    miners: Vec<miner::Controller>,
    miner_dispatch_at: u64,
    marauders: marauder::Manager,
    host: HostState,
}

struct HostState {
    obstacles: HashMap<i64, ObstacleSnapshot>,
    destroyed_pirates: HashMap<i64, ShipView>,
    other_npcs: Vec<i64>,
    positions: Vec<Vector>,
    messages: Vec<NpcMessage>,
    dialog_random: SeededRandom,
}

impl SectorNpcs {
    pub fn references_player(&self, account: &str, observer: i64) -> bool {
        self.pirates.references_player(account, observer)
    }

    pub fn new(tick: u64, catalog: &Catalog) -> Self {
        Self {
            pirates: pirate::Manager::default(),
            collector_dispatch: CollectorDispatch::default(),
            collectors: Vec::new(),
            miners: Vec::new(),
            miner_dispatch_at: 0,
            marauders: marauder::Manager::new(tick, catalog),
            host: HostState {
                obstacles: HashMap::new(),
                destroyed_pirates: HashMap::new(),
                other_npcs: Vec::new(),
                positions: Vec::new(),
                messages: Vec::new(),
                dialog_random: SeededRandom::new(f64::from(uuid::Uuid::new_v4().as_u128() as u32)),
            },
        }
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn benchmark_roster(
        &self,
    ) -> (
        &[StationDispatch],
        &[Controller],
        impl Iterator<Item = i64> + '_,
    ) {
        (
            self.collector_dispatch.stations(),
            &self.collectors,
            self.pirates.ship_ids(),
        )
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn prepare_benchmark_dispatch(&mut self, station: StationDispatch) {
        self.collector_dispatch.restore(vec![station]);
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn benchmark_miner(&self, home_id: i64) -> Option<&miner::Controller> {
        self.miners
            .iter()
            .find(|miner| miner.state.home_id == home_id)
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn benchmark_mining_encounter(&self, miner: i64) -> Option<(i64, &pirate::State)> {
        self.pirates.benchmark_encounter(miner)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn benchmark_collectors(&self, home: i64) -> impl Iterator<Item = i64> + '_ {
        self.collectors
            .iter()
            .filter(move |controller| controller.state.home_id == home)
            .map(|controller| controller.ship_id)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn launch_benchmark_collector(
        &mut self,
        world: NpcWorld<'_>,
        definition: &str,
        station: &StationDispatch,
        items: Vec<PickupItem>,
    ) {
        let mut host = Host::new(world, &mut self.host);
        host.collectors = Some(&mut self.collectors);
        let catalog = Arc::clone(&host.live().catalog);
        host.launch_collector(
            &catalog,
            definition,
            Some(format!("Collection {definition}")),
            &station.home,
            station.home_id,
            items,
        );
    }

    pub fn dispatch(&mut self, world: NpcWorld<'_>) {
        let catalog = Arc::clone(&world.running.world.catalog);
        let mut host = Host::new(world, &mut self.host);
        host.miners = Some(&mut self.miners);
        self.pirates.dispatch(&catalog, &mut host);
        let miners = host.miners.take().expect("pirate pilot roster");
        host.collectors = Some(&mut self.collectors);
        self.collector_dispatch
            .update(host.tick(), &catalog, &mut host);
        host.collectors = None;
        self.marauders.dispatch(&mut host, &catalog);
        host.pirates = Some(&self.pirates);
        host.dispatch_miners(&catalog, miners, &mut self.miner_dispatch_at);
    }

    pub fn update(&mut self, world: NpcWorld<'_>) {
        let catalog = Arc::clone(&world.running.world.catalog);
        let now = world.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(world, &mut self.host);
        host.miners = Some(&mut self.miners);
        self.pirates.update(&catalog, &mut host);
        let miners = host.miners.take().expect("pirate pilot roster");
        host.pirates = Some(&self.pirates);
        miners.retain_mut(|controller| controller.update(now, &catalog, &mut host));
        self.collectors
            .retain_mut(|controller| controller.update(now, &catalog, &mut host));
        host.state.other_npcs.clear();
        host.state.other_npcs.extend(self.pirates.ship_ids());
        host.state
            .other_npcs
            .extend(miners.iter().map(|miner| miner.ship_id));
        host.state
            .other_npcs
            .extend(self.collectors.iter().map(|collector| collector.ship_id));
        self.marauders.update(&mut host, &catalog);
    }

    pub fn after_tick(&mut self, world: NpcWorld<'_>, events: &[SimulationEvent]) {
        let catalog = Arc::clone(&world.running.world.catalog);
        let mut host = Host::new(world, &mut self.host);
        host.miners = Some(&mut self.miners);
        self.pirates.items_collected(events, &catalog, &mut host);
        for controller in &mut self.collectors {
            controller.items_collected(events);
        }
        self.collector_dispatch.items_collected(events);
        self.pirates.hits(events, &catalog, &mut host);
        if events.iter().any(|event| {
            matches!(
                event,
                SimulationEvent::DrillDamage { .. }
                    | SimulationEvent::AsteroidSplit { .. }
                    | SimulationEvent::ItemMined { .. }
                    | SimulationEvent::ItemCollected { .. }
            )
        }) {
            let now = host.tick() as f64 * catalog.simulation.simulation_step;
            let miners = host.miners.take().expect("miner pilot roster");
            for miner in miners {
                miner.observe_mining_events(now, &host, events);
            }
        }
    }

    pub fn drain_messages(&mut self) -> impl Iterator<Item = NpcMessage> + '_ {
        self.host.messages.drain(..)
    }

    /// The world removes destroyed entities before the next controller step.
    pub fn remember_destroyed_ship(&mut self, entity: &Entity) {
        let object = entity.model.object();
        if self.pirates.ship_ids().any(|id| id == object.id) {
            self.host.destroyed_pirates.insert(
                object.id,
                ShipView {
                    id: object.id,
                    name: object.name.clone(),
                    observer_id: object.player_number.unwrap_or_default(),
                    dead: true,
                    ..ShipView::default()
                },
            );
        }
    }

    pub fn capture(&mut self, world: NpcWorld<'_>, saved: &mut SectorState) -> Result<(), String> {
        let host = Host::new(world, &mut self.host);
        let world = host.live();
        let mut npcs = Vec::new();
        for pirate in self.pirates.capture(&host) {
            capture_npc(world, "pirate", pirate.ship_id, &pirate, &mut npcs)?;
        }
        for collector in &self.collectors {
            capture_npc(
                world,
                "collector",
                collector.ship_id,
                &collector.state,
                &mut npcs,
            )?;
        }
        for (id, marauder) in self.marauders.states(&host) {
            capture_npc(world, "marauder", id, marauder, &mut npcs)?;
        }
        for miner in &self.miners {
            capture_npc(world, "miner", miner.ship_id, &miner.state, &mut npcs)?;
        }
        saved.miner_dispatch_at = self.miner_dispatch_at;
        saved.pirate_dispatch_at = self.pirates.dispatch_at;
        saved.npc_dispatch = serde_json::to_value(self.collector_dispatch.stations())
            .map_err(|error| error.to_string())?;
        saved.marauder_dispatch =
            serde_json::to_value(&self.marauders.dispatch).map_err(|error| error.to_string())?;
        saved.npcs = npcs;
        Ok(())
    }

    pub fn restore(&mut self, world: NpcWorld<'_>, saved: &SectorState) -> Result<(), String> {
        let mut host = Host::new(world, &mut self.host);
        self.pirates.dispatch_at = saved.pirate_dispatch_at;
        self.miner_dispatch_at = saved.miner_dispatch_at;
        if !saved.npc_dispatch.is_null() {
            let stations: Vec<StationDispatch> = serde_json::from_value(saved.npc_dispatch.clone())
                .map_err(|error| format!("collector dispatch: {error}"))?;
            self.collector_dispatch.restore(stations);
        }
        self.marauders = marauder::Manager::new(host.tick(), &host.live().catalog);
        if !saved.marauder_dispatch.is_null() {
            self.marauders.dispatch = serde_json::from_value(saved.marauder_dispatch.clone())
                .map_err(|error| format!("marauder dispatch: {error}"))?;
        }
        let world = &mut host.world.running.world;
        let mut controllers = Vec::with_capacity(saved.npcs.len());
        for entry in &saved.npcs {
            let controller = SavedController::decode(entry)?;
            let bytes = STANDARD_NO_PAD
                .decode(&entry.model)
                .map_err(|error| error.to_string())?;
            let snapshot: SavedModel =
                ciborium::from_reader(bytes.as_slice()).map_err(|error| error.to_string())?;
            let mut model = snapshot.restore(&world.catalog, &mut world.outlines)?;
            let EntityKind::Ship(ship) = &mut model else {
                return Err(format!("NPC {} must restore to a ship", entry.id));
            };
            if ship.craft.object.id != entry.id || world.entity(entry.id).is_some() {
                return Err(format!("invalid NPC ship ID {}", entry.id));
            }
            let observer = *host.world.next_observer_id;
            *host.world.next_observer_id = observer.wrapping_add(1);
            ship.craft.object.player_number = Some(observer);
            ship.craft.object.hostile = matches!(
                controller,
                SavedController::Pirate(_) | SavedController::Marauder(_)
            );
            ship.craft.suppress_drops = matches!(controller, SavedController::Marauder(_));
            world.ids.record_entity(entry.id);
            world.add_entity(model, false);
            world.set_player(Player {
                player_number: observer,
                ship_id: entry.id,
                observer_range: SIGHT_RANGE,
            });
            controllers.push((entry.id, observer, controller));
        }

        // All restored observers are present before restoring cross-NPC aggressors.
        let mut pirates = Vec::new();
        for (id, observer, controller) in controllers {
            match controller {
                SavedController::Pirate(state) => pirates.push((id, observer, state)),
                SavedController::Collector(state) => {
                    CollectorEnvironment::set_state(&mut host, id, state.activity);
                    self.collectors
                        .push(Controller::restore(id, observer, state));
                }
                SavedController::Marauder(state) => {
                    self.marauders.restore(&mut host, id, observer, state)
                }
                SavedController::Miner(state) => {
                    host.set_state(id, state.activity.label());
                    self.miners
                        .push(miner::Controller::restore(id, observer, state));
                }
            }
        }
        host.miners = Some(&mut self.miners);
        for (id, observer, state) in pirates {
            if !self.pirates.restore(observer, state, &mut host) {
                host.remove(id, observer);
            }
        }
        Ok(())
    }
}

fn capture_npc(
    world: &World,
    kind: &str,
    id: i64,
    state: &impl Serialize,
    result: &mut Vec<SavedNpc>,
) -> Result<(), String> {
    let Some(entity) = world
        .entity(id)
        .filter(|entity| !entity.model.object().dead)
    else {
        return Ok(());
    };
    let mut bytes = Vec::new();
    let model = SavedModel::capture(&entity.model, &world.catalog);
    ciborium::into_writer(&model, &mut bytes).map_err(|error| error.to_string())?;
    result.push(SavedNpc {
        kind: kind.to_owned(),
        id,
        state: serde_json::to_value(state).map_err(|error| error.to_string())?,
        model: STANDARD_NO_PAD.encode(bytes),
    });
    Ok(())
}

enum SavedController {
    Pirate(pirate::SavedPirate),
    Collector(collector_control::State),
    Marauder(marauder::State),
    Miner(miner::State),
}

impl SavedController {
    fn decode(entry: &SavedNpc) -> Result<Self, String> {
        let state = entry.state.clone();
        let controller = match entry.kind.as_str() {
            "pirate" => serde_json::from_value(state).map(Self::Pirate),
            "collector" => serde_json::from_value(state).map(Self::Collector),
            "marauder" => serde_json::from_value(state).map(Self::Marauder),
            "miner" => serde_json::from_value(state).map(Self::Miner),
            kind => return Err(format!("unknown NPC role {kind:?}")),
        }
        .map_err(|error| format!("NPC {}: {error}", entry.id))?;
        if let Self::Pirate(pirate) = &controller
            && pirate.ship_id != entry.id
        {
            return Err(format!(
                "NPC controller ID does not match ship {}",
                entry.id
            ));
        }
        Ok(controller)
    }
}

struct Host<'a, 'world> {
    world: NpcWorld<'world>,
    collectors: Option<&'a mut Vec<Controller>>,
    miners: Option<&'a mut Vec<miner::Controller>>,
    pirates: Option<&'a pirate::Manager>,
    state: &'a mut HostState,
}

impl<'a, 'world> Host<'a, 'world> {
    fn new(world: NpcWorld<'world>, state: &'a mut HostState) -> Self {
        Self {
            world,
            state,
            collectors: None,
            miners: None,
            pirates: None,
        }
    }

    fn miner_pilot(&self, miner: &miner::Controller) -> Option<pirate::PilotView> {
        let ship = self.live_ship(miner.ship_id)?;
        Some(pirate::PilotView {
            identity: PilotId::Miner(miner.ship_id),
            display_name: ship.craft.object.name.clone(),
            observer_id: miner.observer_id,
            connected: true,
            encounter_after: miner.state.encounter_after,
            ship: pirate_ship(ship, &self.live().catalog, true),
        })
    }

    fn tick(&self) -> u64 {
        self.world.running.world.tick
    }

    fn live(&self) -> &World {
        &self.world.running.world
    }

    fn entity(&self, id: i64) -> Option<&Entity> {
        self.live()
            .entity(id)
            .or_else(|| self.world.regions.sleeping(id))
    }

    fn live_ship(&self, id: i64) -> Option<&Ship> {
        as_ship(self.live().entity(id)?)
    }

    fn ship_name(&self, id: i64) -> Option<&str> {
        self.live_ship(id)
            .map(|ship| ship.craft.object.name.as_str())
            .or_else(|| {
                self.state
                    .destroyed_pirates
                    .get(&id)
                    .map(|ship| ship.name.as_str())
            })
    }

    fn live_ship_mut(&mut self, id: i64) -> Option<&mut Ship> {
        if let EntityKind::Ship(ship) = &mut self.world.running.world.entity_mut(id)?.model {
            Some(ship)
        } else {
            None
        }
    }

    fn station_id(&self, home: &StationDescription) -> i64 {
        self.world.regions.id_offset + i64::from(home.id)
    }

    fn launch_from_station(
        &mut self,
        definition: &str,
        name: String,
        home: &StationDescription,
        home_id: i64,
        configure: impl FnOnce(&mut Ship, &mut World),
    ) -> Option<(i64, i64)> {
        self.spawn_ship(
            definition,
            ObjectProperties {
                position: home.position,
                name: Some(name),
                ..ObjectProperties::default()
            },
            Some(home_id),
            configure,
        )
    }

    fn spawn_ship(
        &mut self,
        definition: &str,
        mut properties: ObjectProperties,
        docked_to: Option<i64>,
        configure: impl FnOnce(&mut Ship, &mut World),
    ) -> Option<(i64, i64)> {
        let world = &mut self.world.running.world;
        let id = world.ids.entity();
        let observer_id = *self.world.next_observer_id;
        *self.world.next_observer_id = observer_id.wrapping_add(1);
        properties.player_number = Some(observer_id);
        let mut ship = Ship::new_player(id, definition, properties, &world.catalog, || {
            world.ids.object()
        })?;
        ship.craft.docked_to = docked_to;
        configure(&mut ship, world);
        world.add_entity(EntityKind::Ship(Box::new(ship)), false);
        world.set_player(Player {
            player_number: observer_id,
            ship_id: id,
            observer_range: SIGHT_RANGE,
        });
        self.state.positions.clear();
        self.state
            .positions
            .extend(self.world.players.iter().filter_map(|player| {
                if !player.in_sector {
                    return None;
                }
                world
                    .entity(player.ship_id)
                    .map(|entity| entity.model.object().position)
            }));
        self.world.regions.sync(world, &self.state.positions);
        if let Some(home) = docked_to {
            let mut random = world.random;
            let bearing = world
                .entity(home)
                .and_then(as_station)
                .and_then(|station| station.launch_bearing(|| random.next_float()));
            world.random = random;
            if let Some(ship) = self.live_ship_mut(id) {
                ship.launch(bearing);
            }
        }
        Some((id, observer_id))
    }

    fn remove(&mut self, ship: i64, observer: i64) {
        let world = &mut self.world.running.world;
        world.remove_player(observer);
        world.remove_entity(ship);
        self.world.inputs.remove(&observer);
        self.state.obstacles.remove(&ship);
        self.state.destroyed_pirates.remove(&ship);
    }

    fn set_input(&mut self, observer: i64, input: Input) {
        let frame = self.world.inputs.entry(observer).or_default();
        frame.input = input;
        frame.changes.clear();
    }

    fn set_state(&mut self, id: i64, state: &'static str) {
        if let Some(ship) = self.live_ship_mut(id) {
            ship.npc_state = state;
        }
    }

    fn can_see(&self, id: i64, target: i64) -> bool {
        self.live_ship(id)
            .zip(self.live_ship(target))
            .is_some_and(|(ship, target)| can_see(ship, target, true, self.live().entities()))
    }

    fn select_dialog(&mut self, lines: &[String]) -> String {
        if lines.is_empty() {
            return String::new();
        }
        lines[(self.state.dialog_random.next_float() * lines.len() as f64) as usize].clone()
    }

    fn say(
        &mut self,
        id: i64,
        role: &'static str,
        lines: &[String],
        substitutions: &[(&str, &str)],
    ) {
        let Some(sender) = self.ship_name(id).map(str::to_owned) else {
            return;
        };
        let mut message = self.select_dialog(lines);
        for (source, replacement) in substitutions {
            message = message.replace(source, replacement);
        }
        self.state.messages.push(NpcMessage {
            recipient: None,
            sender,
            role,
            text: message,
            cargo_demand: None,
        });
    }

    fn sell_cargo(&mut self, ship: i64, credits: &mut f64, exclude: Option<i64>) {
        let world = &mut self.world.running.world;
        let Some(mut entity) = world.entities.take_for_update(&ship) else {
            return;
        };
        if let EntityKind::Ship(pilot) = &mut entity.model {
            let cargo = pilot
                .craft
                .cargo_contents
                .iter()
                .map(CargoObject::id)
                .filter(|&id| Some(id) != exclude)
                .collect::<Vec<_>>();
            let dock = pilot.craft.docked_to;
            if !cargo.is_empty() {
                let mut ids = world.ids;
                let catalog = Arc::clone(&world.catalog);
                let station = dock.and_then(|id| {
                    if let EntityKind::Station(station) = &mut world.entity_mut(id)?.model {
                        Some(station.as_mut())
                    } else {
                        None
                    }
                });
                if pilot.apply_dock_action(
                    &DockAction::Sell { object_ids: cargo },
                    credits,
                    station,
                    &catalog,
                    || ids.entity(),
                ) {
                    world.ids = ids;
                    if let Some(dock) = dock {
                        world.mark_entity_changed(dock);
                    }
                }
            }
        }
        world.finish_entity_update(ship, Some(entity));
    }

    fn advance(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        area: Option<(Vector, f64)>,
    ) -> (FlightContext<'_>, (f64, f64)) {
        let running = &*self.world.running;
        let context = flight_context(
            running,
            self.state.obstacles.entry(id).or_default(),
            id,
            movement,
        );
        let staged_pickup = !movement.collect
            && pilot.careful()
            && running
                .world
                .entity(movement.ignore_id)
                .is_some_and(|entity| {
                    let object = entity.model.object();
                    let ship = context.ship;
                    let close = ship.position.distance_squared(object.position)
                        <= (ship.radius * 4.0).powi(2);
                    // The working pose can be close even while the ore is
                    // outside the range for a routine hatch pass.
                    let stalled_near_stage = movement.arrival_heading.is_some()
                        && ship.position.distance_squared(movement.position)
                            <= (ship.model_radius * 3.7).powi(2)
                        && (ship.velocity - object.velocity).length_squared() < 8.0_f64.powi(2);
                    object.item && (close || stalled_near_stage)
                });
        let collect_nearby = staged_pickup
            || movement.collect
                && context.ship.position.distance(movement.position)
                    <= (context.ship.radius * 4.0)
                        .max(context.ship.maximum_speed * COLLECTION_APPROACH_TIME);
        let centers = if collect_nearby {
            collection_centers(running, id)
        } else {
            SmallVec::new()
        };
        let mut forecast = if collect_nearby {
            contact_forecast(
                running,
                context.ship,
                id,
                movement.ignore_id,
                false,
                &centers,
            )
        } else {
            None
        };
        if let Some(forecast) = &mut forecast {
            if pilot.careful()
                && (staged_pickup || collection_hatch_open(pilot, context.ship, movement))
                && let Some(ship) = running.world.entity(id).and_then(as_ship)
            {
                forecast.predict_hatch_opening(ship);
                add_mining_pickup_neighbors(running, forecast);
            }
            pilot.select_pickup_hatch(forecast);
        }
        let hatch_pass = movement.collect
            && context.ship.position.distance_squared(movement.position)
                <= (context.ship.radius * 2.7).powi(2)
            && (context.ship.velocity - movement.velocity).length_squared() <= 48.0_f64.powi(2);
        let controls = if let Some((origin, radius)) = area {
            pilot.steer_within_with_pickup(context, movement, origin, radius, forecast.as_ref())
        } else {
            pilot.steer_with_pickup(context, movement, forecast.as_ref())
        };
        let controls = if pilot.careful()
            && movement.drilling
            && !context.launching
            && movement.controls.is_none()
        {
            find_drill_feed(running, id, context, movement, controls)
        } else {
            controls
        };
        let controls = if pilot.careful()
            && !context.launching
            && (!hatch_pass || movement.guard_collection_departure)
            && movement.controls.is_none()
        {
            movement
                .departure_station
                .filter(|_| {
                    pilot
                        .nominal_controls
                        .is_some_and(|input| input.thrust >= 0.98)
                })
                .and_then(|station| {
                    miners::verified_departure_thrust(running, id, station, context, controls)
                })
                .or_else(|| {
                    (movement.reserve_station_envelope
                        && movement.evade_fire
                        && pilot
                            .nominal_controls
                            .is_some_and(|input| input.thrust >= 0.98)
                        && pilot.route_waypoint.is_none_or(|waypoint| {
                            waypoint.position.distance_squared(movement.position)
                                < context.ship.model_radius.powi(2)
                        }))
                    .then(|| {
                        miners::verified_station_approach(running, id, context, movement, controls)
                    })
                    .flatten()
                })
                .unwrap_or_else(|| protect_miner_hull(running, id, context, controls))
        } else {
            controls
        };
        let approach_to_cut = pilot.careful()
            && movement.drilling
            && movement.controls.is_none()
            && (context.ship.radius * 2.0..context.ship.model_radius * 4.8)
                .contains(&context.ship.position.distance(movement.position));
        #[cfg(feature = "benchmark-fixtures")]
        let before_assisted_approach = controls;
        let steady_stage = if (movement.staged_cut
            || staged_pickup && movement.arrival_heading.is_some())
            && pilot.route_waypoint.is_none_or(|waypoint| {
                waypoint.position.distance_squared(movement.position)
                    <= (context.ship.model_radius * 0.45).powi(2)
            }) {
            miners::steady_stage(running, id, context, movement, controls, forecast.as_ref())
        } else {
            None
        };
        // A checked hatch approach can pass a wall that the navigation
        // envelope treats as solid. Test the short leg to its next waypoint
        // with the real hull and the loose ore still in the scene.
        let hatch_leg = steady_stage.is_none()
            && pilot.careful()
            && movement.arrival_heading.is_some()
            && !movement.collect
            && !movement.staged_cut
            && movement.controls.is_none()
            && context.ship.velocity.length_squared() < 12.0_f64.powi(2)
            && controls.0 < 0.045
            && pilot.route_waypoint.is_some_and(|waypoint| {
                let gap = context.ship.position.distance(waypoint.position);
                let radius = context.ship.model_radius;
                (radius * 1.2..=radius * 4.3).contains(&gap)
            })
            && running
                .world
                .entity(movement.ignore_id)
                .is_some_and(|entity| entity.model.object().item);
        let controls = if let Some(controls) = steady_stage {
            controls
        } else if movement.escape_terrain || movement.staged_cut || approach_to_cut || hatch_leg {
            let guarded_movement = hatch_leg.then(|| Movement {
                protected_pickup: Some(movement.ignore_id),
                ..movement.clone()
            });
            verify_stalled_miner_move(
                running,
                id,
                context,
                guarded_movement.as_ref().unwrap_or(movement),
                pilot.route_waypoint.map(|waypoint| waypoint.position),
                controls,
            )
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        let assisted_approach = ((approach_to_cut
            || movement.staged_cut && steady_stage.is_some())
            && controls != before_assisted_approach)
            .then_some(controls);
        let controls = if staged_pickup && let Some(forecast) = &forecast {
            forecast.guard_pickup_controls(controls, false)
        } else {
            controls
        };
        let aiming_at_rock = movement.waiting
            && super::contact_forecast::sustained_clearance_turn(context.ship, controls)
            && running
                .world
                .entity(movement.target_id)
                .is_some_and(|entity| matches!(entity.model, EntityKind::Asteroid(_)));
        let controls = if steady_stage.is_none()
            && pilot.careful()
            && (movement.protected_pickup.is_some()
                || movement.staged_cut
                || movement.drilling
                || aiming_at_rock
                || movement.avoid_deflecting_ore)
        {
            guard_mining_pickup(
                running,
                id,
                context.ship,
                movement.protected_pickup,
                movement.avoid_deflecting_ore,
                controls,
            )
        } else {
            controls
        };
        let controls =
            miners::recover_terrain_turn(running, id, pilot, context, movement, controls);
        let controls = if movement.evade_fire {
            let controls =
                miners::avoid_pursuer_line(running, id, pilot, context, movement, controls);
            miners::avoid_retreat_traffic(running, id, context, movement, controls)
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        let before_evasion = controls;
        let controls = if movement.evade_fire {
            evade_mining_projectiles(running, id, pilot, context, movement, controls)
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        {
            pilot.assisted_cut_approach = assisted_approach == Some(controls);
            pilot.evading_fire =
                controls != before_evasion || movement.evade_fire && pilot.pursuer_dodge.is_some();
            pilot.record_pickup_forecast(context, forecast.as_ref(), controls);
        }
        (context, controls)
    }

    fn return_movement(
        &mut self,
        id: i64,
        home: &StationDescription,
        station_id: i64,
        guide: &mut DockingGuide,
    ) -> Movement {
        let running = &*self.world.running;
        let world = &running.world;
        let fallback = Movement {
            position: home.position,
            target_id: station_id,
            ..Movement::default()
        };
        let Some(station) = world.entity(station_id).and_then(as_station) else {
            return fallback;
        };
        let Some(ship) = world.entity(id).and_then(as_ship) else {
            return fallback;
        };
        let local = &ship.craft.object.local_movement;
        let context = flight_context(
            running,
            self.state.obstacles.entry(id).or_default(),
            id,
            &Movement {
                ignore_id: station_id,
                ..Movement::default()
            },
        );
        let Some(mut forecast) = contact_forecast(running, context.ship, id, station_id, true, &[])
        else {
            return fallback;
        };
        guide.movement(
            context,
            docking_station(station),
            (local.parent == Some(station_id)).then_some(local.rate),
            &mut forecast,
        )
    }
}

impl PirateEnvironment for Host<'_, '_> {
    fn tick(&self) -> u64 {
        self.tick()
    }

    fn pilots(&self) -> impl Iterator<Item = pirate::PilotView> {
        self.world
            .players
            .iter()
            .filter(|player| player.in_sector)
            .map(|player| pirate_player(self.live(), player))
            .chain(
                self.miners
                    .iter()
                    .flat_map(|miners| miners.iter())
                    .filter_map(|miner| self.miner_pilot(miner)),
            )
    }

    fn pilot(&self, id: &PilotId) -> Option<pirate::PilotView> {
        match id {
            PilotId::Account(account) => self
                .world
                .players
                .iter()
                .find(|player| &player.account == account)
                .map(|player| pirate_player(self.live(), player)),
            PilotId::Miner(id) => self
                .miners
                .as_ref()?
                .iter()
                .find(|miner| miner.ship_id == *id)
                .and_then(|miner| self.miner_pilot(miner)),
        }
    }

    fn all_player_identities(&self) -> impl Iterator<Item = (String, i64)> {
        self.world
            .players
            .iter()
            .map(|player| (player.account.clone(), player.observer_id))
    }

    fn observer_ship(&self, observer: i64) -> Option<ShipView> {
        PirateEnvironment::ship(self, self.live().player(observer)?.ship_id)
    }

    fn ship(&self, id: i64) -> Option<ShipView> {
        self.live_ship(id)
            .map(|ship| pirate_ship(ship, &self.live().catalog, true))
            .or_else(|| self.state.destroyed_pirates.get(&id).cloned())
    }

    fn loot(&self, id: i64) -> Option<LootView> {
        let object = self.entity(id)?.model.object();
        Some(LootView {
            position: object.position,
            velocity: object.velocity,
            dead: object.dead,
        })
    }

    fn can_see(&self, id: i64, target: i64) -> bool {
        self.can_see(id, target)
    }

    fn nearest_station(&mut self, position: Vector) -> Option<StationDescription> {
        self.world.regions.nearest_station(position)
    }

    fn set_cooldown(&mut self, id: &PilotId, tick: u64) {
        match id {
            PilotId::Account(account) => {
                if let Some(player) = self
                    .world
                    .players
                    .iter_mut()
                    .find(|p| &p.account == account)
                {
                    player.encounter_after = tick;
                }
            }
            PilotId::Miner(id) => {
                if let Some(miner) = self
                    .miners
                    .as_mut()
                    .and_then(|miners| miners.iter_mut().find(|m| m.ship_id == *id))
                {
                    miner.state.encounter_after = tick;
                }
            }
        }
    }

    fn spawn(&mut self, request: SpawnRequest<'_>) -> Option<SpawnedPirate> {
        let name = self.select_dialog(request.names);
        let home_id = self.station_id(request.home);
        let mut ammunition_id = 0;
        let (ship_id, observer_id) =
            self.launch_from_station(request.ship, name, request.home, home_id, |ship, world| {
                ship.craft.object.hostile = true;
                ship.npc_state = "Pursuing";
                ammunition_id = add_ammunition(ship, world, request.ammunition);
            })?;
        Some(SpawnedPirate {
            ship_id,
            observer_id,
            home_id,
            ammunition_id,
        })
    }

    fn remove(&mut self, ship: i64, observer: i64) {
        self.remove(ship, observer);
    }
    fn set_input(&mut self, observer: i64, input: Input) {
        self.set_input(observer, input);
    }

    fn set_state(&mut self, id: i64, activity: pirate::Activity) {
        let label = match activity {
            pirate::Activity::Pursuing => "Pursuing",
            pirate::Activity::Waiting => "Waiting",
            pirate::Activity::Fighting => "Fighting",
            pirate::Activity::Search => "Search",
            pirate::Activity::Collecting => "Collecting",
            pirate::Activity::Returning => "Returning",
            pirate::Activity::Docked => "Docked",
            pirate::Activity::Stranded => "Stranded",
        };
        self.set_state(id, label);
    }

    fn cargo_demand(&mut self, id: i64, victim: &PilotId, active: bool) {
        let victim = match victim {
            PilotId::Miner(ship) => {
                let now = self.tick() as f64 * self.live().catalog.simulation.simulation_step;
                if active
                    && let Some(miner) = self
                        .miners
                        .as_deref_mut()
                        .and_then(|miners| miners.iter_mut().find(|miner| miner.ship_id == *ship))
                {
                    miner.receive_cargo_demand(id, now);
                }
                return;
            }
            PilotId::Account(account) => account,
        };
        if let Some(sender) = self.ship_name(id).map(str::to_owned)
            && self
                .world
                .players
                .iter()
                .any(|player| &player.account == victim && player.connected)
        {
            self.state.messages.push(NpcMessage {
                recipient: Some(victim.to_owned()),
                sender,
                role: "hostile",
                text: String::new(),
                cargo_demand: Some(if active { id } else { 0 }),
            });
        }
    }

    fn announce_attack(&mut self, id: i64, victim: &PilotId, lines: &[String]) {
        self.say(id, "hostile", lines, &[]);
        if let PilotId::Miner(ship) = victim
            && let Some(miner) = self
                .miners
                .as_deref_mut()
                .and_then(|miners| miners.iter_mut().find(|miner| miner.ship_id == *ship))
        {
            miner.receive_attack_warning(id);
        }
    }

    fn release_cargo(&mut self, id: i64) -> bool {
        let catalog = Arc::clone(&self.live().catalog);
        let Some(ship) = self.live_ship_mut(id) else {
            return false;
        };
        ship.cargo_release(&catalog);
        ship.releasing_cargo()
    }

    fn sell_cargo(&mut self, id: i64, credits: &mut f64, exclude: Option<i64>) {
        self.sell_cargo(id, credits, exclude);
    }
    fn say(&mut self, id: i64, lines: &[String], replacements: &[(&str, &str)]) {
        self.say(id, "hostile", lines, replacements);
    }

    fn steer(&mut self, id: i64, pilot: &mut Pilot, movement: &Movement) -> (f64, f64) {
        self.advance(id, pilot, movement, None).1
    }

    fn search(&mut self, id: i64, pilot: &mut Pilot, search: &mut Search) -> (f64, f64) {
        let context = flight_context(
            self.world.running,
            self.state.obstacles.entry(id).or_default(),
            id,
            &Movement::default(),
        );
        pilot.steer(context, &search.movement(context))
    }

    fn attack(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        target: FlightTarget,
        options: AttackOptions,
    ) -> (f64, f64, bool) {
        let context = attack_context(
            self.world.running,
            self.state.obstacles.entry(id).or_default(),
            AttackContextOptions {
                ship_id: id,
                target_id: target.entity_id,
                pass_distance: options.pass_distance,
            },
        );
        pilot.attack(context, target, options)
    }

    fn return_movement(
        &mut self,
        id: i64,
        home: &StationDescription,
        home_id: i64,
        guide: &mut DockingGuide,
    ) -> Movement {
        self.return_movement(id, home, home_id, guide)
    }
}

impl CollectorDispatchEnvironment for Host<'_, '_> {
    fn items(&self) -> impl Iterator<Item = &GameObject> {
        self.live_items().chain(
            self.world
                .regions
                .sleeping_entities()
                .map(|entity| entity.model.object())
                .filter(|object| object.item),
        )
    }

    fn stations(&mut self, origin: Vector, marker_radius: f64) -> Vec<(i64, StationDescription)> {
        let ranges = WorldRanges {
            station_marker: marker_radius,
            ..WorldRanges::default()
        };
        self.world
            .regions
            .procedural
            .query(origin, Some(ranges))
            .station_markers
            .into_iter()
            .map(|station| (self.station_id(&station), (*station).clone()))
            .collect()
    }

    fn assigned(&self, home_id: i64) -> impl Iterator<Item = &PickupItem> {
        self.collectors
            .as_deref()
            .into_iter()
            .flatten()
            .filter(move |collector| {
                collector.state.home_id == home_id
                    && matches!(
                        collector.state.activity,
                        collector_control::Activity::Collecting
                            | collector_control::Activity::Inspecting
                    )
            })
            .flat_map(|collector| collector.state.items.iter())
    }

    fn sample(&mut self) -> f64 {
        self.world.running.world.random.next_float()
    }

    fn launch(&mut self, home: &StationDescription, home_id: i64, items: Vec<PickupItem>) {
        let catalog = Arc::clone(&self.live().catalog);
        self.launch_collector(
            &catalog,
            &catalog.collector_spec.ship,
            None,
            home,
            home_id,
            items,
        );
    }
}

impl Host<'_, '_> {
    fn launch_collector(
        &mut self,
        catalog: &Catalog,
        definition: &str,
        name: Option<String>,
        home: &StationDescription,
        home_id: i64,
        items: Vec<PickupItem>,
    ) {
        let rules = &catalog.collector_spec;
        let name = name.unwrap_or_else(|| self.select_dialog(&rules.names));
        let Some((ship_id, observer_id)) =
            self.launch_from_station(definition, name, home, home_id, |ship, _| {
                ship.npc_state = "Collecting";
            })
        else {
            return;
        };
        let (hull_segments, modules) = self
            .live_ship(ship_id)
            .map(CollectorShip::equipment)
            .unwrap_or_default();
        if let Some(collectors) = &mut self.collectors {
            collectors.push(Controller::restore(
                ship_id,
                observer_id,
                collector_control::State {
                    home: home.clone(),
                    home_id,
                    items,
                    hull_segments,
                    modules,
                    ..collector_control::State::default()
                },
            ));
        }
        self.say(
            ship_id,
            "friendly",
            &catalog.collector_dialog.departure,
            &[],
        );
    }
}

impl CollectorEnvironment for Host<'_, '_> {
    fn ship(&self, id: i64) -> Option<&Ship> {
        self.live_ship(id)
    }

    fn item(&self, id: i64) -> Option<&GameObject> {
        let object = self.entity(id)?.model.object();
        object.item.then_some(object)
    }

    fn live_items(&self) -> impl Iterator<Item = &GameObject> {
        self.live()
            .entities()
            .map(|entity| entity.model.object())
            .filter(|object| object.item)
    }

    fn return_station(&self, home: Vector) -> Option<DockingStation<'_>> {
        self.live()
            .entities()
            .filter_map(as_station)
            .find(|station| {
                !station.craft.object.dead
                    && !station.docking_bays.is_empty()
                    && station.craft.object.position.distance_squared(home) < 1.0
            })
            .map(docking_station)
    }

    fn return_movement(
        &mut self,
        id: i64,
        home: &StationDescription,
        home_id: i64,
        docking: &mut DockingGuide,
    ) -> Movement {
        self.return_movement(id, home, home_id, docking)
    }

    fn steer(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: Movement,
        operating_area: Option<(Vector, f64)>,
    ) -> Input {
        let (context, (thrust, turn)) = self.advance(id, pilot, &movement, operating_area);
        Input {
            thrust,
            turn,
            cargo_hatch: !pilot.terrain_turn_recovering()
                && collection_hatch_open(pilot, context.ship, &movement),
            ..Input::default()
        }
    }

    fn set_input(&mut self, observer: i64, input: Input) {
        self.set_input(observer, input);
    }

    fn set_state(&mut self, id: i64, activity: collector_control::Activity) {
        let label = match activity {
            collector_control::Activity::Collecting => "Collecting",
            collector_control::Activity::Inspecting => "Inspecting",
            collector_control::Activity::Returning => "Returning",
            collector_control::Activity::Stranded => "Stranded",
        };
        self.set_state(id, label);
    }

    fn sell_cargo(&mut self, id: i64, credits: &mut f64) {
        self.sell_cargo(id, credits, None);
    }
    fn remove(&mut self, id: i64, observer: i64) {
        self.remove(id, observer);
    }

    fn say(&mut self, id: i64, lines: &[String], item_name: Option<&str>) {
        if let Some(item_name) = item_name {
            self.say(id, "friendly", lines, &[("{item_name}", item_name)]);
        } else {
            self.say(id, "friendly", lines, &[]);
        }
    }
}

impl MarauderEnvironment for Host<'_, '_> {
    fn tick(&self) -> u64 {
        self.tick()
    }

    fn players(&self) -> impl Iterator<Item = marauder::PlayerView<'_>> {
        self.world
            .players
            .iter()
            .filter(|player| player.in_sector)
            .map(|player| marauder::PlayerView {
                account: &player.account,
                observer_id: player.observer_id,
                ship_id: player.ship_id,
                connected: player.connected,
            })
    }

    fn observer_exists(&self, id: i64) -> bool {
        self.live().player(id).is_some()
    }

    fn ship(&self, id: i64) -> Option<&Ship> {
        self.live_ship(id)
    }

    fn other_npc_ships(&self) -> impl Iterator<Item = i64> {
        self.state.other_npcs.iter().copied()
    }

    fn can_see(&self, id: i64, target: i64) -> bool {
        self.can_see(id, target)
    }

    fn flight_context(&mut self, id: i64, target: Option<i64>) -> FlightContext<'_> {
        flight_context(
            self.world.running,
            self.state.obstacles.entry(id).or_default(),
            id,
            &Movement {
                target_id: target.unwrap_or_default(),
                pass_distance: self.world.running.world.catalog.marauder_spec.pass_distance,
                ..Movement::default()
            },
        )
    }

    fn spawn(&mut self, request: MarauderSpawn<'_>) -> Option<(i64, i64)> {
        self.spawn_ship(
            request.ship_spec,
            ObjectProperties {
                position: request.position,
                rotation: request.rotation,
                name: Some(request.name.into()),
                ..ObjectProperties::default()
            },
            None,
            |ship, world| {
                ship.craft.object.hostile = true;
                for _ in 0..request.weapons {
                    if let Some(spec) = world.catalog.module_specs.get(request.weapon) {
                        let module = InstalledModule::new(
                            world.ids.object(),
                            request.weapon.into(),
                            Arc::clone(spec),
                        );
                        if let Some(mount) = ship.craft.mounts.iter().position(|mount| {
                            mount.module.is_none() && mount.accepts(request.weapon)
                        }) {
                            ship.fit(mount, Some(module));
                        }
                    }
                    add_ammunition(ship, world, request.ammunition);
                }
                ship.craft.suppress_drops = true;
                ship.npc_state = "Pursuing";
                ship.craft.set_module_active("flightMode", true);
            },
        )
    }

    fn remove(&mut self, id: i64, observer: i64) {
        self.remove(id, observer);
    }
    fn set_state(&mut self, id: i64, activity: marauder::Activity) {
        self.set_state(id, activity.label());
    }
    fn set_input(&mut self, observer: i64, input: Input) {
        self.set_input(observer, input);
    }
}

fn as_ship(entity: &Entity) -> Option<&Ship> {
    if let EntityKind::Ship(ship) = &entity.model {
        Some(ship)
    } else {
        None
    }
}

fn as_station(entity: &Entity) -> Option<&Station> {
    if let EntityKind::Station(station) = &entity.model {
        Some(station)
    } else {
        None
    }
}

fn docking_station(station: &Station) -> DockingStation<'_> {
    let object = &station.craft.object;
    DockingStation {
        id: object.id,
        position: object.position,
        velocity: object.velocity,
        rotation: object.rotation,
        spin: object.spin,
        radius: object.radius,
        bays: &station.docking_bays,
    }
}

fn add_ammunition(ship: &mut Ship, world: &mut World, definition: &str) -> i64 {
    let id = world.ids.entity();
    if let Some(item) = Item::new(id, definition, ObjectProperties::default(), &world.catalog) {
        ship.craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(item)));
    }
    id
}

fn pirate_player(world: &World, player: &NpcPlayer) -> pirate::PilotView {
    let ship = world
        .entity(player.ship_id)
        .and_then(as_ship)
        .filter(|_| player.in_sector)
        .map_or_else(
            || ShipView {
                id: player.ship_id,
                observer_id: player.observer_id,
                dead: player.ship_dead,
                ..ShipView::default()
            },
            |ship| {
                pirate_ship(
                    ship,
                    &world.catalog,
                    world.player(player.observer_id).is_some(),
                )
            },
        );
    pirate::PilotView {
        identity: PilotId::Account(player.account.clone()),
        display_name: player.display_name.clone(),
        observer_id: player.observer_id,
        connected: player.connected,
        encounter_after: player.encounter_after,
        ship,
    }
}

pub(crate) fn attack_weapon(ship: &Ship) -> AttackWeapon {
    let mut weapon = AttackWeapon::None;
    for module in intact_modules(ship) {
        let spec = &module.spec;
        if spec.behavior == "beam" && spec.reach > 0.0 {
            return AttackWeapon::Beam { range: spec.reach };
        }
        if matches!(weapon, AttackWeapon::None)
            && spec.behavior == "weapon"
            && spec.projectile.speed > 0.0
            && spec.ammo.is_none_or(|ammo| {
                ship.craft.cargo_contents.iter().any(|entry| {
                    matches!(entry, CargoObject::Item(item) if item.object.resource == Some(ammo)
                        && item.rounds.is_some_and(|rounds| rounds > 0))
                })
            })
        {
            weapon = AttackWeapon::Projectile {
                speed: spec.projectile.speed,
                cannon: matches!(
                    module.definition_id.as_str(),
                    "autogun" | "autogunTurret" | "cannonSm"
                ),
            };
        }
    }
    weapon
}

fn intact_modules(ship: &Ship) -> impl Iterator<Item = &InstalledModule> {
    ship.craft.mounts.iter().filter_map(|mount| {
        let hull = &ship.craft.hulls[mount.hull];
        let module = mount.module.as_ref()?;
        (hull.present && hull.health >= 1.0 && mount.health >= 1.0 && !module.parts.is_empty())
            .then_some(module)
    })
}

fn pirate_ship(ship: &Ship, catalog: &Catalog, resident: bool) -> ShipView {
    let object = &ship.craft.object;
    let radius = physical_bounds(ship, false, catalog.simulation.linear_slop).0;
    let motion = ShipMotion::from_ship(ship, catalog, radius);
    let mut has_hatch = false;
    let mut has_weapon = false;
    for module in intact_modules(ship) {
        let spec = &module.spec;
        has_hatch |= spec.behavior == "cargoHatch";
        has_weapon |= matches!(spec.behavior.as_str(), "weapon" | "beam");
    }
    ShipView {
        id: object.id,
        name: object.name.clone(),
        observer_id: object.player_number.unwrap_or_default(),
        motion,
        dead: object.dead,
        resident,
        docked: ship.craft.docked_to.is_some(),
        launching: ship.craft.launching > 0.0,
        in_transit: ship.craft.transit_time != 0.0,
        stranded: ship.stranded(),
        has_hatch,
        has_weapon,
        weapon: attack_weapon(ship),
        releasing_cargo: ship.releasing_cargo(),
        mined_cargo_value: ship.mined_cargo_value(),
        cargo_space: ship.cargo_space,
        cargo: ship
            .craft
            .cargo_contents
            .iter()
            .map(|entry| match entry {
                CargoObject::Item(item) => pirate::Cargo {
                    id: item.object.id,
                    item: true,
                    rounds: item.rounds.is_some(),
                    price: item.object.price,
                },
                CargoObject::Module(module) => pirate::Cargo {
                    id: module.id,
                    item: false,
                    rounds: false,
                    price: module.spec.price,
                },
            })
            .collect(),
    }
}

pub(crate) struct AttackContextOptions {
    pub ship_id: i64,
    pub target_id: i64,
    pub pass_distance: f64,
}

pub(crate) fn attack_context<'a>(
    running: &RunningWorld,
    snapshot: &'a mut ObstacleSnapshot,
    options: AttackContextOptions,
) -> FlightContext<'a> {
    flight_context(
        running,
        snapshot,
        options.ship_id,
        &Movement {
            target_id: options.target_id,
            pass_distance: options.pass_distance,
            ..Movement::default()
        },
    )
}

pub(crate) fn flight_context<'a>(
    running: &RunningWorld,
    snapshot: &'a mut ObstacleSnapshot,
    id: i64,
    movement: &Movement,
) -> FlightContext<'a> {
    let world = &running.world;
    let catalog = &world.catalog;
    let rules = &catalog.simulation;
    let mut context = FlightContext {
        ship: ShipMotion::default(),
        rules: catalog.npc_movement,
        tick: world.tick,
        simulation_step: rules.simulation_step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    let Some(ship) = world.entity(id).and_then(as_ship) else {
        return context;
    };
    let slop = rules.linear_slop;
    let radius = physical_bounds(ship, false, slop).0;
    context.ship = ShipMotion::from_ship(ship, catalog, radius);
    context.launching = ship.craft.launching > 0.0;
    if movement.controls.is_some() || context.launching && !movement.waiting {
        return context;
    }
    context.target = world.entity(movement.target_id).map(|target| {
        let object = target.model.object();
        let is_ship = as_ship(target).is_some();
        FlightTarget {
            entity_id: object.id,
            position: object.position,
            velocity: object.velocity,
            radius: if is_ship {
                physical_bounds(target, false, slop).0.max(1.0)
            } else {
                object.radius
            },
            is_ship,
        }
    });
    let ignore_id = if !movement.waiting
        && context.target.is_some_and(|target| target.is_ship)
        && (movement.pass_distance > 0.0 || movement.follow_distance > 0.0)
    {
        movement.target_id
    } else {
        movement.ignore_id
    };
    context.obstacles = snapshot.capture(
        CaptureOptions {
            ship_id: id,
            ignore_id: if movement.drilling { 0 } else { ignore_id },
            target_id: movement.target_id,
            can_collect: !movement.drilling && ship.craft.cargo_contents.len() < ship.cargo_space,
            collecting: movement.collect,
            following: movement.follow_distance > 0.0,
            tick: world.tick,
            entity_count: world.entities.len(),
            simulation_step: rules.simulation_step,
            decision_interval: catalog.npc_movement.decision_interval,
            minimum_speed_squared: rules.motion.minimum_speed_squared,
            linear_slop: slop,
        },
        world.entities(),
        |entity| {
            if let EntityKind::Asteroid(asteroid) = &entity.model {
                Some((&asteroid.outline().points, asteroid.geometry_revision()))
            } else {
                None
            }
        },
    );
    context
}

/// Choose a gentle feed when the real cutter is slipping off the mining face.
fn find_drill_feed(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    let Some(craft) = running.world.entity(id).and_then(as_ship) else {
        return controls;
    };
    if ship.position.distance_squared(movement.position) > (ship.model_radius * 1.7).powi(2)
        || (ship.velocity - movement.velocity).length_squared() > 20.0_f64.powi(2)
        || !craft.craft.module_active("hornDrill")
    {
        return controls;
    }
    let Some(forecast) = contact_forecast(running, ship, id, movement.ignore_id, false, &[]) else {
        return controls;
    };
    let horizon = context.rules.decision_interval * 3.0;
    let adequate = (horizon * 0.55 / context.simulation_step).ceil() as u32;
    let mut hits = forecast.drill_contact_ticks(controls, horizon).unwrap_or(0);
    if hits >= adequate {
        return controls;
    }
    let mut chosen = controls;
    let held = (craft.forward, craft.turn);
    if held != controls
        && intact_modules(craft).any(|module| {
            module.spec.behavior == "hornDrill" && module.parts.iter().any(|part| part.biting)
        })
        && let Some(contact) = forecast.drill_contact_ticks(held, horizon)
        && contact > hits + 2
    {
        if contact >= adequate {
            return held;
        }
        (chosen, hits) = (held, contact);
    }
    let current = ship.spin / ship.maximum_turn_rate.max(0.01);
    for (thrust, turn) in [
        (controls.0, controls.1 - 0.16),
        (controls.0, controls.1 + 0.16),
        (0.08, controls.1),
        (0.08, controls.1 - 0.18),
        (0.08, controls.1 + 0.18),
        (0.16, controls.1),
    ] {
        let next = (
            thrust,
            turn.clamp(current - 0.3, current + 0.3).clamp(-1.0, 1.0),
        );
        if let Some(contact) = forecast.drill_contact_ticks(next, horizon)
            && contact > hits + 2
        {
            chosen = next;
            hits = contact;
            if hits >= adequate {
                break;
            }
        }
    }
    chosen
}

fn guard_mining_pickup(
    running: &RunningWorld,
    id: i64,
    ship: ShipMotion,
    pickup: Option<i64>,
    allow_adjustment: bool,
    controls: (f64, f64),
) -> (f64, f64) {
    let Some(target) = nearby_mining_pickup(running, ship, pickup) else {
        return controls;
    };
    let Some(craft) = running.world.entity(id).and_then(as_ship) else {
        return controls;
    };
    let Some(mut forecast) = contact_forecast(running, ship, id, target, false, &[]) else {
        return controls;
    };
    forecast.predict_hatch_closing(craft);
    forecast.protect_loose_ore(pickup, allow_adjustment);
    add_mining_pickup_neighbors(running, &mut forecast);
    forecast.guard_clearance_controls(controls)
}

fn nearby_mining_pickup(
    running: &RunningWorld,
    ship: ShipMotion,
    pickup: Option<i64>,
) -> Option<i64> {
    running
        .world
        .entities()
        .filter_map(|entity| match &entity.model {
            EntityKind::Item(item) if item.object.mined || pickup == Some(item.object.id) => {
                Some(&item.object)
            }
            _ => None,
        })
        .filter_map(|item| {
            let relative_speed = (ship.velocity - item.velocity).length().min(110.0);
            let reach = item.radius + ship.radius + relative_speed * 1.3 + ship.acceleration * 0.08;
            let distance = ship.position.distance_squared(item.position);
            (!item.dead && !item.buried && distance < reach.powi(2)).then_some((distance, item.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

/// When broad clearance checks leave the miner stationary, try a short
/// physically checked move toward the escape route.
fn verify_stalled_miner_move(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    waypoint: Option<Vector>,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    let waypoint =
        waypoint.filter(|point| point.distance_squared(ship.position) > 10.0_f64.powi(2));
    let destination = waypoint.unwrap_or(movement.position);
    let course = destination - ship.position;
    // A stage beyond the current bend can need the same checked pivot as
    // an escape. Nearby cutting poses still use the staging controls.
    let detour_to_cut = movement.staged_cut
        && ship.position.distance_squared(movement.position) > (ship.model_radius * 4.0).powi(2)
        && waypoint.is_some_and(|point| {
            point.distance_squared(movement.position) > ship.model_radius.powi(2)
        });
    let can_pivot = movement.escape_terrain || detour_to_cut;
    let angle = super::steering::heading_error(course.y.atan2(course.x) - ship.rotation);
    if context.launching
        || controls.0 > 0.045
        || ship.velocity.length_squared() > 32.0_f64.powi(2)
        || course.length_squared()
            < if movement.staged_cut || waypoint.is_some() {
                10.0_f64.powi(2)
            } else {
                ship.radius.powi(2)
            }
        || !can_pivot && angle.abs() > 0.85
    {
        return controls;
    }
    let world = &running.world;
    let nearby = context
        .obstacles
        .iter()
        .filter(|object| object.distance(ship.position) < ship.radius * 3.8)
        .filter(|object| {
            object.asteroid || world.entity(object.entity_id).and_then(as_ship).is_some()
        })
        .min_by(|a, b| {
            // Include the pursuing craft as the target if it is nearby.
            // The forecast already includes the neighboring asteroids.
            a.asteroid.cmp(&b.asteroid).then_with(|| {
                a.distance(ship.position)
                    .total_cmp(&b.distance(ship.position))
            })
        });
    let target = if movement.drilling {
        (movement.ignore_id != 0).then_some(movement.ignore_id)
    } else {
        None
    };
    let target = target.or_else(|| nearby.map(|obstacle| obstacle.entity_id));
    let Some(mut forecast) =
        target.and_then(|target| contact_forecast(running, ship, id, target, false, &[]))
    else {
        return controls;
    };
    if let Some(pickup) = movement.protected_pickup
        && nearby_mining_pickup(running, ship, Some(pickup)).is_some()
        && let Some(craft) = world.entity(id).and_then(as_ship)
        && let Some(item) = world.entity(pickup).map(|entity| entity.model.object())
        && let Some(prepared) = running.prepared_collision_body(pickup)
    {
        forecast.predict_hatch_closing(craft);
        forecast.track_ore_near_cut(
            ForecastSource {
                object: item,
                kind: ForecastKind::GameObject,
                prepared: Some(prepared),
            },
            Some(pickup),
        );
        add_mining_pickup_neighbors(running, &mut forecast);
    }
    let desired = super::steering::turn_command(angle, ship.maximum_turn_rate, 1.8);
    let direction = course.normalized();
    let horizon = 1.35;
    let progress = |prediction: &super::contact_forecast::ContactPrediction| {
        course.length() - prediction.ship.position.distance(destination)
            + direction.dot(prediction.ship.velocity) * 0.3
    };
    let baseline = forecast
        .coast_motion(controls, horizon)
        .as_ref()
        .map_or(0.0, progress);
    let thrust = if movement.staged_cut {
        [0.08, 0.16, 0.25]
    } else {
        [0.12, 0.23, 0.36]
    };
    let feed = [controls.1, desired, desired - 0.18, desired + 0.18]
        .into_iter()
        .filter(|_| angle.abs() <= 0.85)
        .flat_map(|turn| thrust.map(|thrust| (thrust, turn.clamp(-1.0, 1.0))))
        .filter_map(|input| {
            let path = forecast.coast_motion(input, horizon)?;
            let gain = progress(&path) - input.1.abs() * 1.5;
            (path.safe && gain > baseline + 3.0).then_some((gain, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, input)) = feed {
        return input;
    }
    if !can_pivot || angle.abs() < 0.25 || ship.maximum_turn_rate <= 0.0 {
        return controls;
    }
    // A stalled ship can have clearance to rotate the long way onto a
    // waypoint. Test both turns, including the forward leg after the turn.
    let interval = context.rules.decision_interval.max(context.simulation_step);
    let spin = ship.spin / ship.maximum_turn_rate;
    [angle, angle - angle.signum() * std::f64::consts::TAU]
        .into_iter()
        .flat_map(|turn| {
            let duration = turn.abs() / (ship.maximum_turn_rate * 0.8);
            [-0.10, 0.14].map(move |change| {
                let delay = ((duration + change) / interval).round().max(1.0) * interval;
                (turn.signum() * 0.8, delay)
            })
        })
        .filter(|(_, delay)| *delay <= 1.8)
        .filter_map(|(turn, delay)| {
            let input = (0.0, turn);
            let plan = HeldControls {
                initial: input,
                after: Some((delay, (0.16, 0.0))),
            };
            let path = forecast.held_motion(plan, delay + 0.75)?;
            let gain = progress(&path) - delay * 4.0 - (spin - turn).abs() * 2.0;
            (path.safe && gain > baseline + 2.0).then_some((gain, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(controls, |(_, input)| input)
}

const PROJECTILE_EVASION_TIME: f64 = 1.2;

fn incoming_projectiles(
    world: &World,
    position: Vector,
    velocity: Vector,
    radius: f64,
    owner: Option<i64>,
) -> impl Iterator<Item = (f64, &Projectile)> {
    world.entities().filter_map(move |entity| {
        let EntityKind::Projectile(shot) = &entity.model else {
            return None;
        };
        let object = &shot.object;
        if object.dead || owner.is_some() && owner == object.player_number {
            return None;
        }
        let offset = object.position - position;
        if offset.length_squared() > SIGHT_RANGE.powi(2) {
            return None;
        }
        let relative = object.velocity - velocity;
        let time = -offset.dot(relative) / relative.length_squared().max(1.0);
        ((0.0..=PROJECTILE_EVASION_TIME).contains(&time)
            && offset.add_scaled(relative, time).length_squared()
                < (radius + object.radius + 65.0).powi(2))
        .then_some((time, shot.as_ref()))
    })
}

fn evade_mining_projectiles(
    running: &RunningWorld,
    id: i64,
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let world = &running.world;
    let ship = context.ship;
    let Some(craft) = world.entity(id).and_then(as_ship) else {
        return controls;
    };
    let horizon = PROJECTILE_EVASION_TIME;
    let held = pilot.projectile_dodge.take();
    let follow_through = held.and_then(|dodge| {
        let elapsed = (context.tick - dodge.starts_at) as f64 * context.simulation_step;
        let pulse = dodge.controls.after?.0;
        let until = (dodge.expires_at - dodge.starts_at) as f64 * context.simulation_step
            + context.rules.decision_interval * 3.0;
        let pursuer = world.entity(movement.hostile_pursuer?).and_then(as_ship)?;
        let object = &pursuer.craft.object;
        (elapsed >= pulse
            && elapsed < until - context.simulation_step
            && movement.controls.is_none()
            && ship.position.distance_squared(movement.position)
                > (ship.model_radius * 14.0).powi(2)
            && !object.dead
            && pursuer.craft.docked_to.is_none()
            && pursuer.npc_state == "Fighting"
            && object.position.distance_squared(ship.position)
                <= world.catalog.pirate_spec.firing_distance.powi(2)
            && clear_sight(object.position, ship.position, id, world.entities()))
        .then_some((dodge, until - elapsed))
    });
    let mut threats: SmallVec<[_; MAX_PROJECTILE_FORECASTS]> = incoming_projectiles(
        world,
        ship.position,
        ship.velocity,
        ship.radius,
        craft.craft.object.player_number,
    )
    .collect();
    if threats.is_empty() && follow_through.is_none() {
        return controls;
    }
    let has_threats = !threats.is_empty();
    #[cfg(feature = "benchmark-fixtures")]
    if has_threats {
        pilot.projectile_forecast = Some(super::flight::ProjectileForecast {
            tracked: threats.len().min(MAX_PROJECTILE_FORECASTS),
            ..Default::default()
        });
    }
    threats.sort_unstable_by(|(a, shot_a), (b, shot_b)| {
        a.total_cmp(b)
            .then_with(|| shot_a.object.id.cmp(&shot_b.object.id))
    });
    let remaining = threats
        .iter()
        .take(MAX_PROJECTILE_FORECASTS)
        .next_back()
        .map_or(horizon, |(time, _)| (time + 0.12).min(horizon));
    let anchor = context
        .obstacles
        .iter()
        .filter(|object| {
            object.asteroid
                || object.station
                || world.entity(object.entity_id).and_then(as_ship).is_some()
        })
        .filter(|object| running.prepared_collision_body(object.entity_id).is_some())
        .min_by(|a, b| {
            a.distance(ship.position)
                .total_cmp(&b.distance(ship.position))
        })
        .map(|object| object.entity_id)
        .or_else(|| {
            // Docking can provide already verified controls without filling
            // the pilot's obstacle list. The station still has a collider.
            world
                .entities()
                .filter_map(as_station)
                .map(|station| &station.craft.object)
                .filter(|object| running.prepared_collision_body(object.id).is_some())
                .min_by(|a, b| {
                    a.position
                        .distance_squared(ship.position)
                        .total_cmp(&b.position.distance_squared(ship.position))
                })
                .map(|object| object.id)
        });
    let Some(mut forecast) = anchor.and_then(|target| {
        let docking =
            movement.controls.is_some() && world.entity(target).and_then(as_station).is_some();
        contact_forecast(running, ship, id, target, docking, &[])
    }) else {
        return controls;
    };
    forecast.avoid_projectiles(threats.into_iter().map(|(_, shot)| shot));
    let hold = |initial| HeldControls {
        initial,
        after: None,
    };
    let Some(baseline) = forecast.held_motion(hold(controls), horizon) else {
        return controls;
    };
    #[cfg(feature = "benchmark-fixtures")]
    if let Some(sample) = &mut pilot.projectile_forecast {
        sample.projected = true;
        sample.danger = baseline.projectile_hit;
    }
    if let Some(dodge) = held.filter(|dodge| has_threats && context.tick < dodge.expires_at) {
        let elapsed = (context.tick - dodge.starts_at) as f64 * context.simulation_step;
        let plan = dodge.controls.remaining(elapsed);
        // A different turn can put the hull back in front of the same
        // volley. Keep the checked maneuver while it still clears the shots.
        if forecast
            .held_motion(plan, horizon)
            .is_some_and(|path| path.safe)
        {
            pilot.projectile_dodge = Some(dodge);
            return plan.initial;
        }
    }
    if let Some((dodge, seconds)) = follow_through {
        // Avoid undoing the lateral departure as the pirate lines up its
        // next shot. Keep advancing while the checked lane stays clear.
        let plan = HeldControls {
            initial: (controls.0.max(0.7), 0.0),
            after: Some((seconds, controls)),
        };
        if forecast.held_motion(plan, horizon).is_some_and(|path| {
            path.safe
                && path.ship.position.distance(movement.position)
                    <= baseline.ship.position.distance(movement.position) + ship.model_radius
        }) {
            pilot.projectile_dodge = Some(dodge);
            return plan.initial;
        }
    }
    if !baseline.projectile_hit {
        return controls;
    }
    let initial_gap = ship.position.distance(movement.position);
    let interval = context.rules.decision_interval;
    // A turn while coasting may leave the hull on the shot's path. Give
    // the same collision forecast powered options even at zero throttle.
    let thrusts = [0.0, controls.0 * 0.6, controls.0, 0.35, 0.7, 1.0];
    #[cfg(feature = "benchmark-fixtures")]
    let mut accepted = 0;
    let choice = [-1.0, -0.7, -0.36, 0.0, 0.36, 0.7, 1.0]
        .into_iter()
        .flat_map(|turn| {
            thrusts
                .into_iter()
                .enumerate()
                .filter(|(index, thrust)| {
                    (*index < 3 || controls.0 < 0.35) && !thrusts[..*index].contains(thrust)
                })
                .map(move |(_, thrust)| (thrust, (controls.1 + turn).clamp(-1.0, 1.0)))
        })
        .flat_map(|input| [interval * 2.0, interval * 3.0].map(|delay| (input, delay)))
        .filter_map(|(input, delay)| {
            let plan = HeldControls {
                initial: input,
                after: Some((delay, controls)),
            };
            let path = forecast.held_motion(plan, horizon)?;
            let gain = initial_gap
                - path.ship.position.distance(movement.position)
                - (input.1 - controls.1).abs() * 18.0;
            #[cfg(feature = "benchmark-fixtures")]
            {
                accepted += usize::from(path.safe);
            }
            path.safe.then_some((gain, plan))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    #[cfg(feature = "benchmark-fixtures")]
    if let Some(sample) = &mut pilot.projectile_forecast {
        sample.clear_inputs = accepted;
    }
    if let Some((_, plan)) = choice {
        pilot.projectile_dodge = Some(ProjectileDodge {
            controls: plan,
            starts_at: context.tick,
            expires_at: context.tick + (remaining / context.simulation_step).ceil() as u64,
        });
        return plan.initial;
    }
    controls
}

fn protect_miner_hull(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    controls: (f64, f64),
) -> (f64, f64) {
    use super::perception::closest_point_on_segment;

    let motion = context.ship;
    let horizon = 1.4;
    let forward = super::flight::direction_of(motion.rotation);
    let ahead = motion.position
        + motion.velocity * horizon
        + forward * (motion.acceleration * controls.0 * context.rules.decision_interval * horizon);
    let nearby = context
        .obstacles
        .iter()
        .filter(|obstacle| {
            let craft = running
                .world
                .entity(obstacle.entity_id)
                .is_some_and(|entity| {
                    as_ship(entity).is_some_and(|ship| {
                        !ship.craft.object.dead && ship.craft.docked_to.is_none()
                    })
                });
            (obstacle.asteroid || obstacle.station || craft)
                && closest_point_on_segment(
                    obstacle.position,
                    motion.position,
                    ahead - obstacle.velocity * horizon,
                )
                .distance_squared(obstacle.position)
                    <= (obstacle.radius + motion.radius + 10.0).powi(2)
        })
        .min_by(|a, b| {
            a.distance(motion.position)
                .total_cmp(&b.distance(motion.position))
        });
    let Some(forecast) = nearby
        .and_then(|obstacle| contact_forecast(running, motion, id, obstacle.entity_id, false, &[]))
    else {
        return controls;
    };
    let Some(mut least_damage) = forecast
        .coast_motion(controls, horizon)
        .filter(|path| !path.safe)
    else {
        return controls;
    };
    let mut best = controls;
    for input in [
        (controls.0 * 0.5, controls.1),
        (0.0, controls.1),
        (controls.0 * 0.5, controls.1 * 0.4),
        (0.0, controls.1 * 0.4),
        (0.0, 0.0),
        (0.0, (controls.1 + 0.55).clamp(-1.0, 1.0)),
        (0.0, (controls.1 - 0.55).clamp(-1.0, 1.0)),
        (0.3, (controls.1 + 0.55).clamp(-1.0, 1.0)),
        (0.3, (controls.1 - 0.55).clamp(-1.0, 1.0)),
    ] {
        let Some(path) = forecast.coast_motion(input, horizon) else {
            continue;
        };
        if path.safe {
            return input;
        }
        if path.collision_damage < least_damage.collision_damage
            || path.collision_damage == least_damage.collision_damage
                && path.seconds > least_damage.seconds + context.rules.decision_interval * 0.5
        {
            (best, least_damage) = (input, path);
        }
    }
    best
}

fn collection_hatch_open(pilot: &Pilot, ship: ShipMotion, movement: &Movement) -> bool {
    if !movement.collect {
        return false;
    }
    if !pilot.careful() {
        return collection_hatch(ship, ship.model_radius, movement.position);
    }
    let offset = movement.position - ship.position;
    let closing = (ship.velocity - movement.velocity)
        .dot(offset.normalized())
        .max(0.0);
    !movement.guard_collection_departure
        && offset.length_squared() <= (ship.radius * 3.8 + closing * 0.35).powi(2)
}

fn collection_centers(running: &RunningWorld, id: i64) -> SmallVec<[Vector; 4]> {
    let Some(ship) = running.world.entity(id).and_then(as_ship) else {
        return SmallVec::new();
    };
    let object = &ship.craft.object;
    let (sin, cos) = (-object.rotation).sin_cos();
    let rotation = RotValue { sin, cos };
    let mut centers = SmallVec::new();
    ship.craft.with_hitboxes(|colliders| {
        for collider in colliders.iter().filter(|collider| collider.catches) {
            centers.push(rotation.rotate(collider.pose.position - object.position));
        }
    });
    centers
}

fn contact_forecast<'a>(
    running: &'a RunningWorld,
    motion: ShipMotion,
    ship: i64,
    target: i64,
    docking: bool,
    centers: &'a [Vector],
) -> Option<ContactForecast<'a>> {
    contact_forecast_with_terrain_reach(running, motion, ship, target, docking, centers, 0.0)
}

fn contact_forecast_with_terrain_reach<'a>(
    running: &'a RunningWorld,
    motion: ShipMotion,
    ship: i64,
    target: i64,
    docking: bool,
    centers: &'a [Vector],
    terrain_reach: f64,
) -> Option<ContactForecast<'a>> {
    let world = &running.world;
    let ship_entity = world.entity(ship)?;
    let ship_model = as_ship(ship_entity)?;
    let target_entity = world.entity(target)?;
    let object = target_entity.model.object();
    let source = |entity: &'a Entity| {
        let object = entity.model.object();
        let kind = match &entity.model {
            EntityKind::Ship(other)
                if object.id != ship
                    && other.craft.docked_to.is_none()
                    && other.craft.transit_time == 0.0 =>
            {
                ForecastKind::PoweredShip {
                    motion: ShipMotion::from_ship(other, &world.catalog, object.radius),
                    controls: (other.forward, other.turn),
                }
            }
            EntityKind::Ship(_) => ForecastKind::Ship,
            EntityKind::Station(station) => ForecastKind::Station {
                local_movement_radius: station.local_movement_radius,
            },
            EntityKind::Asteroid(rock) if rock.decaying() => ForecastKind::DecayingAsteroid,
            EntityKind::Asteroid(_) => ForecastKind::Asteroid,
            _ => ForecastKind::GameObject,
        };
        ForecastSource {
            object,
            kind,
            prepared: running.prepared_collision_body(object.id),
        }
    };
    let mut forecast = ContactForecast::with_terrain_reach(
        ForecastOptions {
            catalog: &world.catalog,
            ship_motion: motion,
            tick: world.tick,
            docking,
            can_dock: ship_model.craft.cockpit.is_some() && ship_model.craft.launching == 0.0,
            can_collect: object.item
                && ship_model.craft.object.player_number.is_some()
                && ship_model.craft.module_active("cargoHatch")
                && (object.message.is_some()
                    || ship_model.craft.cargo_contents.len() < ship_model.cargo_space),
            centers,
        },
        source(ship_entity),
        source(target_entity),
        world
            .entities()
            .filter(|entity| match &entity.model {
                EntityKind::Station(_) | EntityKind::Asteroid(_) => true,
                EntityKind::Ship(craft) => craft.craft.docked_to.is_none(),
                _ => false,
            })
            .map(source),
        terrain_reach,
    );
    forecast.prepare_drill(ship_model);
    Some(forecast)
}

fn add_mining_pickup_neighbors<'a>(running: &'a RunningWorld, forecast: &mut ContactForecast<'a>) {
    forecast.add_pickup_neighbors(running.world.entities().filter_map(|entity| {
        let EntityKind::Item(item) = &entity.model else {
            return None;
        };
        let object = &item.object;
        Some(ForecastSource {
            object,
            kind: ForecastKind::GameObject,
            prepared: running.prepared_collision_body(object.id),
        })
    }));
}

#[cfg(test)]
#[path = "world_host_tests.rs"]
mod tests;
