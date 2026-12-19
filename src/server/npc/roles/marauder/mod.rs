//! Sector-local marauder dispatch, pursuit, and combat.

mod controller;
mod dispatch;
mod target_selection;

pub use controller::*;
pub use dispatch::*;

#[cfg(test)]
mod target_selection_tests;
