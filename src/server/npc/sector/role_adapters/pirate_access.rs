use std::sync::Arc;

use crate::npc::roles::miner;
use crate::npc::roles::pirate::{
    self, LootView, PilotId, PirateEnvironment, ShipView, SpawnRequest, SpawnedPirate,
};
use crate::npc::sector::NpcPlayer;
use crate::npc::sector::flight_context::AttackContextOptions;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::sector::world_access::add_ammunition;
use crate::npc::shared::combat_flight::AttackOptions;
use crate::npc::shared::combat_flight::attack_weapon;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::physical_bounds;
use crate::npc::shared::pilot::{FlightTarget, Movement, Pilot};
use crate::npc::shared::search_pattern::Search;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::objects::craft::CargoObject;
use crate::objects::ship::Ship;
use crate::protocol::{Input, StationDescription};
use crate::simulation::world::World;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

impl PirateEnvironment for WorldAccess<'_, '_> {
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
        self.queue_cargo_demand(id, victim, active);
    }

    fn announce_attack(&mut self, id: i64, victim: &PilotId, lines: &[String]) {
        self.warn_of_attack(id, victim, lines);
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
        ship,
    }
}

pub(in crate::npc) fn pirate_ship(ship: &Ship, catalog: &Catalog, resident: bool) -> ShipView {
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
