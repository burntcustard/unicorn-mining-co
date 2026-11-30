//! Reusable NPC flight, sensing, route planning, and contact forecasting.

pub(crate) mod approach_pickup;
pub(crate) mod combat_flight;
pub(crate) mod docking;
pub(crate) mod flight_recovery;
pub(crate) mod forecast_contact;
pub(crate) mod forecast_motion;
pub(crate) mod perception;
pub(crate) mod pilot;
pub(crate) mod route_pickup;
pub(crate) mod route_waypoint;
pub(crate) mod search_pattern;
pub(crate) mod ship_status;
pub(crate) mod steering;
pub(crate) mod work_environment;

#[cfg(test)]
mod approach_pickup_tests;

#[cfg(test)]
mod combat_flight_tests;

#[cfg(test)]
mod docking_tests;

#[cfg(test)]
mod flight_recovery_tests;

#[cfg(test)]
mod forecast_contact_tests;

#[cfg(test)]
mod forecast_motion_tests;

#[cfg(test)]
mod route_waypoint_tests;
