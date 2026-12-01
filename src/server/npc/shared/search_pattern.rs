//! Bounded search patterns for NPC pilots.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::npc::shared::perception::clear_segment;
use crate::npc::shared::pilot::{FlightContext, Movement, direction_of};
use crate::utilities::vector::Vector;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct Search {
    pub origin: Vector,
    pub heading: f64,
    pub angle: f64,
}

impl Search {
    pub fn movement(&mut self, context: FlightContext<'_>) -> Movement {
        let ship = context.ship;
        let mut lookahead = ship.velocity.length() * context.rules.decision_interval;
        if ship.maximum_turn_rate > 0.0 {
            lookahead += ship.velocity.length() / ship.maximum_turn_rate;
        }
        lookahead = lookahead.max(70.0);
        let radius = ship.radius + context.rules.clearance_distance;
        loop {
            let target = self.origin.add_scaled(
                direction_of(self.heading + self.angle),
                120.0 + 55.0 * self.angle,
            );
            if ship.position.distance(target) >= lookahead
                && clear_segment(target, target, radius, context.obstacles, false)
            {
                return Movement {
                    position: target,
                    ..Movement::default()
                };
            }
            self.angle += PI / 32.0;
        }
    }
}
