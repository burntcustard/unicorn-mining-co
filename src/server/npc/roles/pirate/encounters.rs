//! Schedule encounters, track rivals, and restore pirate pilots.

use crate::npc::roles::pirate::controller::*;
use crate::protocol::SimulationEvent;
use crate::specs::Catalog;
use crate::utilities::{TickTimerOptions, tick_due};

#[derive(Default)]
pub struct Manager {
    pub dispatch_at: u64,
    pub(super) pirates: Vec<Pirate>,
}

impl Manager {
    pub fn references_player(&self, account: &str, observer: i64) -> bool {
        self.pirates.iter().any(|pirate| {
            matches!(&pirate.victim, PilotId::Account(id) if id == account)
                || pirate.aggressors.contains(&observer)
        })
    }

    pub(in crate::npc) fn bounty_ship(&self, account: &str) -> Option<i64> {
        self.pirates
            .iter()
            .find(|npc| {
                npc.state.bounty && matches!(&npc.victim, PilotId::Account(id) if id == account)
            })
            .map(|npc| npc.ship_id)
    }

    pub fn dispatch(
        &mut self,
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) -> Vec<i64> {
        let mut intercepted = Vec::new();
        let tick = environment.tick();
        let step = catalog.simulation.simulation_step;
        let rules = &catalog.pirate_spec;
        let timer = TickTimerOptions {
            tick,
            step,
            interval: rules.dispatch_interval,
            interval_max: 0.0,
        };
        if !tick_due(&mut self.dispatch_at, timer, || unreachable!()) {
            return intercepted;
        }
        let players: Vec<_> = environment
            .pilots()
            .filter(|player| player.connected && player.ship.available())
            .filter_map(|mut player| {
                player.mission_raid = player.mission_raid.filter(|destination| {
                    !player.ship.launching
                        && player.ship.motion.position.distance(*destination) <= 4000.0
                });
                (player.mission_raid.is_some()
                    || player.bounty.is_some()
                    || player.ship.mined_cargo_value > rules.cargo_value_threshold
                        && tick >= player.encounter_after)
                    .then_some(player)
            })
            .collect();
        for player in players {
            // Each contract records its own one-off raid. Don't let an
            // unrelated patrol or mined-cargo encounter prevent interception.
            let raid = player.mission_raid;
            let target = player.bounty.as_ref().filter(|_| raid.is_none());
            if raid.is_none()
                && self.pirates.iter().any(|npc| {
                    npc.victim == player.identity && (target.is_none() || npc.state.bounty)
                })
            {
                continue;
            }
            let mut state = State {
                bounty: target.is_some(),
                credits: rules.starting_credits,
                victim_ship_id: player.ship.id,
                spawned_at: tick as f64 * step,
                ..State::default()
            };
            let request = if let Some(target) = target {
                state.activity = Activity::Patrolling;
                state.destination = target.field;
                SpawnRequest::Patrol(target)
            } else {
                state.destination = player.ship.motion.position;
                if let Some(station) = environment
                    .nearest_station(state.destination)
                    .filter(|home| !home.definition_id.is_empty())
                {
                    state.home = station;
                } else if raid.is_none() {
                    continue;
                }
                SpawnRequest::Cargo {
                    home: &state.home,
                    names: &rules.names,
                    intercept: raid.map(|waypoint| (state.destination, waypoint)),
                }
            };
            let Some(spawned) = environment.spawn(request) else {
                continue;
            };
            let mut npc = Pirate::new(spawned.ship_id, spawned.observer_id, player.identity);
            state.home_id = spawned.home_id;
            npc.state = state;
            npc.ammunition = spawned.ammunition_id;
            if raid.is_some() {
                npc.aggressors.insert(player.observer_id);
                npc.begin_attack(
                    npc.state.spawned_at,
                    catalog,
                    environment,
                    &catalog.pirate_dialog.attack,
                );
                intercepted.push(player.observer_id);
            } else {
                environment.set_state(npc.ship_id, npc.state.activity);
            }
            self.pirates.push(npc);
        }
        intercepted
    }

    pub fn update(&mut self, catalog: &Catalog, environment: &mut impl PirateEnvironment) {
        if self.pirates.is_empty() {
            return;
        }
        // Only cargo encounters need to check the other docked pilots.
        let mut docked = Vec::new();
        if self.pirates.iter().any(|npc| !npc.state.bounty) {
            docked.extend(environment.pilots().filter(|pilot| pilot.ship.docked));
        }
        let tick = environment.tick();
        let now = tick as f64 * catalog.simulation.simulation_step;
        self.pirates
            .retain_mut(|npc| npc.update(tick, now, catalog, environment, &docked));
    }

    pub fn ship_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.pirates.iter().map(|npc| npc.ship_id)
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(in crate::npc) fn benchmark_encounter(&self, victim: i64) -> Option<(i64, &State)> {
        self.pirates
            .iter()
            .find(|pirate| pirate.victim == PilotId::Miner(victim))
            .map(|pirate| (pirate.ship_id, &pirate.state))
    }

    pub fn hits(
        &mut self,
        events: &[SimulationEvent],
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let now = environment.tick() as f64 * catalog.simulation.simulation_step;
        for event in events {
            let (target, by) = match event {
                SimulationEvent::CollisionEvent { b, by, damage, .. }
                    if *by != 0 && damage[1] > 0.0 =>
                {
                    (*b, *by)
                }
                SimulationEvent::LaserDamage {
                    target_id,
                    by,
                    damage,
                    ..
                }
                | SimulationEvent::DrillDamage {
                    target_id,
                    by,
                    damage,
                    ..
                } if *damage > 0.0 => (*target_id, *by),
                _ => continue,
            };
            let Some(npc) = self.pirates.iter_mut().find(|npc| npc.ship_id == target) else {
                continue;
            };
            if by == npc.observer_id || !npc.can_react(environment) {
                continue;
            }
            let Some(source) = environment
                .observer_ship(by)
                .filter(|ship| ship.available() && !ship.launching)
            else {
                continue;
            };
            npc.aggressors.insert(by);
            npc.state.think_after = 0.0;
            if npc.collecting() || !npc.attacking() {
                let lines = npc.retaliation_dialog(source.observer_id, catalog, environment);
                npc.begin_attack(now, catalog, environment, lines);
            }
        }
    }

    pub fn items_collected(
        &mut self,
        events: &[SimulationEvent],
        catalog: &Catalog,
        environment: &mut impl PirateEnvironment,
    ) {
        let tick = environment.tick();
        let now = tick as f64 * catalog.simulation.simulation_step;
        for event in events {
            let SimulationEvent::ItemCollected { by, item_id, .. } = event else {
                continue;
            };
            for npc in &mut self.pirates {
                if !npc.state.cargo_accepted
                    || !npc.collecting()
                    || !npc.loot.contains(item_id)
                    || !npc.can_react(environment)
                {
                    continue;
                }
                let Some(player) = environment.pilots().find(|player| {
                    player.observer_id == *by && player.connected && player.ship.available()
                }) else {
                    break;
                };
                environment.cargo_demand(npc.ship_id, &npc.victim, false);
                if npc.victim != player.identity {
                    environment.set_cooldown(&npc.victim, cooldown(tick, catalog));
                }
                npc.victim.clone_from(&player.identity);
                let state = &mut npc.state;
                state.victim_ship_id = player.ship.id;
                state.victim_visible = environment.can_see(npc.ship_id, player.ship.id);
                state.destination = player.ship.motion.position;
                state.victim_releasing_cargo = player.ship.releasing_cargo;
                state.activity = Activity::Waiting;
                state.think_after = 0.0;
                state.countdown = -1;
                state.collect_after = 0.0;
                state.attack_after = 0.0;
                state.taunt_after = 0.0;
                state.cargo_accepted = false;
                state.search_expired = false;
                state.following = false;
                state.spawned_at = now;
                state.re_demand_after = now + catalog.pirate_spec.loot_theft_delay;
                npc.aggressors.clear();
                state.input.fire = false;
                environment.set_state(npc.ship_id, state.activity);
                environment.say(npc.ship_id, &catalog.pirate_dialog.loot_stolen, &[]);
            }
        }
    }

    pub fn capture(&self, environment: &impl PirateEnvironment) -> Vec<SavedPirate> {
        self.pirates
            .iter()
            .filter(|npc| {
                environment
                    .ship(npc.ship_id)
                    .is_some_and(|ship| !ship.dead && ship.resident)
            })
            .map(|npc| {
                let mut outstanding = npc.aggressors.clone();
                let mut aggressors: Vec<_> = environment
                    .all_player_identities()
                    .filter_map(|(account, observer)| {
                        outstanding.remove(&observer).then_some(account)
                    })
                    .collect();
                let mut aggressor_ships: Vec<_> = outstanding
                    .into_iter()
                    .filter_map(|observer| environment.observer_ship(observer))
                    .map(|ship| ship.id)
                    .collect();
                aggressors.sort();
                aggressor_ships.sort_unstable();
                SavedPirate {
                    ship_id: npc.ship_id,
                    state: npc.state.clone(),
                    victim: npc.victim.clone(),
                    aggressors,
                    aggressor_ships,
                    loot: npc.loot.clone(),
                    loot_target: npc.loot_target,
                    ammunition: npc.ammunition,
                }
            })
            .collect()
    }

    pub fn restore(
        &mut self,
        observer: i64,
        saved: SavedPirate,
        environment: &mut impl PirateEnvironment,
    ) -> bool {
        // A cargo pirate can still fly home and sell its haul without its victim.
        if saved.state.bounty && environment.pilot(&saved.victim).is_none() {
            return false;
        }
        let mut npc = Pirate::new(saved.ship_id, observer, saved.victim);
        npc.state = saved.state;
        npc.loot = saved.loot;
        npc.loot_target = saved.loot_target;
        npc.ammunition = saved.ammunition;
        npc.aggressors
            .extend(saved.aggressors.into_iter().filter_map(|account| {
                environment
                    .pilot(&PilotId::Account(account))
                    .map(|player| player.observer_id)
            }));
        npc.aggressors.extend(
            saved
                .aggressor_ships
                .iter()
                .filter_map(|&id| environment.ship(id).map(|ship| ship.observer_id)),
        );
        environment.set_input(observer, npc.state.input);
        environment.set_state(npc.ship_id, npc.state.activity);
        self.pirates.push(npc);
        true
    }
}

pub(super) fn cooldown(tick: u64, catalog: &Catalog) -> u64 {
    tick + (catalog.pirate_spec.encounter_cooldown / catalog.simulation.simulation_step) as u64
}
