use std::sync::Arc;

use crate::npc::roles::miner;
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::test_support::*;
use crate::objects::item::Item;
use crate::protocol::SimulationEvent;
use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn miner_clears_detached_triangles_while_mining_its_batch() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let mut triangle = |position, decay, source_id| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    decay: Some(decay),
                    radius: Some(38.0),
                    health: Some(15.0),
                    shape_outline: Some(shape_outline(vec![
                        [-30.0, -22.0],
                        [36.0, 0.0],
                        [-10.0, 28.0],
                    ])),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source_id;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    };
    let first = triangle(Vector::new(115.0, 0.0), 0.0, source);
    let second = triangle(Vector::new(128.0, 118.0), 0.0, source);
    let dust = triangle(Vector::new(-95.0, 62.0), 60.0, source);
    let foreign = triangle(Vector::new(-110.0, 180.0), 0.0, source - 1);
    let remaining_seam = world.ids.entity();
    let seam_position = Vector::new(235.0, -140.0);
    let mut seam = Asteroid::new(
        remaining_seam,
        AsteroidProperties {
            object: ObjectProperties {
                position: seam_position,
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
            contents: vec![2],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    seam.source_id = source;
    seam.source_offset = seam_position;
    world.add_entity(EntityKind::Asteroid(Box::new(seam)), false);
    let gold = world.ids.entity();
    let mut item = Item::new(
        gold,
        "gold",
        ObjectProperties {
            position: Vector::new(24.0, 105.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture.warm_up();

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(
        ship,
        observer,
        miner::State {
            asteroid_source: Some(source),
            ..Default::default()
        },
    );
    controller.observe_mining_events(
        0.0,
        &WorldAccess::new(fixture.context(), &mut npcs.access),
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id: gold,
            by: observer,
        }],
    );
    let step = catalog.simulation.simulation_step;
    let mut mined_remaining_seam = false;
    for _ in 0..1_350 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut WorldAccess::new(fixture.context(), &mut npcs.access),
        );
        if fixture.inputs[&observer].input.cargo_hatch {
            for fragment in [first, second] {
                assert!(fixture.running.world.entity(fragment).is_none());
            }
        }
        assert!(!fixture.inputs[&observer].input.search_light);
        let events = fixture.step();
        controller.observe_mining_events(
            now + step,
            &WorldAccess::new(fixture.context(), &mut npcs.access),
            &events,
        );
        assert!(!events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *by == observer && [dust, foreign].contains(target_id))
        }));
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemMined { asteroid_id, by, .. }
                if *by == observer && *asteroid_id == remaining_seam)
        }) {
            assert!(fixture.running.world.entity(first).is_none());
            mined_remaining_seam = true;
        }
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, by, .. }
                if *item_id == gold && *by == observer)
        }) {
            assert!(mined_remaining_seam);
            assert_eq!(fixture.ship(ship).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("the miner did not collect the gold after clearing the split triangles");
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_opens_a_shared_pickup_pocket_before_retrying_the_hatch() {
    use crate::simulation::asteroid_geometry::AsteroidSegment;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let craft = fixture.ship_mut(id);
    // Two pieces from the same cut stayed in the pocket at 4:19 on seed 25.
    craft.craft.object.rotation = -2.17817;
    craft.craft.object.spin = -0.31381;
    craft.craft.object.velocity = Vector::new(6.18032, -6.99113);
    craft.craft.set_module_active("cargoHatch", true);
    craft.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    let wall = world.ids.entity();
    let outline = [
        [-70.68340069, -60.24463013],
        [-67.22287470, -123.51777326],
        [-3.25911992, -92.71445243],
        [-6.71964591, -29.44130930],
        [42.78613232, 16.59495753],
        [105.92163590, -5.21080572],
        [88.00313336, 73.29528342],
        [24.86762977, 95.10104666],
        [-24.63814845, 49.06477984],
        [-74.14392668, 3.02851301],
    ];
    let segments = [
        [9, 0, 1],
        [9, 1, 2],
        [9, 2, 3],
        [9, 3, 4],
        [4, 5, 6],
        [9, 4, 6],
        [9, 6, 7],
        [7, 8, 9],
    ]
    .map(|indices| AsteroidSegment {
        contents: Vec::new(),
        health: 18.0,
        max_health: 18.0,
        mass: 680.0,
        outline: shape_outline(indices.map(|index| outline[index]).to_vec()),
    });
    add_rock(
        world,
        Some(wall),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-110.95628, 4.18627),
                rotation: 1.15623,
                radius: Some(141.0),
                health: Some(144.0),
                shape_outline: Some(shape_outline(outline.to_vec())),
                ..ObjectProperties::default()
            },
            segments: Some(segments.to_vec()),
            ..AsteroidProperties::default()
        },
    );
    let items = [
        Vector::new(-63.67247, -6.72755),
        Vector::new(-59.91810, 12.10145),
    ]
    .map(|position| {
        let id = world.ids.entity();
        add_mined_gold(
            world,
            id,
            ObjectProperties {
                position,
                ..ObjectProperties::default()
            },
        );
        id
    });
    fixture
        .inputs
        .entry(observer)
        .or_default()
        .input
        .cargo_hatch = true;
    fixture.step();
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut pilot = miner::Controller::restore(id, observer, miner::State::default());
    pilot.state.activity = miner::Activity::Collecting;
    pilot.state.target_id = Some(items[0]);
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    pilot.observe_mining_events(
        0.0,
        &access,
        &items.map(|item_id| SimulationEvent::ItemMined {
            asteroid_id: wall,
            source_id: wall,
            item_id,
            by: observer,
        }),
    );
    pilot.update(0.0, &catalog, &mut access);
    assert_eq!(
        pilot.pickup_plan,
        Some("Opening the pocket shared by loose ore")
    );
    assert!(
        !fixture.inputs[&observer].input.cargo_hatch
            && !fixture.inputs[&observer].input.search_light
    );
    let mut cut = false;
    for _ in 0..120 {
        let events = fixture.step();
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *target_id == wall && *by == observer)
        }) {
            cut = true;
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
            break;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        pilot.observe_mining_events(now, &access, &events);
        pilot.update(now, &catalog, &mut access);
    }
    assert!(cut);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_checks_the_other_intact_triangle_after_breaking_the_first() {
    use crate::simulation::asteroid_geometry::AsteroidSegment;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = -0.21645;
    ship.craft.object.spin = 0.02444;
    ship.craft.object.velocity = Vector::new(14.37516, 3.36936);
    ship.forward = 0.055;
    ship.craft.set_module_active("hornDrill", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));

    // The quarry and gold positions from 12:14 on trip four. This wall
    // splits into two full-size triangles, then each can shed small debris.
    let world = &mut fixture.running.world;
    let back_wall_id = world.ids.entity();
    let back_wall = Asteroid::new(
        back_wall_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-95.73013, 24.35014),
                rotation: -1.29057,
                radius: Some(149.22223),
                shape_outline: Some(shape_outline(vec![
                    [38.96069107, -112.771217],
                    [107.38222081, -101.7611561],
                    [56.13969888, -37.505066],
                    [9.35495191, 6.95776418],
                    [5.89442592, 70.23090731],
                    [-12.02407662, 148.73699645],
                    [-61.52985485, 102.70072962],
                    [-58.06932886, 39.42758648],
                    [-54.60880287, -23.84555665],
                    [-7.8240559, -68.30838682],
                ])),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(back_wall)), false);
    let wall_id = world.ids.entity();
    let corners = [
        [-7.94979316, 37.53908673],
        [-57.45557138, -8.49718009],
        [9.96870939, -40.9670024],
        [55.18571043, 15.73332349],
    ];
    let segment = |indices: [usize; 3], health| AsteroidSegment {
        contents: Vec::new(),
        health,
        mass: 680.0,
        max_health: health,
        outline: shape_outline(indices.map(|index| corners[index]).to_vec()),
    };
    let wall = Asteroid::new(
        wall_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(82.5561, 12.6385),
                rotation: -1.16115,
                spin: 0.0112,
                radius: Some(58.0805),
                health: Some(58.0805),
                shape_outline: Some(shape_outline(corners.to_vec())),
                ..ObjectProperties::default()
            },
            segments: Some(vec![segment([0, 1, 2], 40.0), segment([0, 2, 3], 20.0)]),
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(wall)), false);
    let item_id = world.ids.entity();
    add_mined_gold(
        world,
        item_id,
        ObjectProperties {
            position: Vector::new(45.8018, 20.35796),
            velocity: Vector::new(36.22219, 2.86045),
            rotation: 1.77542,
            spin: -0.99414,
            ..ObjectProperties::default()
        },
    );

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.activity = miner::Activity::Clearing;
    controller.state.target_id = Some(item_id);
    let mut triangles = None;
    let mut follow_up = None;
    let mut drilled_second = false;
    for _ in 0..150 {
        let mut wall_split = false;
        let events = fixture.step();
        for event in &events {
            match event {
                SimulationEvent::AsteroidSplit {
                    asteroid_id,
                    by,
                    child_ids,
                } if *asteroid_id == wall_id => {
                    assert_eq!(*by, observer);
                    triangles = <[i64; 2]>::try_from(child_ids.as_slice()).ok();
                    wall_split = true;
                }
                SimulationEvent::DrillDamage { target_id, by, .. }
                    if Some(*target_id) == follow_up && *by == observer =>
                {
                    drilled_second = true;
                }
                _ => {}
            }
        }
        if drilled_second {
            break;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        if wall_split {
            let mut mining = miner::Controller::restore(ship_id, observer, miner::State::default());
            mining.state.activity = miner::Activity::Mining;
            mining.observe_mining_events(now, &access, &events);
            let plan = mining.recorded_work_plan();
            assert_eq!(
                plan["triangleSplits"],
                serde_json::json!([triangles.unwrap()])
            );
            assert!(plan["pickupSplit"].is_null());
        }
        controller.observe_mining_events(now, &access, &events);
        controller.update(now, &catalog, &mut access);
        if controller.pickup_plan == Some("Clearing the second triangle from the same split") {
            follow_up = triangles.unwrap().into_iter().find(|id| {
                fixture
                    .running
                    .world
                    .entity(*id)
                    .is_some_and(|entity| !entity.model.object().dead)
            });
            let input = fixture.inputs[&observer].input;
            assert!(input.horn_drill && !input.cargo_hatch && !input.search_light);
        }
    }
    assert!(drilled_second);
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
}
