//! Mining sorties, ore surveys, clearing rock, and returning to a station.

pub(in crate::npc) mod clearance;
mod controller;
pub(in crate::npc) mod dispatch;
pub(in crate::npc) mod drilling;
mod fragment_work;
mod ore_selection;
pub(in crate::npc) mod retreat;
mod seam_route;
mod survey;

pub use controller::*;
pub use drilling::DrillApproach;

#[cfg(test)]
mod clearance_tests;

#[cfg(test)]
mod mission_tests;

#[cfg(test)]
mod retreat_tests;

#[cfg(test)]
mod survey_tests;
