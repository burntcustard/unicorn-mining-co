//! Generate offers from station profiles without opening distant simulations.

mod convoy;

use crate::game_session::sector_transit::sector_offset;
use crate::objects::mission::MissionTerms;
use crate::protocol::MapMarker;
use crate::simulation::region_manager::RegionManager;
use crate::specs::missions::{CountRange, Destination, MissionSpec, Shipment};

use super::board::{Route, routes};
use super::*;

pub(super) const BOARD_SIZE: usize = 7;

fn count(range: &CountRange, random: &mut SeededRandom) -> usize {
    range.min + (random.next_float() * (range.max - range.min + 1) as f64) as usize
}

impl Destination {
    fn station<'a>(
        self,
        stations: impl Iterator<Item = &'a MapMarker>,
        arrival: Vector,
        rotation: usize,
    ) -> Option<&'a MapMarker> {
        let distance = |station: &&MapMarker| station.position.distance_squared(arrival) as u64;
        match self {
            Self::Nearest => stations.min_by_key(distance),
            Self::Farthest => stations.max_by_key(distance),
            Self::Any => {
                let mut stations: Vec<_> = stations.collect();
                stations.sort_by_key(distance);
                Some(stations[rotation.checked_rem(stations.len())?])
            }
        }
    }
}

impl From<&MissionSpec> for MissionTerms {
    fn from(spec: &MissionSpec) -> Self {
        Self {
            title: spec.title.clone(),
            short_description: spec.short_description.clone(),
            faction: spec.faction.clone(),
            time_limit_minutes: spec.time_limit_minutes,
        }
    }
}

impl survey::Site {
    pub(super) fn assignment(self, required: usize, risk: bool) -> Objective {
        Objective::Survey {
            required,
            scanned: 0,
            arrived: false,
            range: self.range,
            targets: Vec::new(),
            positions: Vec::new(),
            ore_targets: Vec::new(),
            excluded: Vec::new(),
            found_ore: false,
            arrival: self.arrival,
            distance: self.distance,
            risk,
            raid: risk,
            coverage: Default::default(),
        }
    }
}

// Diamond and opal are inclusions in mixed fields. Check the generated contents
// instead of sending the pilot to a field that cannot fill the order.
fn prospect(
    regions: &mut RegionManager,
    arrival: Vector,
    resource: i32,
    required: usize,
    distance: f64,
) -> Option<Vector> {
    let mut fields = regions.fields(arrival, distance);
    fields.retain(|f| f.resource == resource || f.resource > 3);
    fields.sort_by_key(|f| {
        (
            f.resource != resource,
            f.position.distance_squared(arrival) as u64,
        )
    });
    for field in fields {
        let rocks = regions.field_asteroids(&field);
        let matching = rocks
            .iter()
            .flat_map(|rock| &rock.contents)
            .filter(|&&ore| ore == resource);
        if matching.take(required).count() == required {
            return Some(field.position);
        }
    }
    None
}

pub(super) fn profile(seed: u32) -> &'static [Difficulty] {
    use Difficulty::*;
    match seed % 5 {
        0 => &[Easy, Medium],
        2 => &[Medium, Hard],
        _ => &[Easy, Medium, Hard],
    }
}

struct Plan<'a> {
    spec: &'a MissionSpec,
    variant: usize,
    previous: Option<Vector>,
}

struct Issuer {
    id: i64,
    index: usize,
    name: String,
    position: Vector,
    offset: i64,
    round: u64,
    routes: Vec<(usize, Route)>,
}

impl Sectors {
    pub(super) fn ensure_station_offers(&mut self, index: usize, origin: i64, catalog: &Catalog) {
        if self[index].station_offers.contains_key(&origin) {
            self.check_asteroid_offers(index, origin, catalog, None);
            return;
        }
        let start = &mut self[index];
        let offset = start.regions.id_offset;
        let seed = start.sector.seed ^ origin as u32;
        let starter = start.sector.id == catalog.starting_sector_id
            && start
                .regions
                .nearest_station(Vector::ZERO)
                .is_some_and(|s| i64::from(s.id) + offset == origin);
        let tiers = if starter {
            &[Difficulty::Easy, Difficulty::Medium][..]
        } else {
            profile(seed)
        };
        self.generate_station_offers(
            index,
            origin,
            catalog,
            tiers,
            starter,
            self[index].offer_round,
        );
    }

    // Mining can invalidate an unclaimed offer between LIST and ACCEPT.
    // In that case the old ID must never accept the replacement on a stale click.
    pub(super) fn check_asteroid_offers(
        &mut self,
        index: usize,
        origin: i64,
        catalog: &Catalog,
        accept: Option<&str>,
    ) {
        let Some(mut offers) = self[index].station_offers.remove(&origin) else {
            return;
        };
        offers.retain_mut(|job| {
            if accept.is_some_and(|id| id != job.id) {
                return true;
            }
            let target = self.index_of(&job.destination).unwrap();
            let runtime = self.runtimes[target].as_mut();
            let valid = match job.objective {
                Objective::Clear { .. } => {
                    runtime.is_none_or(|sector| job.refill_lane(sector).is_ok())
                }
                Objective::Survey { required, .. } => {
                    let sector = &self.map.sectors[target];
                    let mut generated;
                    let regions = if let Some(runtime) = runtime {
                        &mut runtime.regions.procedural
                    } else if accept.is_some() {
                        generated = RegionManager::new(sector.seed, catalog, Some(sector));
                        &mut generated
                    } else {
                        // An unvisited sector has no removals. Saved sectors load at startup.
                        return true;
                    };
                    let center = job.waypoint.unwrap();
                    if accept.is_some() {
                        let offset = sector_offset(target, &sector.id, catalog);
                        survey::mark(regions, offset, center, &mut job.objective)
                    } else {
                        survey::available(regions, center, required)
                    }
                }
                _ => return true,
            };
            if valid {
                return true;
            }
            let Some(replacement) = self.replace_offer(index, job, catalog) else {
                return false;
            };
            *job = replacement;
            true
        });
        self[index].station_offers.insert(origin, offers);
    }

    fn replace_offer(&mut self, index: usize, job: &Mission, catalog: &Catalog) -> Option<Mission> {
        let origin = job.origin;
        let sector = &mut self[index];
        sector.retired_offers.insert(job.id.clone());
        // Each retirement advances the serial, including after a restart. The
        // suffix keeps replacements separate from the initial planning slots.
        let serial = sector.retired_offers.len();
        let round = sector.offer_round;
        let mut random = SeededRandom::new(f64::from(
            sector.sector.seed ^ origin as u32 ^ round as u32 ^ serial as u32,
        ));
        let issuer = self.issuer(index, origin, catalog, round);
        // Prefer the same kind of work, then other jobs at that difficulty.
        let spec = job.spec(catalog);
        let mut plans = std::iter::once(spec).chain(catalog.mission_specs.iter().filter(|other| {
            other.difficulty == spec.difficulty
                && std::mem::discriminant(&other.task) != std::mem::discriminant(&spec.task)
        }));
        plans.find_map(|spec| {
            let plan = Plan {
                spec,
                variant: 0,
                previous: job.waypoint,
            };
            let mut replacement = issuer.generate(self, catalog, plan, serial, &mut random)?;
            replacement.id.push_str("-replacement");
            Some(replacement)
        })
    }

    fn issuer(&mut self, index: usize, origin: i64, catalog: &Catalog, round: u64) -> Issuer {
        let start = &mut self[index];
        let offset = start.regions.id_offset;
        let (name, position) = if let Some(entity) = start.running.world.entity(origin) {
            let station = entity.model.object();
            (station.name.clone(), station.position)
        } else {
            // A viewer can inspect the board before anyone streams the station.
            let marker = start
                .regions
                .procedural
                .map_stations()
                .iter()
                .find(|station| station.id + offset == origin)
                .expect("known issuing station");
            (
                catalog.station_specs[&marker.definition_id].name.clone(),
                marker.position,
            )
        };
        Issuer {
            id: origin,
            index,
            name,
            position,
            offset,
            round,
            routes: routes(&self.map, index, position)
                .into_iter()
                .enumerate()
                .filter_map(|(i, route)| route.map(|route| (i, route)))
                .collect(),
        }
    }

    pub(super) fn generate_station_offers(
        &mut self,
        index: usize,
        origin: i64,
        catalog: &Catalog,
        tiers: &[Difficulty],
        starter: bool,
        round: u64,
    ) {
        let issuer = self.issuer(index, origin, catalog, round);
        let seed =
            self[index].sector.seed ^ origin as u32 ^ (round as u32).wrapping_mul(0x9e37_79b9);
        let mut random = SeededRandom::new(f64::from(seed));
        let mut plans = Vec::new();
        let mut fallback = Vec::new();
        let rotation = round as usize;
        for spec in &catalog.mission_specs {
            if !tiers.contains(&spec.difficulty) {
                continue;
            }
            let variants = match &spec.task {
                Task::Fetch { minerals, .. } => minerals.len(),
                Task::Delivery { shipments, .. } => shipments.len(),
                _ => 1,
            };
            for variant in 0..variants {
                let plan = Plan {
                    spec,
                    variant,
                    previous: None,
                };
                if !starter || plan.at_start(rotation, variants) {
                    plans.push(plan);
                } else if spec.difficulty == Difficulty::Easy
                    || matches!(spec.task, Task::Survey { .. })
                {
                    fallback.push(plan);
                }
            }
        }
        plans.extend(fallback);
        if !starter {
            for i in (1..plans.len()).rev() {
                let j = (random.next_float() * (i + 1) as f64) as usize;
                plans.swap(i, j);
            }
        }
        // Only count a kind once a real contract exists. A station without a
        // suitable local field can still offer a survey at another difficulty.
        let mut seen = SmallVec::<[_; BOARD_SIZE]>::new();
        let mut offers = Vec::with_capacity(BOARD_SIZE);
        for slot in 0..plans.len() {
            let index = plans
                .iter()
                .position(|plan| !seen.contains(&std::mem::discriminant(&plan.spec.task)))
                .unwrap_or(0);
            let plan = plans.remove(index);
            let kind = std::mem::discriminant(&plan.spec.task);
            if let Some(job) = issuer.generate(self, catalog, plan, slot, &mut random) {
                seen.push(kind);
                offers.push(job);
                if offers.len() == BOARD_SIZE {
                    break;
                }
            }
        }
        // Older checkpoints can have retired IDs without a saved board.
        let sector = &mut self[index];
        offers.retain(|m| !sector.retired_offers.contains(&m.id));
        sector.station_offers.insert(origin, offers);
    }
}

impl Plan<'_> {
    // One job of each type, with a different medium assignment each round.
    fn at_start(&self, rotation: usize, variants: usize) -> bool {
        let medium = match self.spec.task {
            Task::Bounty { .. } => rotation.is_multiple_of(3),
            Task::Survey { .. } => rotation % 3 == 1,
            Task::Delivery { .. } => rotation % 3 == 2,
            Task::Escort { .. } => rotation % 4 == 1,
            Task::Ambush { .. } => rotation % 4 == 3,
            _ => false,
        };
        let variant = match self.spec.task {
            Task::Fetch { .. } if rotation.is_multiple_of(2) || variants == 1 => 0,
            Task::Fetch { .. } => 1 + rotation / 2 % (variants - 1),
            _ => rotation % variants,
        };
        let tier = if medium {
            Difficulty::Medium
        } else {
            Difficulty::Easy
        };
        self.variant == variant && self.spec.difficulty == tier
    }
}

impl Issuer {
    fn generate(
        &self,
        sectors: &mut Sectors,
        catalog: &Catalog,
        plan: Plan<'_>,
        slot: usize,
        random: &mut SeededRandom,
    ) -> Option<Mission> {
        let Plan {
            spec,
            variant,
            previous,
        } = plan;
        let range = match &spec.task {
            Task::Fetch { minerals, .. } => minerals[variant].jumps.unwrap_or(spec.jumps),
            _ => spec.jumps,
        };
        // Sample a jump count first so distant sectors do not outweigh local trips.
        let preferred = if range.min == range.max {
            range.min
        } else if let Task::Ambush { jump_weights, .. } = &spec.task {
            range.min + convoy::weighted_index(jump_weights, random)
        } else {
            count(&range, random)
        };
        let rotation = self.id as usize + self.round as usize + slot;
        // Rotate surveys among reachable fields' sectors. Starting from an
        // arbitrary map index heavily favors the first sector after a gap.
        let first = if matches!(
            spec.task,
            Task::Survey { .. } | Task::Escort { .. } | Task::Ambush { .. }
        ) {
            let mut stops = (0..self.routes.len()).filter(|&i| self.routes[i].1.jumps == preferred);
            rotation
                .checked_rem(stops.clone().count())
                .and_then(|i| stops.nth(i))
                .unwrap_or(0)
        } else {
            rotation % self.routes.len()
        };
        let (before, after) = self.routes.split_at(first);
        let routes = after.iter().chain(before);
        let primary = routes.clone().filter(|(_, route)| route.jumps == preferred);
        let fallback = routes.filter(|(_, route)| {
            route.jumps != preferred && (range.min..=range.max).contains(&route.jumps)
        });
        for &(target, route) in primary.chain(fallback) {
            let jumps = route.jumps;
            let sector = &sectors.map.sectors[target];
            let mut generated;
            let regions = if let Some(runtime) = sectors.runtimes[target].as_mut() {
                &mut runtime.regions.procedural
            } else {
                generated = RegionManager::new(sector.seed, catalog, Some(sector));
                &mut generated
            };
            let mut reward = spec.payout(jumps);
            let (waypoint, objective) = match &spec.task {
                Task::Escort { .. } | Task::Ambush { .. } => {
                    let Some(result) = self.convoy(
                        &sectors.map,
                        catalog,
                        &spec.task,
                        (target, route),
                        regions.map_stations(),
                        random,
                    ) else {
                        continue;
                    };
                    result
                }
                Task::Fetch {
                    minerals,
                    prospect_distance,
                } => {
                    let mineral = &minerals[variant];
                    let resource = catalog.item_specs[&mineral.item].resource;
                    let required = count(&mineral.item_count, random);
                    let Some(position) = prospect(
                        regions,
                        route.arrival,
                        resource,
                        required,
                        *prospect_distance,
                    ) else {
                        continue;
                    };
                    (
                        position,
                        Objective::Fetch {
                            resource,
                            mined: Vec::new(),
                            required,
                            sold: 0,
                        },
                    )
                }
                Task::Bounty {
                    pirates,
                    ship,
                    patrol_distance,
                } => {
                    let Some(field) = bounty::field(
                        regions,
                        sector,
                        route.arrival,
                        patrol_distance,
                        random,
                        catalog,
                    ) else {
                        continue;
                    };
                    (
                        field,
                        Objective::Bounty {
                            ship: ship.clone(),
                            pirate: pirates[rotation % pirates.len()].clone(),
                            loadout: bounty::roll_loadout(ship, random, catalog),
                        },
                    )
                }
                Task::Delivery {
                    shipments,
                    destination,
                    pirate_chance,
                } => {
                    let stations = regions
                        .map_stations()
                        .iter()
                        .filter(|s| target != self.index || s.id != self.id - self.offset);
                    let Some(station) = destination.station(stations, route.arrival, rotation)
                    else {
                        continue;
                    };
                    // Roll once for the offer. The saved contract keeps this exact load.
                    let template = &shipments[variant];
                    let shipment = Shipment {
                        item: template.item.clone(),
                        title: template.title.clone(),
                        purpose: template.purpose.clone(),
                        slots: count(&template.slots, random),
                        bonus_percent: template.bonus_percent,
                        risk_premium: if jumps > 0
                            && template.risk_premium > 0
                            && random.next_float() < *pirate_chance
                        {
                            template.risk_premium
                        } else {
                            0
                        },
                    };
                    let distance = route.distance + route.arrival.distance(station.position);
                    let seconds = 60 + jumps as u64 * 45 + (distance / 170.0).ceil() as u64;
                    reward += ((distance / 1000.0).round() as u32).min(120)
                        + (shipment.slots as u32 - 1) * 5
                        + shipment.risk_premium;
                    (
                        station.position,
                        Objective::Deliver {
                            station: station.id,
                            name: catalog.station_specs[&station.definition_id].name.clone(),
                            items: Vec::new(),
                            raid: shipment.risk_premium > 0,
                            bonus_seconds: bonus_minutes(seconds) * 60,
                            deadline: 0,
                            shipment,
                        },
                    )
                }
                Task::Survey {
                    asteroid_count,
                    pirate_chance,
                    rates,
                    ..
                } => {
                    let required = count(asteroid_count, random);
                    let Some(site) = survey::select(
                        regions,
                        survey::Search {
                            arrival: route.arrival,
                            previous,
                            required,
                            difficulty: spec.difficulty,
                        },
                        random,
                        catalog,
                    ) else {
                        continue;
                    };
                    let risk = random.next_float() < *pirate_chance;
                    reward += (site.distance * rates.per_km + 500) / 1_000
                        + required as u32 * rates.per_asteroid
                        + site.sides * rates.per_side
                        + if risk { rates.risk_premium } else { 0 };
                    (site.center, site.assignment(required, risk))
                }
                Task::Clear { max_asteroids } => {
                    let lane = if target == self.index {
                        let local = sectors.runtimes[target].as_mut().unwrap();
                        lanes::select(local, self.id, *max_asteroids)
                    } else {
                        lanes::distant(
                            regions,
                            &sectors.map,
                            &sector.id,
                            random,
                            *max_asteroids,
                            catalog,
                        )
                    };
                    let Some(lane) = lane else {
                        continue;
                    };
                    (
                        lane.position,
                        Objective::Clear {
                            destroyed: 0,
                            lane: lane.name,
                            endpoints: lane.endpoints,
                            spares: Vec::new(),
                            required: lane.targets.len(),
                            targets: lane.targets,
                        },
                    )
                }
            };
            let kind = objective.kind();
            return Some(Mission {
                id: format!("{}-{kind}-r{}-{slot}", self.id, self.round),
                terms: spec.into(),
                // Rotate the prose independently of the gameplay RNG.
                brief: Some(spec.long_description[rotation % spec.long_description.len()].clone()),
                expires_at: 0,
                origin: self.id,
                origin_name: self.name.clone(),
                origin_sector: sectors.map.sectors[self.index].id.clone(),
                origin_position: self.position,
                destination: sector.id.clone(),
                waypoint: Some(waypoint),
                jumps,
                difficulty: Some(spec.difficulty),
                objective,
                reward: Some(reward),
            });
        }
        None
    }
}

impl Mission {
    pub(super) fn restore_site(&mut self, map: &SectorMap, catalog: &Catalog) {
        // Extend older speed bonuses from their original mission start tick.
        if let Objective::Deliver {
            bonus_seconds,
            deadline,
            ..
        } = &mut self.objective
            && *deadline > 0
        {
            let seconds = bonus_minutes(*bonus_seconds) * 60;
            let extra = seconds - *bonus_seconds;
            *deadline += (extra as f64 / catalog.simulation.simulation_step).round() as u64;
            *bonus_seconds = seconds;
        }
        let legacy_site = match &self.objective {
            Objective::Bounty { ship, .. } => ship.is_empty() || self.waypoint.is_none(),
            Objective::Survey {
                range, distance, ..
            } => *range == 0 || *distance == 0,
            Objective::LegacySurvey => true,
            Objective::Clear {
                required,
                destroyed,
                targets,
                ..
            } => *required == 0 || targets.len() > required.saturating_sub(*destroyed),
            _ => false,
        };
        if !legacy_site && self.terms.time_limit_minutes != 0 {
            return;
        }
        let spec = self.spec(catalog);
        let task = &spec.task;
        if self.terms.time_limit_minutes == 0 {
            self.terms = spec.into();
        }
        if let Objective::Bounty { ship, .. } = &mut self.objective
            && ship.is_empty()
        {
            *ship = spec.bounty_ship().to_owned();
        }
        if let Objective::Survey { range, .. } = &mut self.objective
            && *range == 0
            && let Task::Survey {
                range: original, ..
            } = task
        {
            *range = *original;
        }
        match &mut self.objective {
            Objective::Clear {
                required,
                destroyed,
                targets,
                ..
            } => {
                // Old contracts counted fragments or targeted an entire field.
                if *required == 0 {
                    let Task::Clear { max_asteroids } = task else {
                        unreachable!()
                    };
                    *required = *max_asteroids;
                    *destroyed = 0;
                }
                if targets.len() > required.saturating_sub(*destroyed) {
                    targets.clear();
                    self.waypoint = None;
                }
                return;
            }
            Objective::LegacySurvey | Objective::Survey { distance: 0, .. } => {}
            Objective::Bounty { .. } if self.waypoint.is_none() => {}
            _ => return,
        }
        let Some((origin, target)) = map
            .sector_index(&self.origin_sector)
            .zip(map.sector_index(&self.destination))
        else {
            return;
        };
        let sector = &map.sectors[target];
        let arrival = routes(map, origin, self.origin_position)[target]
            .map_or(Vector::ZERO, |route| route.arrival);
        // Older field surveys already have a contracted site and count.
        // Preserve both and reconstruct the origin of the outbound route.
        if let Objective::Survey {
            arrival: from,
            distance,
            ..
        } = &mut self.objective
        {
            *from = arrival;
            if let Some(center) = self.waypoint {
                *distance = center.distance(arrival).round() as u32;
            }
            return;
        }
        let mut regions = RegionManager::new(sector.seed, catalog, Some(sector));
        let mut random = SeededRandom::new(f64::from(sector.seed ^ self.origin as u32));
        if let Task::Survey { asteroid_count, .. } = task {
            let required = asteroid_count.min;
            let offset = sector_offset(target, &sector.id, catalog);
            let site = survey::select(
                &mut regions,
                survey::Search {
                    arrival,
                    previous: None,
                    required,
                    difficulty: spec.difficulty,
                },
                &mut random,
                catalog,
            );
            self.waypoint = site.as_ref().map(|site| site.center);
            self.objective = site
                .unwrap_or(survey::Site {
                    arrival,
                    ..Default::default()
                })
                .assignment(required, false);
            if let Some(center) = self.waypoint {
                survey::mark(&mut regions, offset, center, &mut self.objective);
            }
        } else if let Task::Bounty {
            patrol_distance, ..
        } = task
        {
            self.waypoint = bounty::field(
                &mut regions,
                sector,
                arrival,
                patrol_distance,
                &mut random,
                catalog,
            );
        }
    }
}
