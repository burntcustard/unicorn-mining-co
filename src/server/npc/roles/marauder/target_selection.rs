//! Keep the current visible target or choose the nearest opponent.

use crate::utilities::vector::Vector;

use super::controller::{Marauder, MarauderEnvironment, active_ship};

impl Marauder {
    pub(super) fn target(
        &self,
        environment: &impl MarauderEnvironment,
        position: Vector,
    ) -> Option<i64> {
        let others = environment
            .players()
            .filter_map(|player| active_ship(environment, player).map(|ship| ship.craft.object.id))
            .chain(environment.other_npc_ships());
        let mut closest = f64::INFINITY;
        let mut best = None;
        for id in others {
            let Some(other) = environment
                .ship(id)
                .filter(|_| environment.can_see(self.ship_id, id))
            else {
                continue;
            };
            if self.state.target_id == Some(id) {
                return Some(id);
            }
            let distance = position.distance_squared(other.craft.object.position);
            if distance < closest || distance == closest && best.is_some_and(|best| id < best) {
                closest = distance;
                best = Some(id);
            }
        }
        best
    }
}
