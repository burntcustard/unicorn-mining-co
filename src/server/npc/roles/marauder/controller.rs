//! Marauder state, pursuit, search, and combat decisions.

use serde::{Deserialize, Serialize};

use crate::npc::shared::combat_flight::{AttackOptions, AttackWeapon, attack_weapon};
use crate::npc::shared::pilot::{FlightContext, Movement, Pilot};
use crate::npc::shared::search_pattern::Search;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;
use crate::utilities::{TickTimerOptions, next_tick};

#[derive(Clone, Copy, Debug)]
pub struct PlayerView<'a> {
    pub account: &'a str,
    pub observer_id: i64,
    pub ship_id: i64,
    pub connected: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MarauderSpawn<'a> {
    pub ship_spec: &'a str,
    pub name: &'static str,
    pub position: Vector,
    pub rotation: f64,
    pub weapon: &'static str,
    pub ammunition: &'static str,
    pub weapons: usize,
}

/// The host supplies one sector's live ships, player observers, and held input queue.
/// Spawning initializes a hostile ship with flight mode active.
pub trait MarauderEnvironment {
    fn tick(&self) -> u64;
    fn players(&self) -> impl Iterator<Item = PlayerView<'_>>;
    fn observer_exists(&self, id: i64) -> bool;
    fn ship(&self, id: i64) -> Option<&Ship>;
    fn other_npc_ships(&self) -> impl Iterator<Item = i64>;
    fn can_see(&self, ship: i64, target: i64) -> bool;
    fn flight_context(&mut self, ship: i64, target: Option<i64>) -> FlightContext<'_>;
    /// Return the new entity and observer IDs, after regional observer registration.
    fn spawn(&mut self, request: MarauderSpawn<'_>) -> Option<(i64, i64)>;
    fn remove(&mut self, ship: i64, observer: i64);
    fn set_state(&mut self, ship: i64, activity: Activity);
    fn set_input(&mut self, observer: i64, input: Input);
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Activity {
    #[default]
    Pursuing,
    Preparing,
    Fighting,
    Search,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pursuing => "Pursuing",
            Self::Preparing => "Preparing",
            Self::Fighting => "Fighting",
            Self::Search => "Search",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub destination: Vector,
    pub search: Search,
    pub visited: bool,
    pub target_id: Option<i64>,
    pub combat_at: u64,
    pub activity: Activity,
}

pub(super) struct Marauder {
    pub(super) state: State,
    pub(super) ship_id: i64,
    pub(super) observer_id: i64,
    pub(super) pilot: Pilot,
    pub(super) input: Input,
    pub(super) think_at: u64,
}

impl Marauder {
    pub(super) fn decision(
        &mut self,
        environment: &mut impl MarauderEnvironment,
        catalog: &Catalog,
        position: Vector,
    ) -> Input {
        let rules = &catalog.marauder_spec;
        let mut input = Input {
            flight_mode: true,
            ..Input::default()
        };
        let target_id = self.target(environment, position);
        let weapon = environment
            .ship(self.ship_id)
            .map_or(AttackWeapon::None, attack_weapon);
        let context = environment.flight_context(self.ship_id, target_id);
        let state = &mut self.state;
        let movement = if let Some(target) = context
            .target
            .filter(|target| Some(target.entity_id) == target_id)
        {
            if state.target_id != target_id {
                state.combat_at = 0;
            }
            state.target_id = target_id;
            state.search.origin = target.position;
            let distance = position.distance(target.position);
            if state.combat_at == 0 && distance <= rules.combat_distance {
                state.combat_at = next_tick(
                    timer(context.tick, rules.combat_delay, catalog),
                    || unreachable!(),
                );
            }
            if state.combat_at > context.tick {
                state.activity = Activity::Preparing;
                return input;
            }
            if state.combat_at != 0 {
                state.activity = Activity::Fighting;
                input.flight_mode = false;
                input.autogun_active = true;
                input.laser_active = true;
                input.plasma_active = true;
                input.target_id = target_id;
                let firing_distance = match weapon {
                    AttackWeapon::Beam { range } => rules.firing_distance.min(range),
                    AttackWeapon::Projectile { .. } => rules.firing_distance,
                    AttackWeapon::None => 0.0,
                };
                (input.thrust, input.turn, input.fire) = self.pilot.attack(
                    context,
                    target,
                    AttackOptions {
                        pass_distance: rules.pass_distance,
                        aim_tolerance: rules.aim_tolerance,
                        weapon,
                        aim_prediction_time: 1.0,
                        can_fire: distance < firing_distance,
                    },
                );
                return input;
            }
            state.activity = Activity::Pursuing;
            Movement {
                position: target.position,
                velocity: target.velocity,
                pass_distance: rules.pass_distance,
                target_id: target.entity_id,
                ..Movement::default()
            }
        } else {
            if state.target_id.take().is_some() {
                state.search.heading = context.ship.rotation;
                state.search.angle = 0.0;
            }
            state.combat_at = 0;
            if state.visited {
                state.activity = Activity::Search;
                state.search.movement(context)
            } else {
                state.activity = Activity::Pursuing;
                Movement {
                    position: state.destination,
                    ..Movement::default()
                }
            }
        };
        (input.thrust, input.turn) = self.pilot.steer(context, &movement);
        input
    }
}

pub(super) fn timer(tick: u64, interval: f64, catalog: &Catalog) -> TickTimerOptions {
    TickTimerOptions {
        tick,
        interval,
        interval_max: 0.0,
        step: catalog.simulation.simulation_step,
    }
}

pub(super) fn active_ship<'a>(
    environment: &'a impl MarauderEnvironment,
    player: PlayerView<'_>,
) -> Option<&'a Ship> {
    let ship = environment.ship(player.ship_id)?;
    (player.connected
        && environment.observer_exists(player.observer_id)
        && !ship.craft.object.dead
        && ship.craft.docked_to.is_none()
        && ship.craft.transit_time == 0.0)
        .then_some(ship)
}
