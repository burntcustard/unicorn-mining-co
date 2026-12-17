//! Mission transports and the guards or raiders flying alongside them.

use serde::{Deserialize, Serialize};

use super::role_adapters::pirate_access::{intercept_point, open_space};
use super::world_access::{WorldAccess, add_item, remove_mining_equipment};
use super::{NpcWorld, SectorNpcs};
use crate::game_session::GateAccess;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::pilot::{Pilot, direction_of};
use crate::objects::mission;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::World;
use crate::specs::missions::Difficulty;
use crate::utilities::vector::Vector;

mod flight;
mod loadout;
#[cfg(test)]
mod tests;

const SPACING: f64 = 200.0;

pub struct Spawn<'a> {
    pub owner: &'a str,
    pub difficulty: Difficulty,
    pub plan: &'a mission::Convoy,
    pub position: Vector,
    pub station: Option<i64>,
    pub destination: Vector,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Order {
    #[default]
    Wait,
    Fly(Vector),
    Gate(Vector),
    Dock {
        station: i64,
        position: Vector,
    },
    Loop(Vector),
}

#[derive(Default, Serialize, Deserialize)]
struct Wingman {
    id: i64,
    offset: f64,
    attacker: Option<i64>,
    #[serde(skip)]
    observer: i64,
    #[serde(skip)]
    pilot: Pilot,
    #[serde(skip)]
    input: Input,
}

// A contract has either friendly guards on a loop or hostile interceptors on
// a delivery route. Save the shared orders once with the transport. Observer
// numbers and cached controls are regenerated after load and sector transfer.
#[derive(Default, Serialize, Deserialize)]
pub struct Convoy {
    pub owner: String,
    pub ship_id: i64,
    pub position: Vector,
    pub combat: bool,
    ambush: bool,
    wing: Vec<Wingman>,
    attackers: Vec<i64>,
    last_seen: f64,
    regrouping: bool,
    #[serde(skip)]
    pub destroyed: bool,
    #[serde(skip)]
    pub destroyed_by: Option<i64>,
    #[serde(skip)]
    pub observer_id: i64,
    #[serde(skip)]
    pub gate_access: GateAccess,
    #[serde(skip)]
    pub order: Order,
    #[serde(skip)]
    last_order: Order,
    #[serde(skip, default = "Pilot::miner")]
    pilot: Pilot,
    #[serde(skip, default = "DockingGuide::miner")]
    docking: DockingGuide,
    #[serde(skip)]
    approach_since: Option<f64>,
    #[serde(skip)]
    input: Input,
    #[serde(skip)]
    think_after: f64,
    #[serde(skip)]
    warn_after: f64,
    #[serde(skip)]
    retire_at: Option<f64>,
}

impl SectorNpcs {
    pub fn convoys(&self) -> impl Iterator<Item = &Convoy> {
        self.convoys
            .iter()
            .filter(|group| group.retire_at.is_none())
    }

    pub fn convoy(&self, id: i64) -> Option<&Convoy> {
        self.convoys().find(|group| group.ship_id == id)
    }

    pub fn convoy_mut(&mut self, id: i64) -> Option<&mut Convoy> {
        self.convoys
            .iter_mut()
            .find(|group| group.ship_id == id && group.retire_at.is_none())
    }

    pub fn spawn_convoy(&mut self, world: NpcWorld<'_>, spawn: Spawn<'_>) -> Option<i64> {
        let mut access = WorldAccess::new(world, &mut self.access);
        let plan = spawn.plan;
        let course = spawn.destination - spawn.position;
        let rotation = course.y.atan2(course.x);
        let direction = direction_of(rotation);
        let offsets = (0..plan.guards).map(|index| {
            let distance = SPACING * (index / 2 + 1) as f64;
            if index.is_multiple_of(2) {
                distance
            } else {
                -distance
            }
        });
        let mut position = spawn.position;
        if spawn.station.is_none() {
            // Move the formation together if a rock or station blocks the chosen route point.
            access.sync_spawn_regions(Some(position));
            let world = access.live();
            let radius = world.catalog.ship_specs.get(&plan.ship)?.radius;
            position = (0..40).find_map(|i| {
                let point = spawn
                    .position
                    .add_scaled(direction_of(i as f64 * 2.4), i as f64 * 30.0);
                (open_space(world, point, radius)
                    && offsets
                        .clone()
                        .all(|offset| open_space(world, point.add_scaled(direction, offset), 40.0)))
                .then_some(point)
            })?;
        }
        let (ship_id, observer_id) = access.spawn_ship(
            &plan.ship,
            ObjectProperties {
                position,
                rotation,
                name: Some(plan.pilot.clone()),
                ..Default::default()
            },
            spawn.station,
            |ship, world| {
                loadout::transport(ship, world, plan, spawn.difficulty);
                ship.npc_state = "Transporting";
            },
        )?;
        let mut group = Convoy {
            owner: spawn.owner.to_owned(),
            ship_id,
            observer_id,
            position,
            ambush: plan.ambush,
            pilot: Pilot::miner(),
            docking: DockingGuide::miner(),
            ..Default::default()
        };
        for (index, offset) in offsets.enumerate() {
            let definition = match spawn.difficulty {
                Difficulty::Easy if access.world.running.world.random.next_float() < 0.5 => {
                    "courser"
                }
                Difficulty::Medium if index == 0 => "arrow",
                _ => "mustang",
            };
            let guard = access.spawn_ship(
                definition,
                ObjectProperties {
                    position: position.add_scaled(direction, offset),
                    rotation,
                    name: Some(format!("{}’s Guard", plan.pilot)),
                    ..Default::default()
                },
                None,
                |ship, world| {
                    loadout::guard(ship, world, definition, spawn.difficulty);
                    ship.npc_state = "Escorting";
                },
            );
            let Some((id, observer)) = guard else {
                group.clear_wing(&mut access);
                access.remove(ship_id, observer_id);
                return None;
            };
            group.wing.push(Wingman {
                id,
                observer,
                offset,
                ..Default::default()
            });
        }
        self.convoys.push(group);
        Some(ship_id)
    }

    pub fn raid_convoy(&mut self, world: NpcWorld<'_>, id: i64, count: usize) -> bool {
        let Some(group) = self.convoys.iter_mut().find(|group| group.ship_id == id) else {
            return false;
        };
        if group.ambush || group.destroyed || count == 0 || !group.wing.is_empty() {
            return false;
        }
        let waypoint = match group.order {
            Order::Fly(point)
            | Order::Gate(point)
            | Order::Dock {
                position: point, ..
            } => point,
            _ => return false,
        };
        let mut access = WorldAccess::new(world, &mut self.access);
        access.sync_spawn_regions(Some(group.position));
        let catalog = access.live().catalog.clone();
        let rules = &catalog.pirate_spec;
        let radius = catalog.ship_specs["courser"].radius;
        for _ in 0..count {
            let Some(position) = intercept_point(
                &mut access.world.running.world,
                group.position,
                waypoint,
                radius,
            ) else {
                group.clear_wing(&mut access);
                return false;
            };
            let facing = group.position - position;
            let name = access.select_dialog(&rules.names);
            let pirate = access.spawn_ship(
                "courser",
                ObjectProperties {
                    position,
                    rotation: facing.y.atan2(facing.x),
                    name: Some(name),
                    ..Default::default()
                },
                None,
                |ship, world| {
                    ship.craft.object.hostile = true;
                    ship.npc_state = "Fighting";
                    add_item(ship, world, "autogunAmmo");
                },
            );
            let Some((id, observer)) = pirate else {
                group.clear_wing(&mut access);
                return false;
            };
            group.wing.push(Wingman {
                id,
                observer,
                ..Default::default()
            });
        }
        group.combat = true;
        group.think_after = 0.0;
        group.last_seen = access.tick() as f64 * catalog.simulation.simulation_step;
        access.say(
            group.wing[0].id,
            "hostile",
            &catalog.pirate_dialog.attack,
            &[],
        );
        true
    }

    pub fn take_convoy(&mut self, world: NpcWorld<'_>, id: i64) -> Option<Convoy> {
        let index = self
            .convoys
            .iter()
            .position(|group| group.ship_id == id && group.retire_at.is_none())?;
        let mut group = self.convoys.swap_remove(index);
        let mut access = WorldAccess::new(world, &mut self.access);
        group.clear_wing(&mut access);
        access.state.obstacles.remove(&id);
        group.gate_access.cancel();
        group.combat = false;
        group.order = Order::Wait;
        group.think_after = 0.0;
        group.pilot = Pilot::miner();
        Some(group)
    }

    pub fn add_convoy(&mut self, group: Convoy) {
        self.convoys.push(group);
    }

    pub fn remove_convoy(&mut self, world: NpcWorld<'_>, id: i64) {
        let Some(index) = self
            .convoys
            .iter()
            .position(|group| group.ship_id == id && group.retire_at.is_none())
        else {
            return;
        };
        let group = &mut self.convoys[index];
        let mut access = WorldAccess::new(world, &mut self.access);
        access.remove(id, group.observer_id);
        if group.destroyed && group.ambush && !group.wing.is_empty() {
            group.retire_at = Some(
                access.tick() as f64 * access.live().catalog.simulation.simulation_step + 30.0,
            );
        } else {
            group.clear_wing(&mut access);
            self.convoys.swap_remove(index);
        }
    }
}

impl Convoy {
    pub(crate) fn wing_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.wing.iter().map(|member| member.id)
    }

    fn clear_wing(&mut self, access: &mut WorldAccess<'_, '_>) {
        for member in self.wing.drain(..) {
            access.remove(member.id, member.observer);
        }
    }

    pub(super) fn restore(&mut self, observer: i64, access: &mut WorldAccess<'_, '_>) {
        self.observer_id = observer;
        if let Some(ship) = access.live_ship_mut(self.ship_id) {
            remove_mining_equipment(ship);
        }
        self.wing.retain_mut(|member| {
            let Some(ship) = access.live_ship_mut(member.id) else {
                return false;
            };
            // On escort missions the wing contains attacking pirates.
            if self.ambush {
                remove_mining_equipment(ship);
            }
            member.observer = ship.craft.object.player_number.unwrap();
            ship.craft.object.hostile = !self.ambush || self.combat;
            true
        });
    }
}
