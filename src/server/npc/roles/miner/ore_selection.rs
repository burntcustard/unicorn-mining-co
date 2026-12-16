use std::collections::HashMap;

use crate::npc::shared::approach_pickup::{continuing_pickup_pass, eligible};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::Movement;
use crate::npc::shared::route_pickup::{PickupRoute, pickup_departure};
use crate::npc::shared::steering::heading_error;
use crate::objects::ship::Ship;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::game_object::GameObject;
use crate::simulation::geometry::rotate_point;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::controller::{Controller, MinerEnvironment};
use super::drilling::DrillApproach;
use super::survey::SurveyedAsteroid;

pub(super) struct OreLoad {
    slots: usize,
    released_by_source: HashMap<i64, usize>,
    waiting: HashMap<i64, usize>,
    rocks: Vec<i64>,
    loose: usize,
}

impl OreLoad {
    pub(super) fn enough_loose(&self) -> bool {
        self.mining_space() == 0
    }

    pub(super) fn mining_space(&self) -> usize {
        self.slots.saturating_sub(self.loose)
    }

    pub(super) fn survey_goal(&self, capacity: usize, next_trip: bool) -> usize {
        // Look for the last third of a load as the horn opens the rock.
        // When scouting for a return trip, the current hold may be nearly full.
        let batch = capacity - capacity / 3;
        if next_trip {
            batch
        } else {
            batch.min(self.mining_space())
        }
    }

    pub(super) fn observed(&self, source: i64) -> usize {
        self.waiting.get(&source).copied().unwrap_or(0)
    }

    pub(super) fn poor_prospect(&self, source: i64, unseen: usize) -> bool {
        // Estimate one more item per unseen section when deciding whether
        // to keep scanning. Only observed ore counts toward a cut.
        (self.observed(source) + unseen) * 2 <= self.mining_space()
    }

    pub(super) fn started(&self, source: i64) -> bool {
        self.released_by_source.contains_key(&source)
    }

    pub(super) fn nearly_mined(&self, source: i64) -> bool {
        let released = self.released_by_source.get(&source).copied().unwrap_or(0);
        let remaining = self.observed(source);
        released >= 6 && (1..=released / 2).contains(&remaining.min(self.mining_space()))
    }
}

#[derive(Default)]
pub(super) struct TargetAttempt {
    id: i64,
    position: Vector,
    waypoint: Vector,
    health: f64,
    revision: u64,
    progress_at: f64,
    cut_progress_at: f64,
    tried_flank: bool,
}

impl TargetAttempt {
    /// Allow time to reach the target and renew the attempt when the drill
    /// damages it. A fragment behind another rock can otherwise pin a trip.
    pub(super) fn stalled_at(
        &mut self,
        rock: &Asteroid,
        position: Vector,
        waypoint: Vector,
        now: f64,
    ) -> bool {
        self.stalled(
            rock.object.id,
            position,
            waypoint,
            rock.object.health,
            rock.segment_state_revision(),
            now,
        )
    }

    fn stalled(
        &mut self,
        id: i64,
        position: Vector,
        waypoint: Vector,
        health: f64,
        revision: u64,
        now: f64,
    ) -> bool {
        // A rotating rock can move its staging point toward a stationary
        // ship. Measure the ship's progress against the previous waypoint.
        let travelled = self.position.distance_squared(position);
        let closed = self.position.distance(self.waypoint) - position.distance(self.waypoint);
        let advanced_cut = self.id != id || health < self.health || revision != self.revision;
        if advanced_cut
            || closed > 14.0
            || travelled > 65.0_f64.powi(2)
                && self.position.distance_squared(self.waypoint) > 180.0_f64.powi(2)
        {
            self.id = id;
            self.position = position;
            self.waypoint = waypoint;
            self.health = health;
            self.revision = revision;
            self.progress_at = now;
            if advanced_cut {
                self.cut_progress_at = now;
                self.tried_flank = false;
            }
        }
        now - self.progress_at > 8.0
    }

    pub(super) fn cut_has_paused(&self, id: i64, now: f64, seconds: f64) -> bool {
        self.id == id && now - self.cut_progress_at >= seconds
    }

    pub(super) fn can_retry_from_flank(&self, id: i64, now: f64) -> bool {
        !self.tried_flank && self.cut_has_paused(id, now, 4.0)
    }

    pub(super) fn retry_from_flank(&mut self, now: f64) {
        self.tried_flank = true;
        self.progress_at = now;
        self.cut_progress_at = now;
    }

    pub(super) fn stationary_cut(&self, id: i64, position: Vector, radius: f64, now: f64) -> bool {
        self.id == id
            && now - self.progress_at >= 1.6
            && position.distance_squared(self.position) < (radius * 0.24).powi(2)
    }
}

#[derive(Default)]
pub(super) struct TargetRetry {
    after: f64,
    delay: f64,
    pickup: Option<PickupRetry>,
    cut_position: Option<Vector>,
}

struct PickupRetry {
    from: Vector,
    rocks: Vec<(i64, Vector, f64, f64)>,
}

impl PickupRetry {
    fn observe(item: Vector, ship: ShipMotion, environment: &impl MinerEnvironment) -> Self {
        let reach = ship.model_radius * 3.0;
        let rocks = environment
            .asteroids()
            .filter(|rock| super::clearance::near_catch_terrain(item, reach, rock))
            .map(|rock| {
                let object = &rock.object;
                (
                    object.id,
                    object.position - item,
                    object.rotation,
                    object.radius,
                )
            })
            .collect();
        Self {
            from: (ship.position - item).normalized(),
            rocks,
        }
    }

    fn different_path(&self, current: &Self, radius: f64) -> bool {
        self.from.dot(current.from) < 0.0
            || self.rocks.len() != current.rocks.len()
            || self.rocks.iter().any(|&(id, previous, angle, extent)| {
                !current
                    .rocks
                    .iter()
                    .any(|&(candidate, position, rotation, _)| {
                        id == candidate
                            && previous.distance_squared(position) < (radius * 0.5).powi(2)
                            && heading_error(rotation - angle).abs() * extent < radius * 0.45
                    })
            })
    }
}

impl TargetRetry {
    pub(super) fn failed(&mut self, now: f64) {
        self.delay = (self.delay * 2.0).clamp(30.0, 180.0);
        self.after = now + self.delay;
        self.cut_position = None;
    }

    pub(super) fn recent(&self, now: f64) -> bool {
        now < self.after + 180.0
    }

    pub(super) fn failed_cut(&mut self, now: f64, position: Vector) {
        self.delay = (self.delay * 1.5).clamp(5.0, 22.0);
        self.after = now + self.delay;
        self.cut_position = Some(position);
    }

    pub(super) fn cut_position(&self) -> Option<Vector> {
        self.cut_position
    }
}

impl Controller {
    pub(super) fn best_surveyed_batch(
        &self,
        environment: &impl MinerEnvironment,
        ship: &Ship,
        catalog: &Catalog,
    ) -> Option<(i64, Vector, f64)> {
        let home = self.state.home.position;
        let slots = free_slots(ship);
        if slots == 0 {
            return None;
        }
        let travel_speed = ship.max_speed().max(1.0) * 0.8;
        let mut batches = HashMap::<i64, SurveyedAsteroid>::new();
        for rock in environment.asteroids().filter(|rock| {
            !rock.object.dead
                && self
                    .survey
                    .sources
                    .get(&rock.source_id)
                    .is_some_and(|survey| survey.has_ore())
        }) {
            // A live source supersedes its saved survey, even if no ore remains.
            let batch = batches.entry(rock.source_id).or_default();
            let position = rock.object.position;
            let range = home.distance_squared(position);
            if range > catalog.miner_spec.operating_radius.powi(2) {
                continue;
            }
            for (seam, contents) in self.known_seams(rock, catalog) {
                if batch.pieces == 0 || range < home.distance_squared(batch.position) {
                    batch.position = position;
                }
                batch.add_seam(rock, seam, contents, catalog);
            }
        }
        for (&source, observation) in &self.survey.sources {
            if let Some(survey) = observation.batch
                && home.distance_squared(survey.position)
                    < catalog.miner_spec.operating_radius.powi(2)
            {
                batches.entry(source).or_insert(survey);
            }
        }
        batches
            .into_iter()
            .filter(|(_, batch)| batch.pieces > 0 && batch.worth_trip(slots, catalog))
            .map(|(source, batch)| {
                let pieces = batch.pieces.min(slots);
                let portion = pieces as f64 / batch.pieces as f64;
                let work = pieces as f64 * 7.0
                    + batch.excavation * portion / ship.craft.object.radius.max(1.0) * 2.0;
                let rate = departure_rate(
                    batch.value * portion,
                    home.distance(batch.position),
                    travel_speed,
                    work,
                );
                (source, batch.position, rate)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2).then_with(|| b.0.cmp(&a.0)))
    }

    pub(super) fn released_ore_site(
        &self,
        environment: &impl MinerEnvironment,
        ship: &Ship,
        catalog: &Catalog,
        now: f64,
    ) -> Option<(i64, f64)> {
        let home = self.state.home.position;
        let travel_speed = ship.max_speed().max(1.0) * 0.8;
        let slots = free_slots(ship);
        if slots == 0 {
            return None;
        }
        let reach = ship.craft.object.radius;
        let released: Vec<_> = self
            .survey
            .released
            .iter()
            .filter(|(id, _)| !self.is_deferred(**id, now))
            .filter_map(|(&id, released)| Some((environment.item(id)?, released.last_seen)))
            .filter(|(item, released)| {
                wanted_pickup(item, catalog)
                    && item.position.distance_squared(*released) < (SIGHT_RANGE * 0.45).powi(2)
                    && home.distance_squared(item.position) > SIGHT_RANGE.powi(2)
                    && home.distance_squared(item.position)
                        < catalog.miner_spec.operating_radius.powi(2)
            })
            .map(|(item, last_seen)| {
                // The blocking rock may be outside the active area while
                // the miner is docked. A lone piece still near that cut
                // remains eligible for pickup on the way to its next site.
                let unfinished_cut = self.interrupted_pickup_cut.is_some_and(|(id, blocker)| {
                    id == item.id
                        && environment.asteroid(blocker).map_or_else(
                            || item.position.distance_squared(last_seen) < (reach * 1.75).powi(2),
                            |rock| super::clearance::near_catch_terrain(item.position, reach, rock),
                        )
                });
                let beside_rock = unfinished_cut
                    || environment.asteroids().any(|rock| {
                        super::clearance::near_catch_terrain(item.position, reach, rock)
                    });
                (item, beside_rock)
            })
            .collect();
        // Compare one reachable patch of already-released ore with an intact
        // batch. A single piece across the field may need a separate trip.
        released
            .iter()
            .filter_map(|(site, beside_rock)| {
                let mut group: Vec<_> = released
                    .iter()
                    .filter_map(|(item, beside_rock)| {
                        let distance = site.position.distance(item.position);
                        let seconds = if *beside_rock { 8.0_f64 } else { 4.0 };
                        (distance <= SIGHT_RANGE * 0.35).then_some((distance, item.price, seconds))
                    })
                    .collect();
                // A lone piece beside rock can need a separate excavation.
                // The outbound pickup pass can still take it if reachable.
                if *beside_rock && group.len().min(slots) == 1 {
                    return None;
                }
                group.sort_unstable_by(|a, b| {
                    a.0.total_cmp(&b.0)
                        .then_with(|| b.1.total_cmp(&a.1))
                        .then_with(|| a.2.total_cmp(&b.2))
                });
                let (value, work) = group.iter().take(slots).fold(
                    (0.0, 0.0),
                    |(value, work), &(distance, price, seconds)| {
                        (value + price, work + seconds + distance / travel_speed)
                    },
                );
                let rate = departure_rate(value, home.distance(site.position), travel_speed, work);
                Some((site.id, rate))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    }

    pub(super) fn ore_load(
        &self,
        environment: &impl MinerEnvironment,
        ship: ShipMotion,
        slots: usize,
        catalog: &Catalog,
    ) -> OreLoad {
        // Keep the surveyed rocks in world order. Both target searches
        // can reuse this pass without scanning the sector again.
        let mut rocks = Vec::new();
        let mut waiting = HashMap::new();
        for rock in environment.asteroids().filter(|rock| !rock.object.dead) {
            let count: usize = self
                .known_seams(rock, catalog)
                .map(|(_, contents)| contents.iter().filter(|&&ore| wanted(ore, catalog)).count())
                .sum();
            if count > 0 {
                rocks.push(rock.object.id);
                *waiting.entry(rock.source_id).or_default() += count;
            }
        }
        let working_source = self
            .state
            .asteroid_source
            .filter(|source| waiting.contains_key(source));
        let mut load = OreLoad {
            slots,
            released_by_source: HashMap::new(),
            waiting,
            rocks,
            loose: 0,
        };
        let mut local_ore = Vec::new();
        for item in environment.live_items().filter(|item| {
            ship.position.distance_squared(item.position) <= SIGHT_RANGE.powi(2)
                && self.within_work_site(item.position)
                && wanted_pickup(item, catalog)
                && item.position.distance_squared(self.state.home.position)
                    < catalog.miner_spec.operating_radius.powi(2)
        }) {
            // Reserve space only for ore the pickup pilot can still locate.
            let Some(ore) = self
                .survey
                .released
                .get(&item.id)
                .filter(|ore| ore.near_last_sighting(item.position, ship.radius))
            else {
                continue;
            };
            load.loose += 1;
            if let Some(source) = ore.source {
                *load.released_by_source.entry(source).or_default() += 1;
                if working_source == Some(source)
                    && ship.position.distance_squared(item.position)
                        < (ship.model_radius * 7.0).powi(2)
                {
                    local_ore.push(item);
                }
            }
        }
        if slots > 0 && working_source.is_some() && load.enough_loose() {
            // Only stop cutting a known seam for a holdful the miner can
            // collect here. Widely scattered or occluded ore stays in memory
            // for pickup, but does not have to fill a slot on this pass.
            local_ore.retain(|item| environment.clear_view(ship.position, item.position, item.id));
            load.loose = local_ore.len();
            if load.loose >= slots.max(2)
                && let Some(craft) = environment.ship(self.ship_id)
            {
                // A visible piece still needs room for the hull and a hatch.
                load.loose =
                    super::clearance::collectable_ore(ship, craft, &local_ore, environment);
            }
        }
        load
    }

    pub(super) fn remember_pickup_path(
        &mut self,
        item: &Movement,
        ship: ShipMotion,
        environment: &impl MinerEnvironment,
    ) {
        self.deferred.entry(item.ignore_id).or_default().pickup =
            Some(PickupRetry::observe(item.position, ship, environment));
    }

    pub(super) fn is_deferred(&self, id: i64, now: f64) -> bool {
        self.deferred
            .get(&id)
            .is_some_and(|retry| now < retry.after)
    }

    pub(super) fn departure_pickups(
        &self,
        now: f64,
        catalog: &Catalog,
        ship: ShipMotion,
        environment: &impl MinerEnvironment,
        slots: usize,
        destination: Vector,
    ) -> Vec<Movement> {
        if slots == 0 || self.survey.released.is_empty() {
            return Vec::new();
        }
        let active = self.outbound_pickup.map(|(id, _)| id);
        let direction = (destination - ship.position).normalized();
        let distance = ship.position.distance(destination);
        let reach = ship.model_radius;
        let mut pickups: Vec<_> = environment
            .live_items()
            .filter_map(|item| {
                self.survey.released.get(&item.id)?;
                let offset = item.position - ship.position;
                let forward = offset.dot(direction);
                let detour = offset.length() + item.position.distance(destination) - distance;
                let continuing = active == Some(item.id);
                if !wanted_pickup(item, catalog)
                    || self.passed_pickups.contains(&item.id)
                    || self.is_deferred(item.id, now)
                    || offset.length_squared() > (reach * 15.0).powi(2)
                    || forward < -reach
                    || detour > reach * 5.0
                    || !environment.clear_view(ship.position, item.position, item.id)
                    || environment.asteroids().any(|rock| {
                        super::clearance::near_catch_terrain(
                            item.position,
                            item.radius * 1.25,
                            rock,
                        )
                    })
                {
                    return None;
                }
                let cost = target_cost(offset.length() * 0.5 + detour, item.price);
                Some((!continuing, cost, item))
            })
            .collect();
        pickups.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.2.id.cmp(&b.2.id))
        });
        pickups
            .into_iter()
            .take(3)
            .map(|(_, _, item)| {
                environment.pickup_approach(
                    ship,
                    self.state.home.position,
                    Movement::pickup(item.id, item.position, item.velocity),
                    vec![destination],
                )
            })
            .collect()
    }

    pub(super) fn pickup_target(
        &mut self,
        environment: &impl MinerEnvironment,
        motion: ShipMotion,
        radius: f64,
        catalog: &Catalog,
        now: f64,
    ) -> Option<(Movement, Vec<Movement>)> {
        let position = motion.position;
        let candidates: Vec<_> = environment
            .live_items()
            .filter(|item| {
                position.distance_squared(item.position) <= SIGHT_RANGE.powi(2)
                    && self.within_work_site(item.position)
                    && item.position.distance_squared(self.state.home.position) < radius.powi(2)
                    && item.price > 0.0
                    && wanted_pickup(item, catalog)
            })
            .filter(|item| {
                let Some(retry) = self.deferred.get(&item.id) else {
                    return true;
                };
                if now < retry.after {
                    return false;
                }
                now >= retry.after + 120.0
                    || retry.pickup.as_ref().is_none_or(|last| {
                        let path = PickupRetry::observe(item.position, motion, environment);
                        last.different_path(&path, motion.model_radius)
                    })
            })
            .filter(|item| {
                self.state.target_id == Some(item.id)
                    || self
                        .survey
                        .released
                        .get(&item.id)
                        .is_some_and(|ore| ore.near_last_sighting(item.position, motion.radius))
                    || environment.clear_view(position, item.position, item.id)
            })
            .collect();
        let mut ranked: Vec<_> = candidates
            .iter()
            .copied()
            .map(|item| {
                let target = Movement::pickup(item.id, item.position, item.velocity);
                let route = super::clearance::pickup_route_cost(motion, &target, environment);
                let lead = (item.position - position).normalized();
                let drift = (item.velocity - motion.velocity)
                    .dot(lead)
                    .clamp(0.0, 100.0);
                let stayed = if self.state.target_id == Some(item.id) {
                    motion.model_radius * 1.25
                } else {
                    0.0
                };
                let priority = self.survey.released.get(&item.id).map_or(0, |ore| {
                    1 + u8::from(ore.source.is_some() && ore.source == self.state.departure_batch)
                });
                let cost = target_cost((route + drift * 0.7 - stayed).max(0.0), item.price);
                (item, priority, cost)
            })
            .collect();
        ranked.sort_unstable_by(|(a, priority_a, cost_a), (b, priority_b, cost_b)| {
            priority_b
                .cmp(priority_a)
                .then_with(|| cost_a.total_cmp(cost_b))
                .then_with(|| a.id.cmp(&b.id))
        });
        let nearest = ranked.first()?.0;
        let (cargo_value, free_space) = environment.ship(self.ship_id).map_or((0.0, 0), |ship| {
            (ship.mined_cargo_value(), free_slots(ship))
        });
        let home = self.state.home.position;
        let pirate_near = environment.pirate_near(position, catalog.miner_spec.threat_radius);
        let approach = |item: &GameObject| {
            let needs_exit =
                pirate_near && cargo_value + item.price > catalog.pirate_spec.cargo_value_threshold;
            // A nearby second catch can fit in the same pass. With room
            // for a valuable load and a pirate nearby, favor the bay after
            // this pass if the next piece is farther away.
            let followup_range = if needs_exit {
                (motion.model_radius * 3.5).powi(2)
            } else {
                f64::INFINITY
            };
            let next = candidates
                .iter()
                .filter(|other| {
                    free_space > 1
                        && other.id != item.id
                        && item.position.distance_squared(other.position) <= followup_range
                })
                .map(|other| other.position)
                .collect();
            environment.pickup_approach(
                motion,
                home,
                Movement::pickup(item.id, item.position, item.velocity),
                next,
            )
        };
        let tick = (now / catalog.simulation.simulation_step).round() as u64;
        let held = self
            .pilot
            .held_pickup_target(tick)
            .filter(|&item| self.input.cargo_hatch && self.state.target_id == Some(item))
            .and_then(|id| candidates.iter().copied().find(|item| item.id == id));
        // The live pilot will check the remaining maneuver against the
        // actual hatch and nearby geometry. Keep it eligible as the ship
        // accelerates past the range used to start a new alternative pass.
        let target = held.unwrap_or_else(|| {
            self.pickup_order_target(nearest, &candidates, motion, free_space, now, environment)
        });
        let primary = approach(target);
        let target_is_distant =
            position.distance_squared(target.position) > (motion.radius * 3.8).powi(2);
        let close = ranked
            .into_iter()
            .filter(|(item, ..)| item.id != target.id)
            .filter(|(item, ..)| {
                let offset = item.position - position;
                let relative = motion.velocity - item.velocity;
                (offset.length_squared() <= (motion.radius * 2.6).powi(2)
                    && relative.length_squared() <= 43.0_f64.powi(2))
                    || target_is_distant && continuing_pickup_pass(motion, offset, relative)
            })
            .take(2)
            .map(|(item, ..)| approach(item))
            .collect();
        Some((primary, close))
    }

    fn pickup_order_target<'a>(
        &mut self,
        nearest: &'a GameObject,
        candidates: &[&'a GameObject],
        ship: ShipMotion,
        slots: usize,
        now: f64,
        environment: &impl MinerEnvironment,
    ) -> &'a GameObject {
        self.pickup_order
            .retain(|id| candidates.iter().any(|item| item.id == *id));
        let active = self
            .state
            .target_id
            .filter(|target| self.pickup_order.contains(target));
        let planned = active.or_else(|| self.pickup_order.first().copied());
        let previous = planned.and_then(|id| candidates.iter().copied().find(|item| item.id == id));
        let rebase = previous.is_some() && self.pickup_order_uses_hatches && active.is_none();
        let leaving_catch = self.catch_coast_until > 0.0 && now < self.catch_coast_until + 1.1;
        let source = |item: &GameObject| self.survey.released.get(&item.id)?.source;
        if self.pickup_order_uses_hatches
            && self.pickup_order.len() == 1
            && (active.is_none() || leaving_catch)
            && let Some(previous) = previous
            && previous.id != nearest.id
            && nearest.position.distance_squared(ship.position) < (ship.model_radius * 2.6).powi(2)
            && previous.position.distance_squared(ship.position) > (ship.model_radius * 8.5).powi(2)
            && environment.clear_view(ship.position, nearest.position, nearest.id)
            && let Some(id) = source(nearest)
            && source(previous) == Some(id)
        {
            // Rock can briefly hide loose ore as the ship finishes a catch.
            // Take it when it comes back into sight before a long return trip.
            self.pickup_order[0] = nearest.id;
            self.pickup_order_uses_hatches = false;
            return nearest;
        }
        if let Some(previous) = previous
            && (!rebase || self.pickup_order.len() < 2)
        {
            return previous;
        }
        let mut batch: Vec<_> = if rebase {
            // The preceding catch may have used a different mouth or left
            // the ship on the other side of the rock. Plan from its real pose.
            candidates
                .iter()
                .copied()
                .filter(|item| self.pickup_order.contains(&item.id))
                .collect()
        } else {
            let Some(id) = source(nearest).filter(|_| slots >= 2) else {
                return nearest;
            };
            candidates
                .iter()
                .copied()
                .filter(|item| {
                    source(item) == Some(id)
                        && item.position.distance_squared(ship.position)
                            < (ship.model_radius * 10.0).powi(2)
                })
                .collect()
        };
        if !(2..=slots.min(12)).contains(&batch.len()) {
            return previous.unwrap_or(nearest);
        }
        if batch.len() == 2
            && batch[0].position.distance_squared(batch[1].position)
                < (ship.model_radius * 2.0).powi(2)
        {
            // Check the immediate hatches and nearby cuts for two pieces
            // in the same pocket. Route the pair if there is a clear path between them.
            return previous.unwrap_or(nearest);
        }
        batch.sort_unstable_by_key(|item| item.id);
        let home = self.state.home.position;
        let large_batch = batch.len() >= 8;
        let route = environment.ship(self.ship_id).and_then(|craft| {
            super::clearance::pickup_batch_route(
                ship,
                craft,
                &batch,
                home,
                rebase || !large_batch,
                environment,
            )
        });
        if route.is_none()
            && let Some(previous) = previous
        {
            return previous;
        }
        self.pickup_order_uses_hatches = route.is_some();
        if route.is_none() && !large_batch {
            return nearest;
        }
        let route = route.unwrap_or_else(|| {
            let cost = |from: ShipMotion, item: &GameObject| {
                let movement = Movement::pickup(item.id, item.position, item.velocity);
                super::clearance::pickup_route_cost(from, &movement, environment) / 55.0
            };
            PickupRoute {
                items: (0..batch.len()).collect(),
                entry: batch
                    .iter()
                    .map(|item| cost(ship, item) + pickup_departure(ship, item.position) * 0.5)
                    .collect(),
                travel_times: batch
                    .iter()
                    .map(|from| {
                        let origin = ShipMotion {
                            position: from.position,
                            velocity: from.velocity,
                            ..ship
                        };
                        batch.iter().map(|item| cost(origin, item)).collect()
                    })
                    .collect(),
                exit: batch
                    .iter()
                    .map(|item| item.position.distance(home) / 175.0)
                    .collect(),
            }
        });
        let prices = batch
            .iter()
            .any(|item| item.price != batch[0].price)
            .then(|| batch.iter().map(|item| item.price).collect::<Vec<_>>());
        let order = route.order(prices.as_deref(), 0.35);
        self.pickup_order = order.iter().map(|&index| batch[index].id).collect();
        order.first().map_or(nearest, |&first| batch[first])
    }

    pub(super) fn observe_released_ore(
        &mut self,
        position: Vector,
        environment: &impl MinerEnvironment,
    ) {
        self.survey.released.retain(|&id, ore| {
            let Some(item) = environment.item(id) else {
                return false;
            };
            // A piece can drift several hull lengths while the rest of its
            // asteroid is cut. Remember where it was last visible.
            if !item.dead
                && !item.buried
                && item.position.distance_squared(ore.last_seen) > 6.0_f64.powi(2)
                && position.distance_squared(item.position) <= SIGHT_RANGE.powi(2)
                && environment.clear_view(position, item.position, id)
            {
                ore.last_seen = item.position;
            }
            true
        });
    }

    pub(crate) fn waiting_batches(&self) -> impl Iterator<Item = i64> + '_ {
        self.survey.released.values().filter_map(|ore| ore.source)
    }

    #[cfg(all(feature = "benchmark-fixtures", any(test, feature = "test-fixtures")))]
    pub(crate) fn released_ore(&self) -> impl Iterator<Item = (i64, Option<i64>, Vector)> + '_ {
        self.survey
            .released
            .iter()
            .map(|(&id, ore)| (id, ore.source, ore.last_seen))
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn batch_fragment_status(
        &self,
        rock: &Asteroid,
        catalog: &Catalog,
        now: f64,
    ) -> (usize, bool) {
        let seams = self.recorded_seams(rock, catalog).count();
        (seams, seams > 0 && self.is_deferred(rock.object.id, now))
    }

    pub(super) fn asteroid_target<'a>(
        &self,
        environment: &'a impl MinerEnvironment,
        motion: ShipMotion,
        catalog: &Catalog,
        load: &OreLoad,
        source: Option<i64>,
        now: f64,
    ) -> Option<(&'a Asteroid, Vector)> {
        if load.enough_loose() || load.rocks.is_empty() {
            return None;
        }
        let position = motion.position;
        // Include remembered ore beyond the pickup range used by OreLoad.
        let mut pending_by_source = HashMap::<i64, usize>::new();
        if source.is_none() {
            for id in self.waiting_batches() {
                *pending_by_source.entry(id).or_default() += 1;
            }
        }
        load.rocks
            .iter()
            .filter_map(|&id| environment.asteroid(id))
            .filter(|rock| {
                let retry = self.deferred.get(&rock.object.id);
                let reached_new_side =
                    retry
                        .and_then(TargetRetry::cut_position)
                        .is_some_and(|from| {
                            from.distance_squared(position) > (motion.model_radius * 1.8).powi(2)
                        });
                !rock.object.dead
                    && self.within_work_site(rock.object.position)
                    && (retry.is_none_or(|retry| now >= retry.after) || reached_new_side)
                    && source.is_none_or(|id| rock.source_id == id)
                    && rock.object.position.distance(self.state.home.position)
                        < catalog.miner_spec.operating_radius
            })
            .flat_map(|rock| {
                // Limit the preference for resuming a batch to four ship radii.
                let pending = pending_by_source.get(&rock.source_id).copied().unwrap_or(0);
                let waiting = pending.min(5) as f64 * 0.8;
                // Mixed rock holds fewer items. Favor shallow seams there
                // since fewer later cuts will benefit from opening a deep one.
                let depth_cost = if rock.object.resource.is_some_and(|ore| ore > 3) {
                    3.5
                } else {
                    2.0
                };
                self.known_seams(rock, catalog)
                    .filter_map(move |(local, contents)| {
                        let price = ore_value(contents, catalog);
                        let seam = rock.object.position + rotate_point(local, rock.object.rotation);
                        let distance = position.distance(seam);
                        // Resume a distant failed approach once it is back in view.
                        if self.deferred.contains_key(&rock.object.id) && distance > SIGHT_RANGE {
                            return None;
                        }
                        let tool_face = rock.object.position
                            + super::clearance::drill_face(rock, position, local);
                        let travel = tool_face - position;
                        let angle = heading_error(travel.y.atan2(travel.x) - motion.rotation).abs();
                        let turning = angle * motion.model_radius * 1.5;
                        let covered = !environment.clear_view(position, tool_face, rock.object.id);
                        // Choose the nearest ore by the distance to a usable
                        // cutting approach. Keep the sale-value preference small.
                        let route_cost = distance
                            + turning
                            + super::clearance::seam_depth(rock, local) * depth_cost
                            + if covered {
                                motion.model_radius * 2.5
                            } else {
                                0.0
                            };
                        let held = source.is_some()
                            && self.ore_focus.is_some_and(|(id, seam)| {
                                id == rock.source_id
                                    && seam.distance_squared(rock.source_offset + local) < 1e-8
                            });
                        // Resume an interrupted batch when its remaining cut
                        // is nearby, while allowing a visibly easier seam in
                        // the same asteroid to take over from a blocked cut.
                        let continuation = if held && !covered { 1.5 } else { 0.0 };
                        let cost = route_cost - motion.model_radius * (continuation + waiting);
                        let in_progress = load.started(rock.source_id);
                        Some((rock, local, target_cost(cost.max(1.0), price), in_progress))
                    })
            })
            .min_by(|a, b| b.3.cmp(&a.3).then_with(|| a.2.total_cmp(&b.2)))
            .map(|(rock, point, _, _)| (rock, point))
    }

    pub(super) fn reachable_observed_seam<'a>(
        &self,
        environment: &'a impl MinerEnvironment,
        ship: ShipMotion,
        rock: &Asteroid,
        current: Vector,
        (catalog, load): (&Catalog, &OreLoad),
    ) -> Option<(&'a Asteroid, Vector, Vector, DrillApproach)> {
        if load.enough_loose() {
            return None;
        }
        let reach = ship.model_radius * 2.8;
        let cut_face = |body: &Asteroid, seam| {
            body.object.position + super::clearance::drill_face(body, ship.position, seam)
        };
        let held_face = cut_face(rock, current);
        let mut alternatives: Vec<_> = load
            .rocks
            .iter()
            .filter_map(|&id| environment.asteroid(id))
            .filter(|candidate| {
                let object = &candidate.object;
                !object.dead
                    && candidate.source_id == rock.source_id
                    && (ship.velocity - object.velocity).length_squared() <= 39.0_f64.powi(2)
                    && ship.position.distance_squared(object.position)
                        <= (reach + object.radius).powi(2)
            })
            .flat_map(|candidate| {
                let object = &candidate.object;
                self.known_seams(candidate, catalog)
                    .filter_map(move |(point, _)| {
                        if object.id == rock.object.id && point.distance_squared(current) < 1e-8 {
                            return None;
                        }
                        let face = cut_face(candidate, point);
                        let offset = face - ship.position;
                        let distance = offset.length();
                        let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
                        if distance >= reach
                            || object.id == rock.object.id
                                && face.distance_squared(held_face)
                                    < (ship.model_radius * 0.28).powi(2)
                            || turn > 1.35
                            || !environment.clear_view(ship.position, face, object.id)
                        {
                            return None;
                        }
                        Some((distance + turn * ship.model_radius, candidate, point, face))
                    })
            })
            .collect();
        alternatives.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.object.id.cmp(&b.1.object.id))
        });
        alternatives
            .into_iter()
            .take(3)
            .find_map(|(_, candidate, point, face)| {
                let drill = environment.verified_drill_approach(
                    self.ship_id,
                    ship,
                    candidate.object.id,
                    face,
                    None,
                    None,
                )?;
                Some((candidate, point, face, drill))
            })
    }
}

fn departure_rate(value: f64, distance: f64, travel_speed: f64, work: f64) -> f64 {
    value / (2.0 * distance / travel_speed + work).max(1.0)
}

fn free_slots(ship: &Ship) -> usize {
    ship.cargo_space
        .saturating_sub(ship.craft.cargo_contents.len())
}

pub(super) fn wanted_pickup(item: &GameObject, catalog: &Catalog) -> bool {
    item.mined && eligible(item) && item.resource.is_some_and(|ore| wanted(ore, catalog))
}

// Doubling sale value justifies about seven percent more travel.
fn target_cost(distance: f64, price: f64) -> f64 {
    distance / price.max(1.0).powf(0.1)
}

pub(super) fn ore_value(contents: &[i32], catalog: &Catalog) -> f64 {
    contents
        .iter()
        .filter(|&&resource| wanted(resource, catalog))
        .filter_map(|&resource| {
            catalog
                .item_specs
                .get(catalog.item_ids.get(resource as usize)?)?
                .price
        })
        .sum()
}

pub(super) fn wanted(resource: i32, catalog: &Catalog) -> bool {
    catalog
        .miner_spec
        .item_filter
        .as_ref()
        .is_none_or(|id| catalog.item_ids.get(resource as usize) == Some(id))
}

#[cfg(test)]
mod tests {
    use super::super::survey::ScanApproach;
    use super::*;
    use crate::simulation::asteroid::AsteroidProperties;
    use crate::simulation::asteroid_geometry::{AsteroidOutlines, AsteroidSegment};
    use crate::simulation::game_object::ObjectProperties;
    use crate::simulation::polygon::ShapeOutline;

    #[test]
    fn loose_ore_reserves_hold_space_for_a_partial_asteroid_batch() {
        let mut load = OreLoad {
            slots: 4,
            released_by_source: [(10, 2), (11, 1)].into(),
            waiting: [(10, 5), (11, 0)].into(),
            rocks: Vec::new(),
            loose: 3,
        };
        assert!(load.observed(10) >= load.survey_goal(12, false));
        assert_eq!(load.mining_space(), 1);
        assert!(!load.enough_loose());
        load.loose = 4;
        assert!(load.enough_loose());
        // Bringing one of the reserved pieces aboard leaves the same room
        // for mining as it had while that piece was loose.
        load.slots -= 1;
        load.loose -= 1;
        assert!(load.enough_loose());
    }

    #[test]
    fn partial_survey_estimates_do_not_count_as_observed_ore() {
        let mut load = OreLoad {
            slots: 12,
            released_by_source: HashMap::new(),
            waiting: [(10, 4), (11, 7)].into(),
            rocks: Vec::new(),
            loose: 0,
        };
        assert_eq!(load.survey_goal(12, false), 8);
        assert!(load.poor_prospect(10, 2));
        assert!(!load.poor_prospect(10, 3));
        assert_eq!(load.observed(10), 4);
        assert_eq!(load.mining_space(), 12);
        assert!(!load.enough_loose());
        load.loose = 5;
        assert!(!load.poor_prospect(10, 2));
        assert_eq!(load.survey_goal(12, false), 7);
        assert_eq!(load.survey_goal(12, true), 8);
    }

    fn square(x: f64, half: f64) -> ShapeOutline {
        ShapeOutline {
            points: vec![
                [x - half, -half],
                [x + half, -half],
                [x + half, half],
                [x - half, half],
            ],
            edges: None,
        }
    }

    fn rock(id: i64, segments: Option<Vec<AsteroidSegment>>) -> Asteroid {
        Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    shape_outline: Some(square(0.0, 20.0)),
                    radius: Some(29.0),
                    ..Default::default()
                },
                segments,
                ..Default::default()
            },
            &Catalog::load().unwrap(),
            &mut AsteroidOutlines::default(),
        )
    }

    #[test]
    fn a_shallower_seam_is_worth_a_longer_approach_in_mixed_rock() {
        use crate::npc::sector::SectorNpcs;
        use crate::npc::sector::world_access::WorldAccess;
        use crate::npc::test_support::{Fixture, ship_motion};
        use crate::simulation::world::EntityKind;
        use std::sync::Arc;

        let catalog = Arc::new(Catalog::load().unwrap());
        let gold = catalog.item_specs["gold"].resource;
        let motion = ship_motion(&catalog);
        let segment = |x| AsteroidSegment {
            contents: vec![gold],
            health: 8.0,
            max_health: 8.0,
            mass: 20.0,
            outline: square(x, 3.0),
        };
        // The far seam adds 20 m of travel but saves 8 m of drilling.
        for (resource, expected) in [(gold, -6.0), (4, 14.0)] {
            let mut fixture = Fixture::new(Arc::clone(&catalog));
            let mut miner = Controller::restore(1, 2, Default::default());
            let mut asteroid = rock(10, Some(vec![segment(-6.0), segment(14.0)]));
            asteroid.object.position.x = 300.0;
            asteroid.object.resource = Some(resource);
            for x in [-6.0, 14.0] {
                miner.survey.record(&asteroid, Vector::new(x, 0.0), true);
            }
            fixture
                .running
                .world
                .add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
            let mut npcs = SectorNpcs::new(0, &catalog);
            let access = WorldAccess::new(fixture.context(), &mut npcs.access);
            let load = miner.ore_load(&access, motion, 12, &catalog);
            let (_, seam) = miner
                .asteroid_target(&access, motion, &catalog, &load, None, 0.0)
                .unwrap();
            assert_eq!(seam.x, expected);
        }
    }

    #[test]
    fn remembered_ore_can_offset_up_to_four_ship_radii_of_extra_travel() {
        use super::super::survey::ReleasedOre;
        use crate::npc::sector::SectorNpcs;
        use crate::npc::sector::world_access::WorldAccess;
        use crate::npc::test_support::{Fixture, ship_motion};
        use crate::simulation::world::EntityKind;
        use std::sync::Arc;

        let catalog = Arc::new(Catalog::load().unwrap());
        let mut fixture = Fixture::new(Arc::clone(&catalog));
        let mut miner = Controller::restore(1, 2, Default::default());
        let motion = ship_motion(&catalog);
        // Equal turns and identical seams, with the second 3.6 radii farther away.
        for (id, y) in [(10, 300.0), (20, -300.0 - 3.6 * motion.model_radius)] {
            let mut asteroid = rock(id, None);
            asteroid.object.position.y = y;
            asteroid.contents.push(catalog.item_specs["gold"].resource);
            miner.survey.record(&asteroid, Vector::ZERO, true);
            fixture
                .running
                .world
                .add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
        }
        let mut npcs = SectorNpcs::new(0, &catalog);
        let access = WorldAccess::new(fixture.context(), &mut npcs.access);
        let load = miner.ore_load(&access, motion, 12, &catalog);
        let target = |miner: &Controller| {
            let (rock, _) = miner
                .asteroid_target(&access, motion, &catalog, &load, None, 0.0)
                .unwrap();
            rock.object.id
        };
        let remember = |miner: &mut Controller, id, source| {
            miner.survey.released.insert(
                id,
                ReleasedOre {
                    source: Some(source),
                    last_seen: Vector::ZERO,
                },
            );
        };
        for id in 30..34 {
            remember(&mut miner, id, 20);
        }
        assert_eq!(target(&miner), 10);
        remember(&mut miner, 34, 20);
        assert_eq!(target(&miner), 20);
        // A sixth piece cannot cancel the first piece at the nearer source.
        remember(&mut miner, 35, 20);
        remember(&mut miner, 36, 10);
        assert_eq!(target(&miner), 10);
    }

    #[test]
    fn survey_follows_split_fragments_only_for_the_miner_who_observed_them() {
        let segment = |x| AsteroidSegment {
            contents: vec![],
            health: 1.0,
            max_health: 1.0,
            mass: 1.0,
            outline: square(x, 3.0),
        };
        let parent = rock(17, Some(vec![segment(-5.0), segment(5.0)]));
        let mut miner = Controller::restore(1, 2, Default::default());
        let mut other = Controller::restore(3, 4, Default::default());
        miner.survey.record(&parent, Vector::new(5.0, 0.0), false);
        other.survey.record(&parent, Vector::new(-5.0, 0.0), false);
        assert!(!miner.already_surveyed(&parent));
        let mut child = rock(23, Some(vec![segment(0.0)]));
        child.source_id = parent.source_id;
        child.source_offset = Vector::new(5.0, 0.0);
        assert!(miner.already_surveyed(&child));
        assert!(!other.already_surveyed(&child));
        child.source_offset.x = -5.0;
        assert!(!miner.already_surveyed(&child));
        assert!(other.already_surveyed(&child));

        miner.state.prospect = Some(parent.object.position);
        miner.state.asteroid_source = Some(parent.source_id);
        let mut state = serde_json::to_value(miner.state).unwrap();
        assert!(state.get("surveyed").is_none());
        assert!(state.get("prospect").is_none());
        assert!(state.get("asteroid_source").is_none());
        state["surveyed"] = serde_json::json!({"17": [{"x": 5.0, "y": 0.0}]});
        let state = serde_json::from_value(state).unwrap();
        let restored = Controller::restore(1, 2, state);
        child.source_offset.x = 5.0;
        assert!(!restored.already_surveyed(&child));
        assert!(!child.exposed_contents());
        assert!(rock(24, None).exposed_contents());
    }

    #[test]
    fn a_complete_survey_remembers_ore_beyond_the_current_hold_space() {
        let catalog = Catalog::load().unwrap();
        let gold = catalog.item_specs["gold"].resource;
        let segment = |x| AsteroidSegment {
            contents: vec![gold; 3],
            health: 8.0,
            max_health: 8.0,
            mass: 20.0,
            outline: square(x, 3.0),
        };
        let mut asteroid = rock(17, Some(vec![segment(-5.0), segment(5.0)]));
        asteroid.object.position = Vector::new(1800.0, 42.0);
        let mut miner = Controller::restore(1, 2, Default::default());
        miner.survey.record(&asteroid, Vector::new(-5.0, 0.0), true);
        miner.remember_surveyed_asteroid(&asteroid, 12, &catalog);
        assert!(miner.survey.batch(asteroid.source_id).is_none());
        miner.survey.record(&asteroid, Vector::new(5.0, 0.0), true);
        miner.remember_surveyed_asteroid(&asteroid, 5, &catalog);
        let survey = miner.survey.batch(asteroid.source_id).unwrap();
        assert_eq!(survey.position, asteroid.object.position);
        assert_eq!(survey.pieces, 6);
        assert_eq!(
            survey.value,
            6.0 * catalog.item_specs["gold"].price.unwrap()
        );
    }

    #[test]
    fn a_deferred_fragment_still_holds_its_pickups_in_the_batch() {
        let catalog = Catalog::load().unwrap();
        let gold = catalog.item_specs["gold"].resource;
        let segment = |x| AsteroidSegment {
            contents: vec![gold],
            health: 8.0,
            max_health: 8.0,
            mass: 20.0,
            outline: square(x, 3.0),
        };
        let original = rock(10, Some(vec![segment(5.0)]));
        let mut fragment = rock(20, Some(vec![segment(0.0)]));
        fragment.source_id = original.source_id;
        fragment.source_offset.x = 5.0;
        let mut pilot = Controller::restore(1, 2, Default::default());
        pilot.survey.record(&original, Vector::new(5.0, 0.0), true);
        pilot.deferred.entry(20).or_default().failed(2.0);
        assert!(pilot.is_deferred(20, 3.0));
        assert!(pilot.source_has_ore(original.source_id, &catalog, [&fragment].into_iter()));
        fragment.object.dead = true;
        assert!(!pilot.source_has_ore(original.source_id, &catalog, [&fragment].into_iter()));
    }

    #[test]
    fn check_the_pickup_corridor_before_approaching() {
        let obstacle = rock(11, None);
        let position = Vector::new(-500.0, 0.0);
        let blocked = |x| {
            super::super::clearance::blocking_face(
                position,
                10.0,
                &Movement::pickup(22, Vector::new(x, 0.0), Vector::ZERO),
                &obstacle,
            )
            .is_some()
        };
        assert!(blocked(0.0)); // Item enclosed in rock, even from a distance.
        assert!(blocked(22.0)); // Rock blocks the final hatch approach.
        assert!(blocked(-22.0));
        assert!(!blocked(-25.0)); // Near face with room to pass on the exposed side.
        assert!(!blocked(-28.0)); // Rock behind an accessible item.
        assert!(!blocked(-100.0));
        // The same pickup just above the corner will clear the outline before arrival.
        let escaping = Movement::pickup(22, Vector::new(22.0, 18.0), Vector::new(0.0, 25.0));
        assert!(
            super::super::clearance::blocking_face(position, 10.0, &escaping, &obstacle).is_none()
        );
        let movement = Movement {
            position: Vector::new(50.0, 0.0),
            ..Default::default()
        };
        assert!(
            super::super::clearance::blocking_face(
                Vector::new(-50.0, 0.0),
                32.0,
                &movement,
                &obstacle
            )
            .is_some()
        );
        assert!(
            super::super::clearance::blocking_face(
                Vector::new(-50.0, 0.0),
                8.0,
                &movement,
                &obstacle
            )
            .is_none()
        );
    }

    #[test]
    fn a_moving_waypoint_does_not_renew_a_stationary_cut() {
        let mut attempt = TargetAttempt::default();
        let start = Vector::ZERO;
        let waypoint = Vector::new(110.0, 0.0);
        assert!(!attempt.stalled(1, start, waypoint, 100.0, 0, 0.0));
        assert!(!attempt.cut_has_paused(1, 1.5, 1.6));
        assert!(!attempt.stationary_cut(1, start, 40.0, 1.5));
        assert!(attempt.stationary_cut(1, start, 40.0, 1.7));
        assert!(!attempt.stationary_cut(1, Vector::new(0.0, 12.0), 40.0, 1.7));
        assert!(!attempt.stalled(1, start, waypoint * 0.5, 100.0, 0, 5.0));
        assert!(attempt.stalled(1, start, waypoint * 0.1, 100.0, 0, 8.1));
        let advanced = Vector::new(20.0, 0.0);
        assert!(!attempt.stalled(1, advanced, waypoint, 100.0, 0, 8.2));
        assert!(attempt.cut_has_paused(1, 8.2, 1.6));
        assert!(attempt.cut_has_paused(1, 8.2, 4.0));
        assert!(!attempt.stalled(1, advanced, waypoint, 99.0, 0, 16.3));
        assert!(!attempt.cut_has_paused(1, 16.3, 1.6));
        assert!(!attempt.stationary_cut(1, advanced, 40.0, 16.3));
        assert!(attempt.stalled(1, advanced, waypoint, 99.0, 0, 24.4));
        assert!(!attempt.stalled(1, advanced, waypoint, 99.0, 1, 24.4));
        assert!(!attempt.cut_has_paused(1, 24.4, 1.6));
    }

    #[test]
    fn scan_approach_tracks_range_then_alignment_before_deferring() {
        let mut scan = ScanApproach::default();
        assert!(!scan.stalled(7, 500.0, None, 0.0));
        assert!(!scan.stalled(7, 475.0, None, 6.0));
        assert!(!scan.has_aimed_at(7));
        assert!(!scan.stalled(7, 245.0, Some((2.0, 8)), 12.0));
        assert!(scan.has_aimed_at(7));
        assert!(!scan.has_aimed_at(8));
        assert!(!scan.stalled(7, 245.0, Some((1.7, 8)), 18.0));
        assert!(!scan.stalled(7, 245.0, Some((1.9, 7)), 25.0));
        assert!(scan.stalled(7, 245.0, Some((1.86, 7)), 33.1));
        assert!(!scan.stalled(8, 500.0, None, 35.0));
        assert!(scan.stalled(8, 499.0, None, 43.1));
    }

    #[test]
    fn survey_finishes_a_sweep_before_changing_turn_direction() {
        let mut scan = ScanApproach::default();
        let left = Vector::new(1.0, -1.0);
        let right = Vector::new(1.0, 1.0);
        assert!(!scan.stalled(7, 200.0, None, 0.0));
        assert_eq!(
            scan.sweep(7, [Some((left, 0.4)), Some((right, 0.7))]),
            Some((left, 0.4))
        );
        assert_eq!(
            scan.sweep(7, [Some((left, 0.3)), Some((right, 0.1))]),
            Some((left, 0.3))
        );
        assert_eq!(
            scan.sweep(7, [None, Some((right, 0.1))]),
            Some((right, 0.1))
        );
        assert_eq!(
            scan.sweep(8, [Some((left, 0.4)), Some((right, 0.7))]),
            Some((left, 0.4))
        );
    }

    #[test]
    fn repeat_approach_failures_expire_without_losing_surveyed_ore() {
        let mut miner = Controller::restore(1, 2, Default::default());
        let target = rock(7, None);
        miner.survey.record(&target, Vector::ZERO, true);
        miner.defer_target(7, 0.0);
        assert!(miner.is_deferred(7, 29.0));
        assert!(!miner.is_deferred(7, 30.0));
        miner.defer_target(7, 60.0);
        assert!(miner.is_deferred(7, 119.0));
        assert!(!miner.is_deferred(7, 120.0));
        assert!(!miner.deferred[&7].recent(300.0));
        assert!(miner.has_surveyed(&target, Vector::ZERO));
    }
}
