use std::sync::Arc;

use crate::npc::sector::SectorNpcs;
use crate::npc::shared::flight_recovery::{self};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::Obstacle;
use crate::npc::shared::pilot::{FlightContext, Movement, Pilot};
use crate::npc::test_support::ship_motion;
use crate::npc::test_support::*;
use crate::simulation::asteroid::AsteroidProperties;
use crate::simulation::game_object::{GameObject, ObjectProperties};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn passing_turn_accounts_for_crossing_traffic_and_head_on_ties() {
    let ship = ShipMotion {
        velocity: Vector::new(100.0, 0.0),
        spin: -0.2,
        ..Default::default()
    };
    let mut other = GameObject::new(
        1,
        ObjectProperties::default(),
        &Catalog::load().unwrap().simulation,
    );
    other.position = Vector::new(100.0, 10.0);
    assert_eq!(flight_recovery::passing_turn(ship, &other, 1.5), -1.0);
    other.velocity.y = -25.0;
    assert_eq!(flight_recovery::passing_turn(ship, &other, 1.5), 1.0);
    other.velocity.y = -10.0;
    assert_eq!(flight_recovery::passing_turn(ship, &other, 1.5), -1.0);
}

#[test]
fn hull_alternatives_keep_the_first_try_and_skip_the_failed_input() {
    let alternatives = |input| flight_recovery::hull_alternatives(input).collect::<Vec<_>>();
    assert_eq!(
        alternatives((0.0, 0.0)),
        [(0.0, 0.55), (0.0, -0.55), (0.3, 0.55), (0.3, -0.55)]
    );
    let reduced = 1.0 - 0.55;
    assert_eq!(
        alternatives((0.0, 1.0)),
        [
            (0.0, 0.4),
            (0.0, 0.0),
            (0.0, reduced),
            (0.3, 1.0),
            (0.3, reduced)
        ]
    );
    assert_eq!(alternatives((1.0, 0.25)).len(), 9);
}

#[test]
fn waypoint_inputs_keep_the_last_try_for_equal_scores() {
    let inputs = flight_recovery::waypoint_inputs(1.0, 1.0, [0.0; 3]).collect::<Vec<_>>();
    assert_eq!(inputs, [(0.0, 1.0 - 0.18), (0.0, 1.0)]);
    let inputs = flight_recovery::waypoint_inputs(-0.2, 0.2, [0.25, 0.5, 1.0]);
    assert_eq!(inputs.count(), 12);
}

#[test]
fn either_pilot_recovers_a_turn_held_at_zero_by_hull_clearance() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    add_rock(
        world,
        Some(rock_id),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(0.0, 90.0),
                radius: Some(76.0),
                shape_outline: Some(shape_outline(vec![
                    [-50.0, -55.0],
                    [50.0, -55.0],
                    [50.0, 40.0],
                    [-50.0, 40.0],
                ])),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
    );
    fixture.warm_up();

    let movement = Movement::pickup(3, Vector::new(90.0, 0.0), Vector::ZERO);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let context = npcs.access.flight_context(&fixture.running, id, &movement);
    for mut pilot in [Pilot::default(), Pilot::miner()] {
        pilot.nominal_controls = Some(crate::npc::shared::pilot::NominalControls {
            thrust: 0.0,
            turn: 0.62,
        });
        for elapsed in [0, 29, 30] {
            flight_recovery::recover_terrain_turn(
                &fixture.running,
                id,
                &mut pilot,
                FlightContext {
                    tick: context.tick + elapsed,
                    ..context
                },
                &movement,
                (0.0, 0.0),
            );
            assert_eq!(
                pilot.terrain_turn_recovering() || pilot.terrain_turn_needs_cut(),
                elapsed == 30
            );
        }
    }
}

#[test]
fn miner_detects_a_turn_pinned_to_a_rotating_asteroid_after_one_second() {
    let catalog = Catalog::load().unwrap();
    let dt = catalog.simulation.simulation_step;
    let mut pilot = Pilot::miner();
    let mut alternating = Pilot::miner();
    let mut rock = GameObject::new(
        2,
        ObjectProperties {
            position: Vector::new(-3625.4357, 2931.5447),
            rotation: -1.756,
            ..ObjectProperties::default()
        },
        &catalog.simulation,
    );
    let mut context = FlightContext {
        ship: ShipMotion {
            position: Vector::new(-3593.5941, 2832.5953),
            rotation: 1.0168,
            model_radius: 40.0,
            ..ShipMotion::default()
        },
        rules: catalog.npc_movement,
        tick: 0,
        simulation_step: dt,
        launching: false,
        obstacles: &[],
        target: None,
    };
    let left = -0.13;
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, left, None)
            .is_none()
    );
    assert!(
        alternating
            .stalled_terrain_turn(context, &rock, left, None)
            .is_none()
    );

    // One second later the visible ship and rock have both rotated, but
    // their relative poses are almost identical to the initial sample.
    context.tick = 29;
    context.ship.position = Vector::new(-3607.5435, 2829.2399);
    context.ship.rotation = 0.8722;
    rock.rotation = -1.8954;
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, left, None)
            .is_none()
    );
    assert!(
        alternating
            .stalled_terrain_turn(context, &rock, -left, None)
            .is_none()
    );
    context.tick = 30;
    let turn = pilot
        .stalled_terrain_turn(context, &rock, left, None)
        .unwrap();
    assert_eq!(turn.direction, -1.0);
    let turn = alternating
        .stalled_terrain_turn(context, &rock, -left, None)
        .unwrap();
    assert_eq!(turn.direction, 1.0);

    context.tick = 33;
    context.ship.rotation -= 0.25;
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, left, None)
            .is_none()
    );
}

#[test]
fn miner_reserves_coasting_distance_on_an_intercepting_course() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    ship.velocity = Vector::new(160.0, 0.0);
    ship.rotation = 0.0;
    let limit = |position: Vector, station: bool| {
        crate::npc::shared::flight_recovery::approach_thrust_limit(
            ship,
            catalog.npc_movement,
            &[Obstacle {
                asteroid: !station,
                station,
                ..Obstacle::circle(position, 40.0)
            }],
            1.0,
        )
    };
    let separation = ship.radius + 40.0 + ship.velocity.length() / ship.drag * 0.5;
    for station in [false, true] {
        assert_eq!(limit(Vector::new(separation, 0.0), station), 0.0);
        assert_eq!(limit(Vector::new(separation, separation), station), 1.0);
    }
}
