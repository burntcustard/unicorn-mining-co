use std::sync::Arc;

use crate::npc::sector::SectorNpcs;
use crate::npc::shared::perception::{Obstacle, clear_segment};
use crate::npc::shared::pilot::{Cruise, FlightContext, Movement, Pilot};
use crate::npc::shared::route_waypoint::{RouteOptions, RoutePlan, plan_route};
use crate::npc::test_support::ship_motion;
use crate::npc::test_support::*;
use crate::objects::item::Item;
use crate::protocol::Input;
use crate::simulation::asteroid::AsteroidProperties;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn blocked_destination_stops_at_the_closest_clear_cell() {
    let target = Vector::new(493.0, 7.0);
    let rock = Obstacle::circle(target, 83.0);
    let path = plan_route(Vector::ZERO, target, 24.0, &[rock]);
    let nearest = (14..=26)
        .flat_map(|x| (-6..=6).map(move |y| Vector::new(f64::from(x * 24), f64::from(y * 24))))
        .map(|point| point.distance(target))
        .filter(|&gap| gap >= 107.0)
        .min_by(f64::total_cmp)
        .unwrap();
    assert_eq!(path.last().unwrap().distance(target), nearest);
}

#[test]
fn a_detour_can_still_finish_on_the_far_side_of_a_wall() {
    let target = Vector::new(452.0, 0.0);
    let wall = (-9..=9)
        .map(|y| Obstacle::circle(Vector::new(420.0, f64::from(y * 48)), 6.0))
        .collect::<Vec<_>>();
    let path = plan_route(Vector::ZERO, target, 24.0, &wall);
    assert_eq!(path.last(), Some(&target));
    assert!(path.iter().any(|point| point.y.abs() > 432.0));
}

#[test]
fn only_paced_flight_needs_extra_room_for_held_input_at_speed() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    let rules = catalog.npc_movement;
    let rock = Obstacle::circle(
        Vector::new(500.0, ship.radius + rules.clearance_distance + 85.0),
        80.0,
    );
    let limit = Cruise {
        clearance: 0.0,
        speed: 180.0,
        thrust: 1.0,
    };
    for (speed, cruise) in [(0.0, Some(limit)), (160.0, Some(limit)), (160.0, None)] {
        let movement = Movement {
            position: Vector::new(1600.0, 0.0),
            cruise,
            ..Default::default()
        };
        let mut pilot = Pilot::miner();
        ship.velocity = Vector::new(speed, 0.0);
        pilot.steer(
            FlightContext {
                ship,
                rules,
                tick: 0,
                simulation_step: catalog.simulation.simulation_step,
                launching: false,
                obstacles: std::slice::from_ref(&rock),
                target: None,
            },
            &movement,
        );
        let waypoint = pilot.route_waypoint.unwrap().position;
        if speed == 0.0 || cruise.is_none() {
            assert_eq!(waypoint, movement.position);
        } else {
            assert!(waypoint.y < 0.0, "narrow pass at speed: {waypoint:?}");
        }
    }
}

#[test]
fn every_pilot_replans_when_pinned_during_travel() {
    let catalog = Catalog::load().unwrap();
    let ship = ship_motion(&catalog);
    let destination = Vector::new(1600.0, 0.0);
    let step = catalog.simulation.simulation_step;
    let interval = (catalog.npc_movement.decision_interval / step).round() as usize;
    let stall = (3.0 / step).round() as u64;
    let travel = Movement {
        position: destination,
        ..Default::default()
    };
    for movement in [
        travel.clone(),
        Movement::pickup(42, destination, Vector::ZERO),
        Movement {
            reserve_station_envelope: true,
            ..travel.clone()
        },
        Movement {
            cruise: Some(Cruise {
                clearance: 0.0,
                speed: 180.0,
                thrust: 1.0,
            }),
            ..travel.clone()
        },
        Movement {
            position: Vector::new(90.0, 0.0),
            ..travel
        },
    ] {
        for mut pilot in [Pilot::default(), Pilot::miner()] {
            for tick in (0..=stall).step_by(interval) {
                pilot.steer(
                    FlightContext {
                        ship,
                        rules: catalog.npc_movement,
                        tick,
                        simulation_step: step,
                        launching: false,
                        obstacles: &[],
                        target: None,
                    },
                    &movement,
                );
                let point = pilot.route_waypoint.unwrap().position;
                if tick < stall {
                    assert_eq!(point, movement.position);
                } else {
                    assert!(
                        point.x <= 0.0 && point.length() > 10.0,
                        "{movement:?}: {point:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_stationary_pilot_can_hold_position_without_triggering_a_detour() {
    let catalog = Catalog::load().unwrap();
    let ship = ship_motion(&catalog);
    let mut pilot = Pilot::default();
    let travel = Movement {
        position: Vector::new(800.0, 0.0),
        ..Default::default()
    };
    let interval = (catalog.npc_movement.decision_interval / catalog.simulation.simulation_step)
        .round() as u64;
    let mut context = FlightContext {
        ship,
        rules: catalog.npc_movement,
        tick: 0,
        simulation_step: catalog.simulation.simulation_step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    for hold in [
        Movement {
            waiting: true,
            ..travel.clone()
        },
        Movement {
            follow_distance: 800.0,
            ..travel.clone()
        },
        Movement {
            cruise: Some(Cruise {
                clearance: 0.0,
                speed: 0.0,
                thrust: 1.0,
            }),
            ..travel.clone()
        },
        Movement {
            reserve_station_envelope: true,
            position: Vector::new(100.0, 0.0),
            ..travel.clone()
        },
    ] {
        for _ in 0..20 {
            pilot.steer(context, &hold);
            assert!(!pilot.navigation.traveling());
            context.tick += interval;
        }
        pilot.steer(context, &travel);
        assert_eq!(pilot.route_waypoint.unwrap().position, travel.position);
        context.tick += interval;
    }
}

#[test]
fn ship_backs_out_when_the_only_clear_path_leads_away_from_the_goal() {
    let mut options = route_options();
    let mut route = RoutePlan::default();
    let rocks = [
        Obstacle::circle(Vector::new(200.0, 0.0), 119.0),
        Obstacle::circle(Vector::new(0.0, 5110.0), 5000.0),
        Obstacle::circle(Vector::new(0.0, -5110.0), 5000.0),
    ];
    let interval = (options.rules.decision_interval / options.simulation_step).round() as u64;
    while options.tick as f64 * options.simulation_step <= 3.0 {
        let (point, _) = route.waypoint(options, &rocks);
        if point.x < 0.0 {
            assert!(clear_segment(
                options.position,
                point,
                options.ship_radius,
                &rocks,
                false
            ));
            return;
        }
        options.tick += interval;
    }
    panic!("did not retreat from the closed end of the channel within three seconds");
}

fn route_options() -> RouteOptions {
    let catalog = Catalog::load().unwrap();
    RouteOptions {
        position: Vector::ZERO,
        target: Vector::new(1600.0, 0.0),
        ship_radius: 80.0,
        minimum_speed_squared: catalog.simulation.motion.minimum_speed_squared,
        simulation_step: catalog.simulation.simulation_step,
        tick: 0,
        rules: catalog.npc_movement,
        traveling: true,
    }
}

#[test]
fn distant_rocks_only_need_a_detour_when_the_ship_approaches() {
    let mut route = RoutePlan::default();
    let mut options = route_options();
    options.target.x = 7500.0;
    let rocks = [Obstacle::circle(Vector::new(2300.0, 0.0), 120.0)];
    assert_eq!(route.waypoint(options, &rocks), (options.target, false));

    options.position.x = 1500.0;
    options.tick += 1;
    let (waypoint, detour) = route.waypoint(options, &rocks);
    assert!(detour && waypoint.y != 0.0);
    let radius = options.ship_radius + options.rules.clearance_distance;
    assert!(clear_segment(
        options.position,
        waypoint,
        radius,
        &rocks,
        false
    ));

    // Backing out of probe range shouldn't cancel the detour.
    options.position.x = 0.0;
    options.tick += 1;
    assert!(route.waypoint(options, &rocks).1);
}

#[test]
fn ship_replans_after_three_seconds_within_two_meters() {
    let mut route = RoutePlan::default();
    let mut options = route_options();
    let interval = (options.rules.decision_interval / options.simulation_step).round() as u64;
    let stall = (3.0 / options.simulation_step).round() as u64;
    // A sideways move beyond two meters starts a fresh three-second window.
    route.waypoint(options, &[]);
    options.tick += interval;
    options.position.y = 2.1;
    let moved_at = options.tick;
    while options.tick < moved_at + stall {
        assert_eq!(route.waypoint(options, &[]), (options.target, false));
        options.position.x = 2.0;
        options.tick += interval;
    }
    let (point, detour) = route.waypoint(options, &[]);
    assert!(detour && point.x <= options.position.x && point.distance(options.position) > 20.0);
}

#[test]
fn starting_a_close_approach_preserves_the_planned_turn() {
    let mut route = RoutePlan::default();
    let mut options = route_options();
    options.rules.route_lookahead = 1600.0;
    let rock = Obstacle::circle(Vector::new(450.0, 0.0), 170.0);
    let (waypoint, detour) = route.waypoint(options, &[rock]);
    let radius = options.ship_radius + options.rules.clearance_distance;
    let onward = route.onward_direction(waypoint, radius);
    assert!(detour && onward.is_some());
    route.pause();
    assert!(!route.traveling());
    assert_eq!(route.onward_direction(waypoint, radius), onward);
}

#[test]
fn time_spent_waiting_does_not_count_as_a_route_stall() {
    let mut route = RoutePlan::default();
    let mut options = route_options();
    let interval = (options.rules.decision_interval / options.simulation_step).round() as u64;
    let stall = (3.0 / options.simulation_step).round() as u64;
    route.waypoint(options, &[]);
    options.tick += 2 * stall;
    let resumed = options.tick;
    while options.tick < resumed + stall {
        assert_eq!(route.waypoint(options, &[]), (options.target, false));
        options.tick += interval;
    }
    assert!(route.waypoint(options, &[]).1);
}

#[test]
fn backing_out_of_a_short_section_does_not_block_the_destination() {
    let mut options = route_options();
    options.target = Vector::new(90.0, 0.0);
    let mut route = RoutePlan::default();
    let interval = (options.rules.decision_interval / options.simulation_step).round() as u64;
    while options.tick as f64 * options.simulation_step < 3.0 {
        route.waypoint(options, &[]);
        options.tick += interval;
    }
    let (retreat, detour) = route.waypoint(options, &[]);
    assert!(detour && retreat.x < 0.0);
    options.position = retreat;
    options.tick += interval;
    assert_eq!(route.waypoint(options, &[]), (options.target, false));
}

#[test]
fn ship_turns_away_from_a_stalled_approach_and_then_resumes_its_course() {
    let mut route = RoutePlan::default();
    let mut options = route_options();
    let interval = (options.rules.decision_interval / options.simulation_step).round() as u64;
    // Sideways motion keeps resetting the short-range pivot check.
    for decision in 0..50 {
        options.position.y = if decision % 2 == 0 { 32.0 } else { -32.0 };
        assert_eq!(route.waypoint(options, &[]), (options.target, false));
        options.tick += interval;
    }
    options.position = Vector::ZERO;
    let (waypoint, detour) = route.waypoint(options, &[]);
    assert!(detour && waypoint.x <= 0.0 && waypoint.length() > 20.0);
    for _ in 0..50 {
        let (point, detour) = route.waypoint(options, &[]);
        if !detour {
            assert!(options.position.y.abs() > 100.0 || options.position.x > 200.0);
            assert_eq!(point, options.target);
            return;
        }
        let offset = point - options.position;
        options.position += offset.normalized() * offset.length().min(50.0);
        options.tick += interval;
    }
    panic!("never returned to the original course");
}

#[test]
fn miner_leaves_room_for_the_turn_at_a_pickup_detour() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(id).craft.object.player_number.unwrap();
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    // Reconstruct the spur that sent the ship wide during a pickup on seed 25.
    add_rock(
        world,
        Some(rock_id),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(68.61209, 78.72985),
                rotation: -2.45139,
                radius: Some(67.4),
                shape_outline: Some(shape_outline(vec![
                    [-1.81856, 47.07513],
                    [-65.33413, 16.48764],
                    [-17.62772, -22.18932],
                    [30.07870, -60.86628],
                    [45.88785, 8.39817],
                ])),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let destination = Vector::new(191.37026, 42.24640);
    let item_id = world.ids.entity();
    let ore = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: destination,
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(ore)), false);
    fixture.warm_up();
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = Vector::ZERO;
    ship.craft.object.velocity = Vector::new(6.40884, 8.74622);
    ship.craft.object.rotation = -0.68189;
    ship.craft.object.spin = -1.27928;
    let movement = Movement::pickup(item_id, destination, Vector::ZERO);
    let mut pilot = Pilot::miner();
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut highest_speed: f64 = 0.0;
    for index in 0..8 {
        let context = npcs.access.flight_context(&fixture.running, id, &movement);
        let (thrust, turn) = pilot.steer(context, &movement);
        if index == 0 {
            let bend = pilot.route_waypoint.expect("rock requires a detour");
            assert!(bend.position != destination && bend.position.y < 0.0);
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust,
            turn,
            ..Default::default()
        };
        for _ in 0..6 {
            fixture.step();
            highest_speed = highest_speed.max(fixture.ship(id).craft.object.velocity.length());
        }
    }
    assert!(
        highest_speed < 98.0,
        "pickup bend reached {highest_speed} m/s"
    );
    assert!(fixture.ship(id).craft.object.position.x > 40.0);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn route_navigates_neighboring_asteroid_clusters_in_either_direction() {
    let catalog = Catalog::load().unwrap();
    let rules = catalog.npc_movement;
    let simulation = &catalog.simulation;
    let ship = ship_motion(&catalog);
    let target = Vector::new(1600.0, 0.0);
    for mirror in [-1.0, 1.0] {
        let mut plan = RoutePlan::default();
        let obstacles = [
            Obstacle::circle(Vector::new(450.0, 0.0), 170.0),
            Obstacle::circle(Vector::new(650.0, mirror * 200.0), 170.0),
            Obstacle::circle(Vector::new(900.0, mirror * -180.0), 170.0),
            Obstacle::circle(Vector::new(1200.0, mirror * 40.0), 170.0),
        ];
        let mut position = Vector::ZERO;
        for decision in 0..100 {
            if position.distance(target) <= 10.0 {
                break;
            }
            let (waypoint, _) = plan.waypoint(
                RouteOptions {
                    position,
                    target,
                    ship_radius: ship.radius,
                    minimum_speed_squared: simulation.motion.minimum_speed_squared,
                    simulation_step: simulation.simulation_step,
                    tick: decision * 6,
                    rules,
                    traveling: true,
                },
                &obstacles,
            );
            let offset = waypoint - position;
            assert!(offset.length() >= 1.0, "route stalled at {position:?}");
            assert!(clear_segment(
                position,
                waypoint,
                ship.radius + rules.clearance_distance,
                &obstacles,
                false
            ));
            position = position.add_scaled(offset.normalized(), offset.length().min(80.0));
        }
        assert!(
            position.distance(target) <= 10.0,
            "never exited cluster at {position:?}"
        );
    }
}
