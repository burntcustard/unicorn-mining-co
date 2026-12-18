//! Shared hatch guidance, collision checks and recovery for cargo pickups.

use smallvec::SmallVec;

use crate::npc::shared::flight_recovery::approach_thrust_limit;
use crate::npc::shared::forecast_contact::{
    ContactForecast, ContactPrediction, HeldControls, contact_forecast, project_pickup,
};
use crate::npc::shared::forecast_motion::{
    PREDICTION_STEP, PredictionOptions, Predictor, ShipMotion,
};
use crate::npc::shared::perception::Obstacle;
use crate::npc::shared::pilot::{FlightContext, Movement, Pilot, direction_of};
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::steering::{Avoidance, heading_error};
use crate::simulation::game_object::GameObject;
use crate::simulation::running_world::RunningWorld;
use crate::specs::NpcMovement;
use crate::utilities::vector::Vector;

pub const COLLECTION_APPROACH_TIME: f64 = 4.0;

#[derive(Default)]
pub(in crate::npc) struct CollectionProgress {
    item_id: i64,
    checked_at: u64,
    distance: f64,
    predictor: Predictor,
}

impl CollectionProgress {
    pub fn update(&mut self, context: FlightContext<'_>, movement: &Movement) {
        if !movement.collect {
            self.item_id = 0;
            self.checked_at = 0;
            self.distance = 0.0;
            return;
        }
        let ship = context.ship;
        let distance = ship.position.distance(movement.position);
        if self.item_id != movement.ignore_id {
            self.item_id = movement.ignore_id;
            self.checked_at = context.tick;
            self.distance = distance;
        }
        if distance < self.distance - 2.0
            || distance > 2.0 * ship.radius
                && ship.velocity.length_squared() >= ship.minimum_speed_squared
            || distance > 4.0 * ship.radius
            || context.tick.wrapping_sub(self.checked_at) as f64 * context.simulation_step >= 2.0
        {
            self.checked_at = context.tick;
            self.distance = distance;
        }
    }

    pub fn wiggle(
        &mut self,
        context: FlightContext<'_>,
        obstacles: &[Obstacle],
        forecast: Option<&ContactForecast<'_>>,
    ) -> Option<f64> {
        let elapsed = context.tick.wrapping_sub(self.checked_at) as f64 * context.simulation_step;
        if self.item_id == 0 || !(0.6..1.4).contains(&elapsed) {
            return None;
        }
        let target = forecast?.target();
        let (ship, rules) = (context.ship, context.rules);
        if target.id != self.item_id || recovery_constrained(ship, target.position, obstacles) {
            return None;
        }
        let mut turn = if ship.maximum_turn_rate > 0.0 {
            1.0_f64.min(1.5 / ship.maximum_turn_rate)
        } else {
            0.0
        };
        if elapsed >= 1.0 {
            turn = -turn;
        }
        let steps = 1.max((rules.decision_interval / PREDICTION_STEP).ceil() as usize);
        self.predictor.reset(
            ship,
            rules,
            PredictionOptions {
                radius: ship.radius,
                obstacles,
                steps,
                ..PredictionOptions::default()
            },
        );
        if !self.predictor.predict(ship.rotation, 0.0, turn).safe {
            turn = 0.0;
        }
        Some(turn)
    }
}

fn recovery_constrained(ship: ShipMotion, target: Vector, obstacles: &[Obstacle]) -> bool {
    let reach = ship.radius + 60.0;
    obstacles.iter().any(|object| {
        !object.station
            && (object.distance(ship.position) < reach || object.distance(target) < reach)
    })
}

pub(in crate::npc) fn collect_controls(
    avoidance: &mut Avoidance,
    ship: ShipMotion,
    rules: NpcMovement,
    obstacles: &[Obstacle],
    forecast: &ContactForecast<'_>,
) -> (f64, f64) {
    let (thrust, turn) = forecast.pickup_controls();
    let thrust = thrust
        .min(approach_thrust_limit(ship, rules, obstacles, 1.0))
        .min(forecast.pickup_thrust_limit());
    let heading = ship.rotation + turn * ship.maximum_turn_rate * rules.decision_interval;
    avoidance.avoid(ship, rules, direction_of(heading), thrust, turn, obstacles)
}

// Integral of the velocity multiplier for a coasting ship with linear drag.
fn drift_time(drag: f64, seconds: f64) -> f64 {
    if drag > 0.0 {
        -(-drag * seconds).exp_m1() / drag
    } else {
        seconds
    }
}

pub(super) struct Intercept {
    center: Vector,
    pub(super) controls: HeldControls,
    seconds: f64,
}

fn hatch_offset(forecast: &ContactForecast<'_>, center: Vector) -> f64 {
    if center.y.abs() < 0.01 {
        0.0
    } else {
        // Leave room beside the wing, but keep smaller items closer to
        // the middle of the hatch so they have more room to drift.
        let clearance = 1.5 * forecast.target().radius;
        forecast
            .outboard_offset(center, 0.8)
            .clamp(-clearance, clearance)
    }
}

/// Choose the side requiring the least turn, then solve for one thrust along
/// that heading. The item must clear the wing before entering the catch circle.
pub(super) fn intercept(
    ship: ShipMotion,
    forecast: &ContactForecast<'_>,
    step: f64,
) -> Option<Intercept> {
    let item = forecast.target();
    let rate = ship.maximum_turn_rate;
    if rate <= 0.0 || ship.acceleration <= 0.0 {
        return None;
    }
    let offset = item.position - ship.position;
    let relative = ship.velocity - item.velocity;
    // Lead the item at its current velocity. The ship slows appreciably
    // while turning, so allow for its drag before applying thrust.
    let coast =
        |seconds| offset + item.velocity * seconds - ship.velocity * drift_time(ship.drag, seconds);
    let distance = offset.length();
    let closing = relative.dot(offset.normalized());
    let gap = (distance - ship.model_radius * 0.5).max(0.0);
    let ahead = coast((gap / closing.max(55.0)).clamp(0.2, 1.2));
    let angular = ship.angular_acceleration.max(0.1);
    let stopping_angle = ship.spin * ship.spin.abs() / (2.0 * angular);
    let lateral = |center: Vector| center.y + hatch_offset(forecast, center);
    let bearing = |point: Vector, center| {
        let y = lateral(center);
        let side = (y / point.length().max(y.abs()).max(0.01)).asin();
        heading_error(point.y.atan2(point.x) - side - ship.rotation)
    };
    let turn_needed = |center| (bearing(ahead, center) - stopping_angle).abs();
    let center = forecast
        .centers()
        .iter()
        .copied()
        .min_by(|&a, &b| turn_needed(a).total_cmp(&turn_needed(b)))?;

    // When the ore is already crossing a mouth, turning can knock it
    // away. Coast for close catches and give longer passes a short push.
    let forward = direction_of(ship.rotation);
    let along = offset.dot(forward);
    let speed = relative.dot(forward);
    if along > center.x && speed > 10.0 && along < speed * 2.0 && ship.spin.abs() < 0.35 {
        let crossing = offset - relative * ((along - center.x) / speed);
        let reach = forecast.outboard_offset(center, 1.0).abs();
        if (forward.cross(crossing) - center.y).abs() <= reach * 1.15 {
            let thrust = if along < ship.model_radius { 0.0 } else { 0.12 };
            return Some(Intercept {
                center,
                controls: HeldControls::coast_after((thrust, 0.0), 0.4),
                seconds: 2.1,
            });
        }
    }

    // Align the end of the turn to a simulation tick. Leave enough time to
    // cover the remaining distance from rest without a high speed exit.
    let delay = (turn_needed(center) / (rate * 0.85)).max(0.2);
    let delay = (delay / step).ceil() * step;
    // A damaged ship may take arbitrarily long to turn. Let the transit
    // pilot keep steering until a short interception is possible.
    if delay >= COLLECTION_APPROACH_TIME {
        return None;
    }
    let length = (coast(delay + 0.5).length() - center.length()).max(0.0);
    let limit = 0.4_f64;
    let run = (length * 2.0 / 90.0)
        .max(0.7)
        .max((length * 2.0 / (limit * ship.acceleration)).sqrt())
        .min(2.0);
    let run = if distance < ship.model_radius {
        0.55
    } else {
        run
    };
    let seconds = delay + run;
    let point = coast(seconds);
    let angle = bearing(point, center);
    let y = lateral(center);
    let travel = ((point.length_squared() - y * y).max(0.0).sqrt() - center.x).max(0.0);
    let drag = ship.drag.max(0.001);
    let thrust =
        (travel * drag / (ship.acceleration * (run - drift_time(drag, run)))).clamp(0.0, limit);

    // Account for spin gained while accelerating into the turn and lost
    // while leveling out. These cancel when the ship starts without spin.
    let spin = (angle / delay).clamp(-rate, rate);
    let change = spin - ship.spin;
    let correction = (change * change.abs() - spin * spin.abs()) / (2.0 * angular);
    let turn = ((angle + correction) / (delay * rate)).clamp(-1.0, 1.0);
    let controls = HeldControls {
        initial: (0.0, turn),
        after: Some((delay, (thrust, 0.0))),
    };
    Some(Intercept {
        center,
        controls,
        seconds,
    })
}

/// Check the actual catch circles even while the doors are closed. The short
/// sightline lets a hatch take an item beside a rock that obscures the bow.
pub(in crate::npc) fn pickup_at_hatch(
    ship: &crate::objects::ship::Ship,
    item: &crate::simulation::game_object::GameObject,
    clear: impl Fn(Vector, Vector) -> bool,
) -> bool {
    let hull = &ship.craft.object;
    if hull.position.distance_squared(item.position) > (2.0 * hull.radius + item.radius).powi(2) {
        return false;
    }
    let mut reachable = false;
    ship.craft.with_hitboxes(|colliders| {
        reachable = colliders.iter().any(|c| {
            c.catches
                && c.collides
                && c.pose.position.distance_squared(item.position) <= c.radius.powi(2)
                && clear(c.pose.position, item.position)
        });
    });
    reachable
}

/// The authored pickup throat centers expressed in ship-local coordinates.
pub fn collection_centers(ship: &crate::objects::ship::Ship, centers: &mut impl Extend<Vector>) {
    use crate::utilities::vector_math::RotValue;

    let object = &ship.craft.object;
    let (sin, cos) = (-object.rotation).sin_cos();
    let inverse = RotValue { sin, cos };
    ship.craft.with_hitboxes(|colliders| {
        centers.extend(
            colliders
                .iter()
                .filter(|collider| collider.catches)
                .map(|collider| inverse.rotate(collider.pose.position - object.position)),
        );
    });
}
pub fn eligible(item: &GameObject) -> bool {
    item.item && !item.dead && !item.buried && item.message.is_none() && item.unlock.is_empty()
}

pub enum PickupRequirement {
    Any,
    Within(f64),
}

#[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
#[derive(Clone, Copy, serde::Serialize)]
pub(crate) struct PickupForecast {
    hatch: Option<Vector>,
    aim_offset: f64,
    arrives: bool,
    safe: bool,
    duration: f64,
    closest: f64,
    impact: f64,
    catch_mount: Option<usize>,
    other_catches: usize,
    item_end: Vector,
    item_end_velocity: Vector,
    ship_end: Vector,
    ship_end_velocity: Vector,
    held_controls: Option<HeldControls>,
    pub(crate) next_phase_tick: Option<u64>,
}

#[derive(Clone, Copy)]
pub(super) struct HatchPass {
    item: i64,
    controls: HeldControls,
    starts_at: u64,
    ends_at: u64,
}

pub(in crate::npc) struct VerifiedPickup {
    pub controls: (f64, f64),
    pub seconds: f64,
}

impl HatchPass {
    fn new(item: i64, controls: HeldControls, seconds: f64, context: FlightContext<'_>) -> Self {
        Self {
            item,
            controls,
            starts_at: context.tick,
            ends_at: context.tick + ((seconds + 0.1) / context.simulation_step).ceil() as u64,
        }
    }

    fn verify(
        self,
        context: FlightContext<'_>,
        forecast: &ContactForecast<'_>,
        deadline: f64,
    ) -> Option<(HeldControls, ContactPrediction)> {
        if self.item != forecast.target().id || context.tick >= self.ends_at {
            return None;
        }
        let controls = self.remaining(context.tick, context.simulation_step);
        let horizon = (self.ends_at - context.tick) as f64 * context.simulation_step;
        let path = forecast.held_motion(controls, horizon.min(deadline))?;
        (path.safe && path.arrived && path.seconds < deadline).then_some((controls, path))
    }

    fn remaining(self, tick: u64, step: f64) -> HeldControls {
        let elapsed = tick.saturating_sub(self.starts_at) as f64 * step;
        self.controls.remaining(elapsed)
    }

    fn phase_tick(self, step: f64) -> Option<u64> {
        self.controls.phase_tick(self.starts_at, step)
    }
}

pub(in crate::npc) fn continuing_pickup_pass(
    ship: ShipMotion,
    offset: Vector,
    relative: Vector,
) -> bool {
    let direction = offset.normalized();
    offset.length_squared() <= (ship.radius * 3.8).powi(2)
        && relative.length_squared() <= 88.0_f64.powi(2)
        && relative.dot(direction) > 12.0
        && relative.cross(direction).abs() < 34.0
}

pub(in crate::npc) fn nearby_pickup_pass(
    ship: ShipMotion,
    offset: Vector,
    relative: Vector,
) -> bool {
    offset.length_squared() <= (ship.radius * 2.7).powi(2)
        && relative.length_squared() <= 48.0_f64.powi(2)
}

impl Pilot {
    /// Skip building a contact scene for a new pass outside the pickup
    /// envelope or on retry delay. Always recheck committed and moving passes.
    pub(in crate::npc) fn pickup_due(
        &self,
        context: FlightContext<'_>,
        target: &GameObject,
        shared: bool,
    ) -> bool {
        let ship = context.ship;
        let offset = target.position - ship.position;
        let relative = ship.velocity - target.velocity;
        if self.held_pickup_target(context.tick) == Some(target.id)
            || continuing_pickup_pass(ship, offset, relative)
        {
            return true;
        }
        let deferred = shared
            && self
                .pickup_retry
                .is_some_and(|(id, tick)| id == target.id && context.tick < tick);
        !deferred && nearby_pickup_pass(ship, offset, relative)
    }

    pub(in crate::npc) fn held_pickup_target(&self, tick: u64) -> Option<i64> {
        self.hatch_pass
            .filter(|pass| tick < pass.ends_at)
            .map(|pass| pass.item)
    }

    pub(in crate::npc) fn pickup_phase_due(&self, item: i64, tick: u64, step: f64) -> bool {
        self.hatch_pass.is_some_and(|pass| {
            pass.item == item && tick < pass.ends_at && pass.phase_tick(step) == Some(tick)
        })
    }

    pub(in crate::npc) fn select_pickup_hatch(&mut self, forecast: &mut ContactForecast<'_>) {
        let item = forecast.target().id;
        if let Some((id, center)) = self.pickup_hatch
            && id == item
            && let Some(&installed) = forecast
                .centers()
                .iter()
                .find(|current| current.distance_squared(center) < 0.01)
        {
            forecast.pickup_center = Some(installed);
        }
        self.pickup_hatch = forecast.pickup_center.map(|center| (item, center));
    }

    pub(in crate::npc) fn defer_pickup(&mut self, context: FlightContext<'_>, item: i64) {
        self.pickup_retry = Some((
            item,
            context.tick + (1.6 / context.simulation_step).round() as u64,
        ));
    }

    /// Check only the chosen maneuver. A blocked pass goes back to ordinary
    /// avoidance or clearance without trying more thrusts, turns or items.
    pub(in crate::npc) fn verified_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &ContactForecast<'_>,
        requirement: PickupRequirement,
    ) -> Option<VerifiedPickup> {
        let deadline = match requirement {
            PickupRequirement::Any => f64::INFINITY,
            PickupRequirement::Within(seconds) if seconds > context.simulation_step => seconds,
            PickupRequirement::Within(_) => return None,
        };
        let target = forecast.target();
        if let Some(pass) = self
            .hatch_pass
            .filter(|pass| pass.item == target.id && context.tick < pass.ends_at)
        {
            let pass = pass.verify(context, forecast, deadline);
            if pass.is_none() && matches!(requirement, PickupRequirement::Any) {
                self.hatch_pass = None;
            }
            return pass.map(|(controls, path)| VerifiedPickup {
                controls: controls.initial,
                seconds: path.seconds,
            });
        }
        let ship = context.ship;
        let offset = target.position - ship.position;
        let relative = ship.velocity - target.velocity;
        if !nearby_pickup_pass(ship, offset, relative)
            && !continuing_pickup_pass(ship, offset, relative)
        {
            return None;
        }
        let plan = intercept(ship, forecast, context.simulation_step)?;
        let path = forecast.held_motion(
            plan.controls,
            (plan.seconds + 0.45)
                .min(COLLECTION_APPROACH_TIME)
                .min(deadline),
        )?;
        if !path.safe || !path.arrived || path.seconds >= deadline {
            return None;
        }
        self.pickup_hatch = Some((target.id, plan.center));
        self.hatch_pass = Some(HatchPass::new(
            target.id,
            plan.controls,
            path.seconds,
            context,
        ));
        Some(VerifiedPickup {
            controls: plan.controls.initial,
            seconds: path.seconds,
        })
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(in crate::npc) fn verified_pickup_plan(&self) -> &'static str {
        if self
            .hatch_pass
            .is_some_and(|pass| pass.controls.initial.1 == 0.0)
        {
            "Holding course through the hatch"
        } else {
            "Turning to intercept the moving item"
        }
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(in crate::npc) fn record_pickup_forecast(
        &mut self,
        context: FlightContext<'_>,
        forecast: Option<&ContactForecast<'_>>,
        controls: (f64, f64),
    ) {
        let ship = context.ship;
        self.pickup_forecast = forecast
            .filter(|forecast| {
                self.careful
                    && ship.position.distance(forecast.target().position) < ship.radius * 4.0
            })
            .and_then(|forecast| {
                let pass = self.hatch_pass.filter(|pass| {
                    pass.item == forecast.target().id && context.tick < pass.ends_at
                });
                let prediction = if let Some(pass) = pass {
                    let remaining = pass.remaining(context.tick, context.simulation_step);
                    let horizon = (pass.ends_at.saturating_sub(context.tick)) as f64
                        * context.simulation_step;
                    forecast.held_motion(remaining, horizon)?
                } else {
                    forecast.predict(controls.0, controls.1, 2.1, 0.0)?
                };
                let hatch = self
                    .pickup_hatch
                    .filter(|(id, _)| *id == forecast.target().id)
                    .map(|(_, center)| center)
                    .or(forecast.pickup_center);
                Some(PickupForecast {
                    hatch,
                    aim_offset: hatch
                        .filter(|_| pass.is_some_and(|p| p.controls.initial.1 != 0.0))
                        .map_or(0.0, |center| hatch_offset(forecast, center)),
                    arrives: prediction.arrived,
                    safe: prediction.safe,
                    duration: prediction.seconds,
                    closest: prediction.closest_distance,
                    impact: prediction.pickup_impact,
                    catch_mount: prediction.catch_mount,
                    other_catches: prediction.additional_catches.len(),
                    item_end: prediction.target.position,
                    item_end_velocity: prediction.target.velocity,
                    ship_end: prediction.ship.position,
                    ship_end_velocity: prediction.ship.velocity,
                    held_controls: pass
                        .map(|pass| pass.remaining(context.tick, context.simulation_step)),
                    next_phase_tick: pass
                        .and_then(|pass| pass.phase_tick(context.simulation_step))
                        .filter(|&tick| tick > context.tick),
                })
            });
    }
}

#[cfg(test)]
#[test]
fn verified_curve_keeps_its_counterturn_only_while_the_catch_is_safe() {
    use crate::npc::test_support::{Fixture, add_mined_gold};
    use crate::simulation::game_object::ObjectProperties;
    use crate::specs::Catalog;
    use std::sync::Arc;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let world = &mut fixture.running.world;
    let item = world.ids.entity();
    add_mined_gold(
        world,
        item,
        ObjectProperties {
            position: Vector::new(-74.74085, 67.96015),
            rotation: 2.26479,
            ..Default::default()
        },
    );
    let ship = fixture.ship_mut(id);
    ship.craft.object.rotation = 2.27398;
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    fixture.warm_up();
    // Seed 25, at the turn reversal 144.47 seconds into the flight.
    let ship = fixture.ship_mut(id);
    ship.craft.object.velocity = Vector::new(-9.8403, -26.96754);
    ship.craft.object.spin = -3.0;
    let motion = ShipMotion::from_ship(ship, &catalog, ship.craft.object.radius);
    let forecast = pickup_forecast(&fixture.running, motion, id, item, true).unwrap();
    let context = FlightContext {
        ship: motion,
        rules: catalog.npc_movement,
        tick: 24,
        simulation_step: catalog.simulation.simulation_step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    let damaged = ShipMotion {
        maximum_turn_rate: 0.001,
        rotation: 0.0,
        spin: 0.0,
        velocity: Vector::ZERO,
        ..motion
    };
    assert!(intercept(damaged, &forecast, context.simulation_step).is_none());
    let counterturn = (0.30, 0.2336);
    let pass = HatchPass {
        item,
        controls: HeldControls {
            initial: (0.11, -1.0),
            after: Some((0.8, counterturn)),
        },
        starts_at: 0,
        ends_at: 74,
    };
    let (controls, path) = pass.verify(context, &forecast, f64::INFINITY).unwrap();
    assert_eq!(controls.initial, counterturn);
    let horizon = (pass.ends_at - context.tick) as f64 * context.simulation_step;
    assert!(!forecast.reliable_held_pickup(&path, controls, horizon + 0.25));
    assert!(pass.verify(context, &forecast, 0.5).is_none());
}

#[cfg(test)]
#[test]
fn pickup_changes_phase_on_the_tick_the_forecast_used() {
    let step = 1.0 / 30.0;
    let pass = HatchPass {
        item: 7,
        controls: HeldControls {
            initial: (0.0, -0.85),
            after: Some((0.35, (0.4, 0.0))),
        },
        starts_at: 50,
        ends_at: 90,
    };
    let pilot = Pilot {
        hatch_pass: Some(pass),
        ..Pilot::miner()
    };
    assert!(!pilot.pickup_phase_due(7, 60, step));
    assert!(pilot.pickup_phase_due(7, 61, step));
    assert_eq!(pass.remaining(61, step).initial, (0.4, 0.0));
    assert!(!pilot.pickup_phase_due(7, 62, step));
    assert!(!pilot.pickup_phase_due(8, 61, step));
}

pub(in crate::npc) fn collection_hatch_open(ship: ShipMotion, movement: &Movement) -> bool {
    movement.collect
        && !movement.guard_collection_departure
        && pickup_hatch_in_range(ship, movement.position, movement.velocity)
}

pub(in crate::npc) fn pickup_hatch_in_range(
    ship: ShipMotion,
    position: Vector,
    velocity: Vector,
) -> bool {
    let offset = position - ship.position;
    let closing = (ship.velocity - velocity).dot(offset.normalized()).max(0.0);
    offset.length_squared() <= (ship.radius * 3.8 + closing * 0.35).powi(2)
}

pub(in crate::npc) fn pickup_centers(running: &RunningWorld, id: i64) -> SmallVec<[Vector; 4]> {
    let mut centers = SmallVec::new();
    let Some(ship) = running.world.entity(id).and_then(as_ship) else {
        return centers;
    };
    collection_centers(ship, &mut centers);
    centers
}

pub(in crate::npc) fn pickup_forecast(
    running: &RunningWorld,
    ship: ShipMotion,
    id: i64,
    item: i64,
    opening: bool,
) -> Option<ContactForecast<'_>> {
    let centers = pickup_centers(running, id);
    let mut forecast = contact_forecast(running, ship, id, item, false, &centers)?;
    if opening {
        project_pickup(running, id, &mut forecast);
    }
    Some(forecast)
}
