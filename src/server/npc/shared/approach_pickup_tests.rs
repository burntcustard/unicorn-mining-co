use std::sync::Arc;

use crate::npc::roles::miner;
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::approach_pickup::{
    PickupRequirement, collection_centers, collection_hatch_open, pickup_forecast,
};
use crate::npc::shared::forecast_contact::{HeldControls, contact_forecast};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::npc::test_support::*;
use crate::objects::ship::Ship;
use crate::protocol::{Input, SimulationEvent};
use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn hatches_stay_closed_until_the_pickup_pass() {
    let ship = ShipMotion {
        radius: 28.0,
        model_radius: 32.0,
        maximum_speed: 255.0,
        ..Default::default()
    };
    let mut pickup = Movement::pickup(2, Vector::new(185.0, 0.0), Vector::ZERO);
    assert!(!collection_hatch_open(ship, &pickup));
    pickup.position.x = 90.0;
    assert!(collection_hatch_open(ship, &pickup));
    pickup.guard_collection_departure = true;
    assert!(!collection_hatch_open(ship, &pickup));
}

#[test]
fn miner_finishes_a_checked_alternative_pickup_as_it_accelerates() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    // The near piece was headed into the hatch on the fourth seed 25
    // sortie when the old target order sent the ship back to the far piece.
    let [distant, inbound] = [
        Vector::new(-143.48188, 347.09458),
        Vector::new(66.24616, -90.05455),
    ]
    .map(|position| {
        let item_id = world.ids.entity();
        add_mined_gold(
            world,
            item_id,
            ObjectProperties {
                position,
                rotation: 1.80984,
                ..Default::default()
            },
        );
        item_id
    });
    let source = world.ids.entity();
    fixture.warm_up();
    let object = &mut fixture.ship_mut(id).craft.object;
    object.velocity = Vector::new(10.51884, -16.56463);
    object.rotation = 1.00857;
    object.spin = 0.81667;
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    let step = catalog.simulation.simulation_step;
    controller.observe_mining_events(
        step,
        &access,
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id: distant,
            by: observer,
        }],
    );
    controller.update(step, &catalog, &mut access);
    assert_eq!(controller.state.target_id, Some(inbound));
    assert!(fixture.inputs[&observer].input.cargo_hatch);
    for _ in 0..90 {
        let events = fixture.step();
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, .. } if *item_id == inbound)
        }) {
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        controller.observe_mining_events(now, &access, &events);
        controller.update(now, &catalog, &mut access);
    }
    panic!("the miner canceled the checked pass before the ore entered the hatch");
}

#[test]
fn miner_checks_the_turn_past_loose_ore_while_the_hatches_are_closed() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let hull = &mut fixture.ship_mut(id).craft.object;
    // At 0:44 on seed 25 a continued turn swept the wing into loose gold.
    hull.rotation = -1.19495;
    hull.velocity = Vector::new(5.91572, -6.32035);
    hull.spin = -1.35;
    let world = &mut fixture.running.world;
    let ore = world.ids.entity();
    add_mined_gold(
        world,
        ore,
        ObjectProperties {
            position: Vector::new(36.69476, -22.22084),
            velocity: Vector::new(3.85540, 1.40936),
            ..ObjectProperties::default()
        },
    );
    let rock = world.ids.entity();
    let asteroid = Asteroid::new(
        rock,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-145.0, -85.0),
                radius: Some(42.0),
                ..ObjectProperties::default()
            },
            point_count: 6,
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
    fixture.inputs.entry(observer).or_default().input.turn = -0.45;
    fixture.step();

    let mut npcs = SectorNpcs::new(0, &catalog);
    let ship = npcs
        .access
        .flight_context(&fixture.running, id, &Movement::default())
        .ship;
    let mut forecast = contact_forecast(&fixture.running, ship, id, ore, false, &[]).unwrap();
    forecast.predict_hatch_closing(fixture.ship(id));
    forecast.protect_loose_ore(None, false);
    let ordinary = (0.0, -0.45);
    let horizon = 0.9;
    let duration = catalog.npc_movement.decision_interval * 3.0;
    let project = |input| {
        forecast
            .held_motion(
                HeldControls {
                    initial: input,
                    after: Some((duration, (0.0, 0.0))),
                },
                horizon,
            )
            .unwrap()
    };
    assert!(forecast.coast_motion(ordinary, horizon).unwrap().safe);
    let lost = project(ordinary);
    assert!(!lost.safe && lost.pickup_impact >= 30.0);
    let guarded = forecast.guard_clearance_controls(ordinary);
    assert!(
        ordinary.1 < guarded.1 && guarded.1 < 0.0,
        "ordinary {ordinary:?}, guarded {guarded:?}, spin {}, maximum turn {}",
        ship.spin,
        ship.maximum_turn_rate
    );
    let safe = project(guarded);
    assert!(safe.safe && safe.pickup_impact == 0.0);
    let aiming = Movement {
        position: Vector::new(-47.0, -38.0),
        target_id: rock,
        waiting: true,
        ..Movement::default()
    };
    let context = npcs.access.flight_context(&fixture.running, id, &aiming);
    let raw = Pilot::miner().steer(context, &aiming);
    let expected = forecast.guard_clearance_controls(raw);
    assert!(
        raw.1 + 0.05 < expected.1,
        "raw {raw:?}, guarded {expected:?}"
    );
    assert!(project(expected).safe);
    let mut pilot = Pilot::miner();
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    let input = access.steer(id, &mut pilot, aiming, None);
    assert_eq!((input.thrust, input.turn), expected);
    let timestep = catalog.simulation.simulation_step;
    for step in 0..(horizon / timestep).round() as u32 {
        let (thrust, turn) = if f64::from(step) * timestep + 1e-9 < duration {
            guarded
        } else {
            (0.0, 0.0)
        };
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust,
            turn,
            ..Input::default()
        };
        fixture.step();
    }
    let item = fixture.running.world.entity(ore).unwrap().model.object();
    assert!(safe.target.position.distance(item.position) < 1.0);
    assert!(!fixture.ship(id).craft.module_active("cargoHatch"));
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn pickup_needs_the_items_center_inside_an_open_hatch() {
    let catalog = Catalog::load().unwrap();
    let mut id = 0;
    let mut ship = Ship::new_player(1, "mustang", ObjectProperties::default(), &catalog, || {
        id -= 1;
        id
    })
    .unwrap();
    ship.craft.object.rotation = std::f64::consts::FRAC_PI_2;
    let mut item = crate::simulation::game_object::GameObject::new(
        2,
        ObjectProperties {
            radius: Some(8.0),
            ..Default::default()
        },
        &catalog.simulation,
    );
    let mut centers = Vec::new();
    collection_centers(&ship, &mut centers);
    let side = *centers.iter().find(|c| c.y > 0.0).unwrap();
    let mouth = ship.craft.object.position
        + crate::simulation::geometry::rotate_point(side, ship.craft.object.rotation);
    item.position = mouth + Vector::new(-10.0, 0.0);
    let reachable = |item: &crate::simulation::game_object::GameObject, blocked: bool| {
        crate::npc::shared::approach_pickup::pickup_at_hatch(&ship, item, |from, _| {
            !blocked && from.distance_squared(mouth) < 1e-6
        })
    };
    assert!(!reachable(&item, false));
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(0.7, 1.0, Some(1));
    let reachable = |item: &crate::simulation::game_object::GameObject, blocked: bool| {
        crate::npc::shared::approach_pickup::pickup_at_hatch(&ship, item, |from, _| {
            !blocked && from.distance_squared(mouth) < 1e-6
        })
    };
    assert!(reachable(&item, false));
    assert!(!reachable(&item, true));
    item.position.x -= 6.0;
    assert!(!reachable(&item, false));
}

#[test]
fn a_straight_pickup_depends_on_the_installed_hatch_geometry() {
    let catalog = Arc::new(Catalog::load().unwrap());
    for (definition, lateral, coasts) in [
        ("finch", -26.0, true),
        ("finch", 13.0, true),
        ("courser", 0.0, true),
        ("courser", 18.0, false),
        ("mustang", -25.0, true),
        ("mustang", 0.0, false),
        ("mustang", 25.0, true),
    ] {
        let mut fixture = Fixture::new(Arc::clone(&catalog));
        let world = &mut fixture.running.world;
        let id = world
            .spawn_player_ship(
                1,
                definition,
                ObjectProperties {
                    velocity: Vector::new(68.0, 0.0),
                    ..Default::default()
                },
            )
            .unwrap();
        let item = world.ids.entity();
        add_mined_gold(
            world,
            item,
            ObjectProperties {
                position: Vector::new(75.0, lateral),
                ..Default::default()
            },
        );
        let ship = fixture.ship_mut(id);
        ship.craft.set_module_active("cargoHatch", true);
        ship.craft.update_modules(1.0, 1.0, None);
        fixture.warm_up();
        let ship = fixture.ship(id);
        let motion = ShipMotion::from_ship(ship, &catalog, ship.craft.object.radius);
        let forecast =
            pickup_forecast(&fixture.running, motion, id, item, true).expect("pickup scene");
        if definition == "courser" && lateral == 0.0 {
            let stationary = ShipMotion {
                velocity: Vector::ZERO,
                ..motion
            };
            let plan = super::approach_pickup::intercept(
                stationary,
                &forecast,
                catalog.simulation.simulation_step,
            )
            .unwrap();
            assert!(plan.controls.initial.1.abs() < 1e-6);
        }
        let coast = HeldControls {
            initial: (0.0, 0.0),
            after: None,
        };
        let catches = forecast
            .held_motion(coast, 2.1)
            .is_some_and(|path| forecast.reliable_held_pickup(&path, coast, 2.1));
        assert_eq!(catches, coasts, "{definition} at {lateral}");
    }
}

#[test]
fn a_time_limited_pickup_bypasses_the_retry_delay() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, None);
    let world = &mut fixture.running.world;
    let ore = world.ids.entity();
    let position = Vector::new(28.0, 25.0);
    add_mined_gold(
        world,
        ore,
        ObjectProperties {
            position,
            ..Default::default()
        },
    );

    fixture.warm_up();
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.access.shared_planning = true;
    fixture.players.clear();
    let mut pilot = Pilot::miner();
    pilot.pickup_retry = Some((ore, u64::MAX));
    let movement = Movement::pickup(ore, position, Vector::ZERO);
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    assert!(
        access
            .verified_pickup(id, &mut pilot, &movement, PickupRequirement::Any)
            .is_none()
    );
    assert!(
        access
            .verified_pickup(id, &mut pilot, &movement, PickupRequirement::Within(1.15))
            .is_some()
    );
}
