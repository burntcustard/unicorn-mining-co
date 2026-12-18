//! Choose the next assigned item and notice nearby unlisted items.

use crate::npc::shared::approach_pickup::eligible;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::steering::heading_error;
use crate::utilities::vector::Vector;

use super::controller::{Activity, CollectorEnvironment, Controller, Inspection};
use super::dispatch::PickupItem;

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
        let speed = ship.maximum_speed.max(1.0);
        let drift = ship.velocity * (1.0 / ship.drag.max(0.001));
        let pickup_time = |position: Vector| {
            let offset = position - ship.position;
            let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation);
            (offset - drift).length() / speed + angle.abs() / ship.maximum_turn_rate.max(0.1)
        };
        let mut selected = current.unwrap_or_else(|| {
            // Prefer a quick catch, but clear outliers early so the last
            // few pickups tend to be near each other and the station.
            let center = items
                .iter()
                .fold(Vector::ZERO, |sum, item| sum + item.position)
                * (1.0 / items.len() as f64);
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let position = target(item).map_or(item.position, |object| object.position);
                    let outlying = position.distance(self.state.home.position) * 0.5
                        + position.distance(center) * 0.25;
                    (index, pickup_time(position) - outlying / speed)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("pickup requires an assigned item")
                .0
        });
        if let Some(index) = current
            && let Some(object) = target(&items[index])
        {
            items[index].position = object.position;
            let distance = ship.position.distance(object.position);
            if distance > 300.0_f64.max(ship.model_radius * 6.0) {
                let mut best = pickup_time(object.position) / 1.3;
                for (index, item) in items.iter().enumerate() {
                    let Some(other) = target(item) else { continue };
                    if distance < ship.position.distance(other.position) * 1.8 + 120.0 {
                        continue;
                    }
                    let duration = pickup_time(other.position);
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
