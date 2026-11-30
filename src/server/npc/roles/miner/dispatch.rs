//! Choose stations and prospects for new mining sorties.

use std::sync::Arc;

use crate::npc::roles::miner::{Activity, Controller, MinerEnvironment, State, StationService};
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::Pilot;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::objects::ship::{Ship, ShipLoadout};
use crate::protocol::Input;
use crate::protocol::StationDescription;
use crate::specs::{Catalog, Miner};
use crate::utilities::tick_timer::{TickTimerOptions, tick_due};
use crate::utilities::vector::Vector;

use super::ore_selection::TargetAttempt;

pub(in crate::npc) trait DispatchEnvironment: WorkEnvironment {
    fn tick(&self) -> u64;
    fn mining_observers(&self) -> impl Iterator<Item = Vector>;
    fn mining_stations(&mut self, origin: Vector) -> Vec<(i64, Arc<StationDescription>)>;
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
) {
    let rules = &catalog.miner_spec;
    let timer = TickTimerOptions {
        tick: world.tick(),
        step: catalog.simulation.simulation_step,
        interval: rules.launch_interval,
        interval_max: 0.0,
    };
    if !tick_due(check_at, timer, || unreachable!()) {
        return;
    }
    let observers: Vec<_> = world.mining_observers().collect();
    // A miner only keeps a sector streaming while a player is in its area.
    // A disabled ship can be retired once it disappears from player view.
    miners.retain(|miner| {
        let nearby = world.ship(miner.ship_id).is_some_and(|ship| {
            let position = ship.craft.object.position;
            // Let the controller settle a completed delivery even if the player just left.
            (ship.craft.docked_to == Some(miner.state.home_id)
                && miner.state.activity != Activity::Docked)
                || observers.iter().any(|observer| {
                    position.distance_squared(*observer) <= SIGHT_RANGE.powi(2)
                        || (!matches!(miner.state.activity, Activity::Stranded | Activity::Docked)
                            && miner.state.home.position.distance_squared(*observer)
                                <= rules.operating_radius.powi(2))
                })
        });
        if !nearby {
            world.remove(miner.ship_id, miner.observer_id);
        }
        nearby
    });
    for position in observers {
        for (home_id, home) in world.mining_stations(position) {
            if miners.iter().any(|miner| miner.state.home_id == home_id) {
                continue;
            }
            if let Some(controller) = launch_miner(world, &home, home_id, rules) {
                miners.push(controller);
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
        starting_ship: world.ship(ship).map(ShipLoadout::capture),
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
            self.state.launch_after = now + rules.launch_interval;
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
            self.state.launch_after = now + rules.launch_interval;
            if let Some(prospect) =
                environment.departure_prospect(&self.state.home, self.state.home_id, rules)
            {
                self.state.prospect = Some(prospect);
                self.state.departure_batch = None;
                self.released_site = None;
                self.ore_viewpoint = (None, 0.0);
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
