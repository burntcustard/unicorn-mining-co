use std::f64::consts::TAU;

use crate::npc::roles::miner;
use crate::npc::roles::pirate::{
    self, LootView, PilotId, PirateEnvironment, ShipView, SpawnRequest, SpawnedPirate,
};
use crate::npc::sector::NpcPlayer;
use crate::npc::sector::flight_context::AttackContextOptions;
use crate::npc::sector::world_access::{WorldAccess, add_item, remove_mining_equipment};
use crate::npc::shared::combat_flight::AttackOptions;
use crate::npc::shared::combat_flight::attack_weapon;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::{clear_sight, physical_bounds};
use crate::npc::shared::pilot::{FlightTarget, Movement, Pilot, direction_of};
use crate::npc::shared::search_pattern::Search;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::objects::craft::CargoObject;
use crate::objects::ship::Ship;
use crate::protocol::{Input, StationDescription};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::World;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

pub(in crate::npc::sector) fn open_space(world: &World, point: Vector, radius: f64) -> bool {
    let margin = radius + world.catalog.npc_movement.clearance_distance;
    world.entities().all(|entity| {
        let object = entity.model.object();
        point.distance_squared(object.position) >= (object.radius + margin).powi(2)
    })
}

// Spawn and patrol in open gaps between the field's actual, streamed rocks.
fn open_point(
    world: &mut World,
    field: Vector,
    radius: f64,
    from: Option<Vector>,
) -> Option<Vector> {
    let reach = world.catalog.pirate_spec.patrol_radius;
    (0..48).find_map(|_| {
        let angle = world.random.next_float() * TAU;
        let point = field.add_scaled(
            direction_of(angle),
            reach * world.random.next_float().sqrt(),
        );
        (from.is_none_or(|last| point.distance_squared(last) >= (reach * 0.5).powi(2))
            && open_space(world, point, radius))
        .then_some(point)
    })
}

// Cut across the approach within sight but outside firing range. Widen
// the search to either side when a rock blocks the direct route.
pub(in crate::npc::sector) fn intercept_point(
    world: &mut World,
    courier: Vector,
    waypoint: Vector,
    radius: f64,
) -> Option<Vector> {
    let route = waypoint - courier;
    let bearing = route.y.atan2(route.x);
    (0..32).find_map(|attempt| {
        let spread = if attempt < 8 { 0.18 } else { 1.3 };
        let angle = bearing + (2.0 * world.random.next_float() - 1.0) * spread;
        let position = courier.add_scaled(direction_of(angle), 1100.0);
        (open_space(world, position, radius) && clear_sight(position, courier, 0, world.entities()))
            .then_some(position)
    })
}

impl PirateEnvironment for WorldAccess<'_, '_> {
    fn tick(&self) -> u64 {
        self.tick()
    }

    fn launch_queued(&self, id: i64) -> bool {
        self.live().launch_queued(id)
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

    fn patrol_point(&mut self, field: Vector, ship: &ShipView) -> Option<Vector> {
        open_point(
            &mut self.world.running.world,
            field,
            ship.motion.model_radius,
            Some(ship.motion.position),
        )
    }

    fn nearest_station(&mut self, position: Vector) -> Option<StationDescription> {
        self.world.regions.nearest_station(position)
    }

    fn set_cooldown(&mut self, id: &PilotId, deadline: u64) {
        match id {
            PilotId::Account(account) => {
                let now = self.tick();
                if let Some(player) = self
                    .world
                    .players
                    .iter_mut()
                    .find(|p| &p.account == account)
                {
                    player.encounter_after = if self.state.benchmark {
                        deadline
                    } else {
                        let scale = 0.9 + self.world.running.world.random.next_float() * 0.2;
                        now + ((deadline - now) as f64 * scale).round() as u64
                    };
                }
            }
            PilotId::Miner(id) => {
                if let Some(miner) = self.miner_mut(*id) {
                    miner.state.encounter_after = deadline;
                }
            }
        }
    }

    fn spawn(&mut self, request: SpawnRequest<'_>) -> Option<SpawnedPirate> {
        let mut properties = ObjectProperties::default();
        let mut home_id = 0;
        let (definition, loadout, docked_to) = match request {
            SpawnRequest::Cargo {
                home,
                names,
                intercept,
            } => {
                if !home.definition_id.is_empty() {
                    home_id = self.station_id(home);
                }
                let definition = "courser";
                if let Some((courier, waypoint)) = intercept {
                    self.sync_spawn_regions(Some(courier));
                    let world = &mut self.world.running.world;
                    let radius = world.catalog.ship_specs.get(definition)?.radius;
                    properties.position = intercept_point(world, courier, waypoint, radius)?;
                    let facing = courier - properties.position;
                    properties.rotation = facing.y.atan2(facing.x);
                } else {
                    properties.position = home.position;
                }
                properties.name = Some(self.select_dialog(names));
                (definition, None, intercept.is_none().then_some(home_id))
            }
            SpawnRequest::Patrol(target) => {
                self.sync_spawn_regions(Some(target.field));
                let world = &mut self.world.running.world;
                let radius = world.catalog.ship_specs.get(&target.ship)?.radius;
                properties.position = open_point(world, target.field, radius, None)?;
                properties.rotation = world.random.next_float() * TAU;
                properties.name = Some(target.name.clone());
                (target.ship.as_str(), Some(target.loadout), None)
            }
        };
        let mut ammunition_id = None;
        let (ship_id, observer_id) =
            self.spawn_ship(definition, properties, docked_to, |ship, world| {
                ship.craft.object.hostile = true;
                if let Some(index) = loadout {
                    remove_mining_equipment(ship);
                    let modules = pirate::Bounty::equipment(definition, index, &world.catalog);
                    ship.fit_loadout(modules, &world.catalog, || world.ids.object())
                        .expect("validated bounty loadout");
                }
                // Keep the Courser's stock pack. Each autogun needs another pack.
                let mut packs = 0;
                for module in intact_modules(ship).filter(|m| m.spec.ammo.is_some()) {
                    packs = packs.max(1);
                    if matches!(module.definition_id.as_str(), "autogun" | "autogunTurret") {
                        packs += 1;
                    }
                }
                for _ in 0..packs {
                    ammunition_id = Some(add_item(ship, world, "autogunAmmo"));
                }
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
            pirate::Activity::Patrolling => "Patrolling",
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
        self.queue_cargo_demand(id, victim, active);
    }

    fn warn_of_attack(&mut self, id: i64, victim: &PilotId) {
        if let PilotId::Miner(ship) = victim
            && let Some(miner) = self.miner_mut(*ship)
        {
            miner.receive_attack_warning(id);
        }
    }

    fn release_cargo(&mut self, id: i64) -> bool {
        let Some(ship) = self.live_ship_mut(id) else {
            return false;
        };
        ship.cargo_release();
        ship.releasing_cargo()
    }

    fn sell_cargo(&mut self, id: i64, credits: &mut f64, exclude: Option<i64>) {
        self.sell_cargo(id, credits, exclude);
    }
    fn say(&mut self, id: i64, lines: &[String], replacements: &[(&str, &str)]) {
        self.say(id, "hostile", lines, replacements);
    }

    fn steer(&mut self, id: i64, pilot: &mut Pilot, movement: Movement) -> Input {
        if movement.collect {
            self.collect(id, pilot, movement, None)
        } else {
            WorkEnvironment::steer(self, id, pilot, movement, None)
        }
    }

    fn search(&mut self, id: i64, pilot: &mut Pilot, search: &mut Search) -> (f64, f64) {
        let context = self
            .state
            .flight_context(self.world.running, id, &Movement::default());
        pilot.steer(context, &search.movement(context))
    }

    fn attack(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        target: FlightTarget,
        options: AttackOptions,
    ) -> (f64, f64, bool) {
        let context = self.state.attack_context(
            self.world.running,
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

impl WorldAccess<'_, '_> {
    pub(in crate::npc) fn miner_pilot(
        &self,
        miner: &miner::Controller,
    ) -> Option<pirate::PilotView> {
        let ship = self.live_ship(miner.ship_id)?;
        Some(pirate::PilotView {
            identity: PilotId::Miner(miner.ship_id),
            display_name: ship.craft.object.name.clone(),
            observer_id: miner.observer_id,
            connected: true,
            encounter_after: miner.state.encounter_after,
            bounty: None,
            mission_raid: None,
            ship: pirate_ship(ship, &self.live().catalog, true),
        })
    }
}
pub(in crate::npc) fn pirate_player(world: &World, player: &NpcPlayer) -> pirate::PilotView {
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
        bounty: player.bounty.clone(),
        mission_raid: player.mission_raid,
        ship,
    }
}

pub(in crate::npc) fn pirate_ship(ship: &Ship, catalog: &Catalog, resident: bool) -> ShipView {
    let object = &ship.craft.object;
    let radius = physical_bounds(ship, false, catalog.simulation.linear_slop).0;
    let motion = ShipMotion::from_ship(ship, catalog, radius);
    let mut has_hatch = false;
    let mut has_weapon = false;
    let mut ready = false;
    for module in intact_modules(ship) {
        let spec = &module.spec;
        has_hatch |= spec.behavior == "cargoHatch";
        if matches!(spec.behavior.as_str(), "weapon" | "beam") {
            has_weapon = true;
            ready |= module.charge_cooldown <= 1e-9;
        }
    }
    ShipView {
        id: object.id,
        name: object.name.clone(),
        observer_id: object.player_number.unwrap_or_default(),
        motion,
        dead: object.dead,
        destroyed_by: ship.craft.destroyed_by,
        resident,
        docked: ship.craft.docked_to.is_some(),
        launching: ship.craft.launching > 0.0,
        in_transit: ship.craft.transit_time != 0.0,
        stranded: ship.stranded(),
        has_hatch,
        has_weapon,
        weapon_charging: has_weapon && !ready,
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
