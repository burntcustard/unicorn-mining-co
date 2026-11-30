//! Pirate encounters, pursuit, and cargo demands.

mod controller;
mod encounters;
mod target_selection;

pub use controller::*;
pub use encounters::Manager;

#[cfg(test)]
mod encounter_tests;

#[cfg(test)]
mod sector_encounter_tests;
