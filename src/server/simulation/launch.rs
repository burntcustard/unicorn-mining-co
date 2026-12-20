//! Share each station's departure slot between player controls and NPC dispatch.
use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::world::{EntityKind, World};
use crate::utilities::vector::Vector;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct LaunchQueue {
    next_tick: u64,
    pub(crate) waiting: VecDeque<i64>,
}

impl World {
    fn launch_station(&self, ship: i64) -> Option<i64> {
        let EntityKind::Ship(ship) = &self.entity(ship)?.model else {
            return None;
        };
        let craft = &ship.craft;
        if craft.object.dead || craft.transit_time != 0.0 {
            return None;
        }
        craft.docked_to
    }

    pub(crate) fn launch_queued(&self, ship: i64) -> bool {
        !self.launches.is_empty()
            && self
                .launch_station(ship)
                .and_then(|station| self.launches.get(&station))
                .is_some_and(|queue| queue.waiting.contains(&ship))
    }

    pub(crate) fn cancel_launch(&mut self, ship: i64) {
        for queue in self.launches.values_mut() {
            queue.waiting.retain(|&id| id != ship);
        }
    }

    pub(crate) fn request_launch(&mut self, ship: i64) {
        let Some(station) = self.launch_station(ship) else {
            return;
        };
        let queue = self.launches.entry(station).or_default();
        if self.tick < queue.next_tick || !queue.waiting.is_empty() {
            if !queue.waiting.contains(&ship) {
                queue.waiting.push_back(ship);
            }
            return;
        }
        queue.next_tick = self.tick + launch_interval(&self.catalog.simulation);
        self.depart(ship, station);
    }

    pub(super) fn advance_launches(&mut self) {
        if self.launches.is_empty() {
            return;
        }
        let mut queues = std::mem::take(&mut self.launches);
        queues.retain(|&station, queue| {
            if self.tick < queue.next_tick {
                return true;
            }
            while let Some(ship) = queue.waiting.pop_front() {
                if self.launch_station(ship) == Some(station) {
                    self.depart(ship, station);
                    queue.next_tick = self.tick + launch_interval(&self.catalog.simulation);
                    return true;
                }
            }
            false
        });
        self.launches = queues;
    }

    fn depart(&mut self, id: i64, station: i64) {
        // Sample the rotating bay at departure, not when the ship joined the line.
        let departure = self.entities.get_mut(&station).and_then(|entity| {
            let EntityKind::Station(station) = &mut entity.model else {
                return None;
            };
            let bearing = station.launch_bearing(|| self.random.next_float());
            station.end_trade_visit(id);
            bearing.map(|angle| (angle, station.launch_offset, station.movement_parent()))
        });
        if let Some(entity) = self.entity_mut(id)
            && let EntityKind::Ship(ship) = &mut entity.model
        {
            if let Some((angle, offset, parent)) = departure {
                ship.craft.object.local_movement.last_parent = Some(parent);
                ship.craft.object.position += Vector::new(angle.cos(), angle.sin()) * offset;
            }
            ship.launch(departure.map(|(angle, ..)| angle));
        }
    }
}

fn launch_interval(rules: &crate::specs::Simulation) -> u64 {
    (rules.flight.station_launch_interval / rules.simulation_step).ceil() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::station::Station;
    use crate::specs::Catalog;
    use std::sync::Arc;

    #[test]
    fn meridian_launch_enables_steering_and_collisions_at_the_bay() {
        use crate::gameplay::collision_world::CollisionEntity;
        use crate::protocol::Input;

        let mut world = World::new(25.0, Arc::new(Catalog::load().unwrap()));
        let mut station = Station::new(
            1,
            "meridian-6",
            Default::default(),
            None,
            &world.catalog,
            || world.ids.object(),
        )
        .unwrap();
        station.docking_bays = vec![0.0];
        let bay = station.bay_back;
        world.add_entity(EntityKind::Station(Box::new(station)), false);
        let id = world
            .spawn_player_ship(1, "mustang", Default::default())
            .unwrap();
        let EntityKind::Ship(ship) = &mut world.entity_mut(id).unwrap().model else {
            unreachable!()
        };
        ship.craft.docked_to = Some(1);
        world.request_launch(id);
        let EntityKind::Ship(ship) = &mut world.entity_mut(id).unwrap().model else {
            unreachable!()
        };
        assert!(ship.craft.launching > 0.0);
        assert!(ship.craft.tracked_collision_source().is_none());
        ship.with_colliders(|parts| assert!(parts.is_empty()));

        // The Mustang nose is 20 units forward, inside its 40-unit radius.
        let steering = Input {
            turn: -1.0,
            ..Input::default()
        };
        ship.craft.object.position.x = bay - 21.0;
        ship.control(steering, &mut Vec::new());
        assert_eq!(ship.forward, 1.0);
        assert_eq!(ship.turn, 0.0);
        ship.with_colliders(|parts| assert!(parts.is_empty()));
        ship.craft.object.position.x = bay - 20.0;
        ship.control(steering, &mut Vec::new());
        assert_eq!(ship.turn, steering.turn);
        assert!(ship.craft.tracked_collision_source().is_some());
        ship.with_colliders(|parts| assert!(!parts.is_empty()));
    }

    #[test]
    fn independent_stations_keep_fifo_order_and_skip_canceled_requests() {
        let mut world = World::new(25.0, Arc::new(Catalog::load().unwrap()));
        let interval = launch_interval(&world.catalog.simulation);
        for station in [1, 2] {
            let station = Station::new(
                station,
                "corral-5",
                Default::default(),
                None,
                &world.catalog,
                || world.ids.object(),
            )
            .unwrap();
            world.add_entity(EntityKind::Station(Box::new(station)), false);
        }
        let mut dock = |player, station| {
            let id = world
                .spawn_player_ship(player, "mustang", Default::default())
                .unwrap();
            let EntityKind::Ship(ship) = &mut world.entity_mut(id).unwrap().model else {
                unreachable!()
            };
            ship.craft.docked_to = Some(station);
            id
        };
        let first = dock(1, 1);
        let second = dock(2, 1);
        let third = dock(3, 1);
        let leaving = dock(4, 1);
        let switching = dock(5, 1);
        let other = dock(6, 2);
        for id in [first, leaving, switching, third, third, second, other] {
            world.request_launch(id);
        }
        assert_eq!(world.launch_station(first), None);
        assert_eq!(world.launch_station(other), None);
        assert_eq!(
            world.launches[&1].waiting,
            [leaving, switching, third, second]
        );
        world.remove_player(4);
        world.remove_entity(switching);
        world.tick = interval - 1;
        world.advance_launches();
        assert!(world.launch_queued(third));
        world.tick += 1;
        world.advance_launches();
        assert_eq!(world.launch_station(leaving), Some(1));
        assert_eq!(world.launch_station(third), None);
        assert!(world.launch_queued(second));
        world.tick += interval;
        world.advance_launches();
        assert_eq!(world.launch_station(second), None);
        world.tick += interval;
        world.advance_launches();
        assert!(world.launches.is_empty());
    }
}
