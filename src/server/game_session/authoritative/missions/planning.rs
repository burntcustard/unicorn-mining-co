//! Generate offers from station profiles without opening distant simulations.

use crate::game_session::sector_transit::sector_offset;
use crate::simulation::region_manager::RegionManager;
use crate::specs::missions::{CountRange, Destination, MissionSpec, Shipment};

use super::board::{Route, routes};
use super::*;

fn count(range: &CountRange, random: &mut SeededRandom) -> usize {
    range.min + (random.next_float() * (range.max - range.min + 1) as f64) as usize
}

impl survey::Site {
    fn assignment(self, required: usize, risk: bool) -> Objective {
        Objective::Survey {
            required,
            scanned: 0,
            arrived: false,
            targets: self.targets,
            positions: self.positions,
            ore_targets: self.ore_targets,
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
        let start = &mut self[index];
        if start.station_offers.contains_key(&origin) {
            return;
        }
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

    pub(super) fn generate_station_offers(
        &mut self,
        index: usize,
        origin: i64,
        catalog: &Catalog,
        tiers: &[Difficulty],
        starter: bool,
        round: u64,
    ) {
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
        let seed = start.sector.seed ^ origin as u32 ^ (round as u32).wrapping_mul(0x9e37_79b9);
        let mut random = SeededRandom::new(f64::from(seed));
        let issuer = Issuer {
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
        };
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
                let plan = Plan { spec, variant };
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
        let mut seen = SmallVec::<[_; 5]>::new();
        let mut offers = Vec::with_capacity(5);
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
                if offers.len() == 5 {
                    break;
                }
            }
        }
        // Rebuild the same five slots after a restart before removing claimed jobs.
        let sector = &mut self[index];
        offers.retain(|m| !sector.claimed_missions.contains(&m.id));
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
        let Plan { spec, variant } = plan;
        let range = match &spec.task {
            Task::Fetch { minerals, .. } => minerals[variant].jumps.unwrap_or(spec.jumps),
            _ => spec.jumps,
        };
        // Sample a jump count first so distant sectors do not outweigh local trips.
        let preferred = if range.min == range.max {
            range.min
        } else {
            count(&range, random)
        };
        let rotation = self.id as usize + self.round as usize + slot;
        // Rotate surveys among reachable fields' sectors. Starting from an
        // arbitrary map index heavily favors the first sector after a gap.
        let first = if matches!(spec.task, Task::Survey { .. }) {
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
            let offset = sector_offset(target, &sector.id, catalog);
            let mut generated;
            let regions = if let Some(runtime) = sectors.runtimes[target].as_mut() {
                &mut runtime.regions.procedural
            } else {
                generated = RegionManager::new(sector.seed, catalog, Some(sector));
                &mut generated
            };
            let mut reward = spec.payout(jumps);
            let (waypoint, objective) = match &spec.task {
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
                    let mut stations: Vec<_> = regions
                        .map_stations()
                        .iter()
                        .filter(|s| target != self.index || s.id != self.id - self.offset)
                        .collect();
                    stations.sort_by_key(|s| s.position.distance_squared(route.arrival) as u64);
                    if stations.is_empty() {
                        continue;
                    }
                    let station = match destination {
                        Destination::Nearest => stations[0],
                        Destination::Any => stations[rotation % stations.len()],
                        Destination::Farthest => stations[stations.len() - 1],
                    };
                    // Roll once for the offer. The saved contract keeps this exact load.
                    let template = &shipments[variant];
                    let shipment = Shipment {
                        item: template.item.clone(),
                        title: template.title.clone(),
                        purpose: template.purpose.clone(),
                        slots: count(&template.slots, random),
                        bonus: template.bonus,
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
                            bonus_seconds: 60
                                + jumps as u64 * 45
                                + (distance / 170.0).ceil() as u64,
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
                        offset,
                        survey::Search {
                            arrival: route.arrival,
                            previous: None,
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
                            required: lane.targets.len(),
                            targets: lane.targets,
                        },
                    )
                }
            };
            let kind = objective.kind();
            return Some(Mission {
                id: format!("{}-{kind}-r{}-{slot}", self.id, self.round),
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
        let spec = self.spec(catalog);
        let task = &spec.task;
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
        // Preserve both and reconstruct the origin of the outbound leg.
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
                offset,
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
