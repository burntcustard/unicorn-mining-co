//! Choose opponents and loose cargo for a pirate to pursue.

use super::controller::{LootView, Pirate, PirateEnvironment, ShipView};

impl Pirate {
    pub(super) fn enemy(
        &mut self,
        ship: &ShipView,
        environment: &impl PirateEnvironment,
    ) -> Option<ShipView> {
        if ship.docked {
            return None;
        }
        self.aggressors.retain(|&observer| {
            environment
                .observer_ship(observer)
                .is_some_and(|target| !target.dead && target.resident)
        });
        self.aggressors
            .iter()
            .filter_map(|&observer| environment.observer_ship(observer))
            .filter(|target| environment.can_see(ship.id, target.id))
            .min_by(|a, b| {
                ship.motion
                    .position
                    .distance_squared(a.motion.position)
                    .total_cmp(&ship.motion.position.distance_squared(b.motion.position))
                    .then_with(|| a.id.cmp(&b.id))
            })
    }

    pub(super) fn select_loot(
        &mut self,
        ship: &ShipView,
        victim: &ShipView,
        environment: &impl PirateEnvironment,
    ) -> (Option<(i64, LootView)>, bool) {
        let mut best = f64::INFINITY;
        let mut nearest = None;
        let mut waiting = false;
        self.loot.retain(|&id| {
            let held = victim.holds(id);
            let loose = environment.loot(id);
            if !held && loose.is_none_or(|item| item.dead) {
                return false;
            }
            waiting |= held;
            if let Some(item) = loose
                && (nearest.is_none()
                    || nearest.is_some_and(|(id, _)| Some(id) != self.loot_target))
            {
                let distance = ship.motion.position.distance_squared(item.position);
                if Some(id) == self.loot_target || distance < best {
                    best = distance;
                    nearest = Some((id, item));
                }
            }
            true
        });
        self.loot_target = nearest.map(|(id, _)| id);
        (nearest, waiting)
    }
}
