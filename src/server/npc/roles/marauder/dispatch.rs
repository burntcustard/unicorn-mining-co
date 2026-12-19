//! Dispatch marauders to distant players and manage active encounters.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::npc::shared::pilot::Pilot;
use crate::npc::shared::search_pattern::Search;
use crate::protocol::Input;
use crate::specs::Catalog;
use crate::utilities::{next_tick, tick_due};

use super::controller::{Marauder, MarauderEnvironment, MarauderSpawn, State, active_ship, timer};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Dispatch {
    pub check_at: u64,
    pub seen: HashSet<String>,
}

pub struct Manager {
    pub dispatch: Dispatch,
    marauders: Vec<Marauder>,
}

impl Manager {
    pub fn new(tick: u64, catalog: &Catalog) -> Self {
        let check_at = next_tick(
            timer(tick, catalog.marauder_spec.check_interval, catalog),
            || unreachable!(),
        );
        Self {
            dispatch: Dispatch {
                check_at,
                ..Dispatch::default()
            },
            marauders: Vec::new(),
        }
    }

    pub fn dispatch(&mut self, environment: &mut impl MarauderEnvironment, catalog: &Catalog) {
        let rules = &catalog.marauder_spec;
        let tick = environment.tick();
        if !tick_due(
            &mut self.dispatch.check_at,
            timer(tick, rules.check_interval, catalog),
            || unreachable!(),
        ) {
            return;
        }
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for player in environment.players() {
            let Some(ship) = active_ship(environment, player) else {
                continue;
            };
            let destination = ship.craft.object.position;
            if destination.length_squared() <= rules.minimum_distance * rules.minimum_distance {
                continue;
            }
            seen.insert(player.account.to_owned());
            if self.dispatch.seen.contains(player.account) {
                pending.push(destination);
            }
        }
        self.dispatch.seen = seen;
        for destination in pending {
            let position = destination.add_scaled(destination.normalized(), rules.spawn_distance);
            let offset = destination - position;
            let heading = offset.y.atan2(offset.x);
            let request = MarauderSpawn {
                ship_spec: &rules.ship,
                name: "Marauder",
                position,
                rotation: heading,
                weapon: "cannonSm",
                ammunition: "autogunAmmo",
                weapons: 2,
            };
            if let Some((ship_id, observer_id)) = environment.spawn(request) {
                let state = State {
                    destination,
                    search: Search {
                        origin: destination,
                        heading,
                        angle: 0.0,
                    },
                    ..State::default()
                };
                self.restore(environment, ship_id, observer_id, state);
            }
        }
    }

    pub fn update(&mut self, environment: &mut impl MarauderEnvironment, catalog: &Catalog) {
        let rules = &catalog.marauder_spec;
        let tick = environment.tick();
        self.marauders.retain_mut(|npc| {
            let Some(ship) = environment.ship(npc.ship_id) else {
                environment.remove(npc.ship_id, npc.observer_id);
                return false;
            };
            let position = ship.craft.object.position;
            if !npc.state.visited
                && position.distance_squared(npc.state.destination)
                    <= rules.arrival_distance * rules.arrival_distance
            {
                npc.state.visited = true;
                npc.think_at = 0;
            }
            let no_players_nearby = || {
                !environment.players().any(|player| {
                    active_ship(environment, player).is_some_and(|ship| {
                        position.distance_squared(ship.craft.object.position)
                            <= rules.despawn_distance * rules.despawn_distance
                    })
                })
            };
            if ship.craft.object.dead
                || ship.craft.docked_to.is_some()
                || (npc.state.visited || ship.stranded()) && no_players_nearby()
            {
                environment.remove(npc.ship_id, npc.observer_id);
                return false;
            }
            if tick_due(
                &mut npc.think_at,
                timer(tick, catalog.npc_movement.decision_interval, catalog),
                || unreachable!(),
            ) {
                npc.input = npc.decision(environment, catalog, position);
                environment.set_state(npc.ship_id, npc.state.activity);
            }
            environment.set_input(npc.observer_id, npc.input);
            true
        });
    }

    pub fn states(
        &self,
        environment: &impl MarauderEnvironment,
    ) -> impl Iterator<Item = (i64, &State)> {
        self.marauders
            .iter()
            .filter(move |npc| {
                environment
                    .ship(npc.ship_id)
                    .is_some_and(|ship| !ship.craft.object.dead)
            })
            .map(|npc| (npc.ship_id, &npc.state))
    }

    /// The host registers the observer before handing over a new or restored ship.
    pub fn restore(
        &mut self,
        environment: &mut impl MarauderEnvironment,
        ship_id: i64,
        observer_id: i64,
        state: State,
    ) {
        environment.set_state(ship_id, state.activity);
        self.marauders.push(Marauder {
            state,
            ship_id,
            observer_id,
            pilot: Pilot::default(),
            input: Input::default(),
            think_at: 0,
        });
    }
}
