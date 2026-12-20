//! Pirate cargo demands, retaliation, search, and return flights.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::npc::roles::pirate::encounters::cooldown;
use crate::npc::shared::approach_pickup::pickup_hatch_in_range;
use crate::npc::shared::combat_flight::{AttackOptions, AttackWeapon};
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::{FlightTarget, Movement, Pilot, direction_of};
use crate::npc::shared::search_pattern::Search;
use crate::protocol::{Input, StationDescription};
use crate::specs::{Catalog, InitialModule};
use crate::utilities::vector::Vector;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Activity {
    #[default]
    Pursuing,
    Waiting,
    Fighting,
    Search,
    Collecting,
    Returning,
    Docked,
    Stranded,
    Patrolling,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct State {
    #[serde(default)]
    pub bounty: bool,
    #[serde(default)]
    pub patrol_until: f64,
    pub search: Search,
    pub destination: Vector,
    pub credits: f64,
    pub victim_ship_id: i64,
    pub victim_visible: bool,
    pub player_seen: bool,
    pub following: bool,
    pub home: StationDescription,
    pub home_id: i64,
    pub activity: Activity,
    pub spawned_at: f64,
    pub warned_at: f64,
    pub think_after: f64,
    pub search_started_at: f64,
    pub search_expired: bool,
    pub defeated: bool,
    pub attack_after: f64,
    pub taunt_after: f64,
    pub collect_after: f64,
    pub re_demand_after: f64,
    pub victim_releasing_cargo: bool,
    pub cargo_accepted: bool,
    pub countdown: i32,
    pub input: Input,
}

/// Existing saves identify a human pilot by account. An NPC keeps its ship ID
/// when observers are reassigned after a restart.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PilotId {
    Account(String),
    Miner(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bounty {
    pub name: String,
    pub ship: String,
    pub field: Vector,
    pub loadout: usize,
}

impl Bounty {
    /// Briefings and every subsequent dispatch use the same changes to the stock ship.
    pub(crate) fn equipment<'a>(
        ship: &str,
        loadout: usize,
        catalog: &'a Catalog,
    ) -> &'a [InitialModule] {
        catalog
            .pirate_spec
            .bounty_loadouts
            .get(ship)
            .and_then(|options| options.get(loadout).or_else(|| options.first()))
            .map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug)]
pub struct PilotView {
    pub identity: PilotId,
    pub display_name: String,
    pub observer_id: i64,
    pub connected: bool,
    pub encounter_after: u64,
    pub bounty: Option<Bounty>,
    pub mission_raid: Option<Vector>,
    pub ship: ShipView,
}

#[derive(Clone, Debug, Default)]
pub struct ShipView {
    pub id: i64,
    pub name: String,
    pub observer_id: i64,
    pub motion: ShipMotion,
    pub dead: bool,
    pub destroyed_by: Option<i64>,
    pub resident: bool,
    pub docked: bool,
    pub launching: bool,
    pub in_transit: bool,
    pub stranded: bool,
    pub has_hatch: bool,
    pub has_weapon: bool,
    pub weapon_charging: bool,
    pub weapon: AttackWeapon,
    pub releasing_cargo: bool,
    pub mined_cargo_value: f64,
    pub cargo_space: usize,
    pub cargo: Vec<Cargo>,
}

impl ShipView {
    pub(super) fn target(&self) -> FlightTarget {
        FlightTarget {
            entity_id: self.id,
            position: self.motion.position,
            velocity: self.motion.velocity,
            radius: self.motion.radius,
            is_ship: true,
        }
    }

    pub(super) fn available(&self) -> bool {
        self.resident && !self.dead && !self.docked && !self.in_transit
    }

    pub(super) fn holds(&self, id: i64) -> bool {
        self.cargo.iter().any(|item| item.id == id)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cargo {
    pub id: i64,
    pub item: bool,
    pub rounds: bool,
    pub price: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct LootView {
    pub position: Vector,
    pub velocity: Vector,
    pub dead: bool,
}

pub enum SpawnRequest<'a> {
    Cargo {
        home: &'a StationDescription,
        names: &'a [String],
        intercept: Option<(Vector, Vector)>,
    },
    Patrol(&'a Bounty),
}

pub struct SpawnedPirate {
    pub ship_id: i64,
    pub observer_id: i64,
    pub home_id: i64,
    pub ammunition_id: Option<i64>,
}

pub trait PirateEnvironment {
    fn tick(&self) -> u64;
    fn pilots(&self) -> impl Iterator<Item = PilotView>;
    fn pilot(&self, id: &PilotId) -> Option<PilotView>;
    fn all_player_identities(&self) -> impl Iterator<Item = (String, i64)>;
    fn observer_ship(&self, observer: i64) -> Option<ShipView>;
    fn ship(&self, id: i64) -> Option<ShipView>;
    fn launch_queued(&self, _id: i64) -> bool {
        false
    }
    fn loot(&self, id: i64) -> Option<LootView>;
    fn can_see(&self, ship: i64, target: i64) -> bool;
    fn patrol_point(&mut self, field: Vector, ship: &ShipView) -> Option<Vector>;
    fn nearest_station(&mut self, position: Vector) -> Option<StationDescription>;
    fn set_cooldown(&mut self, id: &PilotId, tick: u64);
    fn spawn(&mut self, request: SpawnRequest<'_>) -> Option<SpawnedPirate>;
    fn remove(&mut self, ship: i64, observer: i64);
    fn set_input(&mut self, observer: i64, input: Input);
    fn set_state(&mut self, ship: i64, activity: Activity);
    fn cargo_demand(&mut self, ship: i64, victim: &PilotId, active: bool);
    fn announce_cargo_demand(&mut self, ship: i64, victim: &PilotView, lines: &[String]) {
        self.say(ship, lines, &[("{player}", &victim.display_name)]);
        self.cargo_demand(ship, &victim.identity, true);
    }
    fn warn_of_attack(&mut self, _ship: i64, _victim: &PilotId) {}
    fn release_cargo(&mut self, ship: i64) -> bool;
    fn sell_cargo(&mut self, ship: i64, credits: &mut f64, exclude: Option<i64>);
    fn say(&mut self, ship: i64, lines: &[String], replacements: &[(&str, &str)]);
    fn steer(&mut self, ship: i64, pilot: &mut Pilot, movement: Movement) -> Input;
    fn search(&mut self, ship: i64, pilot: &mut Pilot, search: &mut Search) -> (f64, f64);
    fn attack(
        &mut self,
        ship: i64,
        pilot: &mut Pilot,
        target: FlightTarget,
        options: AttackOptions,
    ) -> (f64, f64, bool);
    fn return_movement(
        &mut self,
        ship: i64,
        home: &StationDescription,
        home_id: i64,
        guide: &mut DockingGuide,
    ) -> Movement;
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SavedPirate {
    pub ship_id: i64,
    pub state: State,
    pub victim: PilotId,
    pub aggressors: Vec<String>,
    pub aggressor_ships: Vec<i64>,
    pub loot: Vec<i64>,
    pub loot_target: Option<i64>,
    pub ammunition: Option<i64>,
}

pub(super) struct Pirate {
    pub(super) ship_id: i64,
    pub(super) observer_id: i64,
    pub(super) state: State,
    pub(super) victim: PilotId,
    pub(super) aggressors: HashSet<i64>,
    pub(super) loot: Vec<i64>,
    pub(super) loot_target: Option<i64>,
    pub(super) ammunition: Option<i64>,
    pub(super) pilot: Pilot,
    pub(super) docking: DockingGuide,
}

impl Pirate {
    pub(super) fn new(ship_id: i64, observer_id: i64, victim: PilotId) -> Self {
        Self {
            ship_id,
            observer_id,
            victim,
            state: State::default(),
            aggressors: HashSet::new(),
            loot: Vec::new(),
            loot_target: None,
            ammunition: None,
            pilot: Pilot::default(),
            docking: DockingGuide::default(),
        }
    }

    pub(super) fn collecting(&self) -> bool {
        self.state.activity == Activity::Collecting || self.state.collect_after > 0.0
    }

    pub(super) fn attacking(&self) -> bool {
        self.state.activity == Activity::Fighting
            || self.state.attack_after > 0.0
            || self.state.taunt_after > 0.0
    }

    pub(super) fn can_react(&self, environment: &impl PirateEnvironment) -> bool {
        !self.state.defeated
            && environment
                .ship(self.ship_id)
                .is_some_and(|ship| !ship.dead && !ship.docked)
    }

    fn begin_collection(&mut self, now: f64, catalog: &Catalog) {
        let state = &mut self.state;
        state.re_demand_after = 0.0;
        state.activity = Activity::Waiting;
        state.think_after = 0.0;
        state.countdown = -1;
        state.collect_after = now + catalog.pirate_spec.collect_delay;
        state.cargo_accepted = true;
        if self.aggressors.is_empty() {
            state.attack_after = 0.0;
            state.taunt_after = 0.0;
        }
    }

    pub(super) fn begin_attack(
        &mut self,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
        opponent: i64,
    ) {
        let dialog = &catalog.pirate_dialog;
        let target = environment
            .pilot(&self.victim)
            .filter(|pilot| pilot.observer_id == opponent);
        let lines = if self.collecting() {
            if target.is_some() {
                &dialog.broken_truce
            } else {
                &dialog.defend_loot
            }
        } else if target.is_some()
            && (self.state.bounty || self.state.activity == Activity::Pursuing)
        {
            &dialog.intercept
        } else {
            &dialog.attack
        };
        let state = &mut self.state;
        state.re_demand_after = 0.0;
        if state.activity != Activity::Stranded {
            state.activity = Activity::Waiting;
        }
        state.attack_after = now + catalog.pirate_spec.attack_delay;
        state.collect_after = 0.0;
        state.think_after = 0.0;
        state.countdown = -1;
        state.input.fire = false;
        environment.set_state(self.ship_id, state.activity);
        let name = target.as_ref().map_or("", |pilot| &pilot.display_name);
        environment.say(self.ship_id, lines, &[("{player}", name)]);
        environment.warn_of_attack(self.ship_id, &self.victim);
    }

    fn update_attack(&mut self, now: f64, catalog: &Catalog, environment: &impl PirateEnvironment) {
        self.aggressors.retain(|&observer| {
            environment
                .observer_ship(observer)
                .is_some_and(|ship| ship.resident && !ship.dead)
        });
        let state = &mut self.state;
        if self.aggressors.is_empty() && (state.attack_after > 0.0 || state.taunt_after > 0.0) {
            state.attack_after = 0.0;
            state.taunt_after = 0.0;
            if state.activity == Activity::Fighting
                || state.activity == Activity::Waiting && state.collect_after == 0.0
            {
                if state.cargo_accepted {
                    self.begin_collection(now, catalog);
                } else {
                    state.activity = Activity::Pursuing;
                    state.think_after = 0.0;
                }
            }
        }
        let state = &mut self.state;
        if state.activity == Activity::Waiting
            && state.attack_after > 0.0
            && now + 1e-9 >= state.attack_after
        {
            state.activity = Activity::Fighting;
            state.think_after = 0.0;
        }
    }

    fn update_warning(
        &mut self,
        now: f64,
        victim: &PilotView,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let (rules, dialog) = (&catalog.pirate_spec, &catalog.pirate_dialog);
        let state = &mut self.state;
        if state.collect_after > 0.0 || state.attack_after > 0.0 {
            return;
        }
        if state.re_demand_after > 0.0 {
            if now + 1e-9 < state.re_demand_after {
                return;
            }
            state.warned_at = state.re_demand_after + rules.re_demand_delay - rules.demand_delay;
            state.re_demand_after = 0.0;
            state.countdown = rules.countdown_from + 1;
            environment.announce_cargo_demand(self.ship_id, victim, &dialog.cargo_re_demand);
        }
        let elapsed = now - state.warned_at + 1e-9;
        let remaining =
            (rules.demand_delay + f64::from(rules.countdown_from) - elapsed).ceil() as i32;
        let end = rules.demand_delay + f64::from(rules.countdown_from - 1) + rules.countdown_pause;
        if remaining <= rules.countdown_from && remaining > 0 && remaining < state.countdown {
            state.countdown = remaining;
            environment.say(
                self.ship_id,
                &dialog.countdown,
                &[("{seconds}", &remaining.to_string())],
            );
        }
        if elapsed >= end && state.countdown > 0 {
            state.countdown = 0;
            environment.say(self.ship_id, &dialog.countdown_end, &[]);
        }
        if elapsed >= end + rules.countdown_pause && state.countdown == 0 {
            self.aggressors.insert(victim.observer_id);
            self.begin_attack(now, catalog, environment, victim.observer_id);
        }
    }

    fn call_off_docked(
        &mut self,
        docked: &[PilotView],
        environment: &mut impl PirateEnvironment,
        catalog: &Catalog,
    ) {
        for player in docked {
            let victim =
                player.identity == self.victim && player.ship.id == self.state.victim_ship_id;
            if !(self.aggressors.contains(&player.observer_id)
                || victim && self.state.activity <= Activity::Search && !self.state.cargo_accepted)
            {
                continue;
            }
            environment.say(
                self.ship_id,
                &catalog.pirate_dialog.escaped,
                &[("{player}", &player.display_name)],
            );
            self.aggressors.remove(&player.observer_id);
            self.state.think_after = 0.0;
            if victim {
                environment.cargo_demand(self.ship_id, &self.victim, false);
                // Keep the pilot for the encounter cooldown, but release the ship
                // even if another attacker keeps this pirate in combat.
                self.state.victim_ship_id = 0;
                self.state.victim_visible = false;
                self.loot.clear();
                self.state.collect_after = 0.0;
                self.state.re_demand_after = 0.0;
                self.state.cargo_accepted = false;
                if self.state.activity != Activity::Stranded && self.aggressors.is_empty() {
                    self.state.activity = Activity::Returning;
                }
            }
        }
    }

    fn observe(
        &mut self,
        ship: &ShipView,
        victim: &mut PilotView,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let returning = self.state.activity == Activity::Returning && self.state.search_expired;
        if self.state.activity > Activity::Search && !returning {
            return;
        }
        self.state.victim_visible = victim.ship.id == self.state.victim_ship_id
            && victim.connected
            && environment.can_see(ship.id, victim.ship.id);
        self.state.player_seen |= self.state.victim_visible;
        if self.state.collect_after > 0.0 || self.state.re_demand_after > 0.0 {
            return;
        }
        let enemy = self.enemy(ship, environment);
        let state = &mut self.state;
        if now + 1e-9 < state.attack_after {
            if let Some(enemy) = enemy {
                state.destination = enemy.motion.position;
            }
            return;
        }
        if !state.victim_visible
            && matches!(state.activity, Activity::Waiting | Activity::Fighting)
            && !victim.ship.releasing_cargo
        {
            environment.cargo_demand(self.ship_id, &self.victim, false);
            state.activity = Activity::Pursuing;
        }
        let hostile = self.aggressors.contains(&victim.observer_id);
        let pursue = state.victim_visible && (self.aggressors.is_empty() || hostile);
        if enemy.is_some() || pursue {
            state.destination = enemy.as_ref().unwrap_or(&victim.ship).motion.position;
            if returning {
                state.spawned_at = now;
            }
            state.search_expired = false;
            state.player_seen = true;
            if enemy.is_some() || hostile {
                state.activity = Activity::Fighting;
            } else if state.activity == Activity::Search || returning {
                state.activity = Activity::Pursuing;
            }
            return;
        }
        if matches!(state.activity, Activity::Waiting | Activity::Fighting) {
            state.activity = Activity::Pursuing;
        }
        let radius = catalog.pirate_spec.report_arrival_distance;
        if state.activity == Activity::Pursuing
            && ship.motion.position.distance_squared(state.destination) <= radius * radius
        {
            state.activity = Activity::Search;
            state.search_started_at = now;
            state.search = Search {
                origin: state.destination,
                heading: ship.motion.rotation,
                angle: 0.0,
            };
            let lines = if state.player_seen {
                &catalog.pirate_dialog.lost_player
            } else {
                &catalog.pirate_dialog.search
            };
            environment.say(self.ship_id, lines, &[]);
            return;
        }
        if state.activity != Activity::Search && !returning {
            return;
        }
        let distance = |player: &PilotView| {
            ship.motion
                .position
                .distance_squared(player.ship.motion.position)
        };
        let nearest = environment
            .pilots()
            .filter(|player| {
                player.connected
                    && (self.aggressors.is_empty() || self.aggressors.contains(&player.observer_id))
                    && environment.can_see(ship.id, player.ship.id)
            })
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        if let Some(player) = nearest {
            if returning {
                state.spawned_at = now;
            }
            state.search_expired = false;
            if self.victim != player.identity {
                environment.set_cooldown(&self.victim, cooldown(environment.tick(), catalog));
            }
            if self.victim != player.identity || state.victim_ship_id != player.ship.id {
                self.loot.clear();
                state.victim_releasing_cargo = false;
                state.cargo_accepted = false;
            }
            self.victim.clone_from(&player.identity);
            state.victim_ship_id = player.ship.id;
            state.player_seen = true;
            state.activity = Activity::Pursuing;
            state.destination = player.ship.motion.position;
            state.victim_visible = true;
            *victim = player;
        } else if state.activity == Activity::Search
            && now - state.search_started_at + 1e-9 >= catalog.pirate_spec.search_duration
        {
            environment.say(self.ship_id, &catalog.pirate_dialog.search_expired, &[]);
            state.activity = Activity::Returning;
            self.loot.clear();
            state.search_expired = true;
        }
    }

    pub(super) fn update(
        &mut self,
        tick: u64,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
        docked: &[PilotView],
    ) -> bool {
        let (rules, dialog) = (&catalog.pirate_spec, &catalog.pirate_dialog);
        let Some(ship) = environment.ship(self.ship_id) else {
            self.remove(tick, catalog, environment);
            return false;
        };
        if ship.dead {
            environment.say(self.ship_id, &dialog.destroyed, &[]);
        }
        if self.state.bounty {
            return self.update_bounty(&ship, now, catalog, environment);
        }
        if ship.docked && !ship.dead {
            self.state.activity = Activity::Docked;
            environment.sell_cargo(self.ship_id, &mut self.state.credits, self.ammunition);
        }
        let mut remove = ship.dead || ship.docked || !ship.resident;
        if self.state.home_id == 0 && self.state.activity == Activity::Returning {
            // A raider with no station must get its haul out of view before
            // disappearing. A pursuing pilot can still intercept it.
            let range = catalog.simulation.replication.entity_unload;
            remove |= !self.has_loot(&ship)
                || !environment.pilots().any(|player| {
                    matches!(player.identity, PilotId::Account(_))
                        && player.connected
                        && player.ship.available()
                        && ship
                            .motion
                            .position
                            .distance_squared(player.ship.motion.position)
                            <= range * range
                });
        }
        let elapsed = now - self.state.spawned_at;
        let expired = elapsed > rules.encounter_duration
            && !matches!(self.state.activity, Activity::Search | Activity::Returning);
        let defeated = !self.state.defeated && (!ship.has_hatch || !ship.has_weapon);
        if !remove && (defeated || expired && !ship.stranded && self.state.home_id != 0) {
            let state = &mut self.state;
            state.defeated |= defeated;
            state.activity = Activity::Returning;
            state.think_after = 0.0;
            state.collect_after = 0.0;
            state.attack_after = 0.0;
            state.taunt_after = 0.0;
            state.re_demand_after = 0.0;
            state.search_expired = false;
            state.victim_visible = false;
            self.loot.clear();
            self.aggressors.clear();
            environment.cargo_demand(self.ship_id, &self.victim, false);
            if defeated && let Some(victim) = environment.pilot(&self.victim) {
                environment.say(
                    self.ship_id,
                    &dialog.defeat,
                    &[("{player}", &victim.display_name)],
                );
            }
        } else if !remove && expired {
            let releasable = environment.release_cargo(self.ship_id);
            if releasable && elapsed < rules.encounter_duration + rules.cargo_release_timeout {
                environment.set_input(
                    self.observer_id,
                    Input {
                        cargo_hatch: true,
                        ..Input::default()
                    },
                );
                return true;
            }
            remove = true;
        }
        if remove {
            self.remove(tick, catalog, environment);
            return false;
        }
        if ship.stranded && self.state.activity != Activity::Stranded {
            self.state.activity = Activity::Stranded;
            self.state.think_after = 0.0;
            self.state.collect_after = 0.0;
            self.state.re_demand_after = 0.0;
            environment.cargo_demand(self.ship_id, &self.victim, false);
            environment.say(self.ship_id, &dialog.stranded, &[]);
        } else if self.state.activity == Activity::Stranded && !ship.stranded {
            self.state.activity = Activity::Returning;
            self.state.think_after = 0.0;
        }
        self.call_off_docked(docked, environment, catalog);
        self.update_attack(now, catalog, environment);
        if self.state.collect_after > 0.0 && now + 1e-9 >= self.state.collect_after {
            self.state.activity = Activity::Collecting;
            self.state.collect_after = 0.0;
            self.state.think_after = 0.0;
        }
        let mut victim = if self.state.victim_ship_id == 0 {
            None
        } else {
            environment.pilot(&self.victim)
        };
        if let Some(victim) = &mut victim {
            if now + 1e-9 >= self.state.think_after {
                self.observe(&ship, victim, now, catalog, environment);
            }
            self.track_surrender(&ship, victim, now, catalog, environment);
            if self.state.activity == Activity::Waiting {
                self.update_warning(now, victim, catalog, environment);
            }
        }
        let pickup_phase_due = self.state.activity == Activity::Collecting
            && self.state.input.cargo_hatch
            && self.loot_target.is_some_and(|item| {
                self.pilot
                    .pickup_phase_due(item, tick, catalog.simulation.simulation_step)
            });
        if pickup_phase_due || now + 1e-9 >= self.state.think_after {
            self.state.think_after = now + catalog.npc_movement.decision_interval;
            self.state.input = self.input_for(&ship, victim.as_ref(), now, catalog, environment);
        }
        if self.aggressors.is_empty() && self.state.activity != Activity::Fighting {
            self.state.input.fire = false;
        }
        environment.set_input(self.observer_id, self.state.input);
        environment.set_state(self.ship_id, self.state.activity);
        true
    }

    /// The contract identifies the hunter, but only sight gives away their position.
    fn update_bounty(
        &mut self,
        ship: &ShipView,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) -> bool {
        let Some(hunter) = environment.pilot(&self.victim).filter(|hunter| {
            hunter.connected
                && hunter.ship.available()
                && hunter
                    .bounty
                    .as_ref()
                    .is_some_and(|bounty| bounty.name == ship.name)
                && ship.available()
        }) else {
            environment.remove(self.ship_id, self.observer_id);
            return false;
        };

        if now + 1e-9 >= self.state.think_after {
            self.state.victim_visible = environment.can_see(self.ship_id, hunter.ship.id);
            if self.state.victim_visible {
                self.aggressors.insert(hunter.observer_id);
            }
            self.state.input = self.input_for(ship, Some(&hunter), now, catalog, environment);
            self.state.think_after = now + catalog.npc_movement.decision_interval;
            environment.set_state(self.ship_id, self.state.activity);
        }
        environment.set_input(self.observer_id, self.state.input);
        true
    }

    fn patrol(
        &mut self,
        ship: &ShipView,
        field: Vector,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) -> Input {
        let state = &mut self.state;
        let rules = &catalog.pirate_spec;
        if state.activity != Activity::Patrolling
            || now >= state.patrol_until
            || ship.motion.position.distance(state.destination) < 80.0
        {
            let Some(point) = environment.patrol_point(field, ship) else {
                return Input::default();
            };
            state.destination = point;
            // Try another path if moving rocks block the route.
            state.patrol_until = now + 3.0 * rules.patrol_radius / rules.patrol_speed;
        }
        state.activity = Activity::Patrolling;
        let movement = Movement {
            position: state.destination,
            approach_speed: Some(rules.patrol_speed),
            ..Movement::default()
        };
        environment.steer(ship.id, &mut self.pilot, movement)
    }

    fn track_surrender(
        &mut self,
        ship: &ShipView,
        victim: &PilotView,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let (rules, dialog) = (&catalog.pirate_spec, &catalog.pirate_dialog);
        let state = &mut self.state;
        let releasing = victim.ship.releasing_cargo;
        let new_release = releasing && !state.victim_releasing_cargo;
        state.victim_releasing_cargo = releasing;
        if state.activity <= Activity::Fighting
            && state.victim_visible
            && (now + 1e-9 >= state.think_after || releasing)
        {
            for cargo in &victim.ship.cargo {
                if cargo.item
                    && !cargo.rounds
                    && cargo.price > 0.0
                    && !self.loot.contains(&cargo.id)
                {
                    self.loot.push(cargo.id);
                }
            }
        }
        let available =
            victim.ship.id == state.victim_ship_id && victim.connected && victim.ship.available();
        if state.activity <= Activity::Fighting && state.collect_after == 0.0 {
            let claimed = self.loot.iter().any(|&item| victim.ship.holds(item));
            if new_release
                || state.victim_visible
                    && victim.ship.mined_cargo_value == 0.0
                    && !claimed
                    && self.aggressors.is_empty()
                || victim.ship.dead && !state.cargo_accepted
            {
                if new_release {
                    if state.activity == Activity::Fighting {
                        environment.say(self.ship_id, &dialog.late_surrender, &[]);
                    } else if state.activity == Activity::Waiting {
                        environment.say(self.ship_id, &dialog.surrender, &[]);
                    }
                    self.aggressors.remove(&victim.observer_id);
                }
                environment.cargo_demand(self.ship_id, &self.victim, false);
                self.begin_collection(now, catalog);
            } else if !available && !state.cargo_accepted {
                environment.cargo_demand(self.ship_id, &self.victim, false);
                self.aggressors.remove(&victim.observer_id);
                state.think_after = 0.0;
                if self.aggressors.is_empty() {
                    state.activity = Activity::Returning;
                }
                self.loot.clear();
                state.cargo_accepted = false;
                state.re_demand_after = 0.0;
            }
        }
        let state = &mut self.state;
        if state.activity == Activity::Pursuing
            && state.victim_visible
            && self.aggressors.is_empty()
            && ship
                .motion
                .position
                .distance_squared(victim.ship.motion.position)
                <= rules.follow_start_distance * rules.follow_start_distance
        {
            state.activity = Activity::Waiting;
            state.warned_at = now;
            state.countdown = rules.countdown_from + 1;
            state.following = false;
            state.think_after = 0.0;
            environment.announce_cargo_demand(self.ship_id, victim, &dialog.cargo_demand);
        }
    }

    fn input_for(
        &mut self,
        ship: &ShipView,
        victim: Option<&PilotView>,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) -> Input {
        let rules = &catalog.pirate_spec;
        // Deploy and charge during the approach. Firing still waits for the warning.
        let mut input = Input {
            autogun_active: true,
            laser_active: self.state.bounty,
            plasma_active: self.state.bounty,
            ..Input::default()
        };
        let enemy = self.enemy(ship, environment);
        if self.state.bounty {
            self.pilot.careful = enemy.is_none();
            if enemy.is_none()
                && let Some(bounty) = victim.and_then(|hunter| hunter.bounty.as_ref())
            {
                return self.patrol(ship, bounty.field, now, catalog, environment);
            }
        }
        if enemy.is_none() && self.state.activity >= Activity::Collecting {
            self.state.attack_after = 0.0;
        }
        if let Some(enemy) = &enemy
            && !self.attacking()
        {
            self.begin_attack(now, catalog, environment, enemy.observer_id);
        }
        let announcing = now + 1e-9 < self.state.attack_after;
        self.combat_dialog(enemy.is_some() && !announcing, now, catalog, environment);
        let charging = self.state.bounty && ship.weapon_charging;
        let preparing = announcing || charging;
        if let Some(enemy) = &enemy
            && !preparing
        {
            if self.state.activity != Activity::Stranded {
                self.state.activity = Activity::Fighting;
            }
            self.state.collect_after = 0.0;
            input.target_id = Some(enemy.id);
            let firing_distance = match ship.weapon {
                AttackWeapon::Beam { range } => rules.firing_distance.min(range),
                AttackWeapon::Projectile { .. } => rules.firing_distance,
                AttackWeapon::None => 0.0,
            };
            let options = AttackOptions {
                pass_distance: rules.pass_distance,
                aim_tolerance: rules.aim_tolerance,
                weapon: ship.weapon,
                aim_prediction_time: rules.aim_prediction_time,
                can_fire: ship.motion.position.distance_squared(enemy.motion.position)
                    < firing_distance * firing_distance,
            };
            (input.thrust, input.turn, input.fire) =
                environment.attack(self.ship_id, &mut self.pilot, enemy.target(), options);
            return input;
        }
        if self.state.activity == Activity::Stranded {
            return input;
        }
        // The victim may have retired or disconnected before the pirate docks.
        let Some(victim) = victim else {
            self.state.activity = Activity::Returning;
            let movement = self.home_movement(ship, environment);
            return environment.steer(self.ship_id, &mut self.pilot, movement);
        };
        let state = &mut self.state;
        let waiting = state.activity == Activity::Waiting || preparing;
        let awaiting_loot = state.collect_after > 0.0;
        let movement = if awaiting_loot || waiting && enemy.is_none() && !state.victim_visible {
            input.autogun_active = !awaiting_loot;
            Movement {
                position: state.destination,
                waiting: true,
                ..Movement::default()
            }
        } else if waiting {
            let target = enemy.as_ref().unwrap_or(&victim.ship);
            let distance = ship.motion.position.distance(target.motion.position);
            if distance > rules.follow_start_distance {
                state.following = true;
            } else if distance <= rules.follow_distance + 8.0
                && target.motion.velocity.length() < 10.0
                && (ship.motion.velocity - target.motion.velocity).length() < 10.0
            {
                state.following = false;
            }
            Movement {
                position: target.motion.position,
                velocity: target.motion.velocity,
                target_id: target.id,
                follow_distance: rules.follow_distance,
                // Stay facing the hunter instead of starting a pass before the first shot.
                waiting: !state.following || (charging && distance < rules.firing_distance),
                ..Movement::default()
            }
        } else if state.activity == Activity::Pursuing {
            let mut movement = Movement {
                position: state.destination,
                ..Movement::default()
            };
            if state.victim_visible
                && (self.aggressors.is_empty() || self.aggressors.contains(&victim.observer_id))
            {
                movement.velocity = victim.ship.motion.velocity;
                movement.follow_distance = rules.follow_distance;
                movement.target_id = victim.ship.id;
            }
            movement
        } else if state.activity == Activity::Search {
            (input.thrust, input.turn) =
                environment.search(self.ship_id, &mut self.pilot, &mut state.search);
            return input;
        } else if matches!(state.activity, Activity::Collecting | Activity::Returning) {
            input.autogun_active = false;
            match self.loot_movement(ship, victim, catalog, environment) {
                Some(movement) => movement,
                None => {
                    input.cargo_hatch = pickup_hatch_in_range(
                        ship.motion,
                        victim.ship.motion.position,
                        victim.ship.motion.velocity,
                    );
                    return input;
                }
            }
        } else {
            return input;
        };
        let flight = environment.steer(self.ship_id, &mut self.pilot, movement);
        input.thrust = flight.thrust;
        input.turn = flight.turn;
        input.cargo_hatch = flight.cargo_hatch;
        input
    }

    /// Hold position while the victim is still dropping the next item.
    fn loot_movement(
        &mut self,
        ship: &ShipView,
        victim: &PilotView,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) -> Option<Movement> {
        if self.state.activity == Activity::Collecting {
            let dialog = &catalog.pirate_dialog;
            let (nearest, waiting) = self.select_loot(ship, &victim.ship, environment);
            if ship.cargo.len() >= ship.cargo_space {
                environment.say(self.ship_id, &dialog.cargo_full, &[]);
            } else if let Some((id, item)) = nearest {
                return Some(Movement::pickup(id, item.position, item.velocity));
            } else if victim.ship.releasing_cargo && waiting {
                return None;
            } else if self.has_loot(ship) {
                environment.say(
                    self.ship_id,
                    &dialog.successful_haul,
                    &[("{player}", &victim.display_name)],
                );
            }
            self.state.activity = Activity::Returning;
        }
        Some(self.home_movement(ship, environment))
    }

    fn has_loot(&self, ship: &ShipView) -> bool {
        ship.cargo
            .iter()
            .any(|item| Some(item.id) != self.ammunition && item.price > 0.0)
    }

    fn home_movement(
        &mut self,
        ship: &ShipView,
        environment: &mut impl PirateEnvironment,
    ) -> Movement {
        if self.state.home_id == 0 {
            return Movement {
                position: ship
                    .motion
                    .position
                    .add_scaled(direction_of(ship.motion.rotation), SIGHT_RANGE),
                ..Movement::default()
            };
        }
        environment.return_movement(
            self.ship_id,
            &self.state.home,
            self.state.home_id,
            &mut self.docking,
        )
    }

    fn combat_dialog(
        &mut self,
        attacking: bool,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let state = &mut self.state;
        if !attacking {
            if self.aggressors.is_empty() || state.activity >= Activity::Collecting {
                state.taunt_after = 0.0;
            }
            return;
        }
        if state.taunt_after == 0.0 {
            state.taunt_after = now + catalog.pirate_spec.taunt_interval;
        } else if now + 1e-9 >= state.taunt_after {
            environment.say(self.ship_id, &catalog.pirate_dialog.taunt, &[]);
            state.taunt_after = now + catalog.pirate_spec.taunt_interval;
        }
    }

    fn remove(&self, tick: u64, catalog: &Catalog, environment: &mut impl PirateEnvironment) {
        if self.state.bounty {
            environment.remove(self.ship_id, self.observer_id);
            return;
        }
        environment.cargo_demand(self.ship_id, &self.victim, false);
        environment.remove(self.ship_id, self.observer_id);
        environment.set_cooldown(&self.victim, cooldown(tick, catalog));
    }
}
