use std::sync::Arc;

use crate::objects::ship::Ship;
use crate::simulation::game_object::ObjectProperties;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::flight::{
    AttackOptions, AttackWeapon, FlightContext, FlightTarget, Pilot, direction_of,
};
use super::perception::{Obstacle, ObstacleGeometry, clear_segment};
use super::prediction::{PredictionOptions, Predictor, ShipMotion};
use super::route::{RouteOptions, RoutePlan};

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
fn miner_recognizes_drifting_away_from_a_drill_approach_as_a_blocked_turn() {
    let catalog = Catalog::load().unwrap();
    let rock = GameObject::new(2, ObjectProperties::default(), &catalog.simulation);
    let mut pilot = Pilot::miner();
    let start = Vector::new(-2630.5524, 2641.9163);
    let stage = Some(Vector::new(-2611.3022, 2622.4307));
    let mut context = FlightContext {
        ship: ShipMotion {
            position: start,
            rotation: -2.373,
            model_radius: 40.0,
            ..ShipMotion::default()
        },
        rules: catalog.npc_movement,
        tick: 0,
        simulation_step: catalog.simulation.simulation_step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, 1.0, stage)
            .is_none()
    );
    // This is the failed fifth-trip approach from 886s to 887s. The hull
    // drifts over 35m farther from the drill line while the turn is vetoed.
    context.ship.position = Vector::new(-2659.8982, 2663.9504);
    context.ship.rotation = -2.452;
    context.tick = 29;
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, 1.0, stage)
            .is_none()
    );
    context.tick = 30;
    assert_eq!(
        pilot
            .stalled_terrain_turn(context, &rock, 1.0, stage)
            .unwrap()
            .direction,
        1.0
    );
    context.ship.position = Vector::new(-2616.5, 2627.7);
    assert!(
        pilot
            .stalled_terrain_turn(context, &rock, 1.0, stage)
            .is_none()
    );
}

fn ship_motion(catalog: &Catalog) -> ShipMotion {
    let mut id = -1;
    let mut ship = Ship::new_player(1, "courser", ObjectProperties::default(), catalog, || {
        id -= 1;
        id
    })
    .unwrap();
    ship.craft.launching = 0.0;
    ShipMotion::from_ship(&ship, catalog, 55.0)
}

#[test]
fn combat_pilot_tracks_beam_targets_and_leads_projectile_shots() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    ship.rotation = 0.23;
    let target = FlightTarget {
        entity_id: 2,
        position: Vector::new(300.0, 0.0),
        velocity: Vector::new(0.0, 180.0),
        radius: 40.0,
        is_ship: true,
    };
    let context = FlightContext {
        ship,
        rules: catalog.npc_movement,
        tick: 0,
        simulation_step: catalog.simulation.simulation_step,
        launching: false,
        obstacles: &[],
        target: Some(target),
    };
    let options = AttackOptions {
        pass_distance: 70.0,
        aim_tolerance: 0.12,
        weapon: AttackWeapon::Beam { range: 700.0 },
        aim_prediction_time: 1.0,
        can_fire: true,
    };
    let (_, beam_turn, beam_fire) = Pilot::default().attack(context, target, options);
    assert!(beam_turn < 0.0 && beam_fire);
    let (projectile_thrust, projectile_turn, projectile_fire) = Pilot::default().attack(
        context,
        target,
        AttackOptions {
            weapon: AttackWeapon::Projectile {
                speed: 300.0,
                cannon: false,
            },
            ..options
        },
    );
    assert!(projectile_turn > 0.0 && !projectile_fire);
    assert_eq!(
        projectile_thrust, 1.0,
        "a clear attack pass uses full thrust"
    );

    let nearby = FlightTarget {
        position: Vector::new(210.0, 0.0),
        velocity: Vector::ZERO,
        ..target
    };
    let (nearby_thrust, _, nearby_fire) = Pilot::default().attack(context, nearby, options);
    assert_eq!(nearby_thrust, 0.0, "a beam pilot coasts in effective range");
    assert!(nearby_fire);

    let after_pass = FlightContext {
        ship: ShipMotion {
            position: Vector::new(400.0, 0.0),
            velocity: Vector::new(100.0, 0.0),
            rotation: 0.0,
            ..ship
        },
        ..context
    };
    for weapon in [
        options.weapon,
        AttackWeapon::Projectile {
            speed: 1_000.0,
            cannon: true,
        },
    ] {
        let (thrust, _, fire) =
            Pilot::default().attack(after_pass, nearby, AttackOptions { weapon, ..options });
        assert!(!fire, "the target is now behind the ship");
        assert_eq!(thrust, 1.0, "the ship accelerates away from the target");
    }

    // Keep the shot slightly off the predicted intercept for both weapon profiles.
    let off_axis = FlightContext {
        ship: ShipMotion {
            rotation: (180.0_f64 / 1_000.0).atan() + 0.17,
            ..ship
        },
        ..context
    };
    for (cannon, can_fire, expected) in [
        (true, true, true),
        (false, true, false),
        (true, false, false),
    ] {
        let (_, _, fire) = Pilot::default().attack(
            off_axis,
            target,
            AttackOptions {
                weapon: AttackWeapon::Projectile {
                    speed: 1_000.0,
                    cannon,
                },
                can_fire,
                ..options
            },
        );
        assert_eq!(fire, expected);
    }

    // The farther intercept exceeds the fallback horizon, and faster shots need less lead.
    let speed = 625.0;
    let relative_velocity = Vector::new(145.0, 225.0);
    let velocity = Vector::new(-50.0, 40.0);
    let leading_context = FlightContext {
        ship: ShipMotion {
            velocity,
            rotation: (relative_velocity.y / speed).asin() + 0.10,
            ..ship
        },
        ..context
    };
    for (distance, projectile_speed, expected_fire) in [
        (350.0, speed, true),
        (900.0, speed, true),
        (900.0, speed * 2.0, false),
    ] {
        let moving_target = FlightTarget {
            position: ship.position + Vector::new(distance, 0.0),
            velocity: velocity + relative_velocity,
            ..target
        };
        let (_, _, fire) = Pilot::default().attack(
            leading_context,
            moving_target,
            AttackOptions {
                weapon: AttackWeapon::Projectile {
                    speed: projectile_speed,
                    cannon: false,
                },
                ..options
            },
        );
        assert_eq!(
            fire, expected_fire,
            "firing alignment for a projectile at {projectile_speed} m/s and {distance} m"
        );
    }

    let spinning = FlightContext {
        ship: ShipMotion {
            spin: ship.maximum_turn_rate * 0.8,
            ..ship
        },
        ..context
    };
    let (_, braking_turn, _) = Pilot::default().attack(spinning, target, options);
    assert!(braking_turn > 0.0 && braking_turn < 0.8);

    let mut looping = Pilot::default();
    let mut reversed = false;
    for tick in (0..=240).step_by(6) {
        let (thrust, turn, _) = looping.attack(FlightContext { tick, ..context }, target, options);
        reversed |= turn > 0.0 && thrust == 1.0;
    }
    assert!(reversed, "a persistent turn triggers a powered reversal");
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

#[test]
fn prediction_checks_crossings_between_samples_and_rotating_outlines() {
    let catalog = Catalog::load().unwrap();
    let rules = catalog.npc_movement;
    let mut ship = ship_motion(&catalog);
    let mut obstacle = Obstacle {
        velocity: Vector::new(3000.0, 0.0),
        ..Obstacle::circle(Vector::new(-150.0, 0.0), 1.0)
    };
    let mut forecast = Predictor::default();
    for offset in [0.0, ship.radius + rules.clearance_distance + 10.0] {
        obstacle.position.y = offset;
        forecast.reset(
            ship,
            rules,
            PredictionOptions {
                obstacles: std::slice::from_ref(&obstacle),
                radius: ship.radius,
                ..PredictionOptions::default()
            },
        );
        assert_eq!(forecast.predict(0.0, 0.0, 0.0).safe, offset != 0.0);
    }
    ship.position = Vector::new(0.0, 125.0);
    let polygon = Arc::new(
        ObstacleGeometry::new(
            &[
                [-180.0, -45.0],
                [180.0, -45.0],
                [180.0, 45.0],
                [-180.0, 45.0],
            ],
            0.0,
        )
        .unwrap(),
    );
    for spin in [-0.5, 0.0, 0.5] {
        let rock = Obstacle {
            spin,
            polygon: Some(Arc::clone(&polygon)),
            ..Obstacle::circle(Vector::ZERO, 200.0)
        };
        forecast.reset(
            ship,
            rules,
            PredictionOptions {
                obstacles: std::slice::from_ref(&rock),
                radius: ship.radius,
                ..PredictionOptions::default()
            },
        );
        assert_eq!(forecast.predict(0.0, 0.0, 0.0).safe, spin == 0.0);
    }
}

#[test]
fn obstacle_motion_matches_integrated_turning_braking_and_stop() {
    for (speed, heading, turn, change) in [
        (150.0, 0.7, 0.4, -35.0),
        (90.0, -1.2, -0.3, -40.0),
        (100.0, 0.4, 0.2, 20.0),
    ] {
        let direction = direction_of(heading);
        let side = Vector::new(-direction.y, direction.x);
        let obstacle = Obstacle {
            velocity: direction * speed,
            acceleration: direction * change + side * (speed * turn),
            ..Obstacle::circle(Vector::new(42.0, -71.0), 1.0)
        };
        for duration in [0.2, 1.7, 2.5, 6.0] {
            let mut position = obstacle.position;
            let mut time = 0.0;
            while time < duration {
                let step = 0.0001_f64.min(duration - time);
                let middle = time + step * 0.5;
                let velocity = (speed + change * middle).max(0.0);
                let direction = direction_of(heading + turn * middle);
                position = position.add_scaled(direction, velocity * step);
                time += step;
            }
            assert!(obstacle.position_at(duration).distance(position) <= 0.0001);
        }
    }
}

use super::contact_forecast::{ContactForecast, ForecastKind, ForecastOptions, ForecastSource};
use super::perception::physical_bounds;
use crate::gameplay::collision_world::{CollisionEntity, GameCollisions, ObjectCollider};
use crate::gameplay::game_collisions::ColliderGeometry;
use crate::objects::item::Item;
use crate::objects::station::Station;
use crate::simulation::game_object::GameObject;

enum ForecastEntity<'a> {
    Ship(&'a mut Ship),
    Station(&'a mut Station),
    Item(&'a mut Item),
    Rock(&'a mut GameObject),
}

impl CollisionEntity for ForecastEntity<'_> {
    type Collider = ObjectCollider;

    fn object(&self) -> &GameObject {
        match self {
            Self::Ship(ship) => ship.object(),
            Self::Station(station) => station.object(),
            Self::Item(item) => item.object(),
            Self::Rock(rock) => rock,
        }
    }

    fn object_mut(&mut self) -> &mut GameObject {
        match self {
            Self::Ship(ship) => ship.object_mut(),
            Self::Station(station) => station.object_mut(),
            Self::Item(item) => item.object_mut(),
            Self::Rock(rock) => rock,
        }
    }

    fn with_colliders(&self, use_colliders: impl FnOnce(&[ColliderGeometry<'_, Self::Collider>])) {
        match self {
            Self::Ship(ship) => ship.with_colliders(use_colliders),
            Self::Station(station) => station.with_colliders(use_colliders),
            Self::Item(item) => item.with_colliders(use_colliders),
            Self::Rock(rock) => rock.with_colliders(use_colliders),
        }
    }
}

#[test]
fn pickup_forecast_resolves_colliding_neighbors_without_rejecting_the_ship_path() {
    let catalog = Catalog::load().unwrap();
    let mut ship =
        Ship::new_player(1, "mustang", ObjectProperties::default(), &catalog, || -1).unwrap();
    let mut item = Item::new(
        2,
        "gold",
        ObjectProperties {
            position: Vector::new(75.0, 0.0),
            velocity: Vector::new(65.0, 0.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    let mut rocks = [(3, 60.0, 100.0), (4, 96.0, -100.0)].map(|(id, x, vx)| {
        GameObject::new(
            id,
            ObjectProperties {
                radius: Some(10.0),
                mass: Some(1000.0),
                position: Vector::new(x, 50.0),
                velocity: Vector::new(vx, 0.0),
                ..Default::default()
            },
            &catalog.simulation,
        )
    });
    let mut collisions = GameCollisions::new(&catalog, true);
    let mut entities = vec![
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Item(&mut item),
    ];
    entities.extend(rocks.iter_mut().map(ForecastEntity::Rock));
    collisions.capture_poses(&mut entities);
    collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
    let source = |object, kind| ForecastSource {
        object,
        kind,
        prepared: collisions.prepared_body(object.id),
    };
    let motion = ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius);
    let centers = [Vector::new(0.0, 10.0)];
    let forecast = ContactForecast::new(
        ForecastOptions {
            catalog: &catalog,
            ship_motion: motion,
            tick: 0,
            docking: false,
            can_dock: false,
            can_collect: true,
            centers: &centers,
        },
        source(&ship.craft.object, ForecastKind::Ship),
        source(&item.object, ForecastKind::GameObject),
        rocks
            .iter()
            .map(|object| source(object, ForecastKind::Asteroid)),
    );
    assert_eq!(forecast.source_ids().count(), 4);
    let (_, turn) = forecast.controls_for(&ship.craft.object, &item.object, 0.0);
    assert!(turn < 0.0, "steer the side hatch into the item's path");
    let prediction = forecast.predict(0.0, 0.0, 0.2, 0.0).unwrap();
    assert!(prediction.safe);
    assert!(prediction.closest_distance < prediction.distance);
}

#[test]
fn pickup_forecast_can_follow_ore_after_a_second_item_hits_it() {
    let catalog = Catalog::load().unwrap();
    let mut ship =
        Ship::new_player(1, "mustang", ObjectProperties::default(), &catalog, || -1).unwrap();
    let gold = |id, x, vx| {
        Item::new(
            id,
            "gold",
            ObjectProperties {
                position: Vector::new(x, 0.0),
                velocity: Vector::new(vx, 0.0),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap()
    };
    let (mut target, mut other) = (gold(2, 165.0, -55.0), gold(3, 115.0, 55.0));
    let mut collisions = GameCollisions::new(&catalog, true);
    let mut entities = [
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Item(&mut target),
        ForecastEntity::Item(&mut other),
    ];
    collisions.capture_poses(&mut entities);
    collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
    let source = |object, kind| ForecastSource {
        object,
        kind,
        prepared: collisions.prepared_body(object.id),
    };
    let mut forecast = ContactForecast::new(
        ForecastOptions {
            catalog: &catalog,
            ship_motion: ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius),
            tick: 0,
            docking: false,
            can_dock: false,
            can_collect: false,
            centers: &[],
        },
        source(&ship.craft.object, ForecastKind::Ship),
        source(&target.object, ForecastKind::GameObject),
        [],
    );
    let isolated = forecast.predict(0.0, 0.0, 0.8, 0.0).unwrap();
    forecast.add_pickup_neighbors(std::iter::once(source(
        &other.object,
        ForecastKind::GameObject,
    )));
    let bounced = forecast.predict(0.0, 0.0, 0.8, 0.0).unwrap();
    assert_eq!(forecast.source_ids().count(), 3);
    assert!(bounced.safe && !bounced.arrived);
    assert!(bounced.target.position.x > isolated.target.position.x + 15.0);
}

#[test]
fn stock_pickup_forecast_distinguishes_a_catching_bounce_from_a_deflection() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let trial = |position, speed, exit_rock: Option<Vector>, neighbor: Option<Vector>| {
        let mut next_id = 0;
        let mut ship = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                player_number: Some(1),
                velocity: Vector::new(speed, 0.0),
                ..Default::default()
            },
            &catalog,
            || {
                next_id -= 1;
                next_id
            },
        )
        .unwrap();
        ship.craft.set_module_active("cargoHatch", true);
        ship.craft.update_modules(1.0, 1.0, Some(0));
        let mut item = Item::new(
            2,
            "gold",
            ObjectProperties {
                position,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        let mut rock = exit_rock.map(|position| {
            crate::simulation::game_object::GameObject::new(
                3,
                ObjectProperties {
                    position,
                    radius: Some(30.0),
                    mass: Some(4000.0),
                    ..Default::default()
                },
                rules,
            )
        });
        let mut neighbor = neighbor.map(|position| {
            let mut ore = Item::new(
                4,
                "gold",
                ObjectProperties {
                    position,
                    ..Default::default()
                },
                &catalog,
            )
            .unwrap();
            ore.object.mined = true;
            ore
        });
        let mut collisions = GameCollisions::new(&catalog, true);
        let mut entities = vec![
            ForecastEntity::Ship(&mut ship),
            ForecastEntity::Item(&mut item),
        ];
        entities.extend(rock.iter_mut().map(ForecastEntity::Rock));
        entities.extend(neighbor.iter_mut().map(ForecastEntity::Item));
        collisions.capture_poses(&mut entities);
        collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
        let source = |object, kind| ForecastSource {
            object,
            kind,
            prepared: collisions.prepared_body(object.id),
        };
        let mut centers = Vec::new();
        ship.craft.with_hitboxes(|hitboxes| {
            centers.extend(
                hitboxes
                    .iter()
                    .filter(|c| c.catches)
                    .map(|c| c.pose.position),
            );
        });
        let motion = ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius);
        let mut forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: motion,
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: true,
                centers: &centers,
            },
            source(&ship.craft.object, ForecastKind::Ship),
            source(&item.object, ForecastKind::GameObject),
            rock.iter().map(|body| source(body, ForecastKind::Asteroid)),
        );
        forecast.predict_hatch_opening(&ship);
        forecast.add_pickup_neighbors(
            neighbor
                .iter()
                .map(|item| source(&item.object, ForecastKind::GameObject)),
        );
        let controls = super::contact_forecast::HeldControls {
            initial: (0.12, 0.0),
            after: Some((rules.simulation_step * 12.0, (0.0, 0.0))),
        };
        let path = forecast.held_motion(controls, 1.6).unwrap();
        let reliable = forecast.reliable_held_pickup(&path, controls, 1.6);
        let verified = Pilot::miner().verified_pickup(
            FlightContext {
                ship: motion,
                rules: catalog.npc_movement,
                tick: 0,
                simulation_step: rules.simulation_step,
                launching: false,
                obstacles: &[],
                target: None,
            },
            &mut forecast,
            &[],
        );
        (path, reliable, verified)
    };
    let (guided, reliable, _) = trial(Vector::new(56.0, 25.0), 36.0, None, None);
    assert!(guided.safe && guided.pickup_impact > 10.0 && guided.arrived && reliable);

    let (deflected, reliable, _) = trial(Vector::new(56.0, 9.0), 36.0, None, None);
    assert!(deflected.safe && deflected.pickup_impact > 10.0 && !deflected.arrived && !reliable);

    let (fragile, reliable, _) = trial(Vector::new(56.0, 27.0), 36.0, None, None);
    assert!(fragile.safe && fragile.pickup_impact > 10.0 && fragile.arrived && !reliable);

    for side in [-25.0, 25.0] {
        let (_, _, verified) = trial(Vector::new(83.0, side), 62.0, None, None);
        assert!(verified.is_some(), "no verified moving catch at {side}");
    }

    // The rock is beyond the immediate pickup neighborhood and inside the exit path.
    let (trapped, reliable, _) = trial(
        Vector::new(75.0, 25.0),
        235.0,
        Some(Vector::new(205.0, 0.0)),
        None,
    );
    assert!(trapped.arrived && !trapped.safe && !reliable && trapped.collision_damage > 0.0);

    let (clear, _, _) = trial(Vector::new(75.0, 25.0), 110.0, None, None);
    let (scattered, _, _) = trial(
        Vector::new(75.0, 25.0),
        110.0,
        None,
        Some(Vector::new(68.0, 0.0)),
    );
    assert!(clear.safe && !scattered.safe && scattered.collision_damage == 0.0);

    let (paired, _, _) = trial(
        Vector::new(83.0, 25.0),
        62.0,
        None,
        Some(Vector::new(83.0, -25.0)),
    );
    assert!(paired.safe && paired.arrived && paired.additional_catches.contains(&4));
}

#[test]
fn the_retreat_forecast_accounts_for_asteroid_cover_from_a_live_shot() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let mut ship = Ship::new_player(
        1,
        "mustang",
        ObjectProperties {
            player_number: Some(1),
            ..Default::default()
        },
        &catalog,
        || -1,
    )
    .unwrap();
    let rock = |id, position| {
        GameObject::new(
            id,
            ObjectProperties {
                position,
                radius: Some(24.0),
                mass: Some(4000.0),
                ..Default::default()
            },
            rules,
        )
    };
    let mut distant = rock(2, Vector::new(125.0, 180.0));
    let mut cover = rock(3, Vector::new(84.0, 0.0));
    let shot = crate::objects::projectile::Projectile::new(
        4,
        "autogun",
        ObjectProperties {
            position: Vector::new(200.0, 0.0),
            velocity: Vector::new(-1000.0, 0.0),
            player_number: Some(2),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    let mut collisions = GameCollisions::new(&catalog, true);
    let mut entities = [
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Rock(&mut distant),
        ForecastEntity::Rock(&mut cover),
    ];
    collisions.capture_poses(&mut entities);
    collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
    let source = |object, kind| ForecastSource {
        object,
        kind,
        prepared: collisions.prepared_body(object.id),
    };
    for screened in [false, true] {
        let mut forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius),
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: false,
                centers: &[],
            },
            source(&ship.craft.object, ForecastKind::Ship),
            source(&distant, ForecastKind::Asteroid),
            screened.then(|| source(&cover, ForecastKind::Asteroid)),
        );
        forecast.avoid_projectiles(std::iter::once(&shot));
        let path = forecast.coast_motion((0.0, 0.0), 0.45).unwrap();
        assert_eq!(path.safe, screened);
    }
}

#[test]
fn a_powered_craft_forecast_accounts_for_a_closing_ship() {
    let catalog = Catalog::load().unwrap();
    let trial = |powered| {
        let mut miner = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                velocity: Vector::new(165.0, 0.0),
                ..Default::default()
            },
            &catalog,
            || -1,
        )
        .unwrap();
        let mut pursuer = Ship::new_player(
            2,
            "courser",
            ObjectProperties {
                position: Vector::new(260.0, 0.0),
                velocity: Vector::new(-130.0, 0.0),
                rotation: std::f64::consts::PI,
                ..Default::default()
            },
            &catalog,
            || -2,
        )
        .unwrap();
        let mut collisions = GameCollisions::new(&catalog, true);
        let mut entities = [
            ForecastEntity::Ship(&mut miner),
            ForecastEntity::Ship(&mut pursuer),
        ];
        collisions.capture_poses(&mut entities);
        collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
        let motion = |ship: &Ship| ShipMotion::from_ship(ship, &catalog, ship.craft.object.radius);
        let kind = if powered {
            ForecastKind::PoweredShip {
                motion: motion(&pursuer),
                controls: (1.0, 0.0),
            }
        } else {
            ForecastKind::Ship
        };
        let forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: motion(&miner),
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: false,
                centers: &[],
            },
            ForecastSource {
                object: &miner.craft.object,
                kind: ForecastKind::Ship,
                prepared: collisions.prepared_body(1),
            },
            ForecastSource {
                object: &pursuer.craft.object,
                kind,
                prepared: collisions.prepared_body(2),
            },
            [],
        );
        forecast.coast_motion((0.0, 0.0), 1.15).unwrap().safe
    };
    assert!(trial(false));
    assert!(!trial(true));
}

#[test]
fn drill_forecast_models_stock_horn_warm_up_and_cooldown() {
    let catalog = Catalog::load().unwrap();
    let dt = catalog.simulation.simulation_step;
    for warm in [false, true] {
        let mut ship = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                player_number: Some(1),
                ..Default::default()
            },
            &catalog,
            || -1,
        )
        .unwrap();
        if warm {
            ship.craft.set_module_active("hornDrill", true);
            ship.craft.update_modules(0.5, 1.0, None);
        }
        let mut nose = None;
        ship.with_colliders(|colliders| {
            nose = colliders
                .iter()
                .find(|collider| {
                    matches!(
                        collider.user_data.part,
                        crate::gameplay::collision_world::ColliderPart::DrillTip { .. }
                    )
                })
                .map(|collider| collider.pose.position);
        });
        let mut rock = GameObject::new(
            2,
            ObjectProperties {
                position: nose.unwrap() + Vector::new(10.4, 0.0),
                radius: Some(8.0),
                mass: Some(4000.0),
                ..Default::default()
            },
            &catalog.simulation,
        );
        let mut collisions = GameCollisions::new(&catalog, true);
        let mut entities = [
            ForecastEntity::Ship(&mut ship),
            ForecastEntity::Rock(&mut rock),
        ];
        collisions.capture_poses(&mut entities);
        collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
        let source = |object, kind| ForecastSource {
            object,
            kind,
            prepared: collisions.prepared_body(object.id),
        };
        let mut forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius),
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: false,
                centers: &[],
            },
            source(&ship.craft.object, ForecastKind::Ship),
            source(&rock, ForecastKind::Asteroid),
            [],
        );
        forecast.prepare_drill(&ship);
        let controls = super::contact_forecast::HeldControls {
            initial: (0.0, 0.0),
            after: None,
        };
        let contact = forecast
            .drill_approach(controls, 0.4, |hit| hit.segment.is_none())
            .unwrap();
        let first = contact.first;
        assert!((contact.damage_per_tick - 1.0).abs() < 1e-9);
        assert!(if warm { first <= dt } else { first >= 0.25 });
        let coasting = forecast.coast_motion((0.0, 0.0), 0.13).unwrap().ship;
        assert_eq!(coasting.velocity.x > 2.0, warm, "{:?}", coasting.velocity);
        assert_eq!(ship.craft.module_active("hornDrill"), warm);
    }
}

#[test]
fn a_cut_only_moves_loose_ore_when_the_physics_keeps_it_close() {
    use super::contact_forecast::HeldControls;

    enum OreProtection {
        LooseOre,
        PickupTarget,
        Disabled,
    }
    let catalog = Catalog::load().unwrap();
    let trial = |speed, protection| {
        let mut ship = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                player_number: Some(1),
                velocity: Vector::new(speed, 0.0),
                ..Default::default()
            },
            &catalog,
            || -1,
        )
        .unwrap();
        ship.craft.set_module_active("hornDrill", true);
        ship.craft.update_modules(0.5, 1.0, None);
        let mut rock = GameObject::new(
            2,
            ObjectProperties {
                position: Vector::new(58.0, 0.0),
                radius: Some(8.0),
                mass: Some(1400.0),
                ..Default::default()
            },
            &catalog.simulation,
        );
        let mut ore = Item::new(
            3,
            "gold",
            ObjectProperties {
                position: Vector::new(24.0, 12.0),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        ore.object.mined = true;
        let mut collisions = GameCollisions::new(&catalog, true);
        let mut entities = [
            ForecastEntity::Ship(&mut ship),
            ForecastEntity::Rock(&mut rock),
            ForecastEntity::Item(&mut ore),
        ];
        collisions.capture_poses(&mut entities);
        collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
        let source = |object, kind| ForecastSource {
            object,
            kind,
            prepared: collisions.prepared_body(object.id),
        };
        let mut forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius),
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: false,
                centers: &[],
            },
            source(&ship.craft.object, ForecastKind::Ship),
            source(&rock, ForecastKind::Asteroid),
            [],
        );
        forecast.prepare_drill(&ship);
        let loose = source(&ore.object, ForecastKind::GameObject);
        match protection {
            OreProtection::LooseOre => forecast.track_ore_near_cut(loose, None),
            OreProtection::PickupTarget => forecast.track_ore_near_cut(loose, Some(3)),
            OreProtection::Disabled => forecast.add_pickup_neighbors(std::iter::once(loose)),
        }
        forecast.drill_approach(
            HeldControls {
                initial: (0.0, 0.0),
                after: None,
            },
            0.7,
            |_| true,
        )
    };
    assert!(trial(25.0, OreProtection::LooseOre).is_some());
    assert!(trial(25.0, OreProtection::PickupTarget).is_none());
    assert!(trial(70.0, OreProtection::Disabled).is_some());
    assert!(trial(70.0, OreProtection::LooseOre).is_none());
}

#[test]
fn contact_forecast_leaves_live_cargo_unchanged_and_rejects_station_wall() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let mut id = -1;
    let mut ship = Ship::new_player(
        1,
        "courser",
        ObjectProperties {
            player_number: Some(1),
            ..ObjectProperties::default()
        },
        &catalog,
        || {
            id -= 1;
            id
        },
    )
    .unwrap();
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, None);
    let mut station = Station::new(
        100,
        "corral-5",
        ObjectProperties {
            spin: 0.03,
            ..ObjectProperties::default()
        },
        Some(Vec::new()),
        &catalog,
        || unreachable!(),
    )
    .unwrap();
    let mut item = Item::new(
        101,
        "gold",
        ObjectProperties {
            position: Vector::new(200.0, 50.0),
            velocity: Vector::new(80.0, -35.0),
            spin: -2.4,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.local_movement.parent = Some(100);
    item.object.local_movement.rate = 0.4;
    item.object.decay = 100.0;
    item.object.health = 0.1;
    let mut collisions = GameCollisions::new(&catalog, true);
    let mut entities = [
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Station(&mut station),
        ForecastEntity::Item(&mut item),
    ];
    collisions.capture_poses(&mut entities);
    collisions.step(&mut entities, 0.0, &catalog, &mut Vec::new());
    let before = [&ship.craft.object, &station.craft.object, &item.object].map(Clone::clone);
    let (radius, _) = physical_bounds(&ship, false, rules.linear_slop);
    let motion = ShipMotion::from_ship(&ship, &catalog, radius);
    let forecast = ContactForecast::new(
        ForecastOptions {
            catalog: &catalog,
            ship_motion: motion,
            tick: 0,
            docking: false,
            can_dock: false,
            can_collect: true,
            centers: &[],
        },
        ForecastSource {
            object: &ship.craft.object,
            kind: ForecastKind::Ship,
            prepared: collisions.prepared_body(1),
        },
        ForecastSource {
            object: &item.object,
            kind: ForecastKind::GameObject,
            prepared: collisions.prepared_body(101),
        },
        [ForecastSource {
            object: &station.craft.object,
            kind: ForecastKind::Station {
                local_movement_radius: station.local_movement_radius,
            },
            prepared: collisions.prepared_body(100),
        }],
    );
    assert!(forecast.predict(1.0, 0.0, 6.0, 0.0).is_some());
    for (current, before) in [&ship.craft.object, &station.craft.object, &item.object]
        .into_iter()
        .zip(before)
    {
        assert_eq!(current.position, before.position);
        assert_eq!(current.velocity, before.velocity);
        assert_eq!(current.rotation, before.rotation);
        assert_eq!(current.spin, before.spin);
        assert_eq!(current.health.to_bits(), before.health.to_bits());
        assert_eq!(current.dead, before.dead);
        assert_eq!(current.local_movement.parent, before.local_movement.parent);
        assert_eq!(current.local_movement.rate, before.local_movement.rate);
    }
    assert!(ship.craft.cargo_contents.is_empty());

    ship.craft.object.position = Vector::new(260.0, 150.0);
    let (radius, _) = physical_bounds(&ship, false, rules.linear_slop);
    let motion = ShipMotion::from_ship(&ship, &catalog, radius);
    let forecast = ContactForecast::new(
        ForecastOptions {
            catalog: &catalog,
            ship_motion: motion,
            tick: 0,
            docking: true,
            can_dock: true,
            can_collect: false,
            centers: &[],
        },
        ForecastSource {
            object: &ship.craft.object,
            kind: ForecastKind::Ship,
            prepared: collisions.prepared_body(1),
        },
        ForecastSource {
            object: &station.craft.object,
            kind: ForecastKind::Station {
                local_movement_radius: station.local_movement_radius,
            },
            prepared: collisions.prepared_body(100),
        },
        [],
    );
    let prediction = forecast
        .predict(0.0, 0.0, rules.simulation_step, 0.0)
        .unwrap();
    assert!(!prediction.safe && !prediction.arrived);
}

#[test]
fn miner_reserves_coasting_distance_on_an_intercepting_course() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    ship.velocity = Vector::new(160.0, 0.0);
    ship.rotation = 0.0;
    let limit = |position: Vector, station: bool| {
        super::flight::approach_thrust_limit(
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

#[test]
fn miner_can_keep_moving_along_a_close_asteroid_face() {
    let catalog = Catalog::load().unwrap();
    let ship = ShipMotion {
        radius: 10.0,
        model_radius: 10.0,
        velocity: Vector::new(24.0, 0.0),
        drag: 0.55,
        acceleration: 170.0,
        ..ShipMotion::default()
    };
    let face = ObstacleGeometry::new(
        &[[-80.0, -10.0], [80.0, -10.0], [80.0, 10.0], [-80.0, 10.0]],
        0.0,
    )
    .unwrap();
    let alongside = Obstacle {
        asteroid: true,
        polygon: Some(face.into()),
        ..Obstacle::circle(Vector::new(60.0, 31.0), 81.0)
    };
    let across_course = Obstacle {
        position: Vector::new(103.0, 0.0),
        ..alongside.clone()
    };
    let limit =
        |rock| super::flight::approach_thrust_limit(ship, catalog.npc_movement, &[rock], 1.0);
    assert!(limit(alongside) > 0.8);
    assert!(limit(across_course) < 0.1);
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
    super::collection::collection_centers(&ship, &mut centers);
    let side = *centers.iter().find(|c| c.y > 0.0).unwrap();
    let mouth = ship.craft.object.position
        + crate::simulation::geometry::rotate_point(side, ship.craft.object.rotation);
    item.position = mouth + Vector::new(-10.0, 0.0);
    let reachable = |item: &crate::simulation::game_object::GameObject, blocked: bool| {
        super::collection::pickup_at_hatch(&ship, item, |from, _| {
            !blocked && from.distance_squared(mouth) < 1e-6
        })
    };
    assert!(!reachable(&item, false));
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(0.7, 1.0, Some(1));
    let reachable = |item: &crate::simulation::game_object::GameObject, blocked: bool| {
        super::collection::pickup_at_hatch(&ship, item, |from, _| {
            !blocked && from.distance_squared(mouth) < 1e-6
        })
    };
    assert!(reachable(&item, false));
    assert!(!reachable(&item, true));
    item.position.x -= 6.0;
    assert!(!reachable(&item, false));
}
#[test]
fn miner_flies_around_the_station_to_a_bay_on_the_far_side() {
    use super::navigation::{DockingForecast, DockingGuide, DockingStation};
    use super::perception::closest_point_on_segment;

    struct NoDirectDock;

    impl DockingForecast for NoDirectDock {
        fn controls(&mut self, _: f64) -> (f64, f64) {
            (1.0, 0.0)
        }

        fn reaches_bay(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
            false
        }
    }

    let catalog = Catalog::load().unwrap();
    let ship = ShipMotion {
        position: Vector::new(710.0, 506.0),
        model_radius: 40.0,
        maximum_speed: 255.0,
        drag: 0.56,
        ..ShipMotion::default()
    };
    let station = DockingStation {
        id: 1,
        position: Vector::ZERO,
        velocity: Vector::ZERO,
        rotation: -1.1,
        spin: -0.025,
        radius: 400.0,
        bays: &[0.0],
    };
    let movement = DockingGuide::miner().movement(
        FlightContext {
            ship,
            rules: catalog.npc_movement,
            tick: 0,
            simulation_step: catalog.simulation.simulation_step,
            launching: false,
            obstacles: &[],
            target: None,
        },
        station,
        None,
        &mut NoDirectDock,
    );
    let closest = closest_point_on_segment(station.position, ship.position, movement.position);
    assert!(closest.length() > station.radius + ship.model_radius * 2.0);
    assert!(ship.position.cross(movement.position) < 0.0);
}
