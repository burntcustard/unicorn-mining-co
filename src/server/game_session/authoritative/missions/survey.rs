//! A survey begins at a real field center and samples its innermost asteroids.

use crate::objects::search_light::{coverage::Exposure, search_beams};
use crate::simulation::asteroid_geometry::{AsteroidOutlineOptions, generate_outline};
use crate::simulation::region_manager::RegionManager;

use super::*;

#[derive(Default)]
pub(super) struct Site {
    pub(super) arrival: Vector,
    pub(super) center: Vector,
    pub(super) distance: u32,
    pub(super) targets: Vec<i64>,
    pub(super) positions: Vec<Vector>,
    pub(super) ore_targets: Vec<i64>,
    pub(super) sides: u32,
}

pub(super) struct Search {
    pub(super) arrival: Vector,
    pub(super) previous: Option<Vector>,
    pub(super) required: usize,
    pub(super) difficulty: Difficulty,
}

fn settings(
    catalog: &Catalog,
    difficulty: Difficulty,
) -> (crate::specs::missions::CountRange, u32) {
    catalog
        .mission_specs
        .iter()
        .find_map(|spec| match spec.task {
            Task::Survey {
                distance, range, ..
            } if spec.difficulty == difficulty => Some((distance, range)),
            _ => None,
        })
        .expect("survey difficulty")
}

pub(super) fn select(
    regions: &mut RegionManager,
    offset: i64,
    search: Search,
    random: &mut SeededRandom,
    catalog: &Catalog,
) -> Option<Site> {
    let Search {
        arrival,
        previous,
        required,
        difficulty,
    } = search;
    let (distance, range) = settings(catalog, difficulty);
    let (min, max) = (distance.min as f64, distance.max as f64);
    // Sample a distance, not a field index. There are more fields at the
    // outer edge of the search area than close to the station.
    let goal = min + random.next_float() * (max - min);
    let mut fields = regions.fields(arrival, max);
    fields.retain(|field| {
        Some(field.position) != previous && (min..=max).contains(&field.position.distance(arrival))
    });
    fields.sort_by_cached_key(|field| (field.position.distance(arrival) - goal).abs() as u32);
    for field in fields {
        let center = field.position;
        // Leave room to fly through the arrival zone.
        if !regions.clear_approach(center, f64::from(range) + 50.0, catalog) {
            continue;
        }
        let mut rocks = regions.field_asteroids(&field);
        rocks.retain(|rock| !regions.was_removed(rock.id));
        if rocks.len() < required {
            continue;
        }
        rocks.sort_by(|a, b| {
            center
                .distance_squared(a.position)
                .total_cmp(&center.distance_squared(b.position))
        });
        let Some(ore) = rocks.iter().position(|rock| !rock.contents.is_empty()) else {
            continue;
        };
        // Keep the nearest ore in the initial sample even on a three-rock
        // contract. The other targets stay in order of distance.
        rocks[..=ore].rotate_right(1);
        rocks.truncate(required + 8);
        let mut site = Site {
            arrival,
            center,
            distance: center.distance(arrival).round() as u32,
            targets: Vec::with_capacity(rocks.len()),
            positions: Vec::with_capacity(rocks.len()),
            ore_targets: Vec::new(),
            sides: 0,
        };
        for rock in rocks {
            let id = offset + i64::from(rock.id);
            site.targets.push(id);
            site.positions.push(rock.position);
            if !rock.contents.is_empty() {
                site.ore_targets.push(id);
            }
            if site.targets.len() <= required {
                let outline = generate_outline(
                    AsteroidOutlineOptions {
                        id,
                        point_count: rock.point_count as usize,
                        radius: rock.radius,
                        radius_even: (rock.radius_even != 0.0).then_some(rock.radius_even),
                    },
                    &catalog.region_generation,
                );
                site.sides += outline.points.len() as u32;
            }
        }
        return Some(site);
    }
    None
}

pub(super) fn replacement(sector: &mut SectorRuntime, search: Search) -> Option<Site> {
    let world = &sector.running.world;
    let mut random = SeededRandom::new(f64::from(sector.sector.seed ^ world.tick as u32));
    let regions = &mut sector.regions;
    select(
        &mut regions.procedural,
        regions.id_offset,
        search,
        &mut random,
        &world.catalog,
    )
}

fn flying(world: &World, ship_id: i64) -> Option<&Ship> {
    let ship = world.entity(ship_id).and_then(ship_ref)?;
    let craft = &ship.craft;
    (!craft.object.dead && !craft.docked() && craft.transit_time == 0.0).then_some(ship)
}

pub(super) fn reached(
    sector: &SectorRuntime,
    ship_id: i64,
    site: Vector,
    difficulty: Difficulty,
) -> bool {
    let world = &sector.running.world;
    let Some(ship) = flying(world, ship_id) else {
        return false;
    };
    let (_, range) = settings(&world.catalog, difficulty);
    ship.craft.object.position.distance_squared(site) <= f64::from(range).powi(2)
}

pub(super) fn scan(
    sector: &SectorRuntime,
    ship_id: i64,
    center: Vector,
    objective: &mut Objective,
) -> bool {
    let Objective::Survey {
        required,
        scanned,
        targets,
        positions,
        ore_targets,
        found_ore,
        coverage,
        ..
    } = objective
    else {
        unreachable!()
    };
    let world = &sector.running.world;
    let Some(ship) = flying(world, ship_id) else {
        return false;
    };
    let lights = search_beams(ship)
        .filter(|light| light.active)
        .collect::<SmallVec<[_; 2]>>();
    let reach = lights
        .iter()
        .map(|light| light.maximum_distance())
        .fold(0.0, f64::max);
    let mut beams = None;
    let before = targets.len();
    let mut changed = false;
    // Visit only the rocks already marked on the HUD. A promoted standby
    // becomes eligible on the next tick, never on the same sweep.
    for i in (0..targets.len().min(*required - *scanned)).rev() {
        let id = targets[i];
        if !sector
            .regions
            .procedural
            .was_removed((id - sector.regions.id_offset) as u32)
        {
            let Some(target @ EntityKind::Asteroid(rock)) = world.entity(id).map(|e| &e.model)
            else {
                continue;
            };
            if !rock.object.dead
                && rock.object.position.distance_squared(center)
                    <= world.catalog.region_generation.field_search_margin.powi(2)
            {
                // Trace once, and only with a marked asteroid in reach.
                if lights.is_empty()
                    || rock.uncut_extent().is_some_and(|radius| {
                        rock.object
                            .position
                            .distance_squared(ship.craft.object.position)
                            > (reach + radius).powi(2)
                    })
                {
                    continue;
                }
                let beams = beams.get_or_insert_with(|| {
                    lights
                        .iter()
                        .map(|light| light.trace(ship, world))
                        .collect::<SmallVec<[_; 1]>>()
                });
                let complete = beams.iter().filter(|beam| beam.hits(target)).any(|beam| {
                    match coverage.expose(rock, beam) {
                        Exposure::Complete => true,
                        Exposure::Unchanged => false,
                        Exposure::Partial => {
                            changed = true;
                            false
                        }
                    }
                });
                if !complete {
                    continue;
                }
                *scanned += 1;
                *found_ore |= !rock.contents.is_empty();
            }
        }
        coverage.forget(id);
        targets.remove(i);
        if i < positions.len() {
            positions.remove(i);
        }
        ore_targets.retain(|&other| other != id);
        changed = true;
    }
    // If the last ore-bearing target was mined, promote an ore-bearing
    // standby. Old saves predate both the position and ore lists.
    let remaining = *required - *scanned;
    if targets.len() != before && remaining > 0 && !*found_ore && !positions.is_empty() {
        match targets.iter().position(|id| ore_targets.contains(id)) {
            Some(i) if i >= remaining => {
                targets.swap(remaining - 1, i);
                positions.swap(remaining - 1, i);
            }
            None => {
                targets.clear();
                positions.clear();
                *coverage = Default::default();
            }
            _ => {}
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survey_marks_the_nearest_ore_and_real_rocks_around_a_clear_center() {
        let catalog = Catalog::load().unwrap();
        let mut regions = RegionManager::new(25, &catalog, None);
        let offset = 1 << 32;
        for (required, difficulty) in [
            (1, Difficulty::Easy),
            (3, Difficulty::Medium),
            (24, Difficulty::Hard),
        ] {
            let search = |previous| Search {
                arrival: Vector::ZERO,
                previous,
                required,
                difficulty,
            };
            let choose = |regions: &mut RegionManager| {
                select(
                    regions,
                    offset,
                    search(None),
                    &mut SeededRandom::new(12345.0),
                    &catalog,
                )
                .unwrap()
            };
            let site = choose(&mut regions);
            assert_eq!(choose(&mut regions).targets, site.targets);
            let replacement = select(
                &mut regions,
                offset,
                search(Some(site.center)),
                &mut SeededRandom::new(12345.0),
                &catalog,
            )
            .unwrap();
            assert_ne!(site.center, replacement.center);
            assert!(
                replacement
                    .targets
                    .iter()
                    .all(|id| !site.targets.contains(id))
            );
            let (distance, _) = settings(&catalog, difficulty);
            for center in [site.center, replacement.center] {
                assert!((distance.min as f64..=distance.max as f64).contains(&center.length()));
            }
            assert_eq!(site.distance, site.center.length().round() as u32);
            let field = regions
                .fields(site.center, 1.0)
                .into_iter()
                .find(|field| field.position == site.center)
                .unwrap();
            let mut rocks = regions.field_asteroids(&field);
            rocks.sort_by_key(|rock| site.center.distance_squared(rock.position) as u64);
            let ore = rocks
                .iter()
                .position(|rock| !rock.contents.is_empty())
                .unwrap();
            assert_eq!(site.targets[0], offset + i64::from(rocks.remove(ore).id));
            assert_eq!(site.ore_targets[0], site.targets[0]);
            assert!(site.sides >= 3 * required as u32);
            assert!(site.targets.len() >= required);
            assert_eq!(site.positions.len(), site.targets.len());
            for (i, rock) in rocks.iter().take(site.targets.len() - 1).enumerate() {
                let id = site.targets[i + 1];
                assert_eq!(id, offset + i64::from(rock.id));
                assert_eq!(site.positions[i + 1], rock.position);
                assert_eq!(site.ore_targets.contains(&id), !rock.contents.is_empty());
                assert!(site.center.distance(rock.position) >= 150.0 + rock.radius);
            }
        }
    }

    #[test]
    fn survey_requires_a_sweep_and_remembers_lit_sections_after_reload() {
        use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
        use std::f64::consts::FRAC_PI_2;

        let catalog = Arc::new(Catalog::load().unwrap());
        let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
        let pilot = session.create_account(Instant::now()).unwrap();
        session.play(pilot);
        let id = session.accounts.get(&pilot).unwrap().ship_id;
        let start = session.sectors.start;
        let sector = &mut session.sectors[start];
        let world = &mut sector.running.world;
        let center = Vector::new(60_000.0, 0.0);
        let mut add = |offset, contents| {
            let id = world.ids.entity();
            let rock = Asteroid::new(
                id,
                AsteroidProperties {
                    object: ObjectProperties {
                        position: center + offset,
                        radius: Some(60.0),
                        ..Default::default()
                    },
                    contents,
                    ..Default::default()
                },
                &catalog,
                &mut world.outlines,
            );
            world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
            id
        };
        let empty = add(Vector::new(320.0, 0.0), vec![]);
        let ore = add(Vector::new(0.0, 320.0), vec![2]);
        let objective = |targets: Vec<i64>, required| Objective::Survey {
            required,
            scanned: 0,
            arrived: true,
            positions: vec![center; targets.len()],
            targets,
            coverage: Default::default(),
            ore_targets: vec![ore],
            found_ore: false,
            raid: false,
            risk: false,
            distance: 0,
            arrival: Vector::ZERO,
        };
        let mut job = objective(vec![empty, ore], 2);
        let progress = |job: &Objective| {
            let Objective::Survey {
                scanned, coverage, ..
            } = job
            else {
                unreachable!()
            };
            (*scanned, coverage.percent())
        };
        let ship = world.entity_mut(id).and_then(ship_mut).unwrap();
        ship.craft.object.position = center;
        ship.craft.object.rotation = 0.0;
        assert!(!scan(sector, id, center, &mut job));

        let world = &mut sector.running.world;
        let ship = world.entity_mut(id).and_then(ship_mut).unwrap();
        let lamp = ship
            .craft
            .mounts
            .iter_mut()
            .filter_map(|mount| mount.module.as_mut())
            .find(|module| module.spec.behavior == "searchLight")
            .unwrap();
        lamp.parts.last_mut().unwrap().activation_progress = 1.0;
        // A diamond close to the lens covers the entire fan. Amethyst only tints it.
        let position = center + lamp.parts.last().unwrap().position + Vector::new(25.0, 0.0);
        for (definition, expected) in [("diamond", false), ("amethyst", true)] {
            let world = &mut sector.running.world;
            let item_id = world.ids.entity();
            let item = crate::objects::item::Item::new(
                item_id,
                definition,
                ObjectProperties {
                    position,
                    ..Default::default()
                },
                &catalog,
            )
            .unwrap();
            world.add_entity(EntityKind::Item(Box::new(item)), false);
            let ship = flying(world, id).unwrap();
            let beam = search_beams(ship)
                .find(|lamp| lamp.active)
                .unwrap()
                .trace(ship, world);
            assert_eq!(
                beam.hits(&world.entity(item_id).unwrap().model),
                definition == "diamond"
            );
            // Only asteroids are eligible for this mission, even when
            // the opaque item itself is directly illuminated.
            let mut ineligible = objective(vec![item_id], 1);
            assert!(!scan(sector, id, center, &mut ineligible));
            assert_eq!(scan(sector, id, center, &mut job), expected);
            assert_eq!(progress(&job).1.is_some(), expected);
            sector.running.world.remove_entity(item_id);
        }
        // Repeating a partial hit does not increase coverage. Neither does
        // aiming the same beam at a standby.
        assert!(matches!(progress(&job), (0, Some(1..=99))));
        let before = progress(&job);
        job = serde_json::from_slice(&serde_json::to_vec(&job).unwrap()).unwrap();
        assert!(!scan(sector, id, center, &mut job));
        assert_eq!(progress(&job), before);
        let mut spare = objective(vec![ore, empty], 1);
        assert!(!scan(sector, id, center, &mut spare));

        for (index, (rock, angle)) in [(empty, 0.0), (ore, FRAC_PI_2)].into_iter().enumerate() {
            for turn in 0..12 {
                let world = &mut sector.running.world;
                let EntityKind::Asteroid(target) = &mut world.entity_mut(rock).unwrap().model
                else {
                    unreachable!()
                };
                target.object.rotation = f64::from(turn) * 0.5;
                for i in -12..=12 {
                    let ship = sector
                        .running
                        .world
                        .entity_mut(id)
                        .and_then(ship_mut)
                        .unwrap();
                    ship.craft.object.rotation = angle + f64::from(i) * 0.025;
                    scan(sector, id, center, &mut job);
                }
            }
            assert_eq!(progress(&job), (index + 1, None));
        }
        assert!(
            matches!(job, Objective::Survey { found_ore: true, ref targets, .. } if targets.is_empty())
        );

        // A missing ore target must be replaced with another ore target,
        // even if the nearest standby is empty.
        let mut spare = objective(vec![ore, empty, ore + 1], 1);
        if let Objective::Survey {
            ore_targets,
            positions,
            ..
        } = &mut spare
        {
            ore_targets.push(ore + 1);
            positions[2] = Vector::ZERO;
        }
        sector.regions.restore_removal(ore);
        assert!(scan(sector, id, center, &mut spare));
        assert!(
            matches!(spare, Objective::Survey { scanned: 0, targets, positions, .. } if targets == [ore + 1, empty] && positions[0] == Vector::ZERO)
        );

        // There is no ore left on this list. Request another field rather
        // than sending the pilot back with only empty samples.
        let mut depleted = objective(vec![ore, empty], 1);
        assert!(scan(sector, id, center, &mut depleted));
        assert!(
            matches!(depleted, Objective::Survey { scanned: 0, targets, .. } if targets.is_empty())
        );
    }
}
