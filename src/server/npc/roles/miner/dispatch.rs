//! Choose stations and prospects for new mining sorties.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::npc::roles::miner::{Activity, Controller, MinerEnvironment, State, StationService};
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::Pilot;
use crate::npc::shared::ship_status::intact_modules;
use crate::objects::ship::{Ship, ShipLoadout};
use crate::protocol::Input;
use crate::protocol::StationDescription;
use crate::specs::{Catalog, Miner};
use crate::utilities::tick_timer::{TickTimerOptions, next_tick, tick_due};
use crate::utilities::vector::Vector;

use super::ore_selection::TargetAttempt;

pub(in crate::npc) trait DispatchEnvironment: MinerEnvironment {
    fn tick(&self) -> u64;
    fn sample(&mut self) -> f64;
    fn mining_observers(&self) -> impl Iterator<Item = Vector>;
    fn mining_stations(
        &mut self,
        origin: Vector,
        radius: f64,
    ) -> Vec<(i64, Arc<StationDescription>)>;
    fn home_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector>;
    fn launch_miner(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<(i64, i64)>;
}

pub(in crate::npc) fn dispatch(
    world: &mut impl DispatchEnvironment,
    catalog: &Catalog,
    miners: &mut Vec<Controller>,
    check_at: &mut u64,
    launches: &mut BTreeMap<i64, u64>,
) {
    let rules = &catalog.miner_spec;
    let timer = TickTimerOptions {
        tick: world.tick(),
        step: catalog.simulation.simulation_step,
        interval: rules.check_interval,
        interval_max: 0.0,
    };
    if !tick_due(check_at, timer, || unreachable!()) {
        return;
    }
    let observers: Vec<_> = world.mining_observers().collect();
    let nearby = |point: Vector, radius: f64| {
        observers
            .iter()
            .any(|p| point.distance_squared(*p) <= radius.powi(2))
    };
    miners.retain_mut(|miner| {
        if matches!(miner.state.activity, Activity::Stranded | Activity::Docked) {
            // A stranded ship can only be retired out of sight.
            if !world
                .ship(miner.ship_id)
                .is_some_and(|ship| nearby(ship.craft.object.position, SIGHT_RANGE))
            {
                world.remove(miner.ship_id, miner.observer_id);
                return false;
            }
        } else if miner.state.activity != Activity::Returning
            && !nearby(miner.state.home.position, rules.operating_radius)
        {
            miner.state.activity = Activity::Returning;
            miner.demand_pickup = None;
            miner.pocket_escape = None;
            miner.think_after = 0.0;
        }
        true
    });

    // Benchmarks keep their fixed homes and immediate, repeated departures.
    let repeat = world.repeat_trips();
    let radius = if repeat {
        SIGHT_RANGE
    } else {
        rules.operating_radius
    };
    let next = TickTimerOptions {
        interval: rules.launch_interval_min,
        interval_max: rules.launch_interval_max,
        ..timer
    };
    let first = TickTimerOptions {
        interval: 0.0,
        interval_max: (next.interval + next.interval_max) / 2.0,
        ..timer
    };
    for position in observers {
        for (home_id, home) in world.mining_stations(position, radius) {
            if miners.iter().any(|miner| miner.state.home_id == home_id) {
                continue;
            }
            if !repeat {
                let due = launches
                    .entry(home_id)
                    .or_insert_with(|| next_tick(first, || world.sample()));
                if timer.tick < *due {
                    continue;
                }
            }
            if let Some(controller) = launch_miner(world, &home, home_id, rules) {
                miners.push(controller);
                if !repeat {
                    launches.insert(home_id, next_tick(next, || world.sample()));
                }
            }
        }
    }
}

fn launch_miner(
    world: &mut impl DispatchEnvironment,
    home: &StationDescription,
    home_id: i64,
    rules: &Miner,
) -> Option<Controller> {
    let prospect = world.home_prospect(home, home_id, rules)?;
    let (ship, observer) = world.launch_miner(home, home_id, rules)?;
    let state = State {
        home: home.clone(),
        home_id,
        prospect: Some(prospect),
        starting_ship: if world.repeat_trips() {
            world.ship(ship).map(ShipLoadout::capture)
        } else {
            None
        },
        ..State::default()
    };
    Some(Controller::restore(ship, observer, state))
}

pub(in crate::npc) fn ready_to_mine(ship: &Ship) -> bool {
    let mut drill = false;
    let mut hatch = false;
    let mut power = false;
    let mut engine = false;
    for module in intact_modules(ship) {
        drill |= module.spec.behavior == "hornDrill";
        hatch |= module.spec.behavior == "cargoHatch";
        power |= module.spec.power_generated > 0.0;
        engine |= module.spec.forward_thrust > 0.0;
    }
    drill && hatch && power && engine && !ship.low_fuel()
}

impl Controller {
    pub(super) fn at_home(
        &mut self,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl MinerEnvironment,
    ) -> bool {
        let rules = &catalog.miner_spec;
        if self.state.activity != Activity::Docked {
            environment.sell_cargo(self.ship_id, &mut self.state.credits);
            #[cfg(feature = "benchmark-fixtures")]
            self.reset_flight_telemetry();
            self.state.service_due = true;
            self.state.activity = Activity::Docked;
            self.state.asteroid_source = None;
            self.state.launch_after = now + rules.check_interval;
            self.state.target_id = None;
            self.input = Input::default();
            environment.set_miner_state(self.ship_id, Activity::Docked);
        }
        if self.state.service_due {
            let Some(service) = environment.service_miner(
                self.ship_id,
                &mut self.state.credits,
                self.state.starting_ship.as_ref(),
            ) else {
                environment.set_input(self.observer_id, Input::default());
                return true;
            };
            match service {
                StationService::Maintained { fuel, repair } => {
                    self.state.fuel_cost += fuel;
                    self.state.repair_cost += repair;
                    self.state.repair_count += u64::from(repair > 0.0);
                }
                StationService::Replaced(id) => self.ship_id = id,
            }
            self.state.services += 1;
            self.state.service_due = false;
        }
        if now >= self.state.launch_after && environment.can_keep_mining(self.ship_id) {
            self.state.launch_after = now + rules.check_interval;
            if let Some(prospect) =
                environment.departure_prospect(&self.state.home, self.state.home_id, rules)
            {
                self.state.prospect = Some(prospect);
                self.state.departure_batch = None;
                self.released_site = None;
                if let Some(ship) = environment.ship(self.ship_id) {
                    let released = self.released_ore_site(environment, ship, catalog, now);
                    self.released_site = released.map(|(id, _)| id);
                    if let Some((source, position, rate)) =
                        self.best_surveyed_batch(environment, ship, catalog)
                        && released.is_none_or(|(_, recovery_rate)| rate > recovery_rate * 1.15)
                    {
                        self.released_site = None;
                        self.state.departure_batch = released.map(|_| source);
                        self.state.asteroid_source = Some(source);
                        self.state.prospect = Some(position);
                    }
                }
                self.state.cargo_demanded = false;
                self.state.cargo_demand_from = None;
                self.state.activity = Activity::Mining;
                // A trip planned around loose ore already uses the full
                // collection pilot when it reaches that patch.
                self.outbound_destination = if self.released_site.is_none() {
                    self.state.prospect
                } else {
                    None
                };
                self.pilot = Pilot::miner();
                self.docking = DockingGuide::miner();
                self.return_progress = None;
                self.return_flank = None;
                self.return_bypass = None;
                self.attempt = TargetAttempt::default();
                self.seam_clearance_attempt = TargetAttempt::default();
                self.think_after = now;
                self.input = Input {
                    launch: true,
                    thrust: 1.0,
                    ..Input::default()
                };
                environment.set_miner_state(self.ship_id, Activity::Mining);
            } else if environment.pirate_near(self.state.home.position, rules.threat_radius) {
                // The ship has finished servicing. Recheck the departure
                // soon after the threat clears without servicing it again.
                self.state.launch_after = now + catalog.npc_movement.decision_interval * 3.0;
            }
        }
        environment.set_input(self.observer_id, self.input);
        true
    }
}
