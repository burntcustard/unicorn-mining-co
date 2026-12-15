//! A shipping lane joins a station to another station or a working Jump Gate.

use crate::game_session::sector_transit::build_sector_portals;
use crate::objects::portal::Portal;
use crate::protocol::{AsteroidDescription, FieldDescription};
use crate::simulation::region_manager::RegionManager;

use super::*;

pub(super) struct Lane {
    pub(super) position: Vector,
    pub(super) endpoints: [Vector; 2],
    pub(super) name: String,
    pub(super) targets: Vec<i64>,
}

struct Endpoint {
    position: Vector,
    name: String,
}

fn endpoints(sector: &mut SectorRuntime, origin: i64) -> Option<(Endpoint, Vec<Endpoint>)> {
    let world = &sector.running.world;
    let offset = sector.regions.id_offset;
    let home = world
        .entity(origin)
        .or_else(|| sector.regions.sleeping(origin))
        .and_then(station_ref)
        .map(|station| Endpoint {
            position: station.craft.object.position,
            name: station.craft.object.name.clone(),
        });
    station_lane(
        &mut sector.regions.procedural,
        &world.catalog,
        origin - offset,
        home,
        world.portal_ids().filter_map(|id| portal(world, id)),
    )
}

fn station_lane<'a>(
    regions: &mut RegionManager,
    catalog: &Catalog,
    station: i64,
    mut home: Option<Endpoint>,
    portals: impl Iterator<Item = &'a Portal>,
) -> Option<(Endpoint, Vec<Endpoint>)> {
    let mut destinations = Vec::new();
    for marker in regions.map_stations() {
        let endpoint = Endpoint {
            position: marker.position,
            name: catalog.station_specs[&marker.definition_id].name.clone(),
        };
        if marker.id == station {
            home.get_or_insert(endpoint);
        } else {
            destinations.push(endpoint);
        }
    }
    // Both runtime and generated portals exclude links to disabled sectors.
    for gate in portals.filter(|p| p.gate.is_some() && !p.object.dead) {
        destinations.push(Endpoint {
            position: gate.object.position,
            name: format!("Jump Gate {}", gate.object.name),
        });
    }
    Some((home?, destinations))
}

// A 200m-wide traffic corridor must accommodate the hull of a large ship.
const HALF_WIDTH: f64 = 100.0;

// Project the center onto the open segment, excluding anything beyond the endpoints.
fn crossing(from: Vector, to: Vector, position: Vector, radius: f64) -> bool {
    let route = to - from;
    let fraction = (position - from).dot(route) / route.length_squared();
    fraction > 0.0
        && fraction < 1.0
        && from.add_scaled(route, fraction).distance_squared(position)
            < (radius + HALF_WIDTH).powi(2)
}

fn obstructions(
    from: Vector,
    to: Vector,
    rocks: &[Arc<AsteroidDescription>],
    count: usize,
) -> Vec<&AsteroidDescription> {
    let mut targets: Vec<_> = rocks
        .iter()
        .map(AsRef::as_ref)
        .filter(|rock| crossing(from, to, rock.position, rock.radius))
        .collect();
    // Keep the job on one continuous stretch of the route. All marked
    // obstructions should be within sight of the midpoint on arrival.
    let direction = (to - from).normalized();
    let along = |rock: &AsteroidDescription| (rock.position - from).dot(direction);
    targets.sort_by(|a, b| along(a).total_cmp(&along(b)));
    let mut start = 0;
    let mut best = 0..0;
    for end in 0..targets.len() {
        while along(targets[end]) - along(targets[start]) > 3000.0 {
            start += 1;
        }
        if end + 1 - start > best.len() {
            best = start..end + 1;
            if best.len() == count {
                break;
            }
        }
    }
    targets[best].to_vec()
}

pub(super) fn select(sector: &mut SectorRuntime, origin: i64, count: usize) -> Option<Lane> {
    let ends = endpoints(sector, origin)?;
    search(
        &mut sector.regions.procedural,
        sector.regions.id_offset,
        &sector.running.world.catalog,
        ends,
        count,
    )
}

pub(super) fn distant(
    regions: &mut RegionManager,
    map: &SectorMap,
    sector: &str,
    random: &mut SeededRandom,
    count: usize,
    catalog: &Catalog,
) -> Option<Lane> {
    let stations = regions.map_stations();
    let station = stations
        .get((random.next_float() * stations.len() as f64) as usize)?
        .id;
    let gates = build_sector_portals(map, sector, catalog)?;
    let ends = station_lane(regions, catalog, station, None, gates.portals.iter())?;
    search(regions, gates.id_offset, catalog, ends, count)
}

fn search(
    regions: &mut RegionManager,
    offset: i64,
    catalog: &Catalog,
    (home, destinations): (Endpoint, Vec<Endpoint>),
    count: usize,
) -> Option<Lane> {
    let from = home.position;
    let reach = destinations
        .iter()
        .map(|end| from.distance(end.position))
        .reduce(f64::max)?
        + catalog.region_generation.field_search_margin;
    // Inspect individual rocks only in fields crossed by a valid route.
    let mut best: Option<Lane> = None;
    let mut searched = 0.0;
    for radius in [reach.min(24_000.0), reach] {
        if radius <= searched {
            break;
        }
        let mut fields = regions.fields(from, radius);
        fields.sort_by(|a, b| {
            from.distance_squared(a.position)
                .total_cmp(&from.distance_squared(b.position))
        });
        for field in fields {
            let delta = field.position - from;
            if delta.x.abs().max(delta.y.abs()) < searched {
                continue;
            }
            let mut rocks = None;
            for end in destinations
                .iter()
                .filter(|end| crossing(from, end.position, field.position, field.radius))
            {
                let rocks = rocks.get_or_insert_with(|| regions.field_asteroids(&field));
                let targets = obstructions(from, end.position, rocks, count);
                if targets.len() <= best.as_ref().map_or(0, |lane| lane.targets.len()) {
                    continue;
                }
                let mut name = format!("{} and {}", home.name, end.name);
                if end.name == home.name {
                    name.push_str(&format!(" ({:.0}, {:.0})", end.position.x, end.position.y));
                }
                let position = (targets[0].position + targets.last().unwrap().position) * 0.5;
                let mut targets: Vec<_> = targets
                    .iter()
                    .map(|rock| offset + i64::from(rock.id))
                    .collect();
                targets.sort_unstable();
                let complete = targets.len() == count;
                best = Some(Lane {
                    position,
                    endpoints: [from, end.position],
                    name,
                    targets,
                });
                if complete {
                    return best;
                }
            }
        }
        if best
            .as_ref()
            .is_some_and(|lane| lane.targets.len() >= count.min(4))
        {
            break;
        }
        searched = radius;
    }
    best
}

pub(super) fn rocks_changed(events: &[SimulationEvent]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            SimulationEvent::AsteroidSplit { .. } | SimulationEvent::AsteroidDestroyed { .. }
        )
    })
}

fn intact<'a>(sector: &'a SectorRuntime, targets: &'a [i64]) -> impl Iterator<Item = i64> + 'a {
    let regions = &sector.regions;
    targets.iter().copied().filter(|id| {
        !regions
            .procedural
            .was_removed((id - regions.id_offset) as u32)
    })
}

fn durable(entity: &Entity) -> Option<(i64, i64)> {
    let EntityKind::Asteroid(rock) = &entity.model else {
        return None;
    };
    (!rock.object.dead && rock.object.decay == 0.0).then_some((rock.object.id, rock.source_id))
}

// Only loaded fragments need markers. Unloaded originals keep their generated IDs.
pub(super) fn highlights(sector: &SectorRuntime, targets: &[i64]) -> Vec<i64> {
    let mut ids: Vec<_> = intact(sector, targets).collect();
    if ids.len() != targets.len() {
        for (id, source) in sector.running.world.entities().filter_map(durable) {
            if id != source && targets.contains(&source) {
                ids.push(id);
            }
        }
        ids.sort_unstable();
    }
    ids
}

fn sources(sector: &SectorRuntime) -> impl Iterator<Item = i64> {
    sector
        .running
        .world
        .entities()
        .chain(sector.regions.sleeping_entities())
        .filter_map(durable)
        .map(|(_, source)| source)
}

fn surviving(sector: &SectorRuntime, targets: &[i64]) -> BTreeSet<i64> {
    // Original IDs disappear on splitting. Their durable pieces still count as one target.
    let mut available: BTreeSet<_> = intact(sector, targets).collect();
    if available.len() < targets.len() {
        for source in sources(sector) {
            if targets.contains(&source)
                && available.insert(source)
                && available.len() == targets.len()
            {
                break;
            }
        }
    }
    available
}

pub(super) fn depleted(sector: &SectorRuntime, targets: &[i64], remaining: usize) -> bool {
    targets.len() < remaining
        || (intact(sector, targets).count() < remaining
            && surviving(sector, targets).len() < remaining)
}

// Keep the original route and any unfinished targets. Only search for new
// obstructions when a marked original and all its durable pieces are gone.
pub(super) fn refill(
    sector: &mut SectorRuntime,
    [from, to]: [Vector; 2],
    site: Vector,
    targets: &mut Vec<i64>,
    remaining: usize,
    spares: &mut Vec<(i64, Vector)>,
) -> bool {
    let kept = surviving(sector, targets);
    let needed = remaining.saturating_sub(kept.len());
    if needed == 0 {
        return true;
    }
    let offset = sector.regions.id_offset;
    let regions = &mut sector.regions.procedural;
    let reach = from.distance(to) * 0.5
        + HALF_WIDTH
        + sector
            .running
            .world
            .catalog
            .region_generation
            .field_search_margin;
    let mut fields = regions.fields((from + to) * 0.5, reach);
    // A field centered beyond either endpoint may overlap the open corridor.
    fields.retain(|field| {
        crossing(from, to, field.position, field.radius)
            || [from, to].iter().any(|end| {
                end.distance_squared(field.position) < (field.radius + HALF_WIDTH).powi(2)
            })
    });
    let nearest = |field: &FieldDescription| site.distance(field.position) - field.radius;
    fields.sort_by(|a, b| nearest(a).total_cmp(&nearest(b)));
    let mut choices: Vec<(f64, i64, Vector)> = Vec::new();
    for field in fields {
        if choices.len() == needed && nearest(&field) > choices[needed - 1].0 {
            break;
        }
        for rock in regions.field_asteroids(&field) {
            let id = offset + i64::from(rock.id);
            if !kept.contains(&id) && crossing(from, to, rock.position, rock.radius) {
                choices.push((site.distance(rock.position), id, rock.position));
            }
        }
        choices.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        choices.truncate(needed);
    }
    if choices.len() < needed {
        return false;
    }
    spares.retain(|(id, _)| kept.contains(id));
    targets.clear();
    targets.extend(kept);
    for (_, id, position) in choices {
        targets.push(id);
        spares.push((id, position));
    }
    targets.sort_unstable();
    true
}

pub(super) fn advance(
    sector: &SectorRuntime,
    targets: &mut Vec<i64>,
    player: i64,
    events: &[SimulationEvent],
) -> usize {
    // Only the final durable piece determines credit. Ignore short-lived
    // debris even when it contains ore or a different pilot destroys it.
    let mut cleared = BTreeSet::new();
    let mut check_fragments = false;
    for event in events {
        if let SimulationEvent::AsteroidDestroyed {
            asteroid_id,
            source_id,
            debris: false,
            by,
            ..
        } = *event
        {
            if by != player {
                cleared.remove(&source_id);
            } else if targets.binary_search(&source_id).is_ok() {
                cleared.insert(source_id);
                check_fragments |= asteroid_id != source_id;
            }
        }
    }
    // A direct kill of an unsplit original cannot leave durable fragments.
    if check_fragments && !cleared.is_empty() {
        for source in sources(sector) {
            cleared.remove(&source);
            if cleared.is_empty() {
                return 0;
            }
        }
    }
    if !cleared.is_empty() {
        targets.retain(|target| !cleared.contains(target));
    }
    cleared.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::station::Station;
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};

    fn session() -> AuthoritativeSession {
        AuthoritativeSession::new(25.0, Arc::new(Catalog::load().unwrap())).unwrap()
    }

    fn lane_rocks(
        sector: &mut SectorRuntime,
        position: Vector,
        targets: &[i64],
    ) -> Vec<Arc<AsteroidDescription>> {
        let regions = &mut sector.regions.procedural;
        let rocks: Vec<_> = regions
            .fields(position, 4500.0)
            .iter()
            .flat_map(|field| regions.field_asteroids(field))
            .filter(|rock| targets.contains(&(sector.regions.id_offset + i64::from(rock.id))))
            .collect();
        assert_eq!(rocks.len(), targets.len());
        rocks
    }

    #[test]
    fn only_rocks_obstructing_the_open_corridor_qualify() {
        let crosses = |x, y| {
            crossing(
                Vector::ZERO,
                Vector::new(1000.0, 0.0),
                Vector::new(x, y),
                70.0,
            )
        };
        assert!(crosses(500.0, 0.0));
        assert!(crosses(500.0, HALF_WIDTH + 60.0));
        assert!(!crosses(-1.0, 0.0));
        assert!(!crosses(1001.0, 0.0));
        assert!(!crosses(500.0, HALF_WIDTH + 80.0));
    }

    #[test]
    fn starting_and_trade_stations_offer_real_fields_without_streaming_them() {
        let mut session = session();
        let pilot = session.create_account(Instant::now()).unwrap();
        let position = session.accounts.get(&pilot).unwrap().position;
        let start = session.sectors.start;
        let sector = &mut session.sectors[start];
        let nearest = sector.regions.nearest_station(Vector::ZERO).unwrap();
        let station = sector.regions.id_offset + i64::from(nearest.id);
        let world = &mut sector.running.world;
        let authored = world.ids.entity();
        let trade = Station::new(
            authored,
            "corral-5",
            ObjectProperties {
                position,
                ..Default::default()
            },
            Some(Vec::new()),
            &world.catalog,
            || world.ids.entity(),
        )
        .unwrap();
        world.add_entity(EntityKind::Station(Box::new(trade)), false);
        let before = world.entities().count();
        for id in [station, authored] {
            let lane = select(sector, id, 8).unwrap();
            assert_eq!(sector.running.world.entities().count(), before);
            assert_eq!(lane.targets.len(), 8);
            assert!(!depleted(sector, &lane.targets, 8));
            assert_eq!(highlights(sector, &lane.targets), lane.targets);
            let (home, destinations) = endpoints(sector, id).unwrap();
            let to = lane
                .name
                .strip_prefix(&format!("{} and ", home.name))
                .unwrap();
            let rocks = lane_rocks(sector, lane.position, &lane.targets);
            assert!(destinations.iter().any(|end| {
                to.starts_with(&end.name)
                    && rocks.iter().all(|rock| {
                        crossing(home.position, end.position, rock.position, rock.radius)
                    })
            }));
        }
        let lane = select(sector, station, 8).unwrap();
        sector
            .regions
            .sync(&mut sector.running.world, &[lane.position]);
        assert!(
            lane.targets
                .iter()
                .filter(|&&id| matches!(
                    sector.running.world.entity(id).map(|entity| &entity.model),
                    Some(EntityKind::Asteroid(rock)) if rock.source_id == id
                ))
                .count()
                >= 8
        );
    }

    #[test]
    fn lane_endpoints_include_jump_gates_and_exclude_wormholes() {
        let mut session = session();
        let map = &session.sectors.map;
        let index = map
            .sectors
            .iter()
            .enumerate()
            .position(|(i, s)| {
                i != session.sectors.start
                    && !s.gate_sites.is_empty()
                    && !s.wormhole_sites.is_empty()
            })
            .unwrap();
        session.sectors.load(index, Instant::now(), 0).unwrap();
        let sector = &mut session.sectors[index];
        let offset = sector.regions.id_offset;
        let station = offset + sector.regions.procedural.map_stations()[0].id;
        let (_, destinations) = endpoints(sector, station).unwrap();
        let world = &sector.running.world;
        for gate in world.portal_ids().filter_map(|id| portal(world, id)) {
            assert_eq!(
                destinations
                    .iter()
                    .any(|end| end.position == gate.object.position),
                gate.gate.is_some(),
            );
        }
        let lane = select(sector, station, 8).unwrap();
        assert!(
            lane.targets
                .iter()
                .all(|id| u32::try_from(id - offset).is_ok())
        );
    }

    #[test]
    fn remote_clearances_keep_their_exact_route_after_loading_the_destination() {
        let mut session = session();
        let player = session.create_account(Instant::now()).unwrap();
        session.play(player);
        let start = session.sectors.start;
        let home = session.sectors[start]
            .regions
            .nearest_station(Vector::ZERO)
            .unwrap();
        let origin = session.sectors[start].regions.id_offset + i64::from(home.id);
        let mut catalog = (*session.catalog).clone();
        catalog
            .mission_specs
            .retain(|spec| matches!(spec.task, Task::Clear { .. }));
        let routes = board::routes(&session.sectors.map, start, home.position);
        let offer = |sectors: &mut Sectors, tier| {
            sectors.generate_station_offers(start, origin, &catalog, &[tier], false, 0);
            sectors[start].station_offers[&origin][0].clone()
        };
        for (tier, jumps) in [(Difficulty::Medium, 1), (Difficulty::Hard, 2)] {
            let job = offer(&mut session.sectors, tier);
            let target = session.sectors.index_of(&job.destination).unwrap();
            let route = routes[target].unwrap();
            assert_eq!(route.jumps, jumps);
            assert_eq!(job.jumps, route.jumps);
            assert_eq!(job.reward(&catalog), 200 + 60 * jumps as u32);
            assert!(session.sectors.runtimes[target].is_none());
            let row = job.offer(
                &session.sectors.map,
                &catalog,
                &routes,
                Some(Status::default()),
            );
            assert_eq!(row.waypoint, Some(route.first_gate));
            assert!(row.targets.is_empty());

            session.sectors.load(target, Instant::now(), 0).unwrap();
            let replay = offer(&mut session.sectors, tier);
            assert_eq!(replay.waypoint, job.waypoint);
            let sector = &mut session.sectors[target];
            let Objective::Clear {
                targets, endpoints, ..
            } = &job.objective
            else {
                unreachable!()
            };
            assert!(
                matches!(replay.objective, Objective::Clear { endpoints: route, .. } if route == *endpoints)
            );
            assert!(!targets.is_empty());
            assert_eq!(highlights(sector, targets), *targets);
            let rocks = lane_rocks(sector, job.waypoint.unwrap(), targets);
            let stations: Vec<_> = sector
                .regions
                .procedural
                .map_stations()
                .iter()
                .map(|s| s.position)
                .collect();
            let gates = &sector.regions.gate_sites;
            assert!(stations.iter().any(|&from| {
                stations
                    .iter()
                    .copied()
                    .chain(gates.iter().map(|g| g.position))
                    .any(|to| {
                        [from, to] == *endpoints
                            && rocks
                                .iter()
                                .all(|r| crossing(from, to, r.position, r.radius))
                    })
            }));
        }
    }

    #[test]
    fn refill_keeps_surviving_targets_and_uses_the_nearest_obstruction_on_the_same_lane() {
        let mut session = session();
        let start = session.sectors.start;
        let sector = &mut session.sectors[start];
        let home = sector.regions.nearest_station(Vector::ZERO).unwrap();
        let station = sector.regions.id_offset + i64::from(home.id);
        let lane = select(sector, station, 8).unwrap();
        let [from, to] = lane.endpoints;
        let mut targets = lane.targets[..6].to_vec();
        let mut spares = Vec::new();
        sector.regions.restore_removal(targets[5]);
        assert!(depleted(sector, &targets, 6));
        assert!(!depleted(sector, &targets, 5));

        let offset = sector.regions.id_offset;
        let regions = &mut sector.regions.procedural;
        let mut available: Vec<_> = regions
            .fields((from + to) * 0.5, from.distance(to) * 0.5 + 5000.0)
            .iter()
            .flat_map(|field| regions.field_asteroids(field))
            .filter(|rock| {
                crossing(from, to, rock.position, rock.radius)
                    && !targets.contains(&(offset + i64::from(rock.id)))
            })
            .collect();
        available.sort_by(|a, b| {
            lane.position
                .distance_squared(a.position)
                .total_cmp(&lane.position.distance_squared(b.position))
                .then(a.id.cmp(&b.id))
        });
        let nearest = &available[0];
        assert!(refill(
            sector,
            lane.endpoints,
            lane.position,
            &mut targets,
            6,
            &mut spares
        ));
        assert_eq!(spares, [(offset + i64::from(nearest.id), nearest.position)]);
        assert_eq!(targets.len(), 6);
        assert!(targets.is_sorted());
        assert!(lane.targets[..5].iter().all(|id| targets.contains(id)));
        for rock in available {
            sector.regions.restore_removal(offset + i64::from(rock.id));
        }
        assert!(!refill(
            sector,
            lane.endpoints,
            lane.position,
            &mut targets,
            6,
            &mut spares
        ));
    }

    #[test]
    fn only_the_pilot_destroying_the_last_durable_piece_gets_credit() {
        let mut session = session();
        let start = session.sectors.start;
        let sector = &mut session.sectors[start];
        let world = &mut sector.running.world;
        let mut targets = vec![11, 12];
        let fragment = world.ids.entity();
        let mut rock = Asteroid::new(
            fragment,
            AsteroidProperties::default(),
            &world.catalog,
            &mut world.outlines,
        );
        rock.source_id = 11;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        sector.regions.restore_removal(11);
        sector.regions.sync(world, &[]);
        assert!(sector.regions.sleeping(fragment).is_some());
        assert!(!depleted(sector, &targets, 2));
        let event = |asteroid_id, source_id, by, debris| SimulationEvent::AsteroidDestroyed {
            asteroid_id,
            source_id,
            by,
            debris,
            contents: Vec::new(),
        };
        let earlier = event(20, 11, 1, false);
        assert_eq!(advance(sector, &mut targets, 1, &[earlier]), 0);
        sector
            .regions
            .sync(&mut sector.running.world, &[Vector::ZERO]);
        let mut expected = vec![12, fragment];
        expected.sort_unstable();
        assert_eq!(highlights(sector, &targets), expected);
        sector.running.world.remove_entity(fragment).unwrap();
        let events = [
            event(21, 11, 2, false),
            event(fragment, 11, 1, false),
            event(22, 11, 2, true),
            event(23, 12, 1, false),
            event(24, 12, 2, false),
            event(25, 12, 1, true),
            event(13, 13, 1, false),
        ];
        assert_eq!(advance(sector, &mut targets, 1, &events), 1);
        assert_eq!(targets, [12]);
        assert_eq!(advance(sector, &mut targets, 1, &events), 0);
        assert_eq!(
            advance(sector, &mut targets, 1, &[event(26, 12, 1, true)]),
            0
        );
    }
}
