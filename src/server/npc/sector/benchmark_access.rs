//! Expose benchmark observations and controlled launches.

use std::sync::Arc;

use crate::npc::roles::collector::Controller;
use crate::npc::roles::collector::{PickupItem, StationDispatch};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::sector::{NpcWorld, SectorNpcs};
use crate::utilities::vector::Vector;
#[cfg(feature = "test-fixtures")]
use crate::{
    npc::sector::flight_context::AttackContextOptions,
    npc::shared::{
        combat_flight::{AttackOptions, attack_weapon},
        docking::DockingGuide,
        pilot::{Movement, Pilot},
    },
    objects::ship::Ship,
    protocol::{Input, StationDescription},
    simulation::{running_world::RunningWorld, streaming::StreamingRegions, world::Entity},
};

#[cfg(feature = "benchmark-fixtures")]
use crate::npc::roles::miner;
#[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
use crate::npc::roles::pirate;

impl SectorNpcs {
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn use_fast_docking(&mut self) {
        self.access.careful_docking = false;
    }

    #[cfg(feature = "test-fixtures")]
    pub(crate) fn benchmark_attack(
        &mut self,
        running: &RunningWorld,
        ship: &Ship,
        target_id: i64,
        pilot: &mut Pilot,
    ) -> Input {
        let catalog = &running.world.catalog;
        let context = self.access.attack_context(
            running,
            AttackContextOptions {
                ship_id: ship.craft.object.id,
                target_id,
                pass_distance: 0.0,
            },
        );
        let target = context.target.unwrap();
        let offset = target.position - context.ship.position;
        let in_range = offset.length() < catalog.module_specs["laser"].reach;
        let closing = offset.dot(context.ship.velocity - target.velocity) > 0.0;
        let (thrust, turn, fire) = pilot.attack(
            context,
            target,
            AttackOptions {
                pass_distance: 0.0,
                aim_tolerance: catalog.pirate_spec.aim_tolerance,
                weapon: attack_weapon(ship),
                aim_prediction_time: 0.0,
                can_fire: in_range,
            },
        );
        Input {
            // Coast while closing in laser range so the hunter can keep
            // turning its fixed beams onto the pirate without rushing past.
            thrust: if in_range && closing { 0.0 } else { thrust },
            turn,
            // Let the turret track while the fixed lasers turn toward the target.
            fire: fire || (in_range && ship.stored_power > ship.power_rates().capacity * 0.5),
            target_id: Some(target_id),
            laser_active: true,
            ..Default::default()
        }
    }

    /// Compute controls for a player without inserting an NPC or submitting any inputs.
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn benchmark_steer(
        &mut self,
        running: &mut RunningWorld,
        regions: &mut StreamingRegions<Entity>,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        dock: Option<(&mut DockingGuide, i64)>,
    ) -> Input {
        let world = NpcWorld {
            running,
            regions,
            players: &mut [],
            next_observer_id: &mut 0,
            inputs: &mut Default::default(),
        };
        let mut access = WorldAccess::new(world, &mut self.access);
        let approach;
        let movement = if let Some((guide, station)) = dock {
            let home = StationDescription {
                position: movement.position,
                ..Default::default()
            };
            approach = access.return_movement(id, &home, station, guide);
            &approach
        } else {
            movement
        };
        access.flight_input(id, pilot, movement, None, movement.collect)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn benchmark_roster(
        &self,
    ) -> (
        &[StationDispatch],
        &[Controller],
        impl Iterator<Item = i64> + '_,
    ) {
        (
            self.collector_dispatch.stations(),
            &self.collectors,
            self.pirates.ship_ids(),
        )
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn prepare_benchmark_dispatch(&mut self, station: StationDispatch) {
        self.collector_dispatch.restore(vec![station]);
    }

    pub(crate) fn benchmark_miners(&self) -> impl Iterator<Item = i64> + '_ {
        self.miners.iter().map(|miner| miner.ship_id)
    }

    pub(crate) fn set_benchmark_miner_positions(&mut self, positions: Vec<Vector>) {
        self.access.benchmark_miner_positions = positions;
    }

    pub(crate) fn benchmark_miner_positions(&self) -> &[Vector] {
        &self.access.benchmark_miner_positions
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn benchmark_miner(&self, home_id: i64) -> Option<&miner::Controller> {
        self.miners
            .iter()
            .find(|miner| miner.state.home_id == home_id)
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn benchmark_mining_encounter(&self, miner: i64) -> Option<(i64, &pirate::State)> {
        self.pirates.benchmark_encounter(miner)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn benchmark_collectors(&self, home: i64) -> impl Iterator<Item = i64> + '_ {
        self.collectors
            .iter()
            .filter(move |controller| controller.state.home_id == home)
            .map(|controller| controller.ship_id)
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) fn launch_benchmark_collector(
        &mut self,
        world: NpcWorld<'_>,
        definition: &str,
        station: &StationDispatch,
        items: Vec<PickupItem>,
    ) {
        let mut access = WorldAccess::new(world, &mut self.access);
        access.collectors = Some(&mut self.collectors);
        let catalog = Arc::clone(&access.live().catalog);
        access.launch_collector(
            &catalog,
            definition,
            Some(format!("Collection {definition}")),
            &station.home,
            station.home_id,
            items,
        );
    }
}
