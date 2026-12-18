//! Live entity queries and pickup controls used by miners and collectors.

use crate::npc::roles::miner::MinerEnvironment;
use crate::npc::sector::flight_context::{pickup_in_range, verify_pickup};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::approach_pickup::{PickupRequirement, pickup_forecast};
use crate::npc::shared::docking::{DockingGuide, DockingStation, docking_station};
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::ship_status::as_station;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::objects::ship::Ship;
use crate::protocol::{Input, StationDescription};
use crate::simulation::game_object::GameObject;
use crate::utilities::vector::Vector;

impl WorkEnvironment for WorldAccess<'_, '_> {
    fn ship(&self, id: i64) -> Option<&Ship> {
        self.live_ship(id)
    }

    fn careful_docking(&self) -> bool {
        self.state.careful_docking
    }

    fn item(&self, id: i64) -> Option<&GameObject> {
        let object = self.entity(id)?.model.object();
        object.item.then_some(object)
    }

    fn live_items(&self) -> impl Iterator<Item = &GameObject> {
        self.live()
            .entities()
            .map(|entity| entity.model.object())
            .filter(|object| object.item)
    }

    fn return_station(&self, home: Vector) -> Option<DockingStation<'_>> {
        self.live()
            .entities()
            .filter_map(as_station)
            .find(|station| {
                !station.craft.object.dead
                    && !station.docking_bays.is_empty()
                    && station.craft.object.position.distance_squared(home) < 1.0
            })
            .map(docking_station)
    }

    fn return_movement(
        &mut self,
        id: i64,
        home: &StationDescription,
        home_id: i64,
        docking: &mut DockingGuide,
    ) -> Movement {
        self.return_movement(id, home, home_id, docking)
    }

    fn steer(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: Movement,
        operating_area: Option<(Vector, f64)>,
    ) -> Input {
        self.flight_input(id, pilot, &movement, operating_area, false)
    }

    fn collect(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: Movement,
        operating_area: Option<(Vector, f64)>,
    ) -> Input {
        let inside_area = operating_area.is_none_or(|(origin, radius)| {
            origin.distance_squared(movement.position) <= radius * radius
        });
        self.flight_input(id, pilot, &movement, operating_area, inside_area)
    }

    fn verified_pickup(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        requirement: PickupRequirement,
    ) -> Option<(Input, f64)> {
        let running = &*self.world.running;
        if !pickup_in_range(running, id, movement) {
            return None;
        }
        let shared = matches!(requirement, PickupRequirement::Any)
            && pilot.careful()
            && self.share_planning(id);
        let context = self.state.flight_context(running, id, movement);
        let target = running.world.entity(movement.ignore_id)?.model.object();
        if !pilot.pickup_due(context, target, shared) {
            return None;
        }
        let forecast = pickup_forecast(running, context.ship, id, movement.ignore_id, true)?;
        let pickup = verify_pickup(pilot, context, &forecast, requirement);
        if shared && pickup.is_none() {
            pilot.defer_pickup(context, target.id);
        }
        pickup
    }

    fn set_input(&mut self, observer: i64, input: Input) {
        self.set_input(observer, input);
    }

    fn sell_cargo(&mut self, id: i64, credits: &mut f64) {
        self.sell_cargo(id, credits, None);
    }
    fn remove(&mut self, id: i64, observer: i64) {
        self.remove(id, observer);
    }
}
