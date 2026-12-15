use std::sync::Arc;

use crate::npc::roles::miner;
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::protocol::SimulationEvent;
use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::survey::ReleasedOre;

#[test]
fn survey_keeps_sleeping_fragments_and_forgets_destroyed_sources() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let world = &mut fixture.running.world;
    let source_id = world.ids.entity();
    let fragment_id = world.ids.entity();
    let position = Vector::new(12_000.0, 0.0);
    let mut rock = Asteroid::new(
        fragment_id,
        AsteroidProperties {
            object: ObjectProperties {
                position,
                radius: Some(23.0),
                shape_outline: Some(shape_outline(vec![
                    [-18.0, -13.0],
                    [18.0, 0.0],
                    [-18.0, 13.0],
                ])),
                ..Default::default()
            },
            contents: vec![catalog.item_specs["gold"].resource],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    rock.source_id = source_id;
    let mut miner = miner::Controller::restore(3, 4, Default::default());
    miner.survey.record(&rock, Vector::ZERO, true);
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture.regions.sync(world, &[Vector::ZERO]);
    assert!(world.entity(fragment_id).is_none());
    assert!(fixture.regions.sleeping(fragment_id).is_some());

    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.set_benchmark_miners(true);
    npcs.miners.push(miner);
    let destroyed = |asteroid_id| SimulationEvent::AsteroidDestroyed {
        asteroid_id,
        source_id,
        debris: false,
        by: 0,
        contents: Vec::new(),
    };
    npcs.after_tick(fixture.context(), &[destroyed(source_id)]);
    assert!(npcs.miners[0].survey.sources.contains_key(&source_id));

    let world = &mut fixture.running.world;
    fixture.regions.sync(world, &[position]);
    assert!(world.remove_entity(fragment_id).is_some());
    npcs.after_tick(fixture.context(), &[destroyed(fragment_id)]);
    assert!(npcs.miners[0].survey.sources.is_empty());
}

#[test]
fn miner_revisits_nearby_loose_ore_with_space_for_more() {
    check_miner_reacquires_ore(1.0, 4.0, 2);
}

#[test]
fn miner_flies_to_distant_ore_before_opening_its_hatches() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    // The fifth trip stalled in open space at this heading and range.
    fixture.ship_mut(ship_id).craft.object.rotation = -1.82272;
    for _ in 0..6 {
        let id = fixture.running.world.ids.entity();
        let mut gold = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        gold.object.mined = true;
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(gold)));
    }
    let id = fixture.running.world.ids.entity();
    add_mined_gold(
        &mut fixture.running.world,
        id,
        ObjectProperties {
            position: Vector::new(-110.76410, -353.42676),
            rotation: -1.06098,
            ..ObjectProperties::default()
        },
    );
    fixture.warm_up();

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.home.position = Vector::new(1887.0, 3636.0);
    controller.state.activity = miner::Activity::Collecting;
    controller.state.target_id = Some(id);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    for _ in 0..300 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut WorldAccess::new(fixture.context(), &mut npcs.access),
        );
        if now < 0.5 {
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
        }
        let events = fixture.step();
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, by, .. }
                if *item_id == id && *by == observer)
        }) {
            assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("miner did not catch the distant ore");
}

#[test]
fn miner_can_work_an_indivisible_seam_with_one_slot_left() {
    check_miner_leaves_ore_for_another_trip(1, 2, false);
}

#[test]
fn miner_remembers_unmined_ore_when_a_pirate_interrupts_a_cut() {
    check_miner_leaves_ore_for_another_trip(2, 1, true);
}

fn check_miner_leaves_ore_for_another_trip(slots: usize, first_seam_size: usize, interrupt: bool) {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let capacity = fixture.ship(ship_id).cargo_space;
    for _ in 0..capacity - slots {
        let id = fixture.running.world.ids.entity();
        let gold = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(gold)));
    }
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let rocks = [
        (Vector::new(105.0, 0.0), first_seam_size),
        (Vector::new(115.0, 130.0), 1),
        (Vector::new(235.0, 65.0), 1),
    ]
    .map(|(position, pieces)| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(23.0),
                    health: Some(15.0),
                    shape_outline: Some(shape_outline(vec![
                        [-18.0, -15.0],
                        [18.0, -15.0],
                        [18.0, 15.0],
                        [-18.0, 15.0],
                    ])),
                    ..Default::default()
                },
                contents: vec![2; pieces],
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source;
        rock.source_offset = position;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    });
    fixture.warm_up();
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut released = 0;
    let step = catalog.simulation.simulation_step;
    for _ in 0..1_350 {
        let now = fixture.running.world.tick as f64 * step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        controller.update(now, &catalog, &mut access);
        if released < slots {
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
        }
        let events = fixture.step();
        released += events.iter().filter(|event| {
            matches!(event, SimulationEvent::ItemMined { by, source_id, .. } if *by == observer && *source_id == source)
        }).count();
        let now = fixture.running.world.tick as f64 * step;
        controller.observe_mining_events(
            now,
            &WorldAccess::new(fixture.context(), &mut npcs.access),
            &events,
        );
        if interrupt && released == 1 {
            controller.receive_cargo_demand(-1, now);
            controller.update(
                now,
                &catalog,
                &mut WorldAccess::new(fixture.context(), &mut npcs.access),
            );
            assert_eq!(controller.state.activity, miner::Activity::Returning);
            assert_eq!(controller.survey.batch(source).unwrap().pieces, 2);
            assert!(!fixture.inputs[&observer].input.horn_drill);
            return;
        }
        if fixture.ship(ship_id).craft.cargo_contents.len() == capacity {
            assert_eq!(released, slots.max(first_seam_size));
            let uncut = rocks.len() - 1 - slots.saturating_sub(first_seam_size);
            assert_eq!(
                rocks
                    .iter()
                    .filter(|&&id| fixture.running.world.entity(id).is_some())
                    .count(),
                uncut
            );
            assert_eq!(controller.survey.batch(source).unwrap().pieces, uncut);
            assert_eq!(controller.survey.released.len(), released - slots);
            assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("the miner released {released} pieces without filling the remaining {slots} slots");
}

#[test]
fn miner_revisits_released_ore_beyond_the_local_search() {
    check_miner_reacquires_ore(5.2, 16.0, 1);
}

fn check_miner_reacquires_ore(distance_scale: f64, time_to_reacquire: f64, free_slots: usize) {
    use crate::objects::craft::CargoObject;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let slots = fixture.ship(ship_id).cargo_space;
    for _ in free_slots..slots {
        let id = fixture.running.world.ids.entity();
        let item = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(item)));
    }
    fixture.ship_mut(ship_id).craft.object.rotation = 2.3;
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let item_position = Vector::new(-159.0, 128.0) * distance_scale;
    add_mined_gold(
        world,
        item_id,
        ObjectProperties {
            position: item_position,
            ..ObjectProperties::default()
        },
    );
    // This is the intervening fragment from the first stationary frame in
    // the third trip. The drifted item is out of sight from the ship.
    let rock_id = world.ids.entity();
    add_rock(
        world,
        Some(rock_id),
        AsteroidProperties {
            object: ObjectProperties {
                position: if distance_scale > 1.0 {
                    item_position * 0.63
                } else {
                    Vector::new(-98.0, 59.0)
                },
                rotation: -2.355,
                shape_outline: Some(shape_outline(vec![
                    [21.2, -88.6],
                    [51.5, -30.4],
                    [22.5, 29.4],
                    [-6.5, 89.3],
                    [-54.2, 29.4],
                    [-25.2, -30.4],
                ])),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
    );
    let competing_ore = (free_slots > 1).then(|| {
        let id = world.ids.entity();
        add_rock(
            world,
            Some(id),
            AsteroidProperties {
                object: ObjectProperties {
                    position: Vector::new(125.0, -45.0),
                    radius: Some(23.0),
                    health: Some(15.0),
                    shape_outline: Some(shape_outline(vec![
                        [-18.0, -13.0],
                        [18.0, 0.0],
                        [-18.0, 13.0],
                    ])),
                    ..Default::default()
                },
                contents: vec![catalog.item_specs["gold"].resource],
                ..Default::default()
            },
        );
        id
    });
    let mut controller = miner::Controller::restore(ship_id, observer, Default::default());
    controller.survey.released.insert(
        item_id,
        ReleasedOre {
            last_seen: item_position,
            source: Some(rock_id),
        },
    );
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    assert!(!miner::MinerEnvironment::clear_view(
        &access,
        Vector::ZERO,
        item_position,
        item_id,
    ));
    controller.update(0.0, &catalog, &mut access);
    assert!(!fixture.inputs[&observer].input.cargo_hatch);
    if competing_ore.is_some() {
        assert_eq!(controller.state.activity, miner::Activity::Collecting);
    }

    let mut reacquired = None;
    for _ in 0..600 {
        let events = fixture.step();
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        controller.observe_mining_events(now, &access, &events);
        controller.update(now, &catalog, &mut access);
        assert!(!fixture.inputs[&observer].input.search_light);
        if controller.state.target_id == Some(item_id) {
            reacquired.get_or_insert(now);
        }
        if fixture.ship(ship_id).craft.cargo_contents.len() > slots - free_slots {
            break;
        }
    }
    assert!(reacquired.is_some_and(|seconds| seconds < time_to_reacquire));
    assert!(
        fixture
            .ship(ship_id)
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == item_id)
    );
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
    if let Some(id) = competing_ore {
        assert!(fixture.running.world.entity(id).is_some());
    }
}

#[test]
fn a_miner_cannot_record_seams_through_loose_cargo() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let mut miner =
        miner::Controller::restore(ship_id, fixture.players[0].observer_id, Default::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = 0.0;
    let lamp = ship
        .craft
        .mounts
        .iter_mut()
        .filter_map(|mount| mount.module.as_mut())
        .find(|module| module.spec.behavior == "searchLight")
        .unwrap()
        .parts
        .last_mut()
        .unwrap();
    lamp.activation_progress = 1.0;
    let lens = lamp.position;
    let world = &mut fixture.running.world;
    let rock = world.ids.entity();
    add_rock(
        world,
        Some(rock),
        AsteroidProperties {
            object: ObjectProperties {
                position: lens + Vector::new(300.0, 0.0),
                radius: Some(50.0),
                ..Default::default()
            },
            contents: vec![2],
            ..Default::default()
        },
    );
    let cargo = world.ids.entity();
    add_mined_gold(
        world,
        cargo,
        ObjectProperties {
            position: lens + Vector::new(25.0, 0.0),
            ..Default::default()
        },
    );
    for visible in [false, true] {
        if visible {
            fixture.running.world.remove_entity(cargo);
        }
        let access = WorldAccess::new(fixture.context(), &mut npcs.access);
        miner.observe_illuminated_ore(access.live_ship(ship_id).unwrap(), &access, &catalog);
        assert_eq!(miner.survey.sources.contains_key(&rock), visible);
    }
}
