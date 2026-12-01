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

    pub fn dispatch(&mut self, catalog: &Catalog, environment: &mut impl PirateEnvironment) {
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
            return;
        }
        let players: Vec<_> = environment
            .pilots()
            .filter(|player| {
                player.connected
                    && player.ship.available()
                    && player.ship.mined_cargo_value > rules.cargo_value_threshold
                    && tick >= player.encounter_after
            })
            .collect();
        for player in players {
            if self.pirates.iter().any(|npc| npc.victim == player.identity) {
                continue;
            }
            let Some(home) = environment
                .nearest_station(player.ship.motion.position)
                .filter(|home| !home.definition_id.is_empty())
            else {
                continue;
            };
            let request = SpawnRequest {
                ship: "courser",
                names: &rules.names,
                home: &home,
                ammunition: "autogunAmmo",
            };
            let Some(spawned) = environment.spawn(request) else {
                continue;
            };
            let mut npc = Pirate::new(spawned.ship_id, spawned.observer_id, player.identity);
            npc.state = State {
                destination: player.ship.motion.position,
                credits: rules.starting_credits,
                victim_ship_id: player.ship.id,
                home,
                home_id: spawned.home_id,
                spawned_at: tick as f64 * step,
                ..State::default()
            };
            npc.ammunition = Some(spawned.ammunition_id);
            environment.set_state(npc.ship_id, npc.state.activity);
            self.pirates.push(npc);
        }
    }

    pub fn update(&mut self, catalog: &Catalog, environment: &mut impl PirateEnvironment) {
        let tick = environment.tick();
        let now = tick as f64 * catalog.simulation.simulation_step;
        self.pirates
            .retain_mut(|npc| npc.update(tick, now, catalog, environment));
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
            let Some(source) = environment
                .observer_ship(by)
                .filter(|ship| ship.available() && !ship.launching)
            else {
                continue;
            };
            for npc in &mut self.pirates {
                if npc.ship_id != target
                    || by == npc.observer_id
                    || npc.state.defeated
                    || !environment
                        .ship(npc.ship_id)
                        .is_some_and(|ship| !ship.dead && !ship.docked)
                {
                    continue;
                }
                let ongoing = npc.state.activity == Activity::Fighting
                    || npc.state.attack_after > 0.0
                    || npc.state.taunt_after > 0.0;
                let lines = npc.retaliation_dialog(source.observer_id, catalog, environment);
                npc.aggressors.insert(by);
                npc.state.think_after = 0.0;
                if npc.collecting() || !ongoing {
                    npc.begin_attack(now, catalog, environment, lines);
                }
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
            let Some(player) = environment.pilots().find(|player| {
                player.observer_id == *by && player.connected && player.ship.available()
            }) else {
                continue;
            };
            for npc in &mut self.pirates {
                if npc.state.defeated
                    || !npc.state.cargo_accepted
                    || !npc.collecting()
                    || !npc.loot.contains(item_id)
                    || !environment
                        .ship(npc.ship_id)
                        .is_some_and(|ship| !ship.dead && !ship.docked)
                {
                    continue;
                }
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
        if environment.pilot(&saved.victim).is_none() {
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
