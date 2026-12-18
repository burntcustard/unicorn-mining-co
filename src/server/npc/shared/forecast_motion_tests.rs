use std::f64::consts::PI;
use std::sync::Arc;

use crate::npc::shared::forecast_motion::{PredictionOptions, Predictor};
use crate::npc::shared::perception::{Obstacle, ObstacleGeometry};
use crate::npc::shared::steering::{heading_error, restart_thrust, turn_command};
use crate::npc::test_support::ship_motion;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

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

// Keep the full ordered comparison here so an optimization cannot change
// which command wins a tie or how safe and unsafe candidates are ranked.
fn exhaustive_controls(
    forecast: &mut Predictor,
    heading: f64,
    thrust: f64,
    turn: f64,
) -> ((f64, f64), bool) {
    let nominal = forecast.predict(heading, thrust, turn);
    let mut best = nominal;
    let mut controls = (thrust, turn);
    if !nominal.safe {
        for offset in [
            0.0, -0.15, 0.15, -0.35, 0.35, -0.7, 0.7, -1.2, 1.2, -2.0, 2.0, PI,
        ] {
            let angle = heading + offset;
            let turn = turn_command(
                heading_error(angle - forecast.ship.rotation),
                forecast.ship.maximum_turn_rate,
                1.8,
            );
            for thrust in [0.0, 0.4, 0.7, 1.0] {
                let thrust = restart_thrust(forecast.ship, thrust);
                let mut candidate = forecast.predict(angle, thrust, turn);
                candidate.score -= candidate.position.distance(nominal.position)
                    + candidate.velocity.distance(nominal.velocity) * forecast.rules.response_time;
                if candidate.safe && !best.safe
                    || candidate.safe == best.safe && candidate.score > best.score + 0.001
                {
                    best = candidate;
                    controls = (thrust, turn);
                }
            }
        }
    }
    (controls, best.safe)
}

#[test]
fn bounded_avoidance_matches_every_candidate_in_order() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    let mut forecast = Predictor::default();
    let rock = Obstacle {
        polygon: Some(Arc::new(
            ObstacleGeometry::new(&[[-45.0, -40.0], [60.0, 0.0], [-30.0, 25.0]], 0.0).unwrap(),
        )),
        spin: -1.2,
        ..Obstacle::circle(Vector::new(150.0, 60.0), 65.0)
    };
    let crossing = Obstacle {
        velocity: Vector::new(0.0, 2000.0),
        ..Obstacle::circle(Vector::new(8.0, -100.0), 8.0)
    };
    let wall = Obstacle::circle(Vector::new(120.0, 0.0), 25.0);
    let scenes = [vec![], vec![wall.clone()], vec![rock, wall], vec![crossing]];
    let (mut clear, mut avoided, mut blocked) = (false, false, false);
    for (speed, restart) in [(0.0, 0.5), (0.0, 1.25), (95.0, 0.0), (350.0, 0.0)] {
        ship.velocity = Vector::new(speed, 0.0);
        ship.minimum_speed_squared = (restart * ship.acceleration * ship.visible_substep).powi(2);
        assert_eq!(restart_thrust(ship, 0.0), 0.0);
        if restart > 1.0 {
            assert_eq!(restart_thrust(ship, 0.4), 1.0);
        }
        for obstacles in &scenes {
            forecast.reset(
                ship,
                catalog.npc_movement,
                PredictionOptions {
                    obstacles,
                    radius: ship.radius,
                    ..Default::default()
                },
            );
            for index in -12..=12 {
                let heading = PI * f64::from(index) / 12.0;
                let turn = turn_command(heading, ship.maximum_turn_rate, 1.8);
                for thrust in [0.0, 0.4, 0.7, 1.0] {
                    let thrust = restart_thrust(ship, thrust);
                    let (expected, safe) =
                        exhaustive_controls(&mut forecast, heading, thrust, turn);
                    let actual = forecast.avoid_controls(heading, thrust, turn);
                    assert_eq!(actual, expected, "{heading} {speed} {restart} {thrust}");
                    clear |= safe && actual == (thrust, turn);
                    avoided |= safe && actual != (thrust, turn);
                    blocked |= !safe;
                }
            }
        }
    }
    assert!(clear && avoided && blocked);
}

#[test]
fn steering_keeps_the_first_safe_input_within_the_score_tolerance() {
    let catalog = Catalog::load().unwrap();
    let mut forecast = Predictor::default();
    forecast.reset(
        ship_motion(&catalog),
        catalog.npc_movement,
        Default::default(),
    );
    let coast = forecast.predict(0.0, 0.0, 0.0);
    let mut best = coast;
    best.score = -0.001;
    assert!(forecast.inspect(coast, 0.0, Some(&best)).is_none());
    best.score = -0.0011;
    assert!(forecast.inspect(coast, 0.0, Some(&best)).is_some());
    best.safe = false;
    assert!(forecast.inspect(coast, 1.0, Some(&best)).is_some());
}

#[test]
fn stopping_keeps_the_full_coast_after_the_last_powered_step() {
    let catalog = Catalog::load().unwrap();
    let mut ship = ship_motion(&catalog);
    let mut rules = catalog.npc_movement;
    let step = ship.visible_substep;
    let steps = ((rules.prediction_time + 0.001) / step) as usize;
    let mut forecast = Predictor::default();
    for interval in [0.2, 0.213] {
        rules.decision_interval = interval;
        let powered = (0..steps)
            .take_while(|&i| i as f64 * step < interval)
            .count();
        for speed in [0.0, 80.0, ship.maximum_speed * 1.5] {
            ship.velocity = Vector::new(speed, -10.0);
            for (thrust, turn) in [(0.0, 0.0), (0.4, -0.2), (1.0, 1.0)] {
                forecast.reset(
                    ship,
                    rules,
                    PredictionOptions {
                        step,
                        steps: powered,
                        ..Default::default()
                    },
                );
                let path = forecast.project(ship.rotation, thrust, turn);
                let (mut position, mut velocity) = (path.position, path.velocity);
                for _ in powered..steps {
                    let mut kept = (-ship.drag * step).exp();
                    let speed = velocity.length();
                    if speed > ship.maximum_speed {
                        let after_limit = speed * ship.max_speed_drag.powf(step * 60.0);
                        kept = kept.min(ship.maximum_speed.max(after_limit) / speed);
                    }
                    velocity = velocity * kept;
                    position = position.add_scaled(velocity, step);
                }
                assert_eq!(
                    forecast.stopping_position(ship, rules, thrust, turn),
                    position.add_scaled(velocity, 1.0 / ship.drag)
                );
            }
        }
    }
}
