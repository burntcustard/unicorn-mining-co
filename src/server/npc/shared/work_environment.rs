//! Services shared by pilots that collect and sell items.

use crate::npc::shared::approach_pickup::PickupRequirement;
use crate::npc::shared::docking::return_waypoints;
use crate::npc::shared::docking::{DockingGuide, DockingStation};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::objects::ship::Ship;
use crate::protocol::{Input, StationDescription};
use crate::simulation::game_object::GameObject;
use crate::utilities::vector::Vector;

pub trait WorkEnvironment {
    fn ship(&self, id: i64) -> Option<&Ship>;
    fn careful_docking(&self) -> bool;
    /// Resolve an item in the live or sleeping world.
    fn item(&self, id: i64) -> Option<&GameObject>;
    fn live_items(&self) -> impl Iterator<Item = &GameObject>;
    fn return_station(&self, home: Vector) -> Option<DockingStation<'_>>;
    fn pickup_approach(
        &self,
        ship: ShipMotion,
        home: Vector,
        mut movement: Movement,
        mut next_positions: Vec<Vector>,
    ) -> Movement {
        if next_positions.is_empty() {
            let elapsed = (ship.position.distance(movement.position) + ship.model_radius)
                / ship.maximum_speed.max(1.0);
            next_positions = return_waypoints(
                ship,
                home,
                self.return_station(home),
                elapsed,
                Some(movement.position),
            );
        }
        movement.next_positions = next_positions;
        movement
    }
    fn return_movement(
        &mut self,
        ship: i64,
        home: &StationDescription,
        home_id: i64,
        docking: &mut DockingGuide,
    ) -> Movement;
    /// Use the native pilot and its prepared contact forecast for this decision.
    fn steer(
        &mut self,
        ship: i64,
        pilot: &mut Pilot,
        movement: Movement,
        operating_area: Option<(Vector, f64)>,
    ) -> Input;
    fn collect(
        &mut self,
        ship: i64,
        pilot: &mut Pilot,
        movement: Movement,
        operating_area: Option<(Vector, f64)>,
    ) -> Input;

    fn verified_pickup(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        requirement: PickupRequirement,
    ) -> Option<(Input, f64)>;
    fn set_input(&mut self, observer: i64, input: Input);
    fn sell_cargo(&mut self, ship: i64, credits: &mut f64);
    fn remove(&mut self, ship: i64, observer: i64);
}
