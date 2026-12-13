//! Expose benchmark observations and controlled launches.

use std::sync::Arc;

use crate::npc::roles::collector::Controller;
use crate::npc::roles::collector::{PickupItem, StationDispatch};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::sector::{NpcWorld, SectorNpcs};
use crate::utilities::vector::Vector;

#[cfg(feature = "benchmark-fixtures")]
use crate::npc::roles::miner;
#[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
use crate::npc::roles::pirate;

impl SectorNpcs {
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
