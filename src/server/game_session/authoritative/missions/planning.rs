//! Generate offers from station profiles without opening distant simulations.

use crate::game_session::sector_transit::sector_offset;
use crate::simulation::region_manager::RegionManager;
use crate::specs::missions::{CountRange, MissionSpec, Shipment};

use super::board::{Route, routes};
use super::*;

fn count(range: &CountRange, random: &mut SeededRandom) -> usize {
    range.min + (random.next_float() * (range.max - range.min + 1) as f64) as usize
}

// Diamond and opal are inclusions in mixed fields. Check the generated contents
// instead of sending the pilot to a field that cannot fill the order.
fn prospect(
    regions: &mut RegionManager,
    arrival: Vector,
    resource: i32,
    required: usize,
) -> Option<Vector> {
    let mut fields = regions.fields(arrival, 32_000.0);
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
    difficulty: Difficulty,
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
            offer_round(self.tick, catalog),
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
        let start = &self[index];
        let station = start.running.world.entity(origin).unwrap().model.object();
        let seed = start.sector.seed ^ origin as u32 ^ (round as u32).wrapping_mul(0x9e37_79b9);
        let mut random = SeededRandom::new(f64::from(seed));
        let issuer = Issuer {
            id: origin,
            index,
            name: station.name.clone(),
            position: station.position,
            offset: start.regions.id_offset,
            round,
            routes: routes(&self.map, index, station.position)
                .into_iter()
                .enumerate()
                .filter_map(|(i, route)| route.map(|route| (i, route)))
                .collect(),
        };
        let mut plans = Vec::new();
        let mut fallback = Vec::new();
        let rotation = round as usize;
        for spec in &catalog.mission_specs {
            let variants = match &spec.task {
                Task::Fetch { minerals } => minerals.len(),
                Task::Delivery { shipments, .. } => shipments.len(),
                _ => 1,
            };
            for &difficulty in tiers {
                if !spec.difficulties.contains(&difficulty) {
                    continue;
                }
                for variant in 0..variants {
                    let plan = Plan {
                        spec,
                        difficulty,
                        variant,
                    };
                    if !starter || plan.at_start(rotation, variants) {
                        plans.push(plan);
                    } else if difficulty == Difficulty::Easy {
                        fallback.push(plan);
                    }
                }
            }
        }
        plans.extend(fallback);
        if !starter {
            // Keep the first job of each type ahead of repeats in the shuffled pool.
            for i in (1..plans.len()).rev() {
                let j = (random.next_float() * (i + 1) as f64) as usize;
                plans.swap(i, j);
            }
            let mut seen = std::collections::HashSet::new();
            let (mut first, extras): (Vec<_>, Vec<_>) = plans
                .into_iter()
                .partition(|plan| seen.insert(std::mem::discriminant(&plan.spec.task)));
            first.extend(extras);
            plans = first;
        }
        let mut offers: Vec<_> = plans
            .into_iter()
            .enumerate()
            .filter_map(|(slot, plan)| issuer.generate(self, catalog, plan, slot, &mut random))
            .take(5)
            .collect();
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
        self.variant == variant && self.difficulty == tier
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
            difficulty,
            variant,
        } = plan;
        let jumps = match &spec.task {
            Task::Fetch { minerals } if minerals[variant].adjacent => difficulty.jumps().max(1),
            _ => difficulty.jumps(),
        };
        let rotation = self.id as usize + self.round as usize + slot;
        let (before, after) = self.routes.split_at(rotation % self.routes.len());
        for &(target, route) in after.iter().chain(before) {
            if route.jumps != jumps {
                continue;
            }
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
                Task::Fetch { minerals } => {
                    let mineral = &minerals[variant];
                    let resource = catalog.item_specs[&mineral.item].resource;
                    let required = count(mineral.item_count.get(difficulty), random);
                    let Some(position) = prospect(regions, route.arrival, resource, required)
                    else {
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
                    ships,
                    patrol_distance,
                } => {
                    let Some(field) = bounty::field(
                        regions,
                        sector,
                        route.arrival,
                        patrol_distance.get(difficulty),
                        random,
                        catalog,
                    ) else {
                        continue;
                    };
                    (
                        field,
                        Objective::Bounty {
                            pirate: pirates[rotation % pirates.len()].clone(),
                            loadout: bounty::roll_loadout(ships.get(difficulty), random, catalog),
                        },
                    )
                }
                Task::Delivery { shipments, .. } => {
                    let mut stations: Vec<_> = regions
                        .map_stations()
                        .iter()
                        .filter(|s| target != self.index || s.id != self.id - self.offset)
                        .collect();
                    stations.sort_by_key(|s| s.position.distance_squared(route.arrival) as u64);
                    if stations.is_empty() {
                        continue;
                    }
                    let station = match difficulty {
                        Difficulty::Easy => stations[0],
                        Difficulty::Medium => stations[rotation % stations.len()],
                        Difficulty::Hard => stations[stations.len() - 1],
                    };
                    // Roll once for the offer. The saved contract keeps this exact load.
                    let template = &shipments[variant];
                    let shipment = Shipment {
                        item: template.item.clone(),
                        title: template.title.clone(),
                        purpose: template.purpose.clone(),
                        slots: count(&template.slots, random),
                        bonus: template.bonus,
                        risk_premium: if difficulty == Difficulty::Easy {
                            0
                        } else {
                            template.risk_premium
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
                Task::Survey { asteroid_count, .. } => {
                    let required = count(asteroid_count, random);
                    let Some((site, targets)) =
                        survey::select(regions, offset, route.arrival, required, random, catalog)
                    else {
                        continue;
                    };
                    (
                        site,
                        Objective::Survey {
                            required,
                            scanned: 0,
                            arrived: false,
                            targets,
                        },
                    )
                }
                Task::Clear { asteroid_count } => {
                    let lane = if target == self.index {
                        let local = sectors.runtimes[target].as_mut().unwrap();
                        lanes::select(local, self.id, *asteroid_count)
                    } else {
                        lanes::distant(
                            regions,
                            &sectors.map,
                            &sector.id,
                            random,
                            *asteroid_count,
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
                difficulty: Some(difficulty),
                objective,
                reward: Some(reward),
            });
        }
        None
    }
}

impl Mission {
    pub(super) fn restore_site(&mut self, map: &SectorMap, catalog: &Catalog) {
        let task = &self.objective.spec(catalog).task;
        match &mut self.objective {
            Objective::Clear {
                required,
                destroyed,
                targets,
                ..
            } => {
                // Old contracts counted fragments or targeted an entire field.
                if *required == 0 {
                    let Task::Clear { asteroid_count } = task else {
                        unreachable!()
                    };
                    *required = *asteroid_count;
                    *destroyed = 0;
                }
                if targets.len() > required.saturating_sub(*destroyed) {
                    targets.clear();
                    self.waypoint = None;
                }
                return;
            }
            Objective::LegacySurvey => {}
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
        let mut regions = RegionManager::new(sector.seed, catalog, Some(sector));
        let mut random = SeededRandom::new(f64::from(sector.seed ^ self.origin as u32));
        if let Task::Survey { asteroid_count, .. } = task {
            let required = count(asteroid_count, &mut random);
            let offset = sector_offset(target, &sector.id, catalog);
            let site = survey::select(
                &mut regions,
                offset,
                arrival,
                required,
                &mut random,
                catalog,
            );
            self.waypoint = site.as_ref().map(|(center, _)| *center);
            let targets = site.map(|(_, ids)| ids).unwrap_or_default();
            self.objective = Objective::Survey {
                required,
                scanned: 0,
                arrived: false,
                targets,
            };
        } else if let Task::Bounty {
            patrol_distance, ..
        } = task
        {
            self.waypoint = bounty::field(
                &mut regions,
                sector,
                arrival,
                patrol_distance.get(self.difficulty()),
                &mut random,
                catalog,
            );
        }
    }
}
