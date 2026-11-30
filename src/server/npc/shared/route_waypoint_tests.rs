use std::sync::Arc;

use crate::npc::sector::flight_context::flight_context;
use crate::npc::shared::perception::ObstacleSnapshot;
use crate::npc::shared::perception::{Obstacle, clear_segment};
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::route_waypoint::{RouteOptions, RoutePlan};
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
    let mut snapshot = ObstacleSnapshot::default();
    let mut highest_speed: f64 = 0.0;
    for index in 0..8 {
        let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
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
