//! Station bay approaches and expanding spiral searches.

use crate::npc::shared::flight_recovery::damped_turn;
use crate::npc::shared::forecast_motion::{
    PREDICTION_STEP, PredictionOptions, Predictor, ShipMotion,
};
use crate::npc::shared::perception::{clear_segment, closest_point_on_segment};
use crate::npc::shared::pilot::{FlightContext, Movement, direction_of};
use crate::npc::shared::steering::{heading_error, turn_command};
use crate::objects::station::Station;
use crate::protocol::Input;
use crate::utilities::vector::Vector;

const BAY_PAUSE: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct DockingStation<'a> {
    pub id: i64,
    pub position: Vector,
    pub velocity: Vector,
    pub rotation: f64,
    pub spin: f64,
    pub radius: f64,
    pub bays: &'a [f64],
}

pub trait DockingForecast {
    fn controls(&mut self, bay: f64) -> (f64, f64);
    fn reaches_bay(&mut self, bay: f64, thrust: f64, turn: f64, horizon: f64) -> bool;
}

#[derive(Default)]
pub struct DockingGuide {
    station: Option<i64>,
    bay: usize,
    predictor: Predictor,
    adaptive_bay: bool,
    pub(in crate::npc) careful: bool,
    depart_after: f64,
    aligned_at: Option<f64>,
}

impl DockingGuide {
    pub(in crate::npc) fn miner() -> Self {
        Self {
            adaptive_bay: true,
            ..Self::default()
        }
    }

    /// The launch sequence supplies straight thrust. Coast along the same
    /// bearing briefly once the ship regains control outside the bay.
    pub(in crate::npc) fn departure(&mut self, now: f64, launching: f64) -> Option<Input> {
        if !self.careful {
            return None;
        }
        if launching > 0.0 {
            self.depart_after = now + launching + BAY_PAUSE;
            self.aligned_at = None;
        }
        (now + 1e-9 < self.depart_after).then(|| Input {
            thrust: if launching > 0.0 { 1.0 } else { 0.0 },
            ..Input::default()
        })
    }

    pub fn movement<F: DockingForecast>(
        &mut self,
        context: FlightContext<'_>,
        station: DockingStation<'_>,
        parent_rate: Option<f64>,
        forecast: impl FnOnce() -> Option<F>,
    ) -> Movement {
        let ship = context.ship;
        if station.bays.is_empty() {
            return Movement {
                position: station.position,
                ignore_id: station.id,
                ..Movement::default()
            };
        }
        let selecting = self.station != Some(station.id) || self.bay >= station.bays.len();
        let adaptive = self.adaptive_bay || self.careful;
        let previous_bay = self.bay;
        if selecting || adaptive {
            let lead = if adaptive {
                let distance = (ship.position.distance(station.position) - station.radius).max(0.0);
                (distance / ship.maximum_speed.max(75.0)).min(12.0)
            } else {
                0.0
            };
            let spin = station.spin * (1.0 - parent_rate.unwrap_or(0.0));
            let distance = |bay: f64| {
                let point = station.position.add_scaled(
                    direction_of(station.rotation + bay + spin * lead),
                    station.radius,
                );
                ship.position.distance(point)
            };
            let mut best = if selecting {
                f64::INFINITY
            } else {
                distance(station.bays[self.bay]) - ship.model_radius * 1.5
            };
            self.station = Some(station.id);
            for (index, &bay) in station.bays.iter().enumerate() {
                let distance = distance(bay);
                if distance < best {
                    self.bay = index;
                    best = distance;
                }
            }
        }
        let bay = station.bays[self.bay];
        if selecting || self.bay != previous_bay {
            self.aligned_at = None;
        }
        let relative = ship.position - station.position;
        let spin = station.spin * (1.0 - parent_rate.unwrap_or(0.0));
        let angle = station.rotation + bay;
        let direction = direction_of(angle);
        let (cross, along) = (relative.cross(direction), relative.dot(direction));
        let across = cross.abs();
        let velocity = station.velocity + Vector::new(-relative.y, relative.x) * spin;
        let drift = ship.velocity - velocity;
        let coast_across =
            across.max((cross + drift.cross(direction) / ship.drag.max(0.001)).abs());
        let ring = if adaptive {
            station.radius + ship.model_radius * 2.3
        } else {
            station.radius
        };
        let in_lane = along > 0.0 && along <= ring + ship.model_radius && coast_across < 24.0;
        if self.careful && !in_lane {
            self.aligned_at = None;
        } else if let Some(control) =
            self.direct_dock(context, station, bay, parent_rate, drift, forecast)
        {
            return Movement {
                controls: Some(control),
                ..Movement::default()
            };
        }
        if !adaptive && coast_across < 35.0 && along > 0.0 && along < station.radius + 240.0 {
            let offset = station.position - ship.position;
            let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation);
            let turn = turn_command(angle, ship.maximum_turn_rate, 1.8);
            return Movement {
                controls: Some(Input {
                    turn,
                    ..Input::default()
                }),
                ..Movement::default()
            };
        }
        let lead = 2.0_f64
            .min(ship.position.distance(station.position) / ship.velocity.length().max(70.0));
        let mut outside = station
            .position
            .add_scaled(direction_of(angle + spin * lead), ring);
        let outward = relative.y.atan2(relative.x);
        let to_bay = heading_error(angle + spin * lead - outward);
        let around_hull = adaptive
            && (closest_point_on_segment(station.position, ship.position, outside)
                .distance_squared(station.position)
                < (station.radius + ship.model_radius * 1.4).powi(2)
                || relative.length_squared() < (ring + ship.model_radius * 5.0).powi(2)
                    && to_bay.abs() > 0.34);
        let mut approach_velocity =
            station.velocity + Vector::new(-direction.y, direction.x) * (spin * station.radius);
        let arc_speed = (ship.maximum_speed * 0.6).min(if self.careful { 85.0 } else { 150.0 });
        if around_hull {
            // Reach the bay along the outside of the station, with short
            // chords that leave room between the hull and the ship.
            let next = outward + to_bay.clamp(-0.55, 0.55);
            let radius = ring + ship.model_radius;
            let tangent = direction_of(next + to_bay.signum() * std::f64::consts::FRAC_PI_2);
            outside = station.position.add_scaled(direction_of(next), radius);
            approach_velocity = station.velocity.add_scaled(tangent, arc_speed * 0.7);
        }
        if !adaptive && along > station.radius && across < 100.0 {
            approach_velocity = approach_velocity.add_scaled(direction, -(100.0 - across));
        }
        // Arrive at the outer alignment point slowly enough to coast while
        // the bay turns into position. A verified direct docking pass can
        // still carry its speed through the open bay.
        let approach_speed = adaptive.then(|| {
            let gap = (relative.length() - ring).max(0.0);
            let speed = if around_hull {
                arc_speed
            } else if self.careful {
                16.0
            } else {
                28.0
            };
            speed + gap * ship.drag * 0.8
        });
        Movement {
            position: outside,
            velocity: approach_velocity,
            follow_distance: 10.0,
            target_id: station.id,
            reserve_station_envelope: adaptive,
            approach_speed,
            ..Movement::default()
        }
    }

    fn direct_dock<F: DockingForecast>(
        &mut self,
        context: FlightContext<'_>,
        station: DockingStation<'_>,
        bay: f64,
        parent_rate: Option<f64>,
        drift: Vector,
        forecast: impl FnOnce() -> Option<F>,
    ) -> Option<Input> {
        let ship = context.ship;
        let axis = direction_of(station.rotation + bay);
        let relative = ship.position - station.position;
        let along = relative.dot(axis);
        if along <= 0.0 || relative.cross(axis).abs() > along.max(80.0) {
            return None;
        }
        // Civilian pilots settle on the rotating centerline before committing.
        // Once moving into the bay, use the same contact forecast as a fast pass.
        let position = docking_position(ship, station, bay, parent_rate);
        let now = context.tick as f64 * context.simulation_step;
        if self.careful && self.aligned_at.is_none_or(|t| now - t + 1e-9 < BAY_PAUSE) {
            let offset = position - ship.position;
            let error = heading_error(offset.y.atan2(offset.x) - ship.rotation);
            let turn = turn_command(error, ship.maximum_turn_rate, 1.8);
            if error.abs() <= 0.08 && ship.spin.abs() < 0.15 && drift.length() < 12.0 {
                self.aligned_at.get_or_insert(now);
            } else {
                self.aligned_at = None;
            }
            return Some(Input {
                turn: damped_turn(ship, turn),
                ..Input::default()
            });
        }
        let obstacles: Vec<_> = context
            .obstacles
            .iter()
            .filter(|object| object.entity_id != station.id)
            .cloned()
            .collect();
        let rules = context.rules;
        if !clear_segment(
            ship.position,
            station.position,
            ship.radius + rules.clearance_distance,
            &obstacles,
            true,
        ) {
            return None;
        }
        let mut forecast = forecast()?;
        let (mut thrust, mut turn) = forecast.controls(bay);
        for attempt in 0..2 {
            if attempt == 0 && thrust == 0.0 {
                continue;
            }
            if attempt == 1 {
                thrust = 0.0;
                let offset = position - ship.position;
                turn = turn_command(
                    heading_error(offset.y.atan2(offset.x) - ship.rotation),
                    ship.maximum_turn_rate,
                    1.8,
                );
            }
            if forecast.reaches_bay(bay, thrust, turn, 6.0) {
                let steps = 1.max((rules.decision_interval / PREDICTION_STEP).ceil() as usize);
                self.predictor.reset(
                    ship,
                    rules,
                    PredictionOptions {
                        radius: ship.radius,
                        obstacles: &obstacles,
                        steps,
                        ..PredictionOptions::default()
                    },
                );
                if self.predictor.predict(ship.rotation, thrust, turn).safe {
                    return Some(Input {
                        thrust,
                        turn,
                        ..Input::default()
                    });
                }
            }
        }
        None
    }
}

pub fn docking_position(
    ship: ShipMotion,
    station: DockingStation<'_>,
    bay: f64,
    parent_rate: Option<f64>,
) -> Vector {
    let relative = ship.position - station.position;
    let spin = station.spin * (1.0 - parent_rate.unwrap_or(0.0));
    let lead = 2.0_f64.min(
        0.0_f64.max(relative.length() - station.radius * 0.6) / ship.velocity.length().max(80.0),
    );
    let direction = direction_of(station.rotation + bay + spin * lead);
    let along = relative.dot(direction);
    station.position.add_scaled(
        direction,
        (station.radius * 0.6)
            .min(along - 80.0_f64.max(ship.model_radius * 2.0))
            .max(0.0),
    )
}

pub fn return_waypoints(
    ship: ShipMotion,
    home: Vector,
    station: Option<DockingStation<'_>>,
    elapsed: f64,
    from: Option<Vector>,
) -> Vec<Vector> {
    let Some(station) = station.filter(|station| {
        !station.bays.is_empty() && station.position.distance_squared(home) < 1.0
    }) else {
        return vec![home];
    };
    station
        .bays
        .iter()
        .map(|&bay| {
            let mut angle = station.rotation + bay + station.spin * elapsed;
            if let Some(from) = from {
                let offset = from - station.position;
                let bearing = offset.y.atan2(offset.x);
                let limit = ((station.radius + ship.model_radius) / offset.length().max(1.0))
                    .min(1.0)
                    .acos();
                angle = bearing + heading_error(angle - bearing).clamp(-limit, limit);
            }
            station
                .position
                .add_scaled(direction_of(angle), station.radius + 150.0)
        })
        .collect()
}

pub(in crate::npc) fn docking_station(station: &Station) -> DockingStation<'_> {
    let object = &station.craft.object;
    DockingStation {
        id: object.id,
        position: object.position,
        velocity: object.velocity,
        rotation: object.rotation,
        spin: object.spin,
        radius: object.radius,
        bays: &station.docking_bays,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::Catalog;
    #[test]
    fn projected_return_waypoints_clear_the_station_circle() {
        use crate::npc::shared::perception::point_segment_distance_squared;
        use std::f64::consts::PI;

        let catalog = Catalog::load().unwrap();
        let station = DockingStation {
            id: 1,
            position: Vector::new(100.0, 200.0),
            velocity: Vector::ZERO,
            rotation: 0.4,
            spin: 0.03,
            radius: 400.0,
            bays: &catalog.station_specs["corral-5"].docking_bays,
        };
        let ship = ShipMotion {
            model_radius: 55.0,
            ..ShipMotion::default()
        };
        let elapsed = 7.0;
        let home = station.position;
        let waypoints = return_waypoints(ship, home, Some(station), elapsed, None);
        let expected = home.add_scaled(
            direction_of(station.rotation + station.bays[0] + station.spin * elapsed),
            station.radius + 150.0,
        );
        assert!(waypoints[0].distance(expected) <= 1e-7);
        for distance in [350.0_f64, 450.0, 800.0] {
            for index in 0..32 {
                let from = home.add_scaled(direction_of(f64::from(index) * PI / 16.0), distance);
                for to in return_waypoints(ship, home, Some(station), elapsed, Some(from)) {
                    let clearance = point_segment_distance_squared(home, from, to).sqrt();
                    assert!(clearance + 1e-7 >= distance.min(station.radius + ship.model_radius));
                }
            }
        }
    }
}
