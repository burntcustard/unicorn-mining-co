use super::{Controller, DrillApproach, MinerEnvironment, SurveyedAsteroid};
use crate::npc::collection::pickup_departure;
use crate::npc::collector::eligible;
use crate::npc::flight::{Movement, continuing_pickup_pass};
use crate::npc::perception::SIGHT_RANGE;
use crate::npc::prediction::ShipMotion;
use crate::npc::steering::heading_error;
use crate::objects::ship::Ship;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::asteroid_geometry::center_of;
use crate::simulation::game_object::GameObject;
use crate::simulation::geometry::rotate_point;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;
use std::collections::HashMap;

pub(super) struct SearchBeam {
    pub(super) offset: Vector,
    reach: f64,
    spread: f64,
    corner: f64,
    active: bool,
}

pub(super) struct OreLoad {
    slots: usize,
    released_by_source: HashMap<i64, usize>,
    waiting: HashMap<i64, usize>,
    loose: usize,
}

impl OreLoad {
    pub(super) fn enough_loose(&self) -> bool {
        self.mining_space() == 0
    }

    pub(super) fn mining_space(&self) -> usize {
        self.slots.saturating_sub(self.loose)
    }

    pub(super) fn enough_observed(&self, source: i64) -> bool {
        self.waiting.get(&source).copied().unwrap_or(0) >= self.mining_space()
    }

    pub(super) fn started(&self, source: i64) -> bool {
        self.released_by_source.contains_key(&source)
    }

    pub(super) fn nearly_mined(&self, source: i64) -> bool {
        let released = self.released_by_source.get(&source).copied().unwrap_or(0);
        let remaining = self.waiting.get(&source).copied().unwrap_or(0);
        released >= 6 && (1..=released / 2).contains(&remaining.min(self.mining_space()))
    }
}

impl SearchBeam {
    pub fn heading_for(&self, offset: Vector) -> Option<f64> {
        let distance = offset.length();
        if distance <= self.offset.y.abs() {
            return None;
        }
        let offset_angle = (self.offset.y / distance).asin();
        let projected = distance * offset_angle.cos() - self.offset.x;
        (projected > 0.0 && projected < self.reach - 2.0)
            .then(|| offset.y.atan2(offset.x) - offset_angle)
    }
}

pub(super) fn search_beams(ship: &Ship) -> impl Iterator<Item = SearchBeam> + '_ {
    ship.craft.mounts.iter().filter_map(|mount| {
        let light = mount.module.as_ref().filter(|module| {
            module.spec.behavior == "searchLight"
                && mount.health >= 1.0
                && ship.craft.hulls[mount.hull].present
        })?;
        let beam = light.parts.last()?;
        Some(SearchBeam {
            offset: beam.position,
            reach: light.spec.reach,
            spread: light.spec.spread,
            corner: light.spec.corner,
            active: beam.activation_progress > 0.5,
        })
    })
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
    pub(super) fn stalled(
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
            *self = Self {
                id,
                position,
                waypoint,
                health,
                revision,
                progress_at: now,
                cut_progress_at: if advanced_cut {
                    now
                } else {
                    self.cut_progress_at
                },
                tried_flank: !advanced_cut && self.tried_flank,
            };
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
pub(super) struct ScanApproach {
    id: i64,
    distance: f64,
    facing: f64,
    remaining: usize,
    progress_at: f64,
    sweep_side: Option<usize>,
    viewpoint: Option<(Vector, f64)>,
}

impl ScanApproach {
    pub(super) fn target(&self) -> Option<i64> {
        (self.id != 0).then_some(self.id)
    }

    pub(super) fn set_viewpoint(&mut self, point: Vector, until: f64) {
        self.viewpoint = Some((point, until));
    }

    pub(super) fn viewpoint(&mut self, id: i64, ship: ShipMotion, now: f64) -> Option<Vector> {
        let (point, until) = self.viewpoint.take()?;
        if self.id != id
            || now >= until
            || ship.position.distance_squared(point) <= (ship.model_radius * 0.8).powi(2)
        {
            return None;
        }
        self.viewpoint = Some((point, until));
        Some(point)
    }

    pub(super) fn sweep(
        &mut self,
        id: i64,
        limits: [Option<(Vector, f64)>; 2],
    ) -> Option<(Vector, f64)> {
        if self.id != id {
            self.sweep_side = None;
        }
        let side = self.sweep_side.filter(|&side| limits[side].is_some());
        let side = side.or_else(|| {
            limits
                .into_iter()
                .enumerate()
                .filter_map(|(side, end)| end.map(|(_, angle)| (side, angle)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(side, _)| side)
        })?;
        self.sweep_side = Some(side);
        limits[side]
    }

    pub(super) fn stalled(
        &mut self,
        id: i64,
        distance: f64,
        sweep: Option<(f64, usize)>,
        now: f64,
    ) -> bool {
        // Once within sweep range, lining up the beam is useful progress even
        // if the ship has stopped closing on the asteroid.
        if self.id != id {
            *self = Self {
                id,
                distance,
                facing: f64::INFINITY,
                remaining: usize::MAX,
                progress_at: now,
                sweep_side: self.sweep_side,
                viewpoint: None,
            };
        }
        if sweep.is_none() && distance + 15.0 < self.distance {
            self.distance = distance;
            self.progress_at = now;
        }
        if let Some((angle, remaining)) = sweep
            && (remaining < self.remaining || angle + 0.1 < self.facing)
        {
            self.facing = angle;
            self.remaining = remaining;
            self.progress_at = now;
        }
        now - self.progress_at > 8.0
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
                            && crate::npc::steering::heading_error(rotation - angle).abs() * extent
                                < radius * 0.45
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
        #[derive(Default)]
        struct Batch {
            position: Option<Vector>,
            pieces: usize,
            value: f64,
            excavation: f64,
        }

        let home = self.state.home.position;
        let slots = ship
            .cargo_space
            .saturating_sub(ship.craft.cargo_contents.len());
        let travel_speed = ship.max_speed().max(1.0) * 0.8;
        let mut batches = HashMap::<i64, Batch>::new();
        for rock in environment
            .asteroids()
            .filter(|rock| !rock.object.dead && self.state.seen.contains_key(&rock.source_id))
        {
            let batch = batches.entry(rock.source_id).or_default();
            let position = rock.object.position;
            let range = home.distance_squared(position);
            if range > catalog.miner_spec.operating_radius.powi(2) {
                continue;
            }
            for (seam, contents) in self.known_seams(rock, catalog) {
                batch.pieces += contents
                    .iter()
                    .filter(|&&resource| wanted(resource, catalog))
                    .count();
                batch.value += ore_value(contents, catalog);
                batch.excavation += super::clearance::seam_depth(rock, seam);
                if batch
                    .position
                    .is_none_or(|current| range < home.distance_squared(current))
                {
                    batch.position = Some(position);
                }
            }
        }
        for (&source, survey) in &self.state.surveyed_asteroids {
            if home.distance_squared(survey.position) < catalog.miner_spec.operating_radius.powi(2)
            {
                batches.entry(source).or_insert(Batch {
                    position: Some(survey.position),
                    pieces: survey.pieces,
                    value: survey.value,
                    excavation: survey.excavation,
                });
            }
        }
        batches
            .into_iter()
            .filter(|(_, batch)| {
                slots > 0
                    && batch.pieces > 0
                    && (batch.pieces >= slots.div_ceil(2)
                        || batch.value > catalog.pirate_spec.cargo_value_threshold)
            })
            .filter_map(|(source, batch)| {
                let position = batch.position?;
                let pieces = batch.pieces.min(slots);
                let portion = pieces as f64 / batch.pieces as f64;
                let work = pieces as f64 * 7.0
                    + batch.excavation * portion / ship.craft.object.radius.max(1.0) * 2.0;
                let rate = departure_rate(
                    batch.value * portion,
                    home.distance(position),
                    travel_speed,
                    work,
                );
                Some((source, position, rate))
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
        let slots = ship
            .cargo_space
            .saturating_sub(ship.craft.cargo_contents.len());
        if slots == 0 {
            return None;
        }
        let reach = ship.craft.object.radius;
        let released: Vec<_> = self
            .state
            .released
            .iter()
            .filter(|(id, _)| !self.is_deferred(**id, now))
            .filter_map(|(&id, released)| {
                Some((environment.item(id)?, released.last_seen_position()))
            })
            .filter(|(item, released)| {
                item.mined
                    && eligible(item)
                    && item.resource.is_some_and(|ore| wanted(ore, catalog))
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
        // batch. A single piece across the field may need a whole extra leg.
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
        let mut waiting = HashMap::new();
        for rock in environment.asteroids().filter(|rock| !rock.object.dead) {
            let count: usize = self
                .known_seams(rock, catalog)
                .map(|(_, contents)| contents.iter().filter(|&&ore| wanted(ore, catalog)).count())
                .sum();
            if count > 0 {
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
            loose: 0,
        };
        let mut local_ore = Vec::new();
        for item in environment.live_items().filter(|item| {
            item.mined
                && eligible(item)
                && self.within_work_site(item.position)
                && ship.position.distance_squared(item.position) <= SIGHT_RANGE.powi(2)
                && item.position.distance_squared(self.state.home.position)
                    < catalog.miner_spec.operating_radius.powi(2)
                && item.resource.is_some_and(|ore| wanted(ore, catalog))
        }) {
            let Some(ore) = self.state.released.get(&item.id) else {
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

    pub(super) fn revisit_released_ore(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &impl MinerEnvironment,
        range: f64,
    ) -> Option<Vector> {
        if now < self.ore_viewpoint.1 {
            return self.ore_viewpoint.0.filter(|&point| {
                ((ship.model_radius * 0.7).powi(2)..(range + ship.model_radius * 2.3).powi(2))
                    .contains(&ship.position.distance_squared(point))
            });
        }
        let mut known: Vec<_> = self
            .state
            .released
            .iter()
            .filter(|(id, _)| {
                !self.is_deferred(**id, now) && environment.item(**id).is_some_and(eligible)
            })
            .filter_map(|(&id, ore)| {
                let position = ore.search_position(environment);
                (ship.position.distance_squared(position) <= range.powi(2)
                    && self.within_work_site(position))
                .then_some((id, position))
            })
            .collect();
        known.sort_unstable_by(|&(a, left), &(b, right)| {
            left.distance_squared(ship.position)
                .total_cmp(&right.distance_squared(ship.position))
                .then_with(|| a.cmp(&b))
        });
        let local_reach = ship.model_radius * 10.0;
        let local = known.partition_point(|&(_, position)| {
            ship.position.distance_squared(position) < local_reach.powi(2)
        });
        let viewpoint = super::clearance::ore_viewpoint(ship, &known[..local.min(3)], environment)
            .or_else(|| {
                // Released ore can count toward a full load while it is
                // still outside the reach of a local viewpoint search.
                known[local..]
                    .iter()
                    .map(|&(_, last_seen)| {
                        let outward = (ship.position - last_seen).normalized();
                        last_seen.add_scaled(outward, local_reach * 0.6)
                    })
                    .find(|&point| !environment.pirate_near(point, ship.radius * 2.4))
            });
        self.ore_viewpoint = (viewpoint, now + if viewpoint.is_some() { 7.0 } else { 2.0 });
        viewpoint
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
        if slots == 0 || self.state.released.is_empty() {
            return Vec::new();
        }
        let active = self.outbound_pickup.map(|(id, _)| id);
        let direction = (destination - ship.position).normalized();
        let distance = ship.position.distance(destination);
        let reach = ship.model_radius;
        let mut pickups: Vec<_> = environment
            .live_items()
            .filter_map(|item| {
                self.state.released.get(&item.id)?;
                let offset = item.position - ship.position;
                let forward = offset.dot(direction);
                let detour = offset.length() + item.position.distance(destination) - distance;
                let continuing = active == Some(item.id);
                if !item.mined
                    || !eligible(item)
                    || !item.resource.is_some_and(|ore| wanted(ore, catalog))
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

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn recorded_pickup_retries(
        &self,
    ) -> std::collections::BTreeMap<i64, (f64, Vec<i64>)> {
        self.deferred
            .iter()
            .filter_map(|(&id, retry)| {
                let path = retry.pickup.as_ref()?;
                let rocks = path.rocks.iter().map(|&(id, ..)| id).collect();
                Some((id, (retry.after, rocks)))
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
                catalog.miner_spec.item_filter.as_ref().is_none_or(|id| {
                    catalog
                        .item_specs
                        .get(id)
                        .is_some_and(|spec| item.resource == Some(spec.resource))
                })
            })
            .filter(|item| item.mined && eligible(item) && item.price > 0.0)
            .filter(|item| self.within_work_site(item.position))
            .filter(|item| !self.is_deferred(item.id, now))
            .filter(|item| position.distance_squared(item.position) <= SIGHT_RANGE.powi(2))
            .filter(|item| {
                self.deferred.get(&item.id).is_none_or(|retry| {
                    retry.pickup.as_ref().is_none_or(|last| {
                        now >= retry.after + 120.0
                            || last.different_path(
                                &PickupRetry::observe(item.position, motion, environment),
                                motion.model_radius,
                            )
                    })
                })
            })
            .filter(|item| {
                environment.clear_view(position, item.position, item.id)
                    || self.state.target_id == Some(item.id)
                    || self.state.released.get(&item.id).is_some_and(|known| {
                        known.last_seen_position().distance_squared(item.position)
                            < (motion.radius * 2.0).powi(2)
                    })
            })
            .filter(|item| {
                item.position.distance_squared(self.state.home.position) < radius.powi(2)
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
                (
                    item,
                    target_cost((route + drift * 0.7 - stayed).max(0.0), item.price),
                )
            })
            .collect();
        let priority = |id| {
            self.state.released.get(&id).map_or(0, |ore| {
                1 + u8::from(ore.source.is_some() && ore.source == self.state.departure_batch)
            })
        };
        ranked.sort_unstable_by(|(a, cost_a), (b, cost_b)| {
            priority(b.id)
                .cmp(&priority(a.id))
                .then_with(|| cost_a.total_cmp(cost_b))
                .then_with(|| a.id.cmp(&b.id))
        });
        #[cfg(feature = "benchmark-fixtures")]
        self.pickup_ranking
            .extend(ranked.iter().take(12).map(|(item, cost)| (item.id, *cost)));
        let (cargo_value, free_space) = environment.ship(self.ship_id).map_or((0.0, 0), |ship| {
            (
                ship.mined_cargo_value(),
                ship.cargo_space
                    .saturating_sub(ship.craft.cargo_contents.len()),
            )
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
        let nearest = ranked.first()?.0;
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
            .filter(|(item, _)| item.id != target.id)
            .filter(|(item, _)| {
                let offset = item.position - position;
                let relative = motion.velocity - item.velocity;
                (offset.length_squared() <= (motion.radius * 2.6).powi(2)
                    && relative.length_squared() <= 43.0_f64.powi(2))
                    || target_is_distant && continuing_pickup_pass(motion, offset, relative)
            })
            .take(2)
            .map(|(item, _)| approach(item))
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
        if self.pickup_order_uses_hatches
            && self.pickup_order.len() == 1
            && (active.is_none() || leaving_catch)
            && let Some(previous) = previous
            && previous.id != nearest.id
            && nearest.position.distance_squared(ship.position) < (ship.model_radius * 2.6).powi(2)
            && previous.position.distance_squared(ship.position) > (ship.model_radius * 8.5).powi(2)
            && environment.clear_view(ship.position, nearest.position, nearest.id)
            && self
                .state
                .released
                .get(&nearest.id)
                .and_then(|ore| ore.source)
                .is_some_and(|source| {
                    self.state
                        .released
                        .get(&previous.id)
                        .and_then(|ore| ore.source)
                        == Some(source)
                })
        {
            // Rock can briefly hide loose ore as the ship finishes a catch.
            // Take it when it comes back into sight before a long last leg.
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
            let Some(source) = self
                .state
                .released
                .get(&nearest.id)
                .and_then(|ore| ore.source)
                .filter(|_| slots >= 2)
            else {
                return nearest;
            };
            candidates
                .iter()
                .copied()
                .filter(|item| {
                    self.state.released.get(&item.id).and_then(|ore| ore.source) == Some(source)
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
            // in the same pocket. Route the pair if there is a leg between them.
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
            super::clearance::PickupBatchRoute {
                items: (0..batch.len()).collect(),
                entry: batch
                    .iter()
                    .map(|item| cost(ship, item) + pickup_departure(ship, item.position) * 0.5)
                    .collect(),
                legs: batch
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
        let order = shortest_pickup_order(
            &route.items,
            &route.entry,
            &route.legs,
            &route.exit,
            prices.as_deref(),
        );
        self.pickup_order = order.iter().map(|&index| batch[index].id).collect();
        order.first().map_or(nearest, |&first| batch[first])
    }

    pub(super) fn observe_released_ore(
        &mut self,
        position: Vector,
        environment: &impl MinerEnvironment,
    ) {
        self.state.released.retain(|&id, ore| {
            let Some(item) = environment.item(id) else {
                return false;
            };
            // A piece can drift several hull lengths while the rest of its
            // asteroid is cut. Remember where it was last visible.
            if !item.dead
                && !item.buried
                && item.position.distance_squared(ore.last_seen_position()) > 6.0_f64.powi(2)
                && position.distance_squared(item.position) <= SIGHT_RANGE.powi(2)
                && environment.clear_view(position, item.position, id)
            {
                ore.last_seen = Some(item.position);
                // Loose ore can be carried by a turning asteroid. Remember
                // that surface when it was visible and moving with the ore.
                let surface = environment
                    .asteroids()
                    .filter(|rock| {
                        !rock.decaying()
                            && super::clearance::near_catch_terrain(
                                item.position,
                                item.radius + 6.0,
                                rock,
                            )
                    })
                    .filter_map(|rock| {
                        let body = &rock.object;
                        let offset = item.position - body.position;
                        let surface_velocity =
                            body.velocity + Vector::new(-offset.y, offset.x) * body.spin;
                        let relative_speed = (item.velocity - surface_velocity).length_squared();
                        (relative_speed < 12.0_f64.powi(2)).then_some((
                            relative_speed,
                            rock,
                            offset,
                        ))
                    })
                    .min_by(|a, b| {
                        a.0.total_cmp(&b.0)
                            .then_with(|| a.1.object.id.cmp(&b.1.object.id))
                    })
                    .map(|(_, rock, offset)| (rock, rotate_point(offset, -rock.object.rotation)));
                ore.last_rock = surface.map(|(rock, local)| (rock.object.id, local));
                ore.source_anchor = surface.and_then(|(rock, local)| {
                    (ore.source == Some(rock.source_id)).then_some(local + rock.source_offset)
                });
            }
            true
        });
    }

    pub(super) fn observe_exposed_ore(
        &mut self,
        ship: &Ship,
        environment: &impl MinerEnvironment,
        catalog: &Catalog,
    ) {
        let object = &ship.craft.object;
        for rock in environment.asteroids().filter(|rock| {
            !rock.object.dead
                && rock.exposed_contents()
                && object.position.distance_squared(rock.object.position) <= SIGHT_RANGE.powi(2)
                && rock
                    .contents
                    .iter()
                    .any(|&resource| wanted(resource, catalog))
        }) {
            let local = center_of(rock.outline());
            let world = rock.object.position + rotate_point(local, rock.object.rotation);
            if environment.clear_view(object.position, world, rock.object.id) {
                remember(&mut self.state.seen, rock, local);
            }
        }
    }

    pub(super) fn observe_illuminated_ore(
        &mut self,
        ship: &Ship,
        environment: &impl MinerEnvironment,
        catalog: &Catalog,
    ) {
        let object = &ship.craft.object;
        for light in search_beams(ship).filter(|light| light.active) {
            let origin = object.position + rotate_point(light.offset, object.rotation);
            for rock in environment.asteroids().filter(|r| {
                !r.object.dead
                    && !r.exposed_contents()
                    && origin.distance_squared(r.object.position)
                        <= (light.reach + r.object.radius).powi(2)
            }) {
                for part in rock.segments().into_iter().flatten() {
                    let local = center_of(&part.outline);
                    let world = rock.object.position + rotate_point(local, rock.object.rotation);
                    let beam = rotate_point(world - origin, -object.rotation);
                    if inside_beam(beam, light.reach, light.spread, light.corner)
                        && environment.clear_view(origin, world, rock.object.id)
                    {
                        remember(&mut self.state.surveyed, rock, local);
                        if part.contents.iter().any(|&r| wanted(r, catalog)) {
                            remember(&mut self.state.seen, rock, local);
                        }
                    }
                }
                self.remember_surveyed_asteroid(rock, ship.cargo_space, catalog);
            }
        }
    }

    fn remember_surveyed_asteroid(&mut self, rock: &Asteroid, capacity: usize, catalog: &Catalog) {
        let object = &rock.object;
        if object.id != rock.source_id
            || self.state.surveyed_asteroids.contains_key(&object.id)
            || !self.state.seen.contains_key(&object.id)
            || object.velocity.length_squared() > 16.0_f64.powi(2)
            || !self.already_surveyed(rock)
        {
            return;
        }
        let mut survey = SurveyedAsteroid {
            position: object.position,
            pieces: 0,
            value: 0.0,
            excavation: 0.0,
        };
        for (point, contents) in self.known_seams(rock, catalog) {
            survey.pieces += contents.iter().filter(|&&ore| wanted(ore, catalog)).count();
            survey.value += ore_value(contents, catalog);
            survey.excavation += super::clearance::seam_depth(rock, point);
        }
        if survey.pieces >= capacity.div_ceil(2)
            || survey.value > catalog.pirate_spec.cargo_value_threshold
        {
            self.state.surveyed_asteroids.insert(object.id, survey);
        }
    }

    pub(super) fn remember_remaining_ore(
        &mut self,
        environment: &impl MinerEnvironment,
        source: i64,
        catalog: &Catalog,
    ) {
        let previous = self.state.surveyed_asteroids.remove(&source);
        let mut remaining = SurveyedAsteroid {
            position: previous.map_or(Vector::ZERO, |survey| survey.position),
            pieces: 0,
            value: 0.0,
            excavation: 0.0,
        };
        for rock in environment
            .asteroids()
            .filter(|rock| rock.source_id == source && !rock.object.dead)
        {
            for (point, contents) in self.known_seams(rock, catalog) {
                if remaining.pieces == 0 && previous.is_none() {
                    remaining.position = rock.object.position;
                }
                remaining.pieces += contents.iter().filter(|&&ore| wanted(ore, catalog)).count();
                remaining.value += ore_value(contents, catalog);
                remaining.excavation += super::clearance::seam_depth(rock, point);
            }
        }
        if remaining.pieces > 0 {
            self.state.surveyed_asteroids.insert(source, remaining);
        }
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn survey_progress(&self, rock: &Asteroid) -> Option<[usize; 2]> {
        let count = rock.segments()?.len();
        Some([count - self.unsurveyed(rock).count(), count])
    }

    pub(super) fn already_surveyed(&self, rock: &Asteroid) -> bool {
        !rock.exposed_contents() && self.unsurveyed(rock).next().is_none()
    }

    fn has_surveyed(&self, rock: &Asteroid, local: Vector) -> bool {
        let point = rock.source_offset + local;
        self.state
            .surveyed
            .get(&rock.source_id)
            .is_some_and(|points| points.iter().any(|p| p.distance_squared(point) < 1e-8))
    }

    pub(super) fn known_seams<'a>(
        &'a self,
        rock: &'a Asteroid,
        catalog: &'a Catalog,
    ) -> impl Iterator<Item = (Vector, &'a [i32])> + 'a {
        self.state
            .seen
            .get(&rock.source_id)
            .into_iter()
            .flatten()
            .filter_map(move |&point| {
                let local = point - rock.source_offset;
                // Follow a previously illuminated seam through a split. A
                // released seam no longer belongs to any surviving segment.
                let matches = |center: Vector, contents: &[i32]| {
                    center.distance_squared(local) < 1e-8
                        && contents.iter().any(|&resource| wanted(resource, catalog))
                };
                let contents = if let Some(parts) = rock.segments() {
                    &parts
                        .iter()
                        .find(|part| matches(center_of(&part.outline), &part.contents))?
                        .contents
                } else if matches(center_of(rock.outline()), &rock.contents) {
                    &rock.contents
                } else {
                    return None;
                };
                Some((local, contents.as_slice()))
            })
    }

    #[cfg(any(test, feature = "benchmark-fixtures"))]
    pub(crate) fn source_has_ore<'a>(
        &self,
        source: i64,
        catalog: &Catalog,
        mut rocks: impl Iterator<Item = &'a Asteroid>,
    ) -> bool {
        rocks.any(|rock| {
            rock.source_id == source
                && !rock.object.dead
                && self.known_seams(rock, catalog).next().is_some()
        })
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn waiting_batches(&self) -> impl Iterator<Item = i64> + '_ {
        self.state.released.values().filter_map(|ore| ore.source)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn released_ore(&self) -> impl Iterator<Item = (i64, Option<i64>, Vector)> + '_ {
        self.state
            .released
            .iter()
            .map(|(&id, ore)| (id, ore.source, ore.last_seen_position()))
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn batch_fragment_status(
        &self,
        rock: &Asteroid,
        catalog: &Catalog,
        now: f64,
    ) -> (usize, bool) {
        let seams = self.known_seams(rock, catalog).count();
        (seams, seams > 0 && self.is_deferred(rock.object.id, now))
    }

    pub(super) fn unsurveyed<'a>(
        &'a self,
        rock: &'a Asteroid,
    ) -> impl Iterator<Item = Vector> + 'a {
        rock.segments()
            .into_iter()
            .flatten()
            .map(|part| center_of(&part.outline))
            .filter(|&local| !self.has_surveyed(rock, local))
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
        if load.enough_loose() {
            return None;
        }
        let position = motion.position;
        let mut pending_by_source = HashMap::<i64, usize>::new();
        if source.is_none() {
            for id in self.state.released.values().filter_map(|ore| ore.source) {
                *pending_by_source.entry(id).or_default() += 1;
            }
        }
        environment
            .asteroids()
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
                let pending = pending_by_source.get(&rock.source_id).copied().unwrap_or(0);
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
                        let angle = crate::npc::steering::heading_error(
                            travel.y.atan2(travel.x) - motion.rotation,
                        )
                        .abs();
                        let turning = angle * motion.model_radius * 0.75;
                        let covered = !environment.clear_view(position, tool_face, rock.object.id);
                        // Choose the nearest ore by the distance to a usable
                        // cutting approach. Keep the sale-value preference small.
                        let route_cost = distance
                            + turning
                            + super::clearance::seam_depth(rock, local) * 2.0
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
                        let waiting = pending.min(5) as f64 * 0.8;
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
        let mut alternatives: Vec<_> = environment
            .asteroids()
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

// Children retain their parent's axes; fracture rounding only changes the low
// bits of segment centers. Keep the memory even when a region streams out.
fn remember(memory: &mut HashMap<i64, Vec<Vector>>, rock: &Asteroid, local: Vector) {
    let points = memory.entry(rock.source_id).or_default();
    let point = rock.source_offset + local;
    if !points.iter().any(|p| p.distance_squared(point) < 1e-8) {
        points.push(point);
    }
}

fn departure_rate(value: f64, distance: f64, travel_speed: f64, work: f64) -> f64 {
    value / (2.0 * distance / travel_speed + work).max(1.0)
}

/// Choose the least expensive order across one complete released batch.
fn shortest_pickup_order(
    items: &[usize],
    entry: &[f64],
    legs: &[Vec<f64>],
    end: &[f64],
    prices: Option<&[f64]>,
) -> Vec<usize> {
    let poses = entry.len();
    let full = items.iter().fold(0_usize, |mask, &item| mask | (1 << item));
    let mut weights = vec![1.0; full + 1];
    // Every item left outside can drift away or be lost to an interrupted
    // collection pass. Compare earlier catches even when they all sell for
    // the same price, while still counting the time to finish the route.
    let total = prices.map_or(f64::from(full.count_ones()), |prices| {
        prices
            .iter()
            .enumerate()
            .filter(|(item, _)| full & (1 << item) != 0)
            .map(|(_, price)| price)
            .sum()
    });
    let value_weight = 0.35;
    weights[0] += value_weight;
    for visited in 1..=full {
        let index = visited.trailing_zeros() as usize;
        let value = prices.map_or(1.0, |prices| prices[index]);
        weights[visited] = weights[visited ^ (1 << index)] - value_weight * value / total.max(1.0);
    }
    let mut times = vec![f64::INFINITY; (full + 1) * poses];
    let mut from = vec![None; times.len()];
    for (index, &time) in entry.iter().enumerate() {
        times[(1 << items[index]) * poses + index] = time * weights[0];
    }
    for (visited, &weight) in weights.iter().enumerate().take(full).skip(1) {
        for last in 0..poses {
            let time = times[visited * poses + last];
            if !time.is_finite() {
                continue;
            }
            for (next, &leg) in legs[last].iter().enumerate() {
                let bit = 1 << items[next];
                if visited & bit != 0 {
                    continue;
                }
                let joint = (visited | bit) * poses + next;
                let arrival = time + leg * weight;
                if arrival < times[joint] {
                    times[joint] = arrival;
                    from[joint] = Some(last);
                }
            }
        }
    }
    let last = (0..poses).min_by(|&a, &b| {
        (times[full * poses + a] + end[a]).total_cmp(&(times[full * poses + b] + end[b]))
    });
    let mut order = Vec::with_capacity(full.count_ones() as usize);
    let mut visited = full;
    let mut last = last;
    while let Some(index) = last {
        order.push(items[index]);
        last = from[visited * poses + index];
        visited ^= 1 << items[index];
    }
    order.reverse();
    order
}

// Doubling sale value justifies about seven percent more travel.
fn target_cost(distance: f64, price: f64) -> f64 {
    distance / price.max(1.0).powf(0.1)
}

fn ore_value(contents: &[i32], catalog: &Catalog) -> f64 {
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

// The Search Light model has straight sides and clipped corners at its far end.
fn inside_beam(point: Vector, reach: f64, spread: f64, corner: f64) -> bool {
    let shoulder = reach - corner;
    if point.x <= 0.0 || point.x > reach || shoulder <= 0.0 {
        return false;
    }
    let width = if point.x < shoulder {
        spread * point.x / shoulder
    } else {
        spread - (point.x - shoulder)
    };
    point.y.abs() <= width
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::asteroid::AsteroidProperties;
    use crate::simulation::asteroid_geometry::{AsteroidOutlines, AsteroidSegment};
    use crate::simulation::game_object::ObjectProperties;
    use crate::simulation::polygon::ShapeOutline;

    #[test]
    fn a_pickup_order_avoids_a_costly_return_through_the_field() {
        let legs = vec![
            vec![0.0, 8.0, 9.0],
            vec![1.0, 0.0, 1.0],
            vec![1.0, 3.0, 0.0],
        ];
        assert_eq!(
            shortest_pickup_order(&[0, 1, 2], &[1.0, 2.0, 5.0], &legs, &[0.0; 3], None),
            vec![1, 2, 0]
        );
    }

    #[test]
    fn a_long_pickup_order_brings_the_more_valuable_piece_in_first() {
        let legs = vec![vec![0.0, 3.0], vec![3.0, 0.0]];
        assert_eq!(
            shortest_pickup_order(&[0, 1], &[1.0, 1.0], &legs, &[0.0; 2], Some(&[30.0, 80.0])),
            vec![1, 0],
        );
    }

    #[test]
    fn a_quick_first_catch_can_outweigh_a_slightly_longer_route() {
        let legs = vec![vec![0.0, 3.2], vec![1.0, 0.0]];
        assert_eq!(
            shortest_pickup_order(&[0, 1], &[1.0, 3.0], &legs, &[0.0; 2], None),
            vec![0, 1],
        );
    }

    #[test]
    fn a_different_hatch_pose_can_make_the_rest_of_the_pickup_route_shorter() {
        let legs = vec![
            vec![0.0, 0.0, 10.0, 1.0],
            vec![0.0, 0.0, 1.0, 6.0],
            vec![8.0, 8.0, 0.0, 1.0],
            vec![8.0, 9.0, 8.0, 0.0],
        ];
        assert_eq!(
            shortest_pickup_order(&[0, 0, 1, 2], &[0.2, 0.9, 4.0, 5.0], &legs, &[0.0; 4], None),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn loose_ore_reserves_hold_space_for_a_partial_asteroid_batch() {
        let mut load = OreLoad {
            slots: 4,
            released_by_source: [(10, 2), (11, 1)].into(),
            waiting: [(10, 5), (11, 0)].into(),
            loose: 3,
        };
        assert!(load.enough_observed(10));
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
    fn keep_trying_the_last_needed_cut_with_most_of_the_hold_already_loose() {
        let mut load = OreLoad {
            slots: 11,
            released_by_source: [(10, 8), (11, 1)].into(),
            waiting: [(10, 7), (11, 1)].into(),
            loose: 9,
        };
        assert!(load.nearly_mined(10));
        assert!(!load.nearly_mined(11));
        load.slots -= 2;
        assert!(!load.nearly_mined(10));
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
    fn surveyed_segments_survive_recentring_new_ids_and_pilot_restore() {
        let segment = |x| AsteroidSegment {
            contents: vec![],
            health: 1.0,
            max_health: 1.0,
            mass: 1.0,
            outline: square(x, 3.0),
        };
        let parent = rock(17, Some(vec![segment(-5.0), segment(5.0)]));
        let mut miner = Controller::restore(1, 2, Default::default());
        remember(&mut miner.state.surveyed, &parent, Vector::new(5.0, 0.0));
        assert!(!miner.already_surveyed(&parent));
        let mut child = rock(23, Some(vec![segment(0.0)]));
        child.source_id = parent.source_id;
        child.source_offset = Vector::new(5.0, 0.0);
        let state = serde_json::from_value(serde_json::to_value(miner.state).unwrap()).unwrap();
        let restored = Controller::restore(1, 2, state);
        assert!(restored.already_surveyed(&child));
        child.source_offset.x = -5.0;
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
        for memory in [&mut miner.state.surveyed, &mut miner.state.seen] {
            remember(memory, &asteroid, Vector::new(-5.0, 0.0));
        }
        miner.remember_surveyed_asteroid(&asteroid, 12, &catalog);
        assert!(miner.state.surveyed_asteroids.is_empty());
        for memory in [&mut miner.state.surveyed, &mut miner.state.seen] {
            remember(memory, &asteroid, Vector::new(5.0, 0.0));
        }
        miner.remember_surveyed_asteroid(&asteroid, 5, &catalog);
        let state: super::super::State =
            serde_json::from_value(serde_json::to_value(miner.state).unwrap()).unwrap();
        let survey = state.surveyed_asteroids[&17];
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
        remember(&mut pilot.state.seen, &original, Vector::new(5.0, 0.0));
        pilot.deferred.entry(20).or_default().failed(2.0);
        assert!(pilot.is_deferred(20, 3.0));
        assert!(pilot.source_has_ore(original.source_id, &catalog, [&fragment].into_iter()));
        fragment.object.dead = true;
        assert!(!pilot.source_has_ore(original.source_id, &catalog, [&fragment].into_iter()));

        let previous: super::super::ReleasedOre =
            serde_json::from_str(r#"{"x": 10.0, "y": 20.0}"#).unwrap();
        assert_eq!(previous.last_seen_position(), Vector::new(10.0, 20.0));
        assert_eq!(previous.source, None);
        assert_eq!(previous.source_anchor, None);
    }

    #[test]
    fn check_the_pickup_corridor_before_approaching() {
        let obstacle = rock(11, None);
        let position = Vector::new(-500.0, 0.0);
        let blocked = |x| {
            super::super::blocking_face(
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
        assert!(super::super::blocking_face(position, 10.0, &escaping, &obstacle).is_none());
        let movement = Movement {
            position: Vector::new(50.0, 0.0),
            ..Default::default()
        };
        assert!(
            super::super::blocking_face(Vector::new(-50.0, 0.0), 32.0, &movement, &obstacle)
                .is_some()
        );
        assert!(
            super::super::blocking_face(Vector::new(-50.0, 0.0), 8.0, &movement, &obstacle)
                .is_none()
        );
    }

    #[test]
    fn ore_approach_cuts_a_foreground_wall_within_horn_reach() {
        let wall = rock(11, None);
        let from = Vector::new(-30.0, 0.0);
        let mut approach = Movement {
            position: Vector::new(12.0, 0.0),
            drilling: true,
            ..Default::default()
        };
        let face = super::super::blocking_face(from, 10.0, &approach, &wall).unwrap();
        assert!(face.distance(from) < 20.0);
        approach.position = Vector::new(-30.0, 42.0);
        assert!(super::super::blocking_face(from, 10.0, &approach, &wall).is_none());
    }

    #[test]
    fn price_breaks_close_travel_choices() {
        assert!(target_cost(105.0, 80.0) < target_cost(100.0, 40.0));
        assert!(target_cost(115.0, 80.0) > target_cost(100.0, 40.0));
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
        assert!(!scan.stalled(7, 245.0, Some((2.0, 8)), 12.0));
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
        miner.state.seen.insert(7, vec![Vector::ZERO]);
        miner.defer_target(7, 0.0);
        assert!(miner.is_deferred(7, 29.0));
        assert!(!miner.is_deferred(7, 30.0));
        miner.defer_target(7, 60.0);
        assert!(miner.is_deferred(7, 119.0));
        assert!(!miner.is_deferred(7, 120.0));
        assert!(!miner.deferred[&7].recent(300.0));
        assert_eq!(miner.state.seen[&7], [Vector::ZERO]);
    }

    #[test]
    fn scan_uses_the_lamp_footprint_including_its_clipped_tip() {
        let lit = |x, y| inside_beam(Vector::new(x, y), 100.0, 12.0, 4.0);
        assert!(lit(48.0, 6.0));
        assert!(!lit(48.0, 6.1));
        assert!(lit(100.0, -8.0));
        assert!(!lit(100.0, -8.1));
        assert!(!lit(101.0, 0.0));
        assert!(!lit(-5.0, 0.0));
    }

    #[test]
    fn sweep_checks_range_from_the_installed_lamp() {
        let beam = SearchBeam {
            offset: Vector::new(15.0, -8.0),
            reach: 400.0,
            spread: 35.0,
            corner: 10.0,
            active: true,
        };
        let offset = Vector::new(320.0, 80.0);
        let heading = beam.heading_for(offset).unwrap();
        let point = rotate_point(offset, -heading) - beam.offset;
        assert!(point.y.abs() < 1e-8);
        assert!(inside_beam(point, beam.reach, beam.spread, beam.corner));
        assert!(beam.heading_for(Vector::new(435.0, 0.0)).is_none());
    }
}
