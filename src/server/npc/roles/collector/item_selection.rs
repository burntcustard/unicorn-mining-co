//! Estimate the cost of collecting the assigned items.

use crate::npc::shared::approach_pickup::eligible;
use crate::npc::shared::docking::DockingStation;
use crate::npc::shared::docking::return_waypoints;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::route_pickup::pickup_departure;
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
    let speed = ship.maximum_speed.max(1.0);
    let mut elapsed = n as f64 * ship.model_radius / speed;
    for &position in positions {
        elapsed += home.distance(position) / speed;
    }
    let bays = return_waypoints(ship, home, station, elapsed, None);
    let mut selected = 0;
    let mut best = f64::INFINITY;
    if n > 12 {
        for (index, &position) in positions.iter().enumerate() {
            let cost = pickup_departure(ship, position);
            if cost < best {
                selected = index;
                best = cost;
            }
        }
        return Some(selected);
    }
    crate::npc::shared::route_pickup::PickupRoute {
        items: (0..n).collect(),
        entry: positions
            .iter()
            .map(|&position| pickup_departure(ship, position))
            .collect(),
        legs: positions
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
    ) -> (PickupItem, Option<Vector>) {
        let items = &mut self.state.items;
        let positions: Vec<(Vector, Option<Vector>)> = items
            .iter()
            .map(|item| {
                if !item.taken
                    && let Some(target) =
                        environment.item(item.id).filter(|target| eligible(target))
                {
                    return (target.position, Some(target.velocity));
                }
                (item.position, None)
            })
            .collect();
        let current = items
            .iter()
            .position(|item| Some(item.id) == self.state.target_id);
        let mut selected = if let Some(current) = current {
            items[current].position = positions[current].0;
            current
        } else {
            let points: Vec<_> = positions.iter().map(|&(position, _)| position).collect();
            pickup_route(
                ship,
                self.state.home.position,
                environment.return_station(self.state.home.position),
                &points,
            )
            .expect("pickup requires an assigned item")
        };
        if let Some(current) = current
            && positions[current].1.is_some()
        {
            let distance = ship.position.distance(positions[current].0);
            if distance > 300.0_f64.max(ship.model_radius * 6.0) {
                let mut best = pickup_departure(ship, positions[current].0) / 1.3;
                for (index, &(position, target)) in positions.iter().enumerate() {
                    if index == current
                        || target.is_none()
                        || distance < ship.position.distance(position) * 1.8 + 120.0
                    {
                        continue;
                    }
                    let duration = pickup_departure(ship, position);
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
        items[selected].position = positions[selected].0;
        (items[selected].clone(), positions[selected].1)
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
