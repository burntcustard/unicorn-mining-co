//! Resolve sector entities and apply NPC commands to the running world.

use std::collections::HashMap;
use std::sync::Arc;

use crate::npc::roles::collector::Controller;
use crate::npc::roles::miner;
use crate::npc::roles::pirate::{self, ShipView};
use crate::npc::sector::{NpcMessage, NpcWorld};
use crate::npc::shared::perception::{
    ObstacleGeometryCache, ObstacleSnapshot, SIGHT_RANGE, can_see,
};
use crate::npc::shared::ship_status::as_ship;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::objects::ship::Ship;
use crate::protocol::{DockAction, Input, StationDescription};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::{Entity, EntityKind, Player, World};
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;

pub(in crate::npc) struct WorldAccessState {
    pub(super) blocked_exits: HashMap<i64, i64>,
    pub(in crate::npc) obstacles: HashMap<i64, ObstacleSnapshot>,
    pub(in crate::npc) obstacle_geometry: ObstacleGeometryCache,
    pub(in crate::npc) destroyed_pirates: HashMap<i64, ShipView>,
    pub(in crate::npc) other_npcs: Vec<i64>,
    pub(in crate::npc) positions: Vec<Vector>,
    pub(in crate::npc) messages: Vec<NpcMessage>,
    pub(super) sold_dispatches: Vec<(i64, Box<str>)>,
    pub(in crate::npc) dialog_random: SeededRandom,
    #[cfg(feature = "benchmark-fixtures")]
    pub(in crate::npc) benchmark_miner_positions: Vec<Vector>,
    pub(in crate::npc) benchmark: bool,
    pub(super) careful_docking: bool,
    pub(in crate::npc) launch_miners: bool,
    pub(in crate::npc) shared_planning: bool,
    pub(in crate::npc) miner_sight: super::miner_sight::MinerSight,
}

pub(in crate::npc) struct WorldAccess<'a, 'world> {
    pub(in crate::npc) world: NpcWorld<'world>,
    pub(in crate::npc) collectors: Option<&'a mut Vec<Controller>>,
    pub(in crate::npc) miners: Option<&'a mut Vec<miner::Controller>>,
    pub(in crate::npc) pirates: Option<&'a pirate::Manager>,
    pub(in crate::npc) state: &'a mut WorldAccessState,
}

impl WorldAccess<'_, '_> {
    pub(in crate::npc) fn tick(&self) -> u64 {
        self.world.running.world.tick
    }

    pub(in crate::npc) fn live(&self) -> &World {
        &self.world.running.world
    }

    pub(in crate::npc) fn entity(&self, id: i64) -> Option<&Entity> {
        self.live()
            .entity(id)
            .or_else(|| self.world.regions.sleeping(id))
    }

    pub(in crate::npc) fn miner_mut(&mut self, id: i64) -> Option<&mut miner::Controller> {
        self.miners
            .as_deref_mut()?
            .iter_mut()
            .find(|miner| miner.ship_id == id)
    }

    pub(in crate::npc) fn live_ship(&self, id: i64) -> Option<&Ship> {
        as_ship(self.live().entity(id)?)
    }

    pub(in crate::npc) fn speaker_name(&self, id: i64) -> Option<&str> {
        self.live()
            .entity(id)
            .map(|entity| entity.model.object().name.as_str())
            .or_else(|| {
                self.state
                    .destroyed_pirates
                    .get(&id)
                    .map(|ship| ship.name.as_str())
            })
    }

    pub(in crate::npc) fn live_ship_mut(&mut self, id: i64) -> Option<&mut Ship> {
        if let EntityKind::Ship(ship) = &mut self.world.running.world.entity_mut(id)?.model {
            Some(ship)
        } else {
            None
        }
    }

    pub(in crate::npc) fn station_id(&self, home: &StationDescription) -> i64 {
        self.world.regions.id_offset + i64::from(home.id)
    }

    pub(in crate::npc) fn launch_from_station(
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

    pub(in crate::npc) fn sync_spawn_regions(&mut self, include: Option<Vector>) {
        let world = &mut self.world.running.world;
        self.state.positions.clear();
        #[cfg(feature = "benchmark-fixtures")]
        self.state
            .positions
            .extend_from_slice(&self.state.benchmark_miner_positions);
        for player in self.world.players.iter().filter(|player| player.in_sector) {
            if let Some(ship) = world.entity(player.ship_id) {
                self.state.positions.push(ship.model.object().position);
            }
        }
        self.state.positions.extend(include);
        self.world.regions.sync(world, &self.state.positions);
    }

    pub(in crate::npc) fn spawn_ship(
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
        self.sync_spawn_regions(None);
        if docked_to.is_some() {
            self.world.running.world.request_launch(id);
        }
        Some((id, observer_id))
    }

    pub(in crate::npc) fn remove(&mut self, ship: i64, observer: i64) {
        let world = &mut self.world.running.world;
        world.remove_player(observer);
        // Hull destruction drops cargo into space and docking sells it.
        // Only items still in the hold disappear with a retiring pilot.
        if let Some(entity) = world.remove_entity(ship)
            && let Some(ship) = as_ship(&entity)
        {
            world.lost_dispatches.extend(ship.dispatches());
        }
        self.world.inputs.remove(&observer);
        self.state.obstacles.remove(&ship);
        self.state.destroyed_pirates.remove(&ship);
    }

    pub(in crate::npc) fn set_input(&mut self, observer: i64, input: Input) {
        let frame = self.world.inputs.entry(observer).or_default();
        frame.input = input;
        frame.changes.clear();
    }

    pub(in crate::npc) fn set_state(&mut self, id: i64, state: &'static str) {
        if let Some(ship) = self.live_ship_mut(id) {
            ship.npc_state = state;
        }
    }

    pub(in crate::npc) fn can_see(&self, id: i64, target: i64) -> bool {
        self.live_ship(id)
            .zip(self.live_ship(target))
            .is_some_and(|(ship, target)| can_see(ship, target, true, self.live().entities()))
    }

    pub(in crate::npc) fn select_dialog(&mut self, lines: &[String]) -> String {
        if lines.is_empty() {
            return String::new();
        }
        lines[(self.state.dialog_random.next_float() * lines.len() as f64) as usize].clone()
    }

    pub(in crate::npc) fn say(
        &mut self,
        id: i64,
        role: &'static str,
        lines: &[String],
        substitutions: &[(&str, &str)],
    ) {
        let Some(sender) = self.speaker_name(id).map(str::to_owned) else {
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

    pub(in crate::npc) fn sell_cargo(
        &mut self,
        ship: i64,
        credits: &mut f64,
        exclude: Option<i64>,
    ) {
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
                let dispatches = pilot
                    .dispatches()
                    .filter(|(id, _)| Some(*id) != exclude)
                    .collect::<Vec<_>>();
                if pilot.apply_dock_action(
                    &DockAction::Sell { object_ids: cargo },
                    credits,
                    station,
                    &catalog,
                    || ids.entity(),
                ) {
                    self.state.sold_dispatches.extend(dispatches);
                    world.ids = ids;
                    if let Some(dock) = dock {
                        world.mark_entity_changed(dock);
                    }
                }
            }
        }
        world.finish_entity_update(ship, Some(entity));
    }
}
impl<'a, 'world> WorldAccess<'a, 'world> {
    pub(in crate::npc) fn new(world: NpcWorld<'world>, state: &'a mut WorldAccessState) -> Self {
        Self {
            world,
            state,
            collectors: None,
            miners: None,
            pirates: None,
        }
    }
}

pub(super) fn remove_mining_equipment(ship: &mut Ship) {
    for index in 0..ship.craft.mounts.len() {
        if let Some(module) = &ship.craft.mounts[index].module
            && matches!(module.spec.behavior.as_str(), "hornDrill" | "searchLight")
        {
            ship.fit(index, None);
        }
    }
}

pub(in crate::npc) fn add_item(ship: &mut Ship, world: &mut World, definition: &str) -> i64 {
    let id = world.ids.entity();
    if let Some(item) = Item::new(id, definition, ObjectProperties::default(), &world.catalog) {
        ship.craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(item)));
    }
    id
}
