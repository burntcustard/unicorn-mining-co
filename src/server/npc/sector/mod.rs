//! Connect sector NPCs to live entities, regional streaming, and held controls.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::protocol::InputFrame;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::world::Entity;
use crate::specs::Catalog;
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;

use crate::npc::roles::collector::CollectorDispatch;
use crate::npc::roles::collector::Controller;
use crate::npc::roles::marauder::{self};
pub(crate) use crate::npc::roles::pirate::Bounty;
use crate::npc::roles::pirate::{self};

use crate::npc::roles::miner;
use crate::npc::sector::world_access::{WorldAccess, WorldAccessState};
pub(crate) mod convoy;
mod events;
pub(crate) mod flight_context;
mod miner_sight;
mod persistence;
pub(in crate::npc) mod role_adapters;
mod work_access;
pub(in crate::npc) mod world_access;

#[cfg(feature = "benchmark-fixtures")]
mod benchmark_access;

#[cfg(test)]
mod persistence_tests;

#[derive(Default)]
pub struct NpcPlayer {
    pub account: String,
    pub display_name: String,
    pub observer_id: i64,
    pub ship_id: i64,
    pub ship_dead: bool,
    pub connected: bool,
    pub encounter_after: u64,
    pub in_sector: bool,
    pub bounty: Option<Bounty>,
    pub mission_raid: Option<Vector>,
}

pub struct NpcMessage {
    pub recipient: Option<String>,
    pub sender: String,
    pub role: &'static str,
    pub text: String,
    pub cargo_demand: Option<i64>,
}

pub struct NpcWorld<'a> {
    pub running: &'a mut RunningWorld,
    pub regions: &'a mut StreamingRegions<Entity>,
    pub players: &'a mut [NpcPlayer],
    pub next_observer_id: &'a mut i64,
    pub inputs: &'a mut HashMap<i64, InputFrame>,
}

pub struct SectorNpcs {
    convoys: Vec<convoy::Convoy>,
    pub(in crate::npc) pirates: pirate::Manager,
    pub(in crate::npc) collector_dispatch: CollectorDispatch,
    pub(in crate::npc) collectors: Vec<Controller>,
    pub(in crate::npc) miners: Vec<miner::Controller>,
    pub(in crate::npc) miner_dispatch_at: u64,
    miner_launches: BTreeMap<i64, u64>,
    pub(in crate::npc) marauders: marauder::Manager,
    pub(in crate::npc) access: WorldAccessState,
}

impl SectorNpcs {
    pub fn pirate_dispatch_due(&self, tick: u64) -> bool {
        tick >= self.pirates.dispatch_at
    }

    pub fn references_player(&self, account: &str, observer: i64) -> bool {
        self.pirates.references_player(account, observer)
    }

    pub fn new(tick: u64, catalog: &Catalog) -> Self {
        Self {
            convoys: Vec::new(),
            pirates: pirate::Manager::default(),
            collector_dispatch: CollectorDispatch::default(),
            collectors: Vec::new(),
            miners: Vec::new(),
            miner_dispatch_at: 0,
            miner_launches: BTreeMap::new(),
            marauders: marauder::Manager::new(tick, catalog),
            access: WorldAccessState {
                obstacles: HashMap::new(),
                obstacle_geometry: Default::default(),
                destroyed_pirates: HashMap::new(),
                other_npcs: Vec::new(),
                positions: Vec::new(),
                miner_sight: Default::default(),
                benchmark: false,
                careful_docking: true,
                launch_miners: catalog.miner_spec.enabled,
                shared_planning: false,
                messages: Vec::new(),
                sold_dispatches: Vec::new(),
                dialog_random: SeededRandom::new(f64::from(uuid::Uuid::new_v4().as_u128() as u32)),
                #[cfg(feature = "benchmark-fixtures")]
                benchmark_miner_positions: Vec::new(),
            },
        }
    }

    #[cfg(any(test, feature = "benchmark-fixtures"))]
    pub(crate) fn set_benchmark_miners(&mut self, enabled: bool) {
        self.access.benchmark = true;
        self.access.careful_docking = false;
        self.access.launch_miners = enabled;
    }

    /// Return pilots intercepted this tick so their contracts can record the encounter.
    pub fn dispatch(&mut self, world: NpcWorld<'_>) -> Vec<i64> {
        let catalog = Arc::clone(&world.running.world.catalog);
        let mut access = WorldAccess::new(world, &mut self.access);
        access.miners =
            (access.state.launch_miners || !self.miners.is_empty()).then_some(&mut self.miners);
        let intercepted = self.pirates.dispatch(&catalog, &mut access);
        let miners = access.miners.take();
        access.collectors = Some(&mut self.collectors);
        self.collector_dispatch
            .update(access.tick(), &catalog, &mut access);
        access.collectors = None;
        self.marauders.dispatch(&mut access, &catalog);
        if let Some(miners) = miners {
            access.pirates = Some(&self.pirates);
            miner::dispatch::dispatch(
                &mut access,
                &catalog,
                miners,
                &mut self.miner_dispatch_at,
                &mut self.miner_launches,
            );
        }
        intercepted
    }

    pub fn update(&mut self, world: NpcWorld<'_>) {
        let catalog = Arc::clone(&world.running.world.catalog);
        let now = world.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut access = WorldAccess::new(world, &mut self.access);
        access.miners = (!self.miners.is_empty()).then_some(&mut self.miners);
        // A queued ship is still docked. Its controller must not treat that
        // as a completed trip or start servicing it again.
        self.convoys.retain_mut(|group| {
            access.live().launch_queued(group.ship_id) || group.update(&mut access)
        });
        self.pirates.update(&catalog, &mut access);
        let mut miners = access.miners.take();
        if let Some(miners) = &mut miners {
            access
                .state
                .miner_sight
                .prepare(&access.world.running.world, miners.len());
            access.pirates = Some(&self.pirates);
            // Drill approaches and pickups both run collision forecasts.
            // Read the previous jobs before updating any pilot.
            access.state.shared_planning = miners
                .iter()
                .filter(|miner| {
                    matches!(
                        miner.state.activity,
                        miner::Activity::Mining
                            | miner::Activity::Collecting
                            | miner::Activity::Clearing
                    )
                })
                .nth(1)
                .is_some();
            miners.retain_mut(|controller| {
                access.live().launch_queued(controller.ship_id)
                    || controller.update(now, &catalog, &mut access)
            });
        }
        self.collectors.retain_mut(|controller| {
            access.live().launch_queued(controller.ship_id)
                || controller.update(now, &catalog, &mut access)
        });
        access.state.other_npcs.clear();
        access.state.other_npcs.extend(self.pirates.ship_ids());
        access
            .state
            .other_npcs
            .extend(miners.into_iter().flatten().map(|miner| miner.ship_id));
        access
            .state
            .other_npcs
            .extend(self.collectors.iter().map(|collector| collector.ship_id));
        self.marauders.update(&mut access, &catalog);
    }
}
