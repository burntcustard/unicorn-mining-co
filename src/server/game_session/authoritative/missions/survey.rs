//! A survey begins at a real field center and samples its innermost asteroids.

use crate::objects::modules::search_light::{coverage::Exposure, search_beams};
use crate::protocol::AsteroidDescription;
use crate::simulation::asteroid_geometry::point_count_for;
use crate::simulation::region_manager::RegionManager;

use super::*;

#[derive(Default)]
pub(super) struct Site {
    pub(super) arrival: Vector,
    pub(super) center: Vector,
    pub(super) distance: u32,
    pub(super) range: u32,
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
        let rocks = regions.field_asteroids(&field);
        if !eligible(&rocks, required) {
            continue;
        }
        // Estimate the sample from the whole field without picking targets or
        // generating outlines. The quoted price survives subsequent mining.
        let sides: usize = rocks
            .iter()
            .map(|rock| {
                if rock.point_count > 0 {
                    rock.point_count as usize
                } else {
                    point_count_for(
                        rock.radius,
                        catalog.region_generation.asteroid_point_count_scale,
                    )
                }
            })
            .sum();
        return Some(Site {
            arrival,
            center,
            distance: center.distance(arrival).round() as u32,
            range,
            sides: ((sides * required + rocks.len() / 2) / rocks.len()) as u32,
        });
    }
    None
}

fn eligible(rocks: &[Arc<AsteroidDescription>], required: usize) -> bool {
    rocks.len() >= required && rocks.iter().any(|rock| !rock.contents.is_empty())
}

// The field center identifies the generating field even where two fields overlap.
fn surviving(regions: &mut RegionManager, center: Vector) -> Vec<Arc<AsteroidDescription>> {
    regions
        .fields(center, 1.0)
        .iter()
        .find(|field| field.position == center)
        .map(|field| regions.field_asteroids(field))
        .unwrap_or_default()
}

pub(super) fn available(regions: &mut RegionManager, center: Vector, required: usize) -> bool {
    eligible(&surviving(regions, center), required)
}

// At acceptance mark exactly the contracted sample. During flight fill only
// vacancies, leaving progress and every surviving marker in place.
pub(super) fn mark(
    regions: &mut RegionManager,
    offset: i64,
    center: Vector,
    objective: &mut Objective,
) -> bool {
    let Objective::Survey {
        required,
        scanned,
        targets,
        excluded,
        positions,
        ore_targets,
        found_ore,
        ..
    } = objective
    else {
        unreachable!()
    };
    let needed = required.saturating_sub(*scanned + targets.len());
    if needed == 0 {
        return true;
    }
    let mut rocks = surviving(regions, center);
    rocks.retain(|rock| {
        let id = offset + i64::from(rock.id);
        !targets.contains(&id) && !excluded.contains(&id)
    });
    if rocks.len() < needed
        || (excluded.is_empty() && targets.is_empty() && !eligible(&rocks, needed))
    {
        return false;
    }
    rocks.sort_by(|a, b| {
        center
            .distance_squared(a.position)
            .total_cmp(&center.distance_squared(b.position))
    });
    if !*found_ore
        && ore_targets.is_empty()
        && let Some(i) = rocks.iter().position(|rock| !rock.contents.is_empty())
    {
        rocks[..=i].rotate_right(1);
    }
    for rock in rocks.into_iter().take(needed) {
        let id = offset + i64::from(rock.id);
        targets.push(id);
        positions.push(rock.position);
        if !rock.contents.is_empty() {
            ore_targets.push(id);
        }
    }
    true
}

// Check removals even before the pilot arrives, or while they are away.
// A missing streamed entity alone does not mean an asteroid was mined.
pub(super) fn replenish(sector: &mut SectorRuntime, mission: &mut Mission) -> Result<bool, ()> {
    let Objective::Survey {
        required,
        scanned,
        targets,
        positions,
        ore_targets,
        excluded,
        coverage,
        ..
    } = &mut mission.objective
    else {
        return Ok(false);
    };
    let regions = &mut sector.regions;
    for i in (0..targets.len()).rev() {
        let id = targets[i];
        if regions
            .procedural
            .was_removed((id - regions.id_offset) as u32)
        {
            coverage.forget(id);
            targets.remove(i);
            if i < positions.len() {
                positions.remove(i);
            }
            ore_targets.retain(|&other| other != id);
            excluded.push(id);
        }
    }
    if targets.len() + *scanned >= *required {
        return Ok(false);
    }
    let center = mission.waypoint.ok_or(())?;
    mark(
        &mut regions.procedural,
        regions.id_offset,
        center,
        &mut mission.objective,
    )
    .then_some(true)
    .ok_or(())
}

fn flying(world: &World, ship_id: i64) -> Option<&Ship> {
    let ship = world.entity(ship_id).and_then(ship_ref)?;
    let craft = &ship.craft;
    (!craft.object.dead && !craft.docked() && craft.transit_time == 0.0).then_some(ship)
}

pub(super) fn reached(sector: &SectorRuntime, ship_id: i64, site: Vector, range: u32) -> bool {
    let world = &sector.running.world;
    let Some(ship) = flying(world, ship_id) else {
        return false;
    };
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
        excluded,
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
    let mut changed = false;
    // A replacement becomes eligible on the next tick, never on the same sweep.
    for i in (0..targets.len().min(*required - *scanned)).rev() {
        let id = targets[i];
        let Some(target @ EntityKind::Asteroid(rock)) = world.entity(id).map(|e| &e.model) else {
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
            let complete = beams
                .iter()
                .filter(|beam| beam.hits(target))
                .any(|beam| match coverage.expose(rock, beam) {
                    Exposure::Complete => true,
                    Exposure::Unchanged => false,
                    Exposure::Partial => {
                        changed = true;
                        false
                    }
                });
            if !complete {
                continue;
            }
            *scanned += 1;
            *found_ore |= !rock.contents.is_empty();
        }
        coverage.forget(id);
        excluded.push(id);
        targets.remove(i);
        if i < positions.len() {
            positions.remove(i);
        }
        ore_targets.retain(|&other| other != id);
        changed = true;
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
                    search(None),
                    &mut SeededRandom::new(12345.0),
                    &catalog,
                )
                .unwrap()
            };
            let site = choose(&mut regions);
            assert_eq!(choose(&mut regions).center, site.center);
            let replacement = select(
                &mut regions,
                search(Some(site.center)),
                &mut SeededRandom::new(12345.0),
                &catalog,
            )
            .unwrap();
            assert_ne!(site.center, replacement.center);
            let (distance, range) = settings(&catalog, difficulty);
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
            assert!(site.sides >= 3 * required as u32);
            let center = site.center;
            let mut objective = site.assignment(required, false);
            assert!(mark(&mut regions, offset, center, &mut objective));
            let Objective::Survey {
                targets,
                positions,
                ore_targets,
                ..
            } = objective
            else {
                unreachable!()
            };
            assert_eq!(targets[0], offset + i64::from(rocks.remove(ore).id));
            assert_eq!(ore_targets[0], targets[0]);
            assert_eq!(targets.len(), required);
            assert_eq!(positions.len(), targets.len());
            for (i, rock) in rocks.iter().take(targets.len() - 1).enumerate() {
                let id = targets[i + 1];
                assert_eq!(id, offset + i64::from(rock.id));
                assert_eq!(positions[i + 1], rock.position);
                assert_eq!(ore_targets.contains(&id), !rock.contents.is_empty());
                assert!(center.distance(rock.position) >= f64::from(range) + 50.0 + rock.radius);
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
            range: 100,
            scanned: 0,
            excluded: Vec::new(),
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
        ship.craft.docked_to = None;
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
    }
}
