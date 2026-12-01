//! Station mining sorties using the stock drill, cargo hatches, and docking pilot.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::npc::shared::approach_pickup::PickupRequirement;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::forecast_contact::HeldControls;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::ship_status::ShipStatus;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::objects::ship::{Ship, ShipLoadout};
use crate::protocol::{Input, SimulationEvent, StationDescription};
use crate::simulation::asteroid::Asteroid;
use crate::simulation::geometry::rotate_point;
use crate::simulation::region_generation::{expected_asteroid_items, mixed_ore_fraction};
use crate::specs::{Catalog, Miner};
use crate::utilities::vector::Vector;

use super::clearance::{PickupApproach, blocking_face, drill_face};
use super::drilling::{DrillApproach, MAX_CUT_APPROACH_SPEED, OreApproach, cut_feed_candidate};
use super::ore_selection::{TargetAttempt, TargetRetry};
use super::retreat::{DemandPickup, ReturnBypass};
use super::survey::{ReleasedOre, ScanApproach, SurveyMemory};
use super::{clearance, fragment_work, ore_selection as targets};

pub(crate) const DEMAND_PICKUP_GRACE: f64 = 2.0;
pub(crate) const SEARCH_LIGHT_IDLE_GRACE: f64 = 1.5;
const RECENT_TRIANGLE_SPLITS: usize = 32;
pub(in crate::npc) const POCKET_ESCAPE_SECONDS: f64 = 2.2;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Activity {
    #[default]
    Mining,
    Scanning,
    Collecting,
    Clearing,
    Returning,
    Docked,
    Stranded,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scanning => "Scanning",
            Self::Mining => "Mining",
            Self::Collecting => "Collecting",
            Self::Clearing => "Clearing",
            Self::Returning => "Returning",
            Self::Docked => "Docked",
            Self::Stranded => "Stranded",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PickupExitCut {
    pub(super) item: i64,
    pub(super) rock: i64,
    pub(super) face: Vector,
    pub(super) until: f64,
    pub(super) approach: Option<(f64, DrillApproach)>,
}

#[derive(Clone, Copy)]
pub(super) struct PickupSplit {
    pub(super) item: i64,
    pub(super) triangles: [i64; 2],
    pub(super) until: f64,
}

#[derive(Clone, Copy)]
pub(super) struct PocketEscape {
    pub(super) rock: i64,
    pub(super) pickup: Option<i64>,
    pub(super) started_at: f64,
    pub(super) controls: HeldControls,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct State {
    pub home: StationDescription,
    pub home_id: i64,
    pub credits: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) starting_ship: Option<ShipLoadout>,
    #[serde(default)]
    pub repair_cost: f64,
    #[serde(default)]
    pub fuel_cost: f64,
    #[serde(default)]
    pub services: u64,
    #[serde(default)]
    pub service_due: bool,
    pub activity: Activity,
    // Survey targets are rebuilt from live observations after a restart.
    #[serde(skip)]
    pub target_id: Option<i64>,
    #[serde(skip)]
    pub asteroid_source: Option<i64>,
    #[serde(skip)]
    pub(super) departure_batch: Option<i64>,
    #[serde(skip)]
    pub prospect: Option<Vector>,
    #[serde(default)]
    pub cargo_demanded: bool,
    #[serde(default)]
    pub(super) cargo_demand_from: Option<i64>,
    #[serde(default)]
    pub repair_count: u64,
    #[serde(default)]
    pub launch_after: f64,
    #[serde(default)]
    pub encounter_after: u64,
}

pub(crate) enum StationService {
    Maintained { fuel: f64, repair: f64 },
    Replaced(i64),
}

pub(crate) trait MinerEnvironment: WorkEnvironment {
    fn asteroids(&self) -> impl Iterator<Item = &Asteroid>;
    fn asteroid(&self, id: i64) -> Option<&Asteroid>;
    fn has_asteroid_source(&self, source: i64) -> bool;
    fn clear_view(&self, from: Vector, to: Vector, id: i64) -> bool;
    fn staging_hatches_would_deflect(
        &self,
        id: i64,
        ship: ShipMotion,
        item: i64,
        input: (f64, f64),
    ) -> bool;
    fn verified_cut(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        face: Vector,
        protected_item: Option<i64>,
    ) -> Option<Input> {
        self.verified_drill_approach(id, ship, obstruction, face, protected_item, None)
            .map(DrillApproach::input)
    }
    fn verified_drill_approach(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        face: Vector,
        protected_item: Option<i64>,
        remaining: Option<DrillApproach>,
    ) -> Option<DrillApproach>;
    fn verified_pocket_escape(
        &self,
        ship_id: i64,
        ship: ShipMotion,
        obstruction: i64,
        pickup: Option<Vector>,
        remaining: Option<(HeldControls, f64)>,
    ) -> Option<(HeldControls, Vector)>;
    fn pirate_near(&self, position: Vector, radius: f64) -> bool;
    fn approaching_shot(&self, ship: &Ship, checked: i64) -> Option<i64>;
    fn can_keep_mining(&self, id: i64) -> bool;
    fn departure_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector>;
    fn service_miner(
        &mut self,
        id: i64,
        credits: &mut f64,
        starting_ship: Option<&ShipLoadout>,
    ) -> Option<StationService>;
    fn set_miner_state(&mut self, id: i64, activity: Activity);
}

pub struct Controller {
    pub ship_id: i64,
    pub observer_id: i64,
    pub state: State,
    pub(super) survey: SurveyMemory,
    #[cfg(feature = "benchmark-fixtures")]
    pub decision: Option<(Vector, i64)>,
    #[cfg(feature = "benchmark-fixtures")]
    pub pickup_plan: Option<&'static str>,
    pub(super) pilot: Pilot,
    pub(super) docking: DockingGuide,
    pub(super) return_progress: Option<(f64, f64)>,
    pub(super) return_flank: Option<(Vector, Vector, f64)>,
    pub(super) return_bypass: Option<ReturnBypass>,
    pub(super) demand_pickup: Option<DemandPickup>,
    pub(super) attack_warning: Option<i64>,
    pub(super) checked_shot: i64,
    pub(super) released_site: Option<i64>,
    pub(super) interrupted_pickup_cut: Option<(i64, i64)>,
    pub(super) ore_viewpoint: (Option<Vector>, f64),
    pub(super) outbound_destination: Option<Vector>,
    pub(super) outbound_pickup: Option<(i64, f64)>,
    pub(super) passed_pickups: Vec<i64>,
    pub(super) loaded_site: Option<Vector>,
    pub(super) think_after: f64,
    pub(super) search_light_requested: bool,
    pub(super) search_light_unused_since: Option<f64>,
    pub(super) input: Input,
    pub(super) attempt: TargetAttempt,
    pub(super) seam_clearance_attempt: TargetAttempt,
    pub(super) ore_focus: Option<(i64, Vector)>,
    pub(super) ore_cut: Option<clearance::CutPlan>,
    pub(super) ore_approach: Option<OreApproach>,
    pub(super) fragment_work: Option<fragment_work::FragmentWork>,
    pub(super) cut_flank: Option<(i64, Vector, f64)>,
    pub(super) clearing_rock: Option<i64>,
    pub(super) clearing_pickup_velocity: Option<Vector>,
    pub(super) pickup_exit_cut: Option<PickupExitCut>,
    pub(super) pickup_split: Option<PickupSplit>,
    pub(super) triangle_splits: VecDeque<[i64; 2]>,
    pub(super) exit_cut: Option<(i64, Vector, f64)>,
    pub(super) pocket_escape: Option<PocketEscape>,
    pub(super) pocket_escape_after: f64,
    pub(super) pickup_approach: PickupApproach,
    pub(super) pickup_order: Vec<i64>,
    pub(super) pickup_order_uses_hatches: bool,
    pub(super) last_cargo: usize,
    pub(super) catch_coast_until: f64,
    pub(super) pickup_departure_until: f64,
    pub(super) scan_approach: ScanApproach,
    pub(super) explored: Vec<Vector>,
    pub(super) deferred: HashMap<i64, TargetRetry>,
}

impl Controller {
    pub fn restore(ship_id: i64, observer_id: i64, state: State) -> Self {
        Self {
            ship_id,
            observer_id,
            state,
            survey: SurveyMemory::default(),
            #[cfg(feature = "benchmark-fixtures")]
            decision: None,
            #[cfg(feature = "benchmark-fixtures")]
            pickup_plan: None,
            pilot: Pilot::miner(),
            docking: DockingGuide::miner(),
            return_progress: None,
            return_flank: None,
            return_bypass: None,
            demand_pickup: None,
            attack_warning: None,
            checked_shot: 0,
            released_site: None,
            interrupted_pickup_cut: None,
            ore_viewpoint: (None, 0.0),
            outbound_destination: None,
            outbound_pickup: None,
            passed_pickups: Vec::new(),
            loaded_site: None,
            think_after: 0.0,
            search_light_requested: false,
            search_light_unused_since: None,
            input: Input::default(),
            attempt: TargetAttempt::default(),
            seam_clearance_attempt: TargetAttempt::default(),
            ore_focus: None,
            ore_cut: None,
            ore_approach: None,
            fragment_work: None,
            cut_flank: None,
            clearing_rock: None,
            clearing_pickup_velocity: None,
            pickup_exit_cut: None,
            pickup_split: None,
            triangle_splits: VecDeque::new(),
            exit_cut: None,
            pocket_escape: None,
            pocket_escape_after: 0.0,
            pickup_approach: PickupApproach::default(),
            pickup_order: Vec::new(),
            pickup_order_uses_hatches: false,
            last_cargo: 0,
            catch_coast_until: 0.0,
            pickup_departure_until: 0.0,
            scan_approach: ScanApproach::default(),
            explored: Vec::new(),
            deferred: HashMap::new(),
        }
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn finishing_demand_pickup(&self) -> bool {
        self.demand_pickup.is_some()
            && self.input.cargo_hatch
            && self.state.activity == Activity::Collecting
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn mining_batch(&self, source: i64) -> bool {
        self.state.asteroid_source == Some(source)
            && self.outbound_destination.is_none()
            && matches!(self.state.activity, Activity::Mining | Activity::Clearing)
    }

    pub(in crate::npc) fn observe_mining_events(
        &mut self,
        now: f64,
        environment: &impl MinerEnvironment,
        events: &[SimulationEvent],
    ) {
        for event in events {
            match *event {
                SimulationEvent::DrillDamage {
                    target_id,
                    by,
                    damage,
                    ..
                } if by == self.observer_id && damage > 0.0 => {
                    self.survey.take_batch(target_id);
                    if self.clearing_pickup_velocity.is_some()
                        && self.clearing_rock == Some(target_id)
                    {
                        self.pickup_approach.record_progress(now);
                        if let Some(item) = self.state.target_id
                            && let Some(&triangles) = self
                                .triangle_splits
                                .iter()
                                .rev()
                                .find(|pair| pair.contains(&target_id))
                        {
                            self.pickup_split = Some(PickupSplit {
                                item,
                                triangles,
                                until: now + 3.5,
                            });
                        }
                        if let Some(cut) = self
                            .pickup_exit_cut
                            .as_mut()
                            .filter(|cut| cut.rock == target_id && cut.approach.is_none())
                        {
                            cut.until = now + 1.2;
                        }
                    }
                }
                SimulationEvent::AsteroidSplit {
                    by, ref child_ids, ..
                } if by == self.observer_id => {
                    if let Ok(triangles) = <[i64; 2]>::try_from(child_ids.as_slice())
                        && let Some(ship) = environment.ship(self.ship_id)
                        && triangles.into_iter().all(|id| {
                            environment.asteroid(id).is_some_and(|rock| {
                                clearance::intact_split_triangle(rock, ship.craft.object.radius)
                            })
                        })
                    {
                        // These pieces can still block a hatch after the rest
                        // of the ore is released and collection begins.
                        if self.triangle_splits.len() == RECENT_TRIANGLE_SPLITS {
                            self.triangle_splits.pop_front();
                        }
                        self.triangle_splits.push_back(triangles);
                        if self.clearing_pickup_velocity.is_some()
                            && let Some(item) = self.state.target_id
                        {
                            self.pickup_split = Some(PickupSplit {
                                item,
                                triangles,
                                until: now + 3.5,
                            });
                        }
                    }
                }
                SimulationEvent::AsteroidDestroyed { source_id, .. }
                    if self.survey.sources.contains_key(&source_id)
                        && !environment.has_asteroid_source(source_id) =>
                {
                    self.survey.sources.remove(&source_id);
                }
                SimulationEvent::ItemMined {
                    by,
                    item_id,
                    source_id,
                    ..
                } if by == self.observer_id => {
                    if let Some(item) = environment.item(item_id) {
                        self.survey.released.insert(
                            item_id,
                            ReleasedOre {
                                release_position: item.position,
                                last_seen: None,
                                last_rock: None,
                                source_anchor: None,
                                source: Some(source_id),
                            },
                        );
                    }
                    self.think_after = 0.0;
                }
                SimulationEvent::ItemCollected { item_id, by, .. } => {
                    self.survey.released.remove(&item_id);
                    if self.pickup_split.is_some_and(|split| split.item == item_id) {
                        self.pickup_split = None;
                    }
                    if let Some(pickup) = self.demand_pickup.as_mut()
                        && (by == self.observer_id || pickup.item == Some(item_id))
                    {
                        pickup.caught += u8::from(by == self.observer_id);
                        if pickup.caught >= 2 {
                            self.demand_pickup = None;
                        } else if pickup.item == Some(item_id) {
                            pickup.item = None;
                        }
                        self.think_after = 0.0;
                    }
                }
                _ => {}
            }
        }
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn flight_telemetry(&self) -> &Pilot {
        &self.pilot
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn observed_seam(&self, rock: &Asteroid) -> Option<Vector> {
        let (source, coordinate) = self.ore_focus?;
        (self.state.activity == Activity::Mining && rock.source_id == source).then(|| {
            rock.object.position
                + rotate_point(coordinate - rock.source_offset, rock.object.rotation)
        })
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn recorded_seams<'a>(
        &'a self,
        rock: &'a Asteroid,
        catalog: &'a Catalog,
    ) -> impl Iterator<Item = (Vector, &'a [i32])> + 'a {
        let geometry_ready = rock.exposed_contents() || rock.cached_segments().is_some();
        std::iter::once(rock)
            .filter(move |_| geometry_ready)
            .flat_map(|rock| self.known_seams(rock, catalog))
    }

    #[cfg(all(feature = "benchmark-fixtures", any(test, feature = "test-fixtures")))]
    pub(crate) fn recorded_work_plan(&self) -> serde_json::Value {
        serde_json::json!({
            "source": self.state.asteroid_source,
            "reservedBatch": self.state.departure_batch,
            "launchAfter": self.state.launch_after,
            "prospect": self.state.prospect,
            "releasedSite": self.released_site,
            "outboundDestination": self.outbound_destination,
            "outboundPickup": self.outbound_pickup.map(|(id, _)| id),
            "oreViewpoint": self.ore_viewpoint.0,
            "drillApproach": self.ore_approach.or_else(|| self.fragment_work.as_ref()?.approach()).map(|approach| serde_json::json!({
                "rock": approach.rock,
                "localFace": approach.local_face,
                "startsAt": approach.started_at,
                "horizon": approach.drill.horizon,
                "contactSegment": approach.drill.segment,
                "initial": approach.drill.controls.initial,
                "after": approach.drill.controls.after,
            })),
            "pickupOrder": self.pickup_order,
            "pickupOrderUsesHatches": self.pickup_order_uses_hatches,
            "pickupCut": self.pickup_exit_cut.and_then(|cut| {
                cut.approach.map(|(starts_at, approach)| serde_json::json!({
                    "item": cut.item,
                    "rock": cut.rock,
                    "localFace": cut.face,
                    "startsAt": starts_at,
                    "horizon": approach.horizon,
                    "contactSegment": approach.segment,
                    "initial": approach.controls.initial,
                    "after": approach.controls.after,
                }))
            }),
            "pickupSplit": self.pickup_split.map(|split| (split.item, split.triangles, split.until)),
            "triangleSplits": self.triangle_splits,
            "fragmentWork": self.fragment_work.as_ref().map(fragment_work::FragmentWork::recorded),
        })
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn reset_flight_telemetry(&mut self) {
        self.decision = None;
        self.pickup_plan = None;
        self.pilot.route_waypoint = None;
        self.pilot.pickup_forecast = None;
        self.pilot.nominal_controls = None;
        self.pilot.assisted_cut_approach = false;
        self.pilot.evading_fire = false;
        self.pilot.projectile_forecast = None;
        self.pilot.terrain_turn_action = None;
    }

    pub fn update(
        &mut self,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl MinerEnvironment,
    ) -> bool {
        let Some(ship) = environment.ship(self.ship_id) else {
            environment.remove(self.ship_id, self.observer_id);
            return false;
        };
        if ship.craft.object.dead {
            environment.remove(self.ship_id, self.observer_id);
            return false;
        }
        if ship.craft.docked_to == Some(self.state.home_id) {
            self.search_light_requested = false;
            self.search_light_unused_since = None;
            self.last_cargo = 0;
            self.loaded_site = None;
            self.catch_coast_until = 0.0;
            self.pickup_departure_until = 0.0;
            self.pilot.reset_waypoint_progress();
            self.exit_cut = None;
            self.pocket_escape = None;
            self.pocket_escape_after = 0.0;
            self.pickup_exit_cut = None;
            self.pickup_split = None;
            self.pickup_order.clear();
            self.pickup_order_uses_hatches = false;
            self.outbound_destination = None;
            self.outbound_pickup = None;
            self.passed_pickups.clear();
            self.cut_flank = None;
            self.ore_approach = None;
            self.fragment_work = None;
            self.demand_pickup = None;
            self.attack_warning = None;
            self.checked_shot = 0;
            return self.at_home(now, catalog, environment);
        }
        // Pickup and retreat forecasts need the real colliders of nearby
        // asteroids, which the world prepares on the following step.
        let object = &ship.craft.object;
        if matches!(
            self.state.activity,
            Activity::Clearing | Activity::Collecting | Activity::Returning
        ) {
            for rock in environment.asteroids().filter(|rock| {
                !rock.object.dead
                    && rock.object.position.distance_squared(object.position)
                        <= (rock.object.radius + object.radius * 12.0).powi(2)
            }) {
                rock.segments();
            }
        }
        // The beam can pass over a seam between two flight decisions.
        self.observe_illuminated_ore(ship, environment, catalog);
        let cargo = ship.craft.cargo_contents.len();
        let full = ship.cargo_space > 0 && cargo >= ship.cargo_space;
        let caught = cargo > self.last_cargo && self.state.activity == Activity::Collecting;
        if cargo != self.last_cargo {
            if ship.mined_cargo_value() > catalog.pirate_spec.cargo_value_threshold {
                self.loaded_site.get_or_insert(ship.craft.object.position);
            } else {
                self.loaded_site = None;
            }
        }
        self.last_cargo = cargo;
        if caught {
            // Taking an easier piece can interrupt another pickup approach.
            // Time spent making that catch is progress, even for the next leg.
            self.pickup_approach.record_progress(now);
            let coast =
                clearance::pickup_coast_seconds(&ship.craft.object, environment.asteroids());
            if coast > 0.0 {
                self.catch_coast_until = now + coast;
            }
        }
        let fractured = self
            .clearing_rock
            .is_some_and(|id| environment.asteroid(id).is_none_or(|rock| rock.object.dead));
        let pickup_moved = self.clearing_pickup_velocity.is_some_and(|velocity| {
            self.state
                .target_id
                .and_then(|id| environment.item(id))
                .is_none_or(|item| item.velocity.distance_squared(velocity) > 25.0)
        });
        let new_shot = (self.state.cargo_demanded
            && (self.state.activity == Activity::Returning || self.demand_pickup.is_some()))
        .then(|| environment.approaching_shot(ship, self.checked_shot))
        .flatten();
        if let Some(shot) = new_shot {
            self.checked_shot = shot;
            self.demand_pickup = None;
            if self.state.activity == Activity::Returning {
                self.pocket_escape = None;
            }
        }
        let grace_elapsed = self
            .demand_pickup
            .as_ref()
            .is_some_and(|pickup| now + 1e-9 >= pickup.deadline);
        let step = catalog.simulation.simulation_step;
        let tick_at = |seconds: f64| (seconds / step).round() as u64;
        let tick = tick_at(now);
        let phase_due = |started_at, controls: HeldControls| {
            controls.phase_tick(tick_at(started_at), step) == Some(tick)
        };
        let pickup_phase_due = self.state.activity == Activity::Collecting
            && self.input.cargo_hatch
            && self
                .state
                .target_id
                .is_some_and(|item| self.pilot.pickup_phase_due(item, tick, step));
        let horn_phase_due = self.input.horn_drill
            && match self.state.activity {
                Activity::Mining => self.ore_approach.is_some_and(|approach| {
                    phase_due(approach.started_at, approach.drill.controls)
                }),
                Activity::Clearing => {
                    self.fragment_work
                        .as_ref()
                        .and_then(fragment_work::FragmentWork::approach)
                        .is_some_and(|approach| {
                            phase_due(approach.started_at, approach.drill.controls)
                        })
                        || self
                            .pickup_exit_cut
                            .and_then(|cut| cut.approach)
                            .is_some_and(|(started_at, approach)| {
                                phase_due(started_at, approach.controls)
                            })
                }
                _ => false,
            };
        let escape_phase_due = matches!(
            self.state.activity,
            Activity::Clearing | Activity::Returning
        ) && self
            .pocket_escape
            .is_some_and(|escape| phase_due(escape.started_at, escape.controls));
        // In open space the next pass can use the momentum at the catch.
        let ready_after_catch = caught && self.catch_coast_until <= now;
        if full && (self.state.activity != Activity::Returning || self.input.horn_drill)
            || fractured
            || ready_after_catch
            || pickup_moved
            || grace_elapsed
            || new_shot.is_some()
            || pickup_phase_due
            || horn_phase_due
            || escape_phase_due
            || now + 1e-9 >= self.think_after
        {
            if pickup_moved {
                self.pickup_exit_cut = None;
            }
            self.clearing_pickup_velocity = None;
            self.clearing_rock = None;
            self.think_after = now + catalog.npc_movement.decision_interval;
            self.observe_exposed_ore(ship, environment, catalog);
            self.observe_released_ore(ship.craft.object.position, environment);
            let ship = ShipStatus::observe(ship, catalog);
            #[cfg(feature = "benchmark-fixtures")]
            self.reset_flight_telemetry();
            let mut input = self.input_for(now, catalog, ship, full, environment);
            input.search_light = self.search_light_for(now, input.search_light);
            self.input = input;
            if self.state.activity != Activity::Scanning {
                self.scan_approach = ScanApproach::default();
            }
            environment.set_miner_state(self.ship_id, self.state.activity);
        }
        let mut input = self.input;
        if now < self.catch_coast_until
            && !self.state.cargo_demanded
            && matches!(
                self.state.activity,
                Activity::Collecting | Activity::Mining | Activity::Clearing | Activity::Scanning
            )
        {
            // A confirmed catch can leave the hull passing a rock. Complete
            // that coast before swinging the bow toward the next target.
            input.thrust = 0.0;
            input.turn = 0.0;
        }
        environment.set_input(self.observer_id, input);
        true
    }

    fn input_for(
        &mut self,
        now: f64,
        catalog: &Catalog,
        ship: ShipStatus,
        full: bool,
        environment: &mut impl MinerEnvironment,
    ) -> Input {
        let rules = &catalog.miner_spec;
        let home = self.state.home.position;
        let position = ship.motion.position;
        if ship.docked_to.is_some() {
            self.state.activity = Activity::Returning;
            return Input {
                launch: true,
                thrust: 1.0,
                ..Input::default()
            };
        }
        if ship.stranded {
            self.state.activity = Activity::Stranded;
            return Input::default();
        }
        if let Some(mut grace) = self.demand_pickup.take()
            && !full
            && ship.cargo_space > 0
            && now + 1e-9 < grace.deadline
            && environment.can_keep_mining(self.ship_id)
            && let Some((pickup, input)) = self.checked_demand_pickup(
                ship.motion,
                grace.item,
                grace.deadline - now,
                catalog,
                environment,
            )
        {
            grace.item = Some(pickup.ignore_id);
            self.state.target_id = grace.item;
            self.demand_pickup = Some(grace);
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.decision = Some((pickup.position, pickup.ignore_id));
                self.pickup_plan = Some("Finishing a checked catch before retreating");
            }
            return input;
        }
        if matches!(
            self.state.activity,
            Activity::Returning | Activity::Stranded
        ) || full
            || !environment.can_keep_mining(self.ship_id)
            || self.state.cargo_demanded
        {
            self.fragment_work = None;
            if let Some(source) = self.state.asteroid_source.take()
                && environment.asteroids().any(|rock| rock.source_id == source)
            {
                self.remember_remaining_ore(environment, source, catalog);
            }
            if self.state.activity != Activity::Returning {
                self.pocket_escape = None;
            }
            return self.return_home(now, ship.motion, full, environment);
        }
        if let Some(escape) = self.pocket_escape.take() {
            if let Some(item) = escape.pickup.and_then(|id| environment.item(id))
                && crate::npc::shared::approach_pickup::eligible(item)
            {
                let pickup = Movement::pickup(item.id, item.position, item.velocity);
                if let Some((input, _)) = environment.verified_pickup(
                    self.ship_id,
                    &mut self.pilot,
                    &pickup,
                    PickupRequirement::Within(1.15),
                ) {
                    self.state.activity = Activity::Collecting;
                    self.state.target_id = Some(pickup.ignore_id);
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.decision = Some((pickup.position, pickup.ignore_id));
                        self.pickup_plan = Some(self.pilot.verified_pickup_plan());
                    }
                    return input;
                }
            }
            if let Some(input) = self.continue_pocket_escape(now, ship.motion, escape, environment)
            {
                return input;
            }
        }
        if ship.launching {
            return Input {
                thrust: 1.0,
                ..Input::default()
            };
        }
        let area = Some((home, rules.operating_radius));
        self.deferred.retain(|_, retry| retry.recent(now));
        let slots = ship.cargo_space.saturating_sub(ship.cargo_contents.len());
        let load = self.ore_load(environment, ship.motion, slots, catalog);
        if self.input.horn_drill && self.state.activity == Activity::Mining {
            self.outbound_destination = None;
            self.outbound_pickup = None;
        }
        if let Some(destination) = self.outbound_destination
            && let Some(input) = self.collect_on_departure(
                now,
                catalog,
                ship.motion,
                environment,
                slots,
                destination,
            )
        {
            return input;
        }
        if let Some(id) = self.released_site {
            let item = environment
                .item(id)
                .filter(|item| !item.dead && !item.buried);
            let destination = item
                .and_then(|_| self.survey.released.get(&id))
                .map(ReleasedOre::last_seen_position);
            if let Some(destination) = destination.filter(|&destination| {
                position.distance_squared(destination)
                    > (crate::npc::shared::perception::SIGHT_RANGE * 0.45).powi(2)
            }) {
                self.state.activity = Activity::Collecting;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Returning to ore already released");
                }
                return self.steer_to(
                    now,
                    environment,
                    ship.motion,
                    Movement {
                        position: destination,
                        ..Movement::default()
                    },
                    area,
                );
            }
            if let Some((item, destination)) = item.zip(destination)
                && crate::npc::shared::approach_pickup::eligible(item)
                && destination.distance_squared(item.position) < ship.motion.model_radius.powi(2)
            {
                // Hand the remembered piece to the pickup planner even
                // when a fragment hides it on the inbound leg.
                self.state.target_id = Some(id);
            }
            self.released_site = None;
        }
        if let Some(source) = self.state.asteroid_source
            && let Some(survey) = self.survey.batch(source)
            && !environment
                .asteroids()
                .any(|rock| rock.source_id == source && !rock.object.dead)
        {
            if position.distance_squared(survey.position)
                > (crate::npc::shared::perception::SIGHT_RANGE * 0.75).powi(2)
            {
                self.state.activity = Activity::Mining;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Returning to a surveyed asteroid");
                }
                return self.steer_to(
                    now,
                    environment,
                    ship.motion,
                    Movement {
                        position: survey.position,
                        ..Movement::default()
                    },
                    area,
                );
            }
            // Another ship can work a surveyed asteroid while the miner is
            // away. Use the current scene once we reach its old position.
            self.survey.take_batch(source);
        }
        if let Some((id, waypoint, until)) = self.cut_flank {
            if now < until
                && !load.enough_loose()
                && position.distance_squared(waypoint) > ship.motion.model_radius.powi(2)
                && environment.asteroid(id).is_some_and(|rock| {
                    !rock.object.dead && self.known_seams(rock, catalog).next().is_some()
                })
            {
                self.state.activity = Activity::Mining;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Repositioning to reach the ore");
                }
                return self.steer_to(
                    now,
                    environment,
                    ship.motion,
                    Movement {
                        position: waypoint,
                        escape_terrain: true,
                        avoid_deflecting_ore: true,
                        approach_speed: Some(55.0),
                        ..Default::default()
                    },
                    area,
                );
            }
            self.cut_flank = None;
        }
        if slots > 0
            && self.state.asteroid_source.is_none()
            && let Some(input) = self.continue_pickup_cut(now, ship.motion, environment, area)
        {
            return input;
        }
        if let Some(approach) = self.ore_approach.take()
            && !load.enough_loose()
            && let Some(rock) = environment.asteroid(approach.rock).filter(|rock| {
                !rock.object.dead
                    && self.state.asteroid_source == Some(rock.source_id)
                    && self.known_seams(rock, catalog).any(|(point, _)| {
                        self.ore_focus.is_some_and(|(source, seam)| {
                            source == rock.source_id
                                && seam.distance_squared(rock.source_offset + point) < 1e-8
                        })
                    })
            })
        {
            let object = &rock.object;
            let remaining = approach.drill.remaining(now - approach.started_at);
            let face = object.position + rotate_point(approach.local_face, object.rotation);
            // Confirm the safe remainder before comparing another seam on
            // the same asteroid. Replanning before the bite can lose the cut.
            if remaining.horizon >= catalog.npc_movement.decision_interval
                && let Some(drill) = environment.verified_drill_approach(
                    self.ship_id,
                    ship.motion,
                    object.id,
                    face,
                    None,
                    Some(remaining),
                )
            {
                self.ore_approach = Some(approach);
                self.state.activity = Activity::Mining;
                self.state.target_id = Some(object.id);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.decision = Some((face, object.id));
                    self.pickup_plan = Some("Following a checked drill approach into the ore");
                }
                return Input {
                    horn_drill: true,
                    search_light: !rock.exposed_contents(),
                    ..drill.input()
                };
            }
        }
        let committed = self.state.asteroid_source.and_then(|id| {
            self.asteroid_target(environment, ship.motion, catalog, &load, Some(id), now)
                .map(|(rock, seam)| {
                    let body = &rock.object;
                    let point = body.position + rotate_point(seam, body.rotation);
                    (body.id, seam, point)
                })
        });
        let cutting_seam = self.state.activity == Activity::Mining
            && self.input.horn_drill
            && committed.is_some_and(|(id, _, _)| {
                self.state.target_id == Some(id) && !self.attempt.cut_has_paused(id, now, 0.9)
            });
        if !cutting_seam
            && let Some(input) = self.clear_batch_fragment(
                now,
                ship.motion,
                environment,
                catalog,
                &load,
                committed.map(|(_, _, point)| point),
            )
        {
            return input;
        }
        if !cutting_seam
            && slots > 0
            && let Some(input) = self.open_pocket_before_pickup(
                now,
                ship.motion,
                environment,
                catalog,
                committed.is_none(),
                slots,
            )
        {
            return input;
        }
        if committed.is_none() {
            self.finish_mining_batch(environment, catalog);
        }
        let committed = committed.and_then(|(id, seam, _)| Some((environment.asteroid(id)?, seam)));
        let closest = self.asteroid_target(environment, ship.motion, catalog, &load, None, now);
        // Finish a nearby detour with the ordinary pickup pilot if its
        // short outbound approach ran out of time.
        let retrying_outbound_pickup =
            self.outbound_destination.is_some() && !self.passed_pickups.is_empty();
        if slots > 0
            && (committed.is_none() || retrying_outbound_pickup)
            && let Some((mut movement, close_pickups)) = self.pickup_target(
                environment,
                ship.motion,
                rules.operating_radius,
                catalog,
                now,
            )
            && (committed.is_none()
                || retrying_outbound_pickup
                    && self.passed_pickups.contains(&movement.ignore_id)
                    && position.distance_squared(movement.position)
                        < (ship.motion.model_radius * 4.0).powi(2))
            && (self.state.target_id == Some(movement.ignore_id)
                || self.survey.released.contains_key(&movement.ignore_id)
                || closest.is_none_or(|(r, local)| {
                    position.distance_squared(movement.position)
                        <= position.distance_squared(
                            r.object.position + rotate_point(local, r.object.rotation),
                        )
                }))
        {
            self.ore_viewpoint = (None, 0.0);
            let distant = position.distance_squared(movement.position)
                > (ship.motion.model_radius * 4.0).powi(2);
            if distant
                && self.state.activity != Activity::Collecting
                && environment.asteroids().any(|rock| {
                    clearance::near_catch_terrain(position, ship.motion.model_radius * 1.6, rock)
                })
            {
                self.pickup_departure_until = now + 0.9;
            }
            let changed_pickup =
                self.state.target_id != Some(movement.ignore_id) || !self.input.cargo_hatch;
            let was_clearing = self.state.activity == Activity::Clearing;
            self.state.activity = Activity::Collecting;
            self.state.target_id = Some(movement.ignore_id);
            // A catch or cut can leave the wing beside rock. Ease the first
            // turn toward the next distant item and check the actual hull.
            movement.guard_collection_departure = distant
                && (now < self.pickup_departure_until
                    || self.catch_coast_until > 0.0 && now < self.catch_coast_until + 1.1);
            let checked = if let Some((mut input, mut seconds)) = environment.verified_pickup(
                self.ship_id,
                &mut self.pilot,
                &movement,
                PickupRequirement::Any,
            ) {
                let mut target = &movement;
                if changed_pickup && seconds > 1.5 {
                    // An earlier hatch entry can be safer and quicker than
                    // finishing a wide swing around another loose piece.
                    for other in &close_pickups {
                        if let Some((faster, time)) = environment.verified_pickup(
                            self.ship_id,
                            &mut self.pilot,
                            other,
                            PickupRequirement::Within(seconds - 0.9),
                        ) {
                            input = faster;
                            seconds = time;
                            target = other;
                            break;
                        }
                    }
                }
                Some((target, input, seconds))
            } else {
                None
            };
            if checked.is_none()
                && let Some(item) = environment.item(movement.ignore_id)
                && let Some(hull) = environment.ship(self.ship_id)
                && crate::npc::shared::approach_pickup::pickup_at_hatch(hull, item, |from, to| {
                    environment.clear_view(from, to, item.id)
                })
            {
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Item at hatch");
                }
                return Input {
                    cargo_hatch: true,
                    ..Input::default()
                };
            }
            let horn = &catalog.module_specs["hornDrill"];
            let damage_rate = horn.damage * horn.damage_steps_per_second;
            let target = checked.map_or(&movement, |(target, _, _)| target);
            let active_split = self
                .pickup_split
                .filter(|split| split.item == target.ignore_id && now < split.until);
            let source = self
                .survey
                .released
                .get(&target.ignore_id)
                .and_then(|ore| ore.source);
            let recent_splits = self.triangle_splits.iter().rev().copied().filter(|pair| {
                (changed_pickup || was_clearing)
                    && active_split.is_none_or(|active| active.triangles != *pair)
                    && source.is_some_and(|source| {
                        pair.iter().copied().any(|id| {
                            environment
                                .asteroid(id)
                                .is_some_and(|rock| !rock.object.dead && rock.source_id == source)
                        })
                    })
            });
            if let Some((triangles, (cut, _pair_intact))) = active_split
                .map(|split| split.triangles)
                .into_iter()
                .chain(recent_splits)
                .find_map(|triangles| {
                    clearance::finish_pickup_split(
                        self.ship_id,
                        ship.motion,
                        target,
                        triangles,
                        damage_rate,
                        checked.map(|(_, _, seconds)| seconds),
                        environment,
                    )
                    .map(|cut| (triangles, cut))
                })
                && let Some(input) =
                    self.begin_pickup_exit_cut(now, environment, ship.motion, target, cut, area)
            {
                self.state.target_id = Some(target.ignore_id);
                self.pickup_split = Some(
                    active_split
                        .filter(|split| split.triangles == triangles)
                        .unwrap_or(PickupSplit {
                            item: target.ignore_id,
                            triangles,
                            until: now + 3.5,
                        }),
                );
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some(if _pair_intact {
                        "Clearing a triangle from the same split"
                    } else {
                        "Clearing the second triangle from the same split"
                    });
                }
                return input;
            }
            if (changed_pickup || was_clearing)
                && let Some(cut) = clearance::split_pickup_cut(
                    self.ship_id,
                    ship.motion,
                    target,
                    &close_pickups,
                    damage_rate,
                    checked.map(|(_, _, seconds)| seconds),
                    environment,
                )
                && let Some(input) =
                    self.begin_pickup_exit_cut(now, environment, ship.motion, target, cut, area)
            {
                self.state.target_id = Some(target.ignore_id);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Clearing an intact triangle from the hatch lane");
                }
                return input;
            }
            if (changed_pickup || was_clearing)
                && let Some(source) = source
                && let Some(cut) = clearance::pickup_triangle_within_horn_reach(
                    self.ship_id,
                    ship.motion,
                    target,
                    source,
                    damage_rate,
                    checked.map(|(_, _, seconds)| seconds),
                    environment,
                )
                && let Some(input) =
                    self.begin_pickup_exit_cut(now, environment, ship.motion, target, cut, area)
            {
                self.state.target_id = Some(target.ignore_id);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Clearing an intact triangle beside the horn");
                }
                return input;
            }
            if let Some((target, input, _)) = checked {
                self.state.target_id = Some(target.ignore_id);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.decision = Some((target.position, target.ignore_id));
                    self.pickup_plan = Some(if target.ignore_id == movement.ignore_id {
                        self.pilot.verified_pickup_plan()
                    } else {
                        "Taking a quicker checked hatch approach"
                    });
                }
                return input;
            }
            if let Some(cut) = self.pickup_exit_cut.take().filter(|cut| {
                cut.approach.is_none() && cut.item == movement.ignore_id && now < cut.until
            }) && let Some(rock) = environment
                .asteroid(cut.rock)
                .filter(|rock| !rock.object.dead)
            {
                let face = rock.object.position + rotate_point(cut.face, rock.object.rotation);
                if let Some(controls) = environment.verified_cut(
                    self.ship_id,
                    ship.motion,
                    cut.rock,
                    face,
                    Some(cut.item),
                ) {
                    self.pickup_exit_cut = Some(cut);
                    return self.clear_pickup_wall(
                        environment,
                        ship.motion,
                        &movement,
                        (cut.rock, face, controls),
                        area,
                    );
                }
            }
            if !close_pickups.is_empty()
                && !self.input.horn_drill
                && let Some(cut) = clearance::quick_pickup_cut(
                    self.ship_id,
                    ship.motion,
                    &movement,
                    damage_rate,
                    environment,
                )
                && let Some(input) =
                    self.begin_pickup_exit_cut(now, environment, ship.motion, &movement, cut, area)
            {
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Clearing a triangle from the pickup lane");
                }
                return input;
            }
            // Try another nearby ready item when the current one needs a
            // longer cut. Only switch if the forecast can complete it now.
            for other in close_pickups {
                if let Some((input, _)) = environment.verified_pickup(
                    self.ship_id,
                    &mut self.pilot,
                    &other,
                    PickupRequirement::Any,
                ) {
                    self.state.target_id = Some(other.ignore_id);
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.decision = Some((other.position, other.ignore_id));
                        self.pickup_plan = Some("Taking a reachable nearby item first");
                    }
                    return input;
                }
            }
            if let Some(cut) = self.pickup_approach.cut_pickup_pocket(
                now,
                self.ship_id,
                ship.motion,
                &movement,
                environment,
                true,
            ) {
                let input =
                    self.clear_pickup_path(now, environment, ship.motion, &movement, cut, area);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Opening the pocket shared by loose ore");
                }
                return input;
            }
            if let Some((id, face, approach)) = clearance::pickup_transit_cut(
                self.ship_id,
                ship.motion,
                &movement,
                environment,
                |rock| {
                    // Keep ore for another trip when this cut would only
                    // shorten the flight to a load we have already freed.
                    !load.enough_loose() || self.known_seams(rock, catalog).next().is_none()
                },
            ) && let Some(rock) = environment.asteroid(id)
            {
                self.hold_pickup_cut(now, movement.ignore_id, rock, face, approach);
                let input = self.clear_pickup_wall(
                    environment,
                    ship.motion,
                    &movement,
                    (id, face, approach.input()),
                    area,
                );
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Cutting a split fragment on the way to loose ore");
                }
                return input;
            }
            if let Some(exit) =
                self.pickup_approach
                    .recover(now, ship.motion, &movement, environment)
            {
                self.state.activity = Activity::Clearing;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Backing out of stalled approach");
                }
                let input = self.fly_to(environment, exit, area);
                if (self.pilot.terrain_turn_needs_cut()
                    || input.thrust < 0.025
                        && ship.motion.velocity.length_squared() < 14.0_f64.powi(2))
                    && let Some(cut) =
                        self.cut_pickup_exit(now, environment, ship.motion, area, false)
                {
                    return cut;
                }
                return input;
            }
            if self.pickup_approach.exhausted() {
                // Preserve the loose ore in memory and retry when the
                // fragments move or there is a different line in.
                self.pickup_approach = PickupApproach::default();
                self.remember_pickup_path(&movement, ship.motion, environment);
                return self.defer_target(movement.ignore_id, now);
            }
            if let Some(hull) = environment.ship(self.ship_id)
                && let Some(entry) = self.pickup_approach.hatch_approach(
                    now,
                    ship.motion,
                    &movement,
                    hull,
                    catalog,
                    environment,
                )
            {
                if let Some((cut, _plan)) = self.pickup_approach.cut_hatch_shortcut(
                    self.ship_id,
                    ship.motion,
                    &movement,
                    &entry,
                    damage_rate,
                    environment,
                ) && let Some(input) =
                    self.begin_pickup_exit_cut(now, environment, ship.motion, &movement, cut, area)
                {
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.pickup_plan = Some(_plan);
                    }
                    return input;
                }
                if let Some(source) = source
                    && let Some(cut) = clearance::cut_hatch_lane_fragment(
                        self.ship_id,
                        ship.motion,
                        &movement,
                        &entry,
                        damage_rate,
                        source,
                        environment,
                    )
                {
                    let input =
                        self.clear_pickup_path(now, environment, ship.motion, &movement, cut, area);
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.pickup_plan = Some("Cutting a compound fragment from the hatch lane");
                    }
                    return input;
                }
                return self.fly_pickup_entry(now, ship.motion, environment, entry, area);
            }
            if let Some(cut) = self.pickup_approach.stage_transit_fragment(
                now,
                self.ship_id,
                ship.motion,
                &movement,
                damage_rate,
                environment,
            ) {
                let input =
                    self.clear_pickup_path(now, environment, ship.motion, &movement, cut, area);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Approaching a split fragment that blocks the pickup");
                }
                return input;
            }
            if let Some(cut) = self.pickup_approach.cut_pickup_lip(
                now,
                self.ship_id,
                ship.motion,
                &movement,
                environment,
            ) {
                let input = self.clear_obstruction(environment, ship.motion, &movement, cut, area);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Clearing the wall that narrows the hatch approach");
                }
                return input;
            }
            if let Some(hull) = environment.ship(self.ship_id)
                && let Some(cut) = self.pickup_approach.cut(
                    now,
                    self.ship_id,
                    ship.motion,
                    &movement,
                    hull,
                    environment,
                )
            {
                return self.clear_pickup_path(now, environment, ship.motion, &movement, cut, area);
            }
            if let Some(position) = self.pickup_approach.waypoint(
                now,
                self.ship_id,
                ship.motion,
                &movement,
                environment,
            ) {
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.decision = Some((position, 0));
                    self.pickup_plan = Some("Repositioning around the item");
                }
                let input = environment.steer(
                    self.ship_id,
                    &mut self.pilot,
                    Movement {
                        position,
                        target_id: movement.ignore_id,
                        protected_pickup: Some(movement.ignore_id),
                        escape_terrain: true,
                        ..Default::default()
                    },
                    area,
                );
                return self.finish_pickup_flight(now, environment, ship.motion, area, input);
            }
            #[cfg(feature = "benchmark-fixtures")]
            if movement.guard_collection_departure {
                self.pickup_plan = Some("Turning clear before flying to the next item");
            }
            let input = self.fly_to(environment, movement, area);
            return self.finish_pickup_flight(now, environment, ship.motion, area, input);
        }

        if slots > 0
            && committed.is_none()
            && !load.enough_loose()
            && let Some(point) = self.revisit_released_ore(
                now,
                ship.motion,
                environment,
                ship.motion.model_radius * 7.0,
            )
        {
            return self.regain_sight_of_released_ore(now, ship.motion, environment, area, point);
        }

        let reach = catalog.module_specs["searchLight"].reach;
        // An incidental sweep can expose a promising seam while the rest
        // of its source is still hidden. Keep looking if we haven't seen
        // enough ore for the space available on this trip.
        let survey_before_cut = committed
            .is_none()
            .then(|| {
                closest.map(|(rock, _)| rock).filter(|rock| {
                    !load.started(rock.source_id)
                        && !load.enough_observed(rock.source_id)
                        && !rock.exposed_contents()
                        && !self.already_surveyed(rock)
                })
            })
            .flatten();
        let completing_survey = committed.is_none()
            && closest.is_some_and(|(rock, _)| {
                self.scan_approach.target() == Some(rock.object.id)
                    && !self.already_surveyed(rock)
                    && !load.enough_observed(rock.source_id)
                    && position.distance(rock.object.position) - rock.object.radius
                        < reach + ship.motion.model_radius
            });
        let survey_local = committed.is_none()
            && closest.is_some_and(|(rock, ore)| {
                let point = rock.object.position + rotate_point(ore, rock.object.rotation);
                position.distance(point) > reach * 1.65
                    && environment.asteroids().any(|candidate| {
                        !candidate.object.dead
                            && !candidate.decaying()
                            && !candidate.exposed_contents()
                            && !self.is_deferred(candidate.object.id, now)
                            && !self.already_surveyed(candidate)
                            && self.within_work_site(candidate.object.position)
                            && position.distance(candidate.object.position)
                                - candidate.object.radius
                                < reach * 0.75
                            && candidate.object.position.distance(home) < rules.operating_radius
                            && environment.clear_view(
                                position,
                                candidate.object.position,
                                candidate.object.id,
                            )
                    })
            });
        self.state.activity = Activity::Mining;
        if let Some((rock, ore)) = committed
            .or(closest
                .filter(|_| !survey_local && !completing_survey && survey_before_cut.is_none()))
        {
            let object = &rock.object;
            let range = position.distance(object.position);
            let near = range < object.radius + ship.motion.maximum_speed * 2.0;
            let offset = if near {
                drill_face(rock, position, ore)
            } else {
                Vector::ZERO
            };
            let movement = Movement {
                position: object.position + offset,
                velocity: object.velocity + Vector::new(-offset.y, offset.x) * object.spin,
                ignore_id: object.id,
                drilling: true,
                ..Movement::default()
            };

            let direct_face = movement.position;
            let exposed = rock.exposed_contents();
            let same_seam = self.ore_focus.is_some_and(|(id, previous)| {
                id == rock.source_id && previous.distance_squared(ore + rock.source_offset) < 1e-8
            });
            let returning_to_survey = committed.is_some()
                && self.outbound_destination.is_some()
                && self.survey.batch(rock.source_id).is_some()
                && range < crate::npc::shared::perception::SIGHT_RANGE;
            let close = near && range < object.radius + ship.motion.radius * 5.0;
            // Visible ore needs no survey, but another rock can still
            // block the hull from reaching its exposed face.
            let blocked_fragment = exposed
                && close
                && environment.asteroids().any(|other| {
                    other.object.id != object.id
                        && clearance::rock_blocks_approach(ship.motion, movement.position, other)
                });
            let shallow = ((!exposed && (returning_to_survey || close)) || blocked_fragment)
                .then(|| {
                    let craft = environment.ship(self.ship_id)?;
                    let (radius, _) = crate::npc::shared::perception::physical_bounds(
                        craft,
                        false,
                        catalog.simulation.linear_slop,
                    );
                    clearance::shallow_ore_approach(
                        ShipMotion {
                            // Check the same envelope the navigator will use
                            // on the way to this cutting position.
                            radius: radius + catalog.npc_movement.clearance_distance,
                            ..ship.motion
                        },
                        craft,
                        rock,
                        ore,
                        &movement,
                        environment,
                        self.ore_cut.filter(|_| same_seam),
                    )
                })
                .flatten();
            self.ore_cut = shallow.as_ref().map(|(_, plan)| *plan);
            let movement = shallow.map_or(movement, |(mut movement, _)| {
                if returning_to_survey
                    && position.distance_squared(movement.position)
                        > (ship.motion.model_radius * 6.0).powi(2)
                {
                    // Aim for the working face on the way in. The shared
                    // pilot still brakes for the rock and the staging pose.
                    movement.approach_speed = None;
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.pickup_plan = Some("Approaching a remembered cutting face");
                    }
                }
                movement
            });
            let planned_face = self
                .ore_cut
                .map_or(movement.position, |cut| cut.world_face(rock));
            let approach = movement
                .staged_cut
                .then_some((movement.position, planned_face));
            let seam = object.position + rotate_point(ore, object.rotation);
            if let Some((stage, _)) = approach
                && let Some((id, face, controls)) = clearance::split_shortcuts_to_seam(
                    ship.motion,
                    rock,
                    direct_face,
                    stage,
                    seam,
                    environment.asteroids(),
                )
                .into_iter()
                .find_map(|(id, face)| {
                    let controls =
                        environment.verified_cut(self.ship_id, ship.motion, id, face, None)?;
                    Some((id, face, controls))
                })
                && let Some(fragment) = environment.asteroid(id)
            {
                self.hold_seam_clearance(now, rock, ore, fragment, face);
                let input = self.clear_route_fragment(
                    environment,
                    ship.motion,
                    &movement,
                    (id, face, controls),
                    area,
                );
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan =
                        Some("Removing a split triangle to reach the closer ore face");
                }
                return input;
            }
            let mut staged_blocker = None;
            if near
                && (movement.staged_cut
                    || !environment.clear_view(position, planned_face, object.id)
                    || planned_face.distance(seam)
                        > clearance::seam_depth(rock, ore) + ship.motion.model_radius * 0.9)
                && (ship.motion.velocity - object.velocity).length_squared()
                    < MAX_CUT_APPROACH_SPEED.powi(2)
            {
                let blockers = clearance::seam_blockers(
                    ship.motion,
                    rock,
                    ore,
                    approach,
                    environment.asteroids(),
                );
                if !blockers.is_empty() {
                    // The broad approach corridor can overlap a fragment
                    // while the horn still has a safe cut to an observed seam.
                    let ready = (position.distance_squared(planned_face)
                        < (ship.motion.model_radius * 2.6).powi(2))
                    .then(|| {
                        let drill = environment.verified_drill_approach(
                            self.ship_id,
                            ship.motion,
                            object.id,
                            planned_face,
                            None,
                            None,
                        )?;
                        drill
                            .reaches_seam(rock, ore)
                            .then_some((rock, ore, planned_face, drill))
                    })
                    .flatten();
                    let cut = ready.or_else(|| {
                        let (candidate, seam, face, drill) = self.reachable_observed_seam(
                            environment,
                            ship.motion,
                            rock,
                            ore,
                            (catalog, &load),
                        )?;
                        drill
                            .reaches_seam(candidate, seam)
                            .then_some((candidate, seam, face, drill))
                    });
                    if let Some((candidate, seam, face, drill)) = cut {
                        let changed_seam = ready.is_none();
                        if changed_seam {
                            self.ore_cut = None;
                        }
                        #[cfg(feature = "benchmark-fixtures")]
                        {
                            self.pickup_plan = Some("Cutting a reachable ore-bearing section");
                        }
                        return self.follow_ore_approach(
                            now,
                            candidate,
                            seam,
                            face,
                            drill,
                            changed_seam
                                || drill.controls.initial.0 >= 0.32
                                    && drill.controls.after.is_some(),
                        );
                    }
                }
                for (id, face) in blockers {
                    let Some(fragment) = environment.asteroid(id) else {
                        continue;
                    };
                    if let Some(controls) =
                        environment.verified_cut(self.ship_id, ship.motion, id, face, None)
                    {
                        self.hold_seam_clearance(now, rock, ore, fragment, face);
                        return self.clear_route_fragment(
                            environment,
                            ship.motion,
                            &movement,
                            (id, face, controls),
                            area,
                        );
                    }
                    if staged_blocker.is_some() || self.is_deferred(id, now) {
                        continue;
                    }
                    let Some(cut) = environment.ship(self.ship_id).and_then(|craft| {
                        clearance::stage_seam_blocker(
                            ship.motion,
                            craft,
                            fragment,
                            face,
                            environment,
                        )
                    }) else {
                        continue;
                    };
                    // Keep this staging option available while testing faces
                    // that the horn could cut from the current position.
                    staged_blocker = Some((cut, fragment));
                }
            }
            if staged_blocker.is_none()
                && self.attempt.stalled(
                    object.id,
                    position,
                    movement.position,
                    object.health,
                    rock.segment_state_revision(),
                    now,
                )
            {
                let retry = self.deferred.entry(object.id).or_default();
                let previous = retry
                    .cut_position()
                    .map(|from| (from - position).normalized());
                retry.failed_cut(now, position);
                self.attempt = TargetAttempt::default();
                self.ore_cut = None;
                // Preserve a mostly released batch when the ship is still
                // coasting. The flank checks the drift as well as the turn.
                let flank_speed: f64 = if load.nearly_mined(rock.source_id) {
                    60.0
                } else {
                    38.0
                };
                if (ship.motion.velocity - object.velocity).length_squared() < flank_speed.powi(2)
                    && let Some(waypoint) = [3.0, 5.0].into_iter().find_map(|reach| {
                        clearance::reachable_flank(
                            ship.motion,
                            movement.position,
                            previous,
                            ship.motion.model_radius * reach,
                            environment,
                        )
                    })
                {
                    self.cut_flank = Some((object.id, waypoint, now + 5.0));
                }
                return Input::default();
            }
            self.state.asteroid_source = Some(rock.source_id);
            self.ore_focus = Some((rock.source_id, ore + rock.source_offset));
            self.state.target_id = Some(object.id);
            self.state.prospect = None;
            if self.outbound_destination.is_some() {
                self.outbound_destination = Some(movement.position);
            }

            let approaching_cut =
                planned_face.distance_squared(position) < (ship.motion.model_radius * 2.35).powi(2);
            if (movement.staged_cut || approaching_cut)
                && (ship.motion.velocity - object.velocity).length_squared()
                    < MAX_CUT_APPROACH_SPEED.powi(2)
            {
                let face = planned_face;
                let ahead = face - position;
                let verified = |face| {
                    environment
                        .verified_drill_approach(
                            self.ship_id,
                            ship.motion,
                            object.id,
                            face,
                            None,
                            None,
                        )
                        .map(|drill| (face, drill))
                };
                let cut = (ahead.length_squared() < (ship.motion.model_radius * 3.0).powi(2))
                    .then(|| verified(face))
                    .flatten()
                    .or_else(|| {
                        let craft = environment.ship(self.ship_id)?;
                        clearance::nearby_seam_faces(
                            ship.motion,
                            craft,
                            rock,
                            ore,
                            face,
                            (movement.staged_cut && !movement.direct_stage)
                                .then_some(movement.position),
                            environment,
                        )
                        .into_iter()
                        .find_map(verified)
                    });
                if let Some((point, drill)) = cut {
                    #[cfg(feature = "benchmark-fixtures")]
                    if point != face {
                        self.pickup_plan = Some("Cutting a face the horn can already reach");
                    }
                    let hold = drill.controls.initial.0 >= 0.32 && drill.controls.after.is_some();
                    return self.follow_ore_approach(now, rock, ore, point, drill, hold);
                }
            }

            if (movement.staged_cut || self.attempt.cut_has_paused(object.id, now, 1.6))
                && let Some((candidate, seam, face, drill)) = self.reachable_observed_seam(
                    environment,
                    ship.motion,
                    rock,
                    ore,
                    (catalog, &load),
                )
            {
                // A split can leave an easier observed seam in another body.
                // Check the nearby cut before moving to a distant stance.
                self.ore_cut = None;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Taking a reachable seam on the same asteroid");
                }
                return self.follow_ore_approach(now, candidate, seam, face, drill, true);
            }

            if load.nearly_mined(rock.source_id)
                && staged_blocker.is_none()
                && self.attempt.can_retry_from_flank(object.id, now)
                && (ship.motion.velocity - object.velocity).length_squared()
                    < MAX_CUT_APPROACH_SPEED.powi(2)
                && let Some(waypoint) = [2.5, 4.0].into_iter().find_map(|reach| {
                    clearance::reachable_flank(
                        ship.motion,
                        planned_face,
                        None,
                        ship.motion.model_radius * reach,
                        environment,
                    )
                })
            {
                // Keep the batch and approach the last seam from a new side.
                self.attempt.retry_from_flank(now);
                self.ore_cut = None;
                self.cut_flank = Some((object.id, waypoint, now + 4.0));
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Taking another approach to the remaining seam");
                }
                return Input::default();
            }

            if let Some((cut, fragment)) = staged_blocker {
                let body = &fragment.object;
                if !self.seam_clearance_attempt.stalled(
                    body.id,
                    position,
                    cut.position,
                    body.health,
                    fragment.segment_state_revision(),
                    now,
                ) {
                    #[cfg(feature = "benchmark-fixtures")]
                    {
                        self.pickup_plan = Some("Approaching a fragment that blocks the ore");
                    }
                    return self.clear_obstruction(environment, ship.motion, &movement, cut, area);
                }
                self.deferred
                    .entry(body.id)
                    .or_default()
                    .failed_cut(now, position);
            }

            let mut drill = near
                && movement.drilling
                && position.distance(movement.position) <= ship.motion.radius * 2.0;
            let probe = near
                .then(|| cut_feed_candidate(ship.motion, &movement))
                .flatten();
            let target_id = object.id;
            let stationary_cut = drill
                && (ship.motion.velocity - object.velocity).length_squared() < 6.0_f64.powi(2)
                && self
                    .attempt
                    .stationary_cut(target_id, position, ship.motion.model_radius, now);
            let mut input = self.steer_to(now, environment, ship.motion, movement, area);
            if self.state.activity == Activity::Clearing || self.pilot.terrain_turn_recovering() {
                return input;
            }
            let feeding = self.try_cut_feed(environment, ship.motion, probe, None, &mut input);
            let stalled =
                stationary_cut && !feeding && input.thrust <= 0.015 && input.turn.abs() < 0.12;
            if stalled
                && let Some(waypoint) = [1.9, 3.0].into_iter().find_map(|reach| {
                    clearance::reachable_flank(
                        ship.motion,
                        planned_face,
                        None,
                        ship.motion.model_radius * reach,
                        environment,
                    )
                })
            {
                // The drill is on but it cannot reach this face. Move to a
                // clear flank and set up a new cut on the observed seam.
                self.attempt = TargetAttempt::default();
                self.ore_cut = None;
                self.cut_flank = Some((target_id, waypoint, now + 4.0));
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Moving aside after the horn cannot reach");
                }
                return Input::default();
            }
            if stalled && now >= self.pocket_escape_after {
                self.pocket_escape_after = now + 1.0;
                if let Some((controls, destination)) = environment.verified_pocket_escape(
                    self.ship_id,
                    ship.motion,
                    target_id,
                    None,
                    None,
                ) && !environment.pirate_near(destination, ship.motion.model_radius * 2.4)
                {
                    return self.follow_pocket_escape(
                        PocketEscape {
                            rock: target_id,
                            pickup: None,
                            started_at: now,
                            controls,
                        },
                        controls,
                        destination,
                    );
                }
            }
            drill |= feeding;
            input.cargo_hatch = false;
            input.horn_drill = drill;
            input.search_light = drill && !exposed;
            return input;
        }

        self.state.target_id = None;
        if load.enough_loose() {
            self.state.activity = Activity::Collecting;
            if let Some(point) = self.revisit_released_ore(
                now,
                ship.motion,
                environment,
                crate::npc::shared::perception::SIGHT_RANGE,
            ) {
                return self.regain_sight_of_released_ore(
                    now,
                    ship.motion,
                    environment,
                    area,
                    point,
                );
            }
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some("Waiting to retry released ore");
            }
            return Input::default();
        }
        // Hunt for a fresh face from which the stock ship has a reasonable
        // chance of reaching its bay during a normal pirate demand.
        let pirate = &catalog.pirate_spec;
        let demand_window = pirate.demand_delay
            + f64::from(pirate.countdown_from.saturating_sub(1).max(0))
            + 2.0 * pirate.countdown_pause
            + pirate.attack_delay;
        let cruise = ship.motion.maximum_speed * 0.75;
        let safe_leg = cruise * (demand_window - 8.0).max(0.0);
        let survey_cost = |point: Vector| {
            position.distance(point) + (point.distance(home) - safe_leg).max(0.0) * 1.5
        };
        let prior_scan = self
            .scan_approach
            .target()
            .and_then(|id| environment.asteroid(id));
        let prior_scan = prior_scan.filter(|rock| {
            !rock.object.dead
                && !rock.decaying()
                && !self.is_deferred(rock.object.id, now)
                && !self.already_surveyed(rock)
        });
        let scan = survey_before_cut
            .or(prior_scan.filter(|rock| {
                // A closer prospect can come into sight during transit.
                // Keep the chosen sweep once the lamp is about to reach it.
                self.search_light_requested
                    || position.distance(rock.object.position) - rock.object.radius
                        <= reach + ship.motion.model_radius * 2.0
            }))
            .or_else(|| {
                let comparing_prospects = slots * 3 >= ship.cargo_space * 2
                    && self.state.prospect.is_some_and(|point| {
                        position.distance(point)
                            > crate::npc::shared::perception::SIGHT_RANGE * 1.15
                    });
                let mut prospects = environment
                    .asteroids()
                    .filter(|r| {
                        !r.object.dead
                            && !r.decaying()
                            && !r.exposed_contents()
                            && !self.is_deferred(r.object.id, now)
                            && self.within_work_site(r.object.position)
                            && r.object.position.distance(home) < rules.operating_radius
                            && position.distance(r.object.position)
                                < crate::npc::shared::perception::SIGHT_RANGE
                            && !self.already_surveyed(r)
                            && (!survey_local
                                || position.distance(r.object.position) - r.object.radius
                                    < reach * 0.75
                                    && environment.clear_view(
                                        position,
                                        r.object.position,
                                        r.object.id,
                                    ))
                    })
                    .filter_map(|rock| {
                        let penalty =
                            clearance::survey_face_penalty(ship.motion, rock, environment);
                        let offset = rock.object.position - position;
                        let turn = crate::npc::shared::steering::heading_error(
                            offset.y.atan2(offset.x) - ship.motion.rotation,
                        )
                        .abs();
                        let orientation = turn * ship.motion.model_radius;
                        // An untouched rock's size and field type suggest how
                        // much useful cargo a survey might find. The horn
                        // still needs a seam seen in the search light.
                        let radius = rock.object.radius;
                        let digging = (radius - 75.0).max(0.0) * (1.0 + radius / 75.0);
                        let expected = rock.object.resource.map_or(1.0, |resource| {
                            let fraction = if resource > 3 {
                                (0..4)
                                    .filter(|&ore| targets::wanted(ore, catalog))
                                    .map(mixed_ore_fraction)
                                    .sum()
                            } else {
                                f64::from(targets::wanted(resource, catalog))
                            };
                            if fraction == 0.0 {
                                return 0.0;
                            }
                            // Estimate the portion we can bring back. For
                            // mixed ore, allow for the unwanted fraction.
                            let room = (load.mining_space() as f64 / fraction).floor() as usize;
                            expected_asteroid_items(
                                radius,
                                resource,
                                &catalog.region_generation,
                                room,
                            ) * fraction
                        });
                        let useful = expected.min(slots as f64).max(1.0);
                        // At the field entrance it can be quicker to reach a
                        // fuller source and make one survey and collection pass.
                        if comparing_prospects && useful < slots as f64 * 0.55 {
                            return None;
                        }
                        let continuity = prior_scan
                            .filter(|previous| previous.object.id == rock.object.id)
                            .map_or(0.0, |_| ship.motion.model_radius * 2.5);
                        Some((
                            rock,
                            (survey_cost(rock.object.position)
                                + penalty
                                + orientation
                                + digging / useful.sqrt()
                                - continuity)
                                / useful.powf(0.4),
                        ))
                    });
                let first = prospects.next()?;
                let second = prospects.next();
                // While still cruising into the field, keep looking
                // briefly for a second viable body to compare with this one.
                if comparing_prospects
                    && second.is_none()
                    && ship.motion.velocity.length_squared() > 140.0_f64.powi(2)
                {
                    return None;
                }
                std::iter::once(first)
                    .chain(second)
                    .chain(prospects)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(rock, _)| rock)
            });
        if let Some(rock) = scan {
            self.state.activity = Activity::Scanning;
            let obj = &rock.object;
            if self.outbound_destination.is_some() {
                self.outbound_destination = Some(obj.position);
            }
            let delta = obj.position - position;
            let distance = delta.length();
            let within_light = distance - obj.radius <= reach;
            let mut remaining = 0;
            let mut limits = [None, None];
            let light = if within_light {
                environment
                    .ship(self.ship_id)
                    .and_then(|ship| super::survey::search_beams(ship).next())
            } else {
                None
            };
            if let Some(light) = &light {
                // Sweep across each side as one continuous turn. Only actual
                // illumination counts, including rock lit on the way across.
                for local in self.unsurveyed(rock) {
                    remaining += 1;
                    let point = obj.position + rotate_point(local, obj.rotation);
                    let offset = point - position;
                    let Some(heading) = light.heading_for(offset) else {
                        continue;
                    };
                    let angle =
                        crate::npc::shared::steering::heading_error(heading - ship.motion.rotation);
                    let side = usize::from(angle >= 0.0);
                    let angle = angle.abs();
                    let origin = position + rotate_point(light.offset, heading);
                    if limits[side].is_none_or(|(_, previous)| angle > previous)
                        && environment.clear_view(origin, point, obj.id)
                    {
                        let direction = Vector::new(heading.cos(), heading.sin());
                        limits[side] =
                            Some((position.add_scaled(direction, offset.length()), angle));
                    }
                }
            }
            let aim = self.scan_approach.sweep(obj.id, limits);
            if !within_light
                && let Some(point) = self.scan_approach.viewpoint(obj.id, ship.motion, now)
            {
                return self.fly_scan_viewpoint(environment, obj.id, point, area);
            }
            if self.scan_approach.stalled(
                obj.id,
                distance,
                aim.map(|(_, angle)| (angle, remaining)),
                now,
            ) {
                if completing_survey {
                    // Work the observed seams if other rock hides the rest
                    // of this face. Keep the partial survey for later.
                    self.scan_approach = ScanApproach::default();
                    return Input::default();
                }
                return self.defer_target(obj.id, now);
            }
            if aim.is_none()
                && remaining > 0
                && distance - obj.radius < ship.motion.model_radius * 2.5
                && ship.motion.velocity.length_squared() < 36.0_f64.powi(2)
                && let Some(light) = light
                && let Some(point) = self
                    .scan_approach
                    .viewpoint(obj.id, ship.motion, now)
                    .or_else(|| {
                        let point = clearance::survey_viewpoint(
                            ship.motion,
                            rock,
                            &light,
                            self.unsurveyed(rock),
                            environment,
                        )?;
                        self.scan_approach.set_viewpoint(point, now + 3.0);
                        Some(point)
                    })
            {
                let mut input = self.fly_scan_viewpoint(environment, obj.id, point, area);
                input.search_light = true;
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Moving to light the remaining rock");
                }
                return input;
            }
            let movement = Movement {
                position: aim.map_or_else(
                    || obj.position - delta.normalized() * (reach * 0.6),
                    |(point, _)| point,
                ),
                waiting: aim.is_some(),
                target_id: obj.id,
                ..Movement::default()
            };
            let mut input = self.steer_to(now, environment, ship.motion, movement, area);
            input.search_light = within_light && self.state.activity == Activity::Scanning;
            return input;
        }
        if self.loaded_site.is_some() {
            self.state.activity = Activity::Collecting;
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some("Holding in the current mining area");
            }
            return self.wait_in_field(ship.motion, environment, area);
        }
        // Once a patch is surveyed, look beyond sight range for fresh rock.
        let sight = crate::npc::shared::perception::SIGHT_RANGE;
        if self
            .explored
            .iter()
            .all(|point| point.distance(position) > sight * 0.5)
        {
            self.explored.push(position);
        }
        let unvisited = |point: Vector| {
            self.explored
                .iter()
                .all(|seen| seen.distance(point) > sight * 0.75)
        };
        if self.state.prospect.is_none_or(|point| !unvisited(point)) {
            let extent = (rules.operating_radius / sight).floor() as i32;
            self.state.prospect = (-extent..=extent)
                .flat_map(|x| {
                    (-extent..=extent)
                        .map(move |y| home + Vector::new(f64::from(x), f64::from(y)) * sight)
                })
                .filter(|point| {
                    point.distance(home) < rules.operating_radius - sight * 0.5 && unvisited(*point)
                })
                .min_by(|a, b| survey_cost(*a).total_cmp(&survey_cost(*b)));
        }
        if let Some(prospect) = self.state.prospect {
            return self.steer_to(
                now,
                environment,
                ship.motion,
                Movement {
                    position: prospect,
                    ..Movement::default()
                },
                area,
            );
        }
        Input::default()
    }

    pub(super) fn within_work_site(&self, point: Vector) -> bool {
        // A valuable load makes a long move to another patch much riskier.
        // Finish nearby work while keeping a short escape through the field.
        self.loaded_site.is_none_or(|site| {
            point.distance_squared(site)
                <= (crate::npc::shared::perception::SIGHT_RANGE * 0.85).powi(2)
        })
    }

    fn finish_mining_batch(&mut self, environment: &impl MinerEnvironment, catalog: &Catalog) {
        self.fragment_work = None;
        if let Some(source) = self.state.asteroid_source.take() {
            self.remember_remaining_ore(environment, source, catalog);
        }
        self.ore_focus = None;
        self.ore_cut = None;
    }

    fn collect_on_departure(
        &mut self,
        now: f64,
        catalog: &Catalog,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        slots: usize,
        destination: Vector,
    ) -> Option<Input> {
        let previous = self
            .outbound_pickup
            .take()
            .filter(|&(id, _)| self.survey.released.contains_key(&id));
        if let Some((id, until)) = previous
            && now >= until
        {
            self.passed_pickups.push(id);
        }
        let active = previous.filter(|&(_, until)| now < until);
        self.outbound_pickup = active;
        let candidates =
            self.departure_pickups(now, catalog, ship, environment, slots, destination);
        let mut staged = None;
        for pickup in candidates {
            let id = pickup.ignore_id;
            let gap = ship.position.distance(pickup.position);
            let until = active
                .filter(|&(active, _)| active == id)
                .map_or_else(|| now + (3.0 + gap / 110.0).min(8.0), |(_, until)| until);
            if let Some((input, seconds)) = environment.verified_pickup(
                self.ship_id,
                &mut self.pilot,
                &pickup,
                PickupRequirement::Within(2.6),
            ) {
                // Give a checked pass time to reach its hatch even if the
                // approach filled the original detour allowance.
                let until =
                    if self.input.cargo_hatch && active.is_some_and(|(active, _)| active == id) {
                        until
                    } else {
                        until.max(now + seconds + 0.3)
                    };
                self.outbound_pickup = Some((id, until));
                self.state.activity = Activity::Collecting;
                self.state.target_id = Some(id);
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.decision = Some((pickup.position, id));
                    self.pickup_plan = Some("Collecting leftover ore on the way out");
                }
                return Some(input);
            }
            // Leave time to line up a catch before a fast transit takes us
            // past the piece. Close approaches still require a verified catch.
            if staged.is_none() && gap > ship.model_radius * 1.8 {
                staged = Some((pickup, until));
            }
        }
        let Some((mut pickup, until)) = staged else {
            if let Some((id, _)) = self.outbound_pickup.take() {
                self.passed_pickups.push(id);
                self.state.target_id = None;
            }
            return None;
        };
        let id = pickup.ignore_id;
        self.outbound_pickup = Some((id, until));
        self.state.activity = Activity::Collecting;
        self.state.target_id = Some(id);
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.decision = Some((pickup.position, id));
            self.pickup_plan = Some("Lining up leftover ore on the way out");
        }
        pickup.protected_pickup = Some(id);
        pickup.approach_speed = Some(100.0);
        Some(self.fly_to(
            environment,
            pickup,
            Some((
                self.state.home.position,
                catalog.miner_spec.operating_radius,
            )),
        ))
    }

    fn wait_in_field(
        &mut self,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        area: Option<(Vector, f64)>,
    ) -> Input {
        let home = self.state.home.position;
        let bearing = if clearance::departure_blocked(ship, home, environment) {
            clearance::return_flank(ship, home, None, environment)
        } else {
            Some(home)
        };
        bearing.map_or_else(Input::default, |position| {
            self.fly_to(
                environment,
                Movement {
                    position,
                    waiting: true,
                    ..Movement::default()
                },
                area,
            )
        })
    }

    fn regain_sight_of_released_ore(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        area: Option<(Vector, f64)>,
        point: Vector,
    ) -> Input {
        self.state.activity = Activity::Collecting;
        self.state.target_id = None;
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.pickup_plan = Some("Moving to regain sight of released ore");
        }
        self.steer_to(
            now,
            environment,
            ship,
            Movement {
                position: point,
                approach_speed: Some(65.0),
                escape_terrain: true,
                avoid_deflecting_ore: true,
                ..Movement::default()
            },
            area,
        )
    }

    pub(super) fn steer_to(
        &mut self,
        now: f64,
        environment: &mut impl MinerEnvironment,
        ship: ShipMotion,
        mut movement: Movement,
        area: Option<(Vector, f64)>,
    ) -> Input {
        let home = &self.state.home;
        let station_gap = ship.position.distance(home.position) - home.radius;
        movement.departure_station = ((self.outbound_destination.is_some()
            || self.released_site.is_some())
            && (ship.radius..ship.model_radius * 8.0).contains(&station_gap)
            && ship.position.distance_squared(movement.position)
                > (ship.model_radius * 12.0).powi(2))
        .then_some(self.state.home_id);
        if !movement.waiting
            && let Some((id, local, until)) = self.exit_cut.take()
            && now < until
            && let Some(rock) = environment.asteroid(id).filter(|rock| !rock.object.dead)
        {
            let face = rock.object.position + rotate_point(local, rock.object.rotation);
            if let Some(controls) =
                environment.verified_cut(self.ship_id, ship, id, face, movement.protected_pickup)
            {
                self.exit_cut = Some((id, local, until));
                return self.clear_route_fragment(
                    environment,
                    ship,
                    &movement,
                    (id, face, controls),
                    area,
                );
            }
        }
        if !movement.waiting
            && let Some((rock, face)) = environment
                .asteroids()
                .filter(|rock| {
                    !rock.object.dead
                        && rock.object.id != movement.ignore_id
                        && rock.object.id != movement.target_id
                })
                .filter_map(|rock| {
                    blocking_face(ship.position, ship.radius, &movement, rock)
                        .map(|face| (rock, face))
                })
                .min_by(|a, b| {
                    ship.position
                        .distance_squared(a.1)
                        .total_cmp(&ship.position.distance_squared(b.1))
                })
        {
            let cut = clearance::cut_approach(ship, &movement, rock, face, environment);
            return self.clear_obstruction(environment, ship, &movement, cut, area);
        }
        let input = self.fly_to(environment, movement.clone(), area);
        if self.pilot.terrain_turn_needs_cut()
            && let Some(craft) = environment.ship(self.ship_id)
            && let Some((rock, face)) =
                clearance::rock_near_horn(craft, ship.model_radius * 0.8, environment.asteroids())
            && let Some(wall) = environment.asteroid(rock)
            && let Some(controls) =
                environment.verified_cut(self.ship_id, ship, rock, face, movement.protected_pickup)
        {
            let object = &wall.object;
            let local = rotate_point(face - object.position, -object.rotation);
            self.exit_cut = Some((rock, local, now + 3.2));
            return self.clear_route_fragment(
                environment,
                ship,
                &movement,
                (rock, face, controls),
                area,
            );
        }
        let Some(blocked_for) =
            self.pilot
                .waypoint_stall_duration(now, ship, &movement, input.thrust)
        else {
            return input;
        };
        let route = self.pilot.route_waypoint.map(|point| point.position);
        let drill_detour = self.state.activity == Activity::Mining
            && self.ore_focus.is_some()
            && (ship.model_radius * 4.0..ship.model_radius * 7.5)
                .contains(&ship.position.distance(movement.position))
            && route.is_some_and(|point| {
                point.distance_squared(movement.position) > ship.model_radius.powi(2)
            });
        // A detour can end at a nearby corner while the ship is still
        // pinned. Use the same recovery as a route that reports a hold.
        let scan_pocket = self.state.activity == Activity::Scanning
            && !self.search_light_requested
            && route.is_some_and(|point| {
                point.distance_squared(ship.position) < (ship.model_radius * 1.25).powi(2)
            });
        if blocked_for
            < if drill_detour || scan_pocket {
                1.0
            } else {
                2.8
            }
        {
            return input;
        }
        if scan_pocket
            && let Some(point) = [2.7, 3.9].into_iter().find_map(|reach| {
                clearance::reachable_flank(
                    ship,
                    movement.position,
                    None,
                    ship.model_radius * reach,
                    environment,
                )
            })
        {
            self.pilot.reset_waypoint_progress();
            self.scan_approach.set_viewpoint(point, now + 4.2);
            return self.fly_scan_viewpoint(environment, movement.target_id, point, area);
        }
        // A local detour can end inside a pocket of fragments. Its nearest
        // blocker may be next to the route and outside the line to the goal.
        let destination = if scan_pocket {
            movement.position
        } else {
            route.unwrap_or(movement.position)
        };
        let wall = (drill_detour || scan_pocket)
            .then(|| {
                clearance::rock_near_horn(
                    environment.ship(self.ship_id)?,
                    ship.model_radius * 0.9,
                    environment.asteroids(),
                )
            })
            .flatten();
        let cuts = wall
            .into_iter()
            .chain(clearance::escape_fragments(
                ship,
                destination,
                drill_detour || scan_pocket,
                environment,
            ))
            .filter(|(rock, _)| !scan_pocket || *rock != movement.target_id);
        for (rock, face) in cuts {
            if let Some(controls) = environment.verified_cut(self.ship_id, ship, rock, face, None)
                && let Some(rock_body) = environment.asteroid(rock)
            {
                let object = &rock_body.object;
                let local = rotate_point(face - object.position, -object.rotation);
                self.exit_cut = Some((rock, local, now + 3.2));
                return self.clear_route_fragment(
                    environment,
                    ship,
                    &movement,
                    (rock, face, controls),
                    area,
                );
            }
        }
        if drill_detour
            && self.cut_flank.is_none()
            && let Some(id) = self.state.target_id
            && let Some(waypoint) = clearance::reachable_flank(
                ship,
                movement.position,
                Some((destination - ship.position).normalized()),
                ship.model_radius * 3.4,
                environment,
            )
        {
            self.pilot.reset_waypoint_progress();
            self.cut_flank = Some((id, waypoint, now + 4.0));
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some("Taking a different route to the drill stage");
            }
            return self.fly_to(
                environment,
                Movement {
                    position: waypoint,
                    escape_terrain: true,
                    avoid_deflecting_ore: true,
                    approach_speed: Some(55.0),
                    ..Movement::default()
                },
                area,
            );
        }
        input
    }

    pub(super) fn fly_to(
        &mut self,
        environment: &mut impl MinerEnvironment,
        movement: Movement,
        area: Option<(Vector, f64)>,
    ) -> Input {
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.decision = Some((
                movement.position,
                if movement.ignore_id != 0 {
                    movement.ignore_id
                } else {
                    movement.target_id
                },
            ));
        }
        environment.steer(self.ship_id, &mut self.pilot, movement, area)
    }

    fn fly_pickup_entry(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        movement: Movement,
        area: Option<(Vector, f64)>,
    ) -> Input {
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.pickup_plan = Some("Following a checked hatch route");
        }
        let staged = movement.arrival_heading.is_some() && !movement.waiting;
        let item = movement.ignore_id;
        #[cfg(feature = "benchmark-fixtures")]
        let stage_gap = ship.position.distance(movement.position);
        let mut input = self.fly_to(environment, movement, area);
        #[cfg(feature = "benchmark-fixtures")]
        if staged
            && stage_gap > ship.model_radius * 2.8
            && input.thrust > 0.045
            && self
                .pilot
                .nominal_controls
                .is_some_and(|controls| controls.thrust < 0.045)
        {
            self.pickup_plan = Some("Advancing into a checked hatch lane");
        }
        if self.pilot.terrain_turn_needs_cut()
            && let Some(cut) = self.cut_pickup_exit(now, environment, ship, area, false)
        {
            return cut;
        }
        let blocked = self.pickup_approach.observe_hatch_route(
            now,
            ship,
            self.pilot.route_waypoint.map(|waypoint| waypoint.position),
        );
        if staged
            && blocked
            && input.thrust < 0.07
            && ship.velocity.length_squared() < 23.0_f64.powi(2)
            && !self.pilot.terrain_turn_recovering()
        {
            if let Some(cut) = self.cut_pickup_exit(now, environment, ship, area, true) {
                #[cfg(feature = "benchmark-fixtures")]
                {
                    self.pickup_plan = Some("Cutting the rock beside a stalled hatch approach");
                }
                return cut;
            }
            if input.thrust < 0.025
                && input.turn.abs() < 0.12
                && ship.velocity.length_squared() < 8.0_f64.powi(2)
            {
                self.pickup_approach.abandon_hatch_route(now, item);
            }
        }
        let ore = environment.item(item);
        // A remembered piece may still warrant a route through the field
        // before it is close enough for the hatch to take part.
        input.cargo_hatch = !self.pilot.terrain_turn_recovering()
            && ore.is_some_and(|ore| {
                ship.position.distance_squared(ore.position) < (ship.radius * 4.0).powi(2)
                    || environment.clear_view(ship.position, ore.position, item)
            });
        if staged
            && input.cargo_hatch
            && ore.is_some_and(|ore| {
                ship.position.distance_squared(ore.position) < (ship.model_radius * 2.7).powi(2)
                    && environment.asteroids().any(|rock| {
                        clearance::near_catch_terrain(ore.position, ship.model_radius * 1.15, rock)
                    })
            })
            && environment.staging_hatches_would_deflect(
                self.ship_id,
                ship,
                item,
                (input.thrust, input.turn),
            )
        {
            input.cargo_hatch = false;
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some("Keeping the doors clear while lining up the hatch");
            }
        }
        input
    }

    fn finish_pickup_flight(
        &mut self,
        now: f64,
        environment: &mut impl MinerEnvironment,
        ship: ShipMotion,
        area: Option<(Vector, f64)>,
        input: Input,
    ) -> Input {
        if self.pilot.terrain_turn_needs_cut()
            && let Some(cut) = self.cut_pickup_exit(now, environment, ship, area, false)
        {
            return cut;
        }
        if now >= self.pocket_escape_after
            && input.thrust < 0.075
            && ship.velocity.length_squared() < 25.0_f64.powi(2)
            && !self.pilot.terrain_turn_recovering()
            && let Some(id) = self.state.target_id
            && let Some(item) = environment.item(id)
            && ship.position.distance_squared(item.position) < (ship.model_radius * 5.5).powi(2)
            && let Some(rock) = clearance::pickup_pocket_wall(ship, environment.asteroids())
            && (environment
                .asteroid(rock)
                .is_some_and(|wall| clearance::rock_blocks_approach(ship, item.position, wall))
                || self.pickup_approach.observe_hatch_route(
                    now,
                    ship,
                    self.pilot
                        .route_waypoint
                        .map(|waypoint| waypoint.position)
                        .filter(|&position| position != ship.position)
                        .or(Some(item.position)),
                ))
        {
            self.pocket_escape_after = now + 1.0;
            // When the loose ore is already close, check whether the horn
            // can open a hatch approach before swinging away from the rock.
            let distance_squared = ship.position.distance_squared(item.position);
            let nearly_stationary =
                (ship.velocity - item.velocity).length_squared() < 18.0_f64.powi(2);
            let direct_obstruction = environment.asteroid(rock).is_some_and(|wall| {
                wall.object.radius < ship.model_radius * 1.85
                    || nearly_stationary
                        && clearance::rock_blocks_approach(ship, item.position, wall)
            });
            let pickup = item
                .position
                .add_scaled(item.velocity, POCKET_ESCAPE_SECONDS);
            let cut_before_leaving = direct_obstruction
                || distance_squared < (ship.model_radius * 2.55).powi(2)
                || nearly_stationary && distance_squared < (ship.model_radius * 3.65).powi(2);
            if cut_before_leaving
                && let Some(cut) = self.cut_pickup_exit(now, environment, ship, area, false)
            {
                return cut;
            }
            if let Some((controls, destination)) =
                environment.verified_pocket_escape(self.ship_id, ship, rock, Some(pickup), None)
                && !environment.pirate_near(destination, ship.model_radius * 2.4)
            {
                return self.follow_pocket_escape(
                    PocketEscape {
                        rock,
                        pickup: Some(id),
                        started_at: now,
                        controls,
                    },
                    controls,
                    destination,
                );
            }
            if !cut_before_leaving
                && let Some(cut) = self.cut_pickup_exit(now, environment, ship, area, false)
            {
                return cut;
            }
        }
        input
    }

    pub(super) fn defer_target(&mut self, id: i64, now: f64) -> Input {
        self.deferred.entry(id).or_default().failed(now);
        self.attempt = TargetAttempt::default();
        self.ore_focus = None;
        self.state.target_id = None;
        Input::default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_the_search_light_between_local_tasks_and_extinguishes_it_on_return() {
        let mut miner = Controller::restore(1, 1, State::default());
        let mut light = |seconds, activity, request| {
            miner.state.activity = activity;
            miner.input.search_light = miner.search_light_for(seconds, request);
            miner.input.search_light
        };

        assert!(!light(0.0, Activity::Clearing, false));
        assert!(light(0.2, Activity::Scanning, true));
        assert!(light(0.4, Activity::Mining, false));
        assert!(light(1.2, Activity::Mining, true));
        assert!(light(1.4, Activity::Clearing, false));
        assert!(light(4.0, Activity::Clearing, false));
        assert!(light(4.2, Activity::Collecting, false));
        assert!(light(5.6, Activity::Collecting, false));
        assert!(!light(5.8, Activity::Collecting, false));
        assert!(!light(5.9, Activity::Collecting, true));
        assert!(!light(6.0, Activity::Clearing, true));
        assert!(light(6.2, Activity::Mining, true));
        assert!(!light(6.4, Activity::Returning, false));
        assert!(!light(6.6, Activity::Mining, false));
    }
}
