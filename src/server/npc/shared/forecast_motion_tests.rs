use std::sync::Arc;

use crate::npc::shared::forecast_motion::{PredictionOptions, Predictor};
use crate::npc::shared::perception::{Obstacle, ObstacleGeometry};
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
