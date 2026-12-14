//! A survey begins at a real field center and samples its innermost asteroids.

use crate::npc::shared::perception::clear_sight;
use crate::objects::search_light::search_beams;
use crate::simulation::geometry::rotate_point;
use crate::simulation::region_manager::RegionManager;

use super::*;

pub(super) fn select(
    regions: &mut RegionManager,
    offset: i64,
    arrival: Vector,
    required: usize,
    random: &mut SeededRandom,
    catalog: &Catalog,
) -> Option<(Vector, Vec<i64>)> {
    // About two to three minutes at Mustang cruising speed.
    let mut fields = regions.fields(arrival, 42_000.0);
    fields.retain(|field| (28_000.0..=42_000.0).contains(&field.position.distance(arrival)));
    let first = (random.next_float() * fields.len() as f64) as usize;
    fields.rotate_left(first);
    for field in fields {
        let center = field.position;
        // Leave room to fly through the 100m arrival zone.
        if !regions.clear_approach(center, 150.0, catalog) {
            continue;
        }
        let mut rocks = regions.field_asteroids(&field);
        // The initial group and any replacements must be in sight from the marker.
        let reach = catalog.simulation.visible_range - 100.0;
        rocks.retain(|rock| center.distance_squared(rock.position) <= reach.powi(2));
        if rocks.len() < required {
            continue;
        }
        rocks.sort_by(|a, b| {
            center
                .distance_squared(a.position)
                .total_cmp(&center.distance_squared(b.position))
        });
        // Standbys replace targets mined by other pilots. Only the first
        // remaining targets are marked and eligible for credit.
        let targets = rocks
            .iter()
            .take(required + 8)
            .map(|rock| offset + i64::from(rock.id))
            .collect();
        return Some((center, targets));
    }
    None
}

pub(super) fn replacement(
    sector: &mut SectorRuntime,
    origin: Vector,
    remaining: usize,
) -> Option<(Vector, Vec<i64>)> {
    let world = &sector.running.world;
    let mut random = SeededRandom::new(f64::from(sector.sector.seed ^ world.tick as u32));
    let regions = &mut sector.regions;
    select(
        &mut regions.procedural,
        regions.id_offset,
        origin,
        remaining,
        &mut random,
        &world.catalog,
    )
}

fn flying(world: &World, ship_id: i64) -> Option<&Ship> {
    let ship = world.entity(ship_id).and_then(ship_ref)?;
    let craft = &ship.craft;
    (!craft.object.dead && !craft.docked() && craft.transit_time == 0.0).then_some(ship)
}

pub(super) fn reached(sector: &SectorRuntime, ship_id: i64, site: Vector) -> bool {
    let world = &sector.running.world;
    let Some(ship) = flying(world, ship_id) else {
        return false;
    };
    let range = world
        .catalog
        .mission_specs
        .iter()
        .find_map(|spec| match spec.task {
            Task::Survey { range, .. } => Some(range),
            _ => None,
        })
        .unwrap();
    ship.craft.object.position.distance_squared(site) <= f64::from(range).powi(2)
}

pub(super) fn scan(
    sector: &SectorRuntime,
    ship_id: i64,
    center: Vector,
    targets: &mut Vec<i64>,
    remaining: usize,
) -> usize {
    let world = &sector.running.world;
    let Some(ship) = flying(world, ship_id) else {
        return 0;
    };
    let object = &ship.craft.object;

    let mut active = remaining;
    let mut scanned = 0;
    targets.retain(|&id| {
        if sector
            .regions
            .procedural
            .was_removed((id - sector.regions.id_offset) as u32)
        {
            return false;
        }
        if active == 0 {
            return true;
        }
        active -= 1;
        let Some(EntityKind::Asteroid(rock)) = world.entity(id).map(|entity| &entity.model) else {
            return true;
        };
        if rock.object.position.distance_squared(center)
            > world.catalog.region_generation.field_search_margin.powi(2)
        {
            return false;
        }
        let revealed = search_beams(ship)
            .filter(|light| light.active)
            .any(|light| {
                let origin = object.position + rotate_point(light.offset, object.rotation);
                light.in_range(origin, rock)
                    && light
                        .illuminated(
                            origin,
                            object.rotation,
                            rock,
                            &world.catalog,
                            |from, to, id| clear_sight(from, to, id, world.entities()),
                        )
                        .any(|(_, part)| rock.contents.is_empty() || !part.contents.is_empty())
            });
        scanned += usize::from(revealed);
        !revealed
    });
    scanned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survey_marks_innermost_rocks_around_a_clear_distant_center() {
        let catalog = Catalog::load().unwrap();
        let mut regions = RegionManager::new(25, &catalog, None);
        let offset = 1 << 32;
        let choose = |regions: &mut RegionManager| {
            select(
                regions,
                offset,
                Vector::ZERO,
                8,
                &mut SeededRandom::new(12345.0),
                &catalog,
            )
            .unwrap()
        };
        let (center, ids) = choose(&mut regions);
        assert_eq!(choose(&mut regions), (center, ids.clone()));
        assert!((28_000.0..=42_000.0).contains(&center.length()));
        let field = regions
            .fields(center, 1.0)
            .into_iter()
            .find(|field| field.position == center)
            .unwrap();
        let mut rocks = regions.field_asteroids(&field);
        rocks.sort_by(|a, b| {
            center
                .distance_squared(a.position)
                .total_cmp(&center.distance_squared(b.position))
        });
        assert!(ids.len() >= 8);
        for (id, rock) in ids.iter().zip(rocks) {
            assert_eq!(*id, offset + i64::from(rock.id));
            assert!(center.distance(rock.position) >= 150.0 + rock.radius);
        }
    }

    #[test]
    fn a_clear_active_beam_reveals_empty_and_ore_bearing_rocks_once() {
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
        let mut targets = vec![empty, ore];
        let ship = world.entity_mut(id).and_then(ship_mut).unwrap();
        ship.craft.object.position = center;
        ship.craft.object.rotation = 0.0;
        assert_eq!(scan(sector, id, center, &mut targets, 2), 0);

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
        // The empty rock is not marked while it is only a standby.
        let mut spare = vec![ore, empty];
        assert_eq!(scan(sector, id, center, &mut spare, 1), 0);
        assert_eq!(scan(sector, id, center, &mut targets, 2), 1);
        assert_eq!(targets, [ore]);
        assert_eq!(scan(sector, id, center, &mut targets, 1), 0);

        let mut hits = 0;
        for i in -12..=12 {
            let ship = sector
                .running
                .world
                .entity_mut(id)
                .and_then(ship_mut)
                .unwrap();
            ship.craft.object.rotation = FRAC_PI_2 + f64::from(i) * 0.025;
            hits += scan(sector, id, center, &mut targets, 1);
        }
        assert_eq!(hits, 1);
        assert!(targets.is_empty());
        sector.regions.restore_removal(ore);
        assert_eq!(scan(sector, id, center, &mut spare, 1), 0);
        assert_eq!(spare, [empty]);
    }
}
