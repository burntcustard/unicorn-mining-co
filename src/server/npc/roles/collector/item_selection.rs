//! Estimate the cost of collecting the assigned items.

use crate::npc::shared::approach_pickup::eligible;
use crate::npc::shared::docking::{DockingStation, return_waypoints};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::route_pickup::{PickupRoute, pickup_departure};
use crate::utilities::vector::Vector;

use super::controller::{Activity, CollectorEnvironment, Controller, Inspection};
use super::dispatch::PickupItem;

pub fn pickup_route(
    ship: ShipMotion,
    home: Vector,
    station: Option<DockingStation<'_>>,
    positions: &[Vector],
) -> Option<usize> {
    let n = positions.len();
    if n == 0 {
        return None;
    }
    let entry = positions
        .iter()
        .map(|&position| pickup_departure(ship, position));
    if n > 12 {
        return entry
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index);
    }
    let speed = ship.maximum_speed.max(1.0);
    let mut elapsed = n as f64 * ship.model_radius / speed;
    for &position in positions {
        elapsed += home.distance(position) / speed;
    }
    let bays = return_waypoints(ship, home, station, elapsed, None);
    PickupRoute {
        items: (0..n).collect(),
        entry: entry.collect(),
        travel_times: positions
            .iter()
            .map(|from| {
                positions
                    .iter()
                    .map(|&to| from.distance(to) / speed)
                    .collect()
            })
            .collect(),
        exit: positions
            .iter()
            .map(|&position| {
                bays.iter()
                    .map(|&bay| position.distance(bay) / speed)
                    .fold(f64::INFINITY, f64::min)
            })
            .collect(),
    }
    .order(None, 0.0)
    .first()
    .copied()
}

impl Controller {
    pub(super) fn pickup_target(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &impl CollectorEnvironment,
    ) -> (usize, Option<Vector>) {
        let items = &mut self.state.items;
        let target = |item: &PickupItem| {
            if item.taken {
                None
            } else {
                environment.item(item.id).filter(|object| eligible(object))
            }
        };
        let current = items
            .iter()
            .position(|item| Some(item.id) == self.state.target_id);
        let mut selected = current.unwrap_or_else(|| {
            let points: Vec<_> = items
                .iter()
                .map(|item| target(item).map_or(item.position, |object| object.position))
                .collect();
            let home = self.state.home.position;
            pickup_route(ship, home, environment.return_station(home), &points)
                .expect("pickup requires an assigned item")
        });
        if let Some(index) = current
            && let Some(object) = target(&items[index])
        {
            items[index].position = object.position;
            let distance = ship.position.distance(object.position);
            if distance > 300.0_f64.max(ship.model_radius * 6.0) {
                let mut best = pickup_departure(ship, object.position) / 1.3;
                for (index, item) in items.iter().enumerate() {
                    let Some(other) = target(item) else { continue };
                    if distance < ship.position.distance(other.position) * 1.8 + 120.0 {
                        continue;
                    }
                    let duration = pickup_departure(ship, other.position);
                    if duration < best {
                        selected = index;
                        best = duration;
                    }
                }
            }
        }
        let id = items[selected].id;
        if self.state.target_id != Some(id) {
            if let Some(previous) = self.state.target_id {
                self.state
                    .attempts
                    .insert(previous, now - self.state.attempt_started_at);
            }
            self.state.target_id = Some(id);
            self.state.attempt_started_at =
                now - self.state.attempts.get(&id).copied().unwrap_or_default();
        }
        let velocity = target(&items[selected]).map(|object| {
            items[selected].position = object.position;
            object.velocity
        });
        (selected, velocity)
    }

    pub(super) fn notice(
        &mut self,
        now: f64,
        position: Vector,
        mut distance_squared: f64,
        environment: &impl CollectorEnvironment,
    ) {
        let mut nearest = None;
        for object in environment.live_items() {
            if !eligible(object)
                || self.state.inspected.contains(&object.id)
                || self
                    .state
                    .items
                    .iter()
                    .any(|item| item.id == object.id && !item.taken)
            {
                continue;
            }
            let distance = position.distance_squared(object.position);
            if distance < distance_squared {
                nearest = Some(object);
                distance_squared = distance;
            }
        }
        if let Some(object) = nearest {
            self.state.inspect = Some(Inspection {
                item: object.into(),
                arrived_at: 0.0,
                started_at: now,
                announced: false,
            });
            self.state.inspected.insert(object.id);
            self.state.activity = Activity::Inspecting;
        }
    }
}
