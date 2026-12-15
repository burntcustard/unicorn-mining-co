//! Cargo pickup recovery, candidate forecasts, and departure scoring.

use smallvec::SmallVec;

use crate::npc::shared::flight_recovery::approach_thrust_limit;
use crate::npc::shared::forecast_contact::{COLLECTION_TURN_GAIN, ContactForecast};
use crate::npc::shared::forecast_contact::{
    ContactPrediction, HeldControls, PickupForecastLimit, contact_forecast, pickup_turn,
    project_pickup,
};
use crate::npc::shared::forecast_motion::{
    PREDICTION_STEP, PredictionOptions, Predictor, ShipMotion,
};
use crate::npc::shared::perception::Obstacle;
use crate::npc::shared::pilot::Pilot;
use crate::npc::shared::pilot::{FlightContext, Movement, direction_of};
use crate::npc::shared::route_pickup::pickup_departure_time;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::steering::{Avoidance, heading_error, turn_command};
use crate::simulation::game_object::GameObject;
use crate::simulation::running_world::RunningWorld;
use crate::specs::NpcMovement;
use crate::utilities::vector::Vector;

pub const COLLECTION_APPROACH_TIME: f64 = 4.0;
const COLLECTION_PREDICTION_TIME: f64 = 2.1;
const PIVOT_SPEED: f64 = 22.0;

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
    movement: &Movement,
    obstacles: &[Obstacle],
    forecast: &ContactForecast<'_>,
) -> (f64, f64) {
    let target = forecast.target();
    let offset = target.position - ship.position;
    let bearing = offset.y.atan2(offset.x);
    let careful_pickup = forecast.rocks || forecast.precise_pickup;
    let gain = if careful_pickup {
        1.8
    } else {
        COLLECTION_TURN_GAIN
    };
    let direct = turn_command(
        heading_error(bearing - ship.rotation),
        ship.maximum_turn_rate,
        gain,
    );
    let (approach_thrust, desired) = if careful_pickup {
        forecast.pickup_controls()
    } else {
        (1.0, direct)
    };
    // Evaluate attainable changes in rotation against the same contact model
    // that selects the hatch pass. This avoids alternating full-lock turns.
    let turns = [desired, 0.0, -1.0, 1.0].map(|turn| {
        if careful_pickup {
            crate::npc::shared::forecast_contact::pickup_turn(ship, turn)
        } else {
            turn
        }
    });
    let maximum_thrust = if careful_pickup {
        approach_thrust_limit(ship, rules, obstacles, 1.0)
    } else {
        1.0
    }
    .min(forecast.pickup_thrust_limit());
    let (mut best, mut best_thrust, mut best_turn) = (f64::INFINITY, 0.0, desired);
    for (index, turn) in turns.into_iter().enumerate() {
        if turns[..index]
            .iter()
            .any(|&previous| (previous - turn).abs() < 0.001)
        {
            continue;
        }
        let thrusts = [approach_thrust.min(maximum_thrust), 0.0, maximum_thrust];
        for (index, thrust) in thrusts.into_iter().enumerate() {
            if thrusts[..index].contains(&thrust) {
                continue;
            }
            let horizon = COLLECTION_PREDICTION_TIME.min(if forecast.precise_pickup {
                best.max(0.25) + 1.0
            } else {
                best
            });
            let Some(prediction) = forecast.predict(thrust, turn, horizon, 0.0) else {
                let thrust = if recovery_constrained(ship, target.position, obstacles) {
                    0.0
                } else {
                    1.0
                };
                return avoidance.avoid(
                    ship,
                    rules,
                    direction_of(bearing),
                    thrust,
                    desired,
                    obstacles,
                );
            };
            if !prediction.safe {
                continue;
            }
            let arrives = prediction.arrived
                && (!forecast.precise_pickup
                    || forecast.reliable_pickup(&prediction, (thrust, turn), horizon));
            let score = if arrives {
                let departure =
                    pickup_departure_time(ship, &prediction.ship, &movement.next_positions);
                prediction.seconds + 0.25 * departure
                    - forecast.additional_pickup_savings(&prediction, &movement.next_positions)
            } else {
                // Favor a pass that brings a real hatch near the item, with the
                // endpoint favoring control over a fast overshoot.
                let knocked_away = if forecast.precise_pickup && prediction.pickup_impact > 8.0 {
                    60.0 + prediction.pickup_impact
                } else {
                    0.0
                };
                1000.0
                    + (0.75 * prediction.closest_distance + 0.25 * prediction.distance)
                    + knocked_away
            };
            let change = if careful_pickup {
                // Among similarly good passes, prefer a steady approach along the
                // hatch bearing over steering hard for a marginally earlier contact.
                (turn - desired).abs()
                    * if arrives {
                        0.3
                    } else {
                        ship.model_radius * 0.4
                    }
            } else {
                0.0
            };
            let score = score + change;
            if score < best {
                best = score;
                best_thrust = thrust;
                best_turn = turn;
            }
        }
    }
    if best.is_infinite() {
        return avoidance.avoid(ship, rules, direction_of(bearing), 0.0, desired, obstacles);
    }
    let remaining = obstacles
        .iter()
        .filter(|obstacle| !forecast.source_ids().any(|id| id == obstacle.entity_id));
    let heading = ship.rotation + best_turn * ship.maximum_turn_rate / gain;
    avoidance.avoid(
        ship,
        rules,
        direction_of(heading),
        best_thrust,
        best_turn,
        remaining,
    )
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

#[derive(Clone, Copy)]
pub(super) struct HatchAim {
    center: Vector,
    offset: f64,
}

pub(in crate::npc) struct VerifiedPickup {
    pub controls: (f64, f64),
    pub seconds: f64,
    score: f64,
}

struct PickupCandidate {
    controls: HeldControls,
    seconds: f64,
    cost: f64,
    score: f64,
    arrives: bool,
}

impl PickupCandidate {
    fn verified(self) -> VerifiedPickup {
        VerifiedPickup {
            controls: self.controls.initial,
            seconds: self.seconds,
            score: self.score,
        }
    }
}

fn pickup_exit_time(ship: ShipMotion, future: &GameObject, next: &[Vector]) -> f64 {
    // Allow for the drift while the pilot lines up the next hatch pass.
    let after_coast = future.position.add_scaled(future.velocity, 0.65);
    next.iter()
        .filter(|&&point| {
            point.distance_squared(future.position) < (ship.model_radius * 8.0).powi(2)
        })
        .map(|&point| {
            let before = point - future.position;
            let after = point - after_coast;
            let moving_away = (after.length() - before.length()).max(0.0);
            let overshoot = (-after.dot(before.normalized())).max(0.0);
            (moving_away + overshoot * 0.5) / 50.0
        })
        .reduce(f64::min)
        .unwrap_or(0.0)
}

fn pickup_time_cost(ship: ShipMotion, future: &GameObject, seconds: f64, next: &[Vector]) -> f64 {
    seconds
        + 0.25 * pickup_departure_time(ship, future, next)
        + 0.72 * pickup_exit_time(ship, future, next)
}

fn pickup_score(
    ship: ShipMotion,
    forecast: &ContactForecast<'_>,
    path: &ContactPrediction,
    next: &[Vector],
) -> f64 {
    pickup_time_cost(ship, &path.ship, path.seconds, next)
        - forecast.additional_pickup_savings(path, next)
}

fn has_nearby_pickup(ship: ShipMotion, position: Vector, next: &[Vector]) -> bool {
    let range = (ship.model_radius * 8.0).powi(2);
    next.iter()
        .any(|&point| point.distance_squared(position) < range)
}

fn control_bits((thrust, turn): (f64, f64)) -> (u64, u64) {
    (thrust.to_bits(), turn.to_bits())
}

/// Search short arcs that can swing an installed hatch past the item.
fn search_pickup_turns(
    context: FlightContext<'_>,
    forecast: &mut ContactForecast<'_>,
    limit: f64,
    destinations: &[Vector],
    deadline: f64,
) -> Option<(Vector, PickupCandidate)> {
    let center = *forecast.centers().first()?;
    // Held controls check every hatch in the same simulation. The selected
    // center only guides steering when we return to following the item.
    forecast.pickup_center = forecast.centers().last().copied();
    let ship = context.ship;
    let drive = limit.clamp(0.22, 0.55);
    let interval = context.rules.decision_interval.max(context.simulation_step);
    let decision_time = |seconds: f64| (seconds / interval).round().max(1.0) * interval;
    let full_horizon = 2.8_f64;
    let horizon = full_horizon.min(deadline);
    let maximum_savings = forecast.maximum_pickup_savings(destinations);
    let shared = forecast.shared_search;
    let mut tried = SmallVec::<[_; 26]>::new();
    let mut failed_initial_inputs = SmallVec::<[_; 8]>::new();
    let mut evaluate = |controls: HeldControls, best: &mut Option<PickupCandidate>| {
        // Clamping the turn or quantizing its duration can reproduce an
        // earlier candidate. It cannot improve on the best path already seen.
        let initial = control_bits(controls.initial);
        let initial_until = controls
            .after
            .map_or(horizon, |(delay, _)| delay.min(horizon));
        let key = (
            initial,
            controls
                .after
                .map(|(seconds, input)| (seconds.to_bits(), control_bits(input))),
        );
        if tried.contains(&key)
            || failed_initial_inputs
                .iter()
                .any(|&(earlier, failed_at)| earlier == initial && failed_at < initial_until)
        {
            return;
        }
        tried.push(key);
        let path = if let Some(winner) = best
            .as_ref()
            .filter(|best| best.arrives && best.cost.is_finite())
        {
            forecast.held_competitive_pickup(
                controls,
                horizon,
                PickupForecastLimit {
                    latest_catch: winner.cost + maximum_savings,
                    can_improve: &|future, seconds, impact| {
                        let optimistic = pickup_time_cost(ship, future, seconds, destinations)
                            - maximum_savings
                            + impact * 0.06;
                        !optimistic.is_finite() || optimistic.total_cmp(&winner.cost).is_lt()
                    },
                },
            )
        } else {
            forecast.held_motion(controls, horizon)
        };
        let Some(path) = path else {
            return;
        };
        if !path.safe {
            if let Some(failed_at) = path.initial_input_failure_time {
                failed_initial_inputs.push((initial, failed_at));
            }
            return;
        }
        let arrives =
            path.seconds < deadline && forecast.reliable_held_pickup(&path, controls, full_horizon);
        let score = if arrives {
            pickup_score(ship, forecast, &path, destinations)
        } else {
            (path.closest_distance + 0.4 * path.distance) / ship.model_radius
        };
        let cost = score + path.pickup_impact * 0.06;
        if best.as_ref().is_none_or(|winner| {
            if arrives == winner.arrives {
                cost.total_cmp(&winner.cost).is_lt()
            } else {
                arrives
            }
        }) {
            *best = Some(PickupCandidate {
                controls,
                cost,
                score,
                seconds: path.seconds,
                arrives,
            });
        }
    };
    let mut best = None;
    for turn in [-0.73, 0.0, 0.73] {
        for delay in [0.35, 0.75] {
            let controls = HeldControls {
                initial: (drive * 0.22, turn),
                after: Some((decision_time(delay), (drive * 0.6, turn * -0.32))),
            };
            evaluate(controls, &mut best);
        }
    }
    let clamp_input =
        |(thrust, turn): (f64, f64)| (thrust.clamp(0.0, drive), turn.clamp(-1.0, 1.0));
    let probe = |initial, delay: f64, following| HeldControls {
        initial: clamp_input(initial),
        after: Some((decision_time(delay.clamp(0.2, 1.2)), clamp_input(following))),
    };
    for step in [1.0, 0.5] {
        // In a busy field, refine a missed approach but keep a verified
        // catch instead of trying ten more variations on the same turn.
        if shared && best.as_ref()?.arrives {
            break;
        }
        let controls = best.as_ref()?.controls;
        let initial = controls.initial;
        let Some((delay, following)) = controls.after else {
            break;
        };
        for scale in [-step, step] {
            let (thrust, turn) = initial;
            let (drive_out, turn_out) = following;
            for controls in [
                probe((thrust, turn + scale * 0.4), delay, following),
                probe(initial, delay + scale * 0.24, following),
                probe((thrust + scale * drive * 0.26, turn), delay, following),
                probe(initial, delay, (drive_out + scale * drive * 0.35, turn_out)),
                probe(initial, delay, (drive_out, turn_out + scale * 0.38)),
            ] {
                evaluate(controls, &mut best);
            }
        }
    }
    let best = best?;
    best.arrives.then_some((center, best))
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
        // The original turn already passed the input-variation checks. While
        // drifting away from slow ore in open space, changing that turn can
        // lose a catch that the actual controls still make safely.
        let item = forecast.target();
        let drift = context.ship.velocity - item.velocity;
        let turning_back = !forecast.rocks
            && item.velocity.length_squared() < 8.0_f64.powi(2)
            && drift.length_squared() > PIVOT_SPEED.powi(2)
            && drift.dot(item.position - context.ship.position) < 0.0;
        // A verified curve depends on reversing the turn at the planned tick.
        // Keep checking the actual path for a safe catch. Perturbing the
        // second input here can cancel the turn halfway through the pass.
        let completing_curve = self.controls.after.is_some_and(|(_, (_, turn))| {
            turn * self.controls.initial.1 < 0.0 && controls.after.is_none()
        });
        (path.seconds < deadline
            && path.safe
            && path.arrived
            && (turning_back
                || completing_curve
                || forecast.reliable_held_pickup(&path, controls, horizon + 0.25)))
        .then_some((controls, path))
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

fn nearby_pickup_pass(ship: ShipMotion, offset: Vector, relative: Vector) -> bool {
    offset.length_squared() <= (ship.radius * 2.7).powi(2)
        && relative.length_squared() <= 48.0_f64.powi(2)
}

impl Pilot {
    /// Skip building a contact scene for a new pass outside the search
    /// envelope or on retry delay. Always recheck committed and moving passes.
    pub(in crate::npc) fn pickup_search_due(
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
                .retry_pickup_search
                .iter()
                .any(|&(id, tick)| id == target.id && context.tick < tick);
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
        if let Some((id, aim)) = self.pickup_hatch
            && id == item
            && let Some(&installed) = forecast
                .centers()
                .iter()
                .find(|current| current.distance_squared(aim.center) < 0.01)
        {
            forecast.pickup_center = Some(installed);
            forecast.pickup_offset = aim.offset;
        }
        self.pickup_hatch = forecast.pickup_center.map(|center| {
            (
                item,
                HatchAim {
                    center,
                    offset: forecast.pickup_offset,
                },
            )
        });
    }

    /// Compare full approaches to both installed hatches before an estimate
    /// based on a hull-sized gap sends the miner back to the drill.
    pub(in crate::npc) fn verified_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        next_positions: &[Vector],
    ) -> Option<VerifiedPickup> {
        self.search_pickup(context, forecast, next_positions, f64::INFINITY)
    }

    fn search_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        next_positions: &[Vector],
        deadline: f64,
    ) -> Option<VerifiedPickup> {
        let ship = context.ship;
        let target = forecast.target();
        let offset = target.position - ship.position;
        let relative = ship.velocity - target.velocity;
        let nearby = nearby_pickup_pass(ship, offset, relative);
        // Evaluate a ship already on a pickup pass before braking it to the
        // speed needed to pivot in place. Test the real hatch and hull at speed.
        let continuing_pass = continuing_pickup_pass(ship, offset, relative);
        let item = target.id;
        let held = self
            .hatch_pass
            .filter(|pass| pass.item == item && context.tick < pass.ends_at);
        if let Some(pass) = held {
            if let Some((controls, path)) = pass.verify(context, forecast, deadline) {
                self.select_pickup_hatch(forecast);
                return Some(VerifiedPickup {
                    controls: controls.initial,
                    seconds: path.seconds,
                    score: pickup_score(ship, forecast, &path, next_positions),
                });
            }
            self.hatch_pass = None;
        }
        // A pass that was already checked can accelerate beyond the starting
        // envelope. Revalidate it before closing a hatch in front of the ore.
        if !nearby {
            if !continuing_pass {
                return None;
            }
            let spin = (ship.spin / ship.maximum_turn_rate.max(0.01)).clamp(-1.0, 1.0);
            let turns = [0.0, spin * 0.5, -0.09, 0.09];
            for (index, &turn) in turns.iter().enumerate() {
                if turns[..index].contains(&turn) {
                    continue;
                }
                let controls =
                    HeldControls::coast_after((0.0, turn), context.rules.decision_interval * 2.0);
                let horizon = 2.5_f64;
                if let Some(path) = forecast.held_motion(controls, horizon.min(deadline))
                    && path.seconds < deadline
                    && forecast.reliable_held_pickup(&path, controls, horizon)
                {
                    self.hatch_pass = Some(HatchPass::new(item, controls, path.seconds, context));
                    return Some(VerifiedPickup {
                        controls: controls.initial,
                        seconds: path.seconds,
                        score: pickup_score(ship, forecast, &path, next_positions),
                    });
                }
            }
        }
        // Keep checking fast or committed passes and time-limited opportunities.
        let shared = forecast.shared_search && held.is_none() && !continuing_pass;
        let previous = self.pickup_hatch.filter(|(id, _)| *id == item);
        let limit = approach_thrust_limit(ship, context.rules, context.obstacles, 1.0)
            .min(forecast.pickup_thrust_limit());
        let followup = forecast.has_close_pickup_followup(next_positions);
        if nearby
            && followup
            && let Some(pickup) =
                self.paired_pickup(context, forecast, next_positions, limit, deadline)
        {
            return Some(pickup);
        }
        let slower_pass = has_nearby_pickup(ship, target.position, next_positions);
        let maximum_savings = forecast.maximum_pickup_savings(next_positions);
        struct Approach {
            cost: f64,
            aim: HatchAim,
            pickup: Option<VerifiedPickup>,
        }
        let full_horizon = 2.8_f64;
        let horizon = full_horizon.min(deadline);
        let mut best: Option<Approach> = None;
        let mut within_reach = !forecast.shared_search;
        let mut failed_first_inputs = SmallVec::<[_; 8]>::new();
        // With one aim per hatch, leave room for the ore to clear the wing.
        // Aiming at the center can send it straight into the leading edge.
        let first = if shared { 0.92 } else { 0.0 };
        for fraction in [first, 0.44, 0.72] {
            for index in 0..forecast.centers().len() {
                let center = forecast.centers()[index];
                let offset = forecast.outboard_offset(center, fraction);
                if fraction != 0.0 && offset == 0.0 {
                    continue;
                }
                forecast.pickup_center = Some(center);
                forecast.pickup_offset = offset;
                let (thrust, turn) = forecast.pickup_controls();
                let drive = thrust.min(limit);
                let controls = [(drive * 0.55, turn), (drive, turn), (0.0, turn), (0.0, 0.0)];
                let controls = &controls[usize::from(!slower_pass)..];
                let switch = if previous.is_some_and(|(_, last)| {
                    last.center.distance_squared(center) > 0.01
                        || (last.offset - offset).abs() > 0.01
                }) {
                    0.18
                } else {
                    0.0
                };
                for (index, &command) in controls.iter().enumerate() {
                    let key = control_bits(command);
                    if failed_first_inputs.contains(&key)
                        || controls[..index]
                            .iter()
                            .any(|&earlier| control_bits(earlier) == key)
                    {
                        continue;
                    }
                    let winner = best.as_ref().filter(|best| best.pickup.is_some());
                    let path = if let Some(best) = winner {
                        // Even a perfect exit can only save the bonus for extra catches.
                        forecast.predict_competitive_pickup(
                            command,
                            horizon,
                            PickupForecastLimit {
                                latest_catch: best.cost + maximum_savings - switch,
                                can_improve: &|future, seconds, impact| {
                                    let optimistic_cost =
                                        pickup_time_cost(ship, future, seconds, next_positions)
                                            - maximum_savings
                                            + switch
                                            + impact * 0.04;
                                    optimistic_cost < best.cost
                                },
                            },
                        )
                    } else {
                        forecast.predict(command.0, command.1, horizon, 0.0)
                    };
                    let Some(path) = path else {
                        continue;
                    };
                    if !path.safe {
                        // The aim only affects steering after the first held input.
                        if path.initial_input_failure_time.is_some() {
                            failed_first_inputs.push(key);
                        }
                        continue;
                    }
                    within_reach |= path.closest_distance < ship.model_radius;
                    let aim = HatchAim { center, offset };
                    let cost = |score: f64| score + switch + path.pickup_impact * 0.04;
                    if path.arrived && path.seconds < deadline {
                        let score = pickup_score(ship, forecast, &path, next_positions);
                        let cost = cost(score);
                        if winner.is_none_or(|best| cost < best.cost)
                            && forecast.reliable_pickup(&path, command, full_horizon)
                        {
                            best = Some(Approach {
                                cost,
                                aim,
                                pickup: Some(VerifiedPickup {
                                    controls: command,
                                    seconds: path.seconds,
                                    score,
                                }),
                            });
                            continue;
                        }
                    }
                    // A miss can guide steering only until we have a verified catch.
                    if winner.is_none() {
                        let gap = path.closest_distance * 0.8 + path.distance * 0.2;
                        let cost = cost(10.0 + gap / ship.model_radius);
                        if best.as_ref().is_none_or(|best| cost < best.cost) {
                            best = Some(Approach {
                                cost,
                                aim,
                                pickup: None,
                            });
                        }
                    }
                }
            }
            if shared
                || best
                    .as_ref()
                    .and_then(|best| best.pickup.as_ref())
                    .is_some_and(|pass| !followup || pass.seconds <= 0.8)
            {
                break;
            }
        }
        if let Some(Approach { aim, pickup, .. }) = best
            && (nearby || pickup.is_some())
        {
            forecast.pickup_center = Some(aim.center);
            forecast.pickup_offset = aim.offset;
            self.pickup_hatch = Some((item, aim));
            if pickup.is_some() {
                self.hatch_pass = None;
                return pickup;
            }
        }
        if shared {
            // Keep the primary item and both alternatives. Otherwise testing the
            // next piece immediately forgets a miss on the previous one.
            self.retry_pickup_search.rotate_right(1);
            self.retry_pickup_search[0] = (
                item,
                context.tick + (1.6 / context.simulation_step).round() as u64,
            );
        }
        // A pivot sweeps the hatch across the hull. In a busy field, keep
        // approaching if every safe pass still leaves a wider gap than that.
        if nearby && within_reach {
            self.pivot_pickup(context, forecast, limit, next_positions, deadline)
        } else {
            None
        }
    }

    pub(in crate::npc) fn verified_pickup_before(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        next: &[Vector],
        seconds: f64,
    ) -> Option<VerifiedPickup> {
        if seconds <= context.simulation_step || seconds.is_nan() {
            return None;
        }
        let committed = (self.pickup_hatch, self.hatch_pass, self.pivot_retry);
        let aim = (forecast.pickup_center, forecast.pickup_offset);
        let catch = self
            .search_pickup(context, forecast, next, seconds)
            .filter(|pickup| pickup.score.is_finite() && pickup.seconds < seconds);
        if catch.is_none() {
            (self.pickup_hatch, self.hatch_pass, self.pivot_retry) = committed;
            (forecast.pickup_center, forecast.pickup_offset) = aim;
        }
        catch
    }

    // Steering toward either item alone can swing the opposite wing into
    // the other one. Test one straight pass before searching individual aims.
    fn paired_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &ContactForecast<'_>,
        next: &[Vector],
        thrust: f64,
        deadline: f64,
    ) -> Option<VerifiedPickup> {
        let ship = context.ship;
        let forward = direction_of(ship.rotation);
        let offset = forecast.target().position - ship.position;
        let side = forward.cross(offset);
        if thrust <= 0.0
            || forward.dot(offset) <= 0.0
            || !forecast.centers().iter().any(|p| p.y < 0.0)
            || !forecast.centers().iter().any(|p| p.y > 0.0)
            || !next.iter().any(|&point| {
                let other = point - ship.position;
                forward.dot(other) > 0.0
                    && forward.cross(other) * side < 0.0
                    && other.length_squared() < (ship.model_radius * 3.0).powi(2)
            })
        {
            return None;
        }
        let controls = HeldControls::constant((thrust, 0.0));
        let horizon = deadline.min(1.2);
        let path = forecast.held_motion(controls, horizon)?;
        if path.seconds >= deadline
            || forecast.additional_pickup_savings(&path, next) == 0.0
            || !forecast.reliable_held_pickup(&path, controls, horizon)
        {
            return None;
        }
        self.hatch_pass = Some(HatchPass::new(
            forecast.target().id,
            controls,
            path.seconds,
            context,
        ));
        Some(VerifiedPickup {
            controls: controls.initial,
            seconds: path.seconds,
            score: pickup_score(ship, forecast, &path, next),
        })
    }

    fn pivot_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        limit: f64,
        next_positions: &[Vector],
        deadline: f64,
    ) -> Option<VerifiedPickup> {
        let item = forecast.target();
        let ship = context.ship;
        let slower_pass = has_nearby_pickup(ship, item.position, next_positions);
        let near =
            ship.position.distance_squared(item.position) <= (ship.model_radius * 2.15).powi(2);
        // Close enough to sweep the mouth past the item even with some
        // drift. Each candidate still has to catch with a clear hull sweep.
        let speed_limit = if near { 40.0 } else { PIVOT_SPEED };
        if (ship.velocity - item.velocity).length_squared() > speed_limit.powi(2)
            || self
                .pivot_retry
                .is_some_and(|(id, tick)| id == item.id && context.tick < tick)
        {
            return None;
        }
        self.pivot_retry = Some((
            item.id,
            context.tick + (0.6 / context.simulation_step).ceil() as u64,
        ));
        let mut best: Option<PickupCandidate> = None;
        let drives = [limit * 0.3, 0.0, limit * 0.6, limit];
        let drives = &drives[usize::from(!slower_pass)..];
        let maximum_savings = forecast.maximum_pickup_savings(next_positions);
        // A clean pivot can swing the opposite hatch into place without moving the bow.
        for turn in [-0.85, -0.45, 0.45, 0.85] {
            let turn_cost = f64::abs(turn) * 0.12;
            let mut failures = SmallVec::<[_; 2]>::new();
            for delay in [0.35, 0.7] {
                let mut tried = SmallVec::<[_; 4]>::new();
                for &drive in drives {
                    let plan = HeldControls {
                        initial: (0.0, turn),
                        after: Some((delay, (drive, 0.0))),
                    };
                    let full_horizon = best
                        .as_ref()
                        .map_or(2.6, |best| (best.seconds + 0.6).min(2.6));
                    let horizon = full_horizon.min(deadline);
                    let key = (drive.to_bits(), horizon.to_bits());
                    if tried.contains(&key)
                        || failures.iter().any(|&(failed_horizon, failed_at)| {
                            failed_horizon == horizon.to_bits() && failed_at < delay.min(horizon)
                        })
                    {
                        continue;
                    }
                    tried.push(key);
                    let winner = best.as_ref().map(|best| best.cost);
                    let can_improve = |future: &GameObject, seconds, impact| {
                        let optimistic = pickup_time_cost(ship, future, seconds, next_positions)
                            - maximum_savings
                            + impact * 0.06
                            + turn_cost;
                        winner.is_none_or(|winner| optimistic < winner)
                    };
                    let limit = winner.map(|winner| PickupForecastLimit {
                        latest_catch: winner + maximum_savings - turn_cost,
                        can_improve: &can_improve,
                    });
                    let path = match limit {
                        Some(limit) => forecast.held_competitive_pickup(plan, horizon, limit),
                        None => forecast.held_motion(plan, horizon),
                    };
                    let Some(path) = path else {
                        continue;
                    };
                    if !path.safe {
                        if let Some(failed_at) = path.initial_input_failure_time {
                            failures.push((horizon.to_bits(), failed_at));
                        }
                        continue;
                    }
                    let score = pickup_score(ship, forecast, &path, next_positions);
                    let cost = score + path.pickup_impact * 0.06 + turn_cost;
                    if winner.is_none_or(|best| cost < best)
                        && path.seconds < deadline
                        && forecast.reliable_held_pickup(&path, plan, full_horizon + 0.25)
                    {
                        best = Some(PickupCandidate {
                            controls: plan,
                            cost,
                            score,
                            seconds: path.seconds,
                            arrives: true,
                        });
                    }
                }
            }
        }
        let item = item.id;
        let plan = if let Some(best) = best {
            best
        } else {
            let (center, plan) =
                search_pickup_turns(context, forecast, limit, next_positions, deadline)?;
            forecast.pickup_center = Some(center);
            forecast.pickup_offset = 0.0;
            self.pickup_hatch = Some((
                item,
                HatchAim {
                    center,
                    offset: 0.0,
                },
            ));
            plan
        };
        self.hatch_pass = Some(HatchPass::new(item, plan.controls, plan.seconds, context));
        Some(plan.verified())
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(in crate::npc) fn verified_pickup_plan(&self) -> &'static str {
        let Some(pass) = self.hatch_pass else {
            return "Following a tested hatch approach";
        };
        let (thrust, turn) = pass.controls.initial;
        match pass.controls.after {
            None if turn == 0.0 && thrust > 0.0 => "Flying straight through a pair of items",
            Some((_, (0.0, 0.0))) if thrust == 0.0 && turn.abs() < 0.1 => {
                "Coasting through a tested hatch pass"
            }
            Some((_, (_, next_turn))) if next_turn.abs() > f64::EPSILON => {
                "Following a tested curve into the hatch"
            }
            _ => "Following a tested pivot and catch",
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
                let prediction = if let Some(pass) = self.hatch_pass {
                    let remaining = pass.remaining(context.tick, context.simulation_step);
                    let horizon = (pass.ends_at.saturating_sub(context.tick)) as f64
                        * context.simulation_step;
                    forecast.held_motion(remaining, horizon)?
                } else {
                    forecast.predict(controls.0, controls.1, 2.1, 0.0)?
                };
                Some(PickupForecast {
                    hatch: forecast.pickup_center,
                    aim_offset: forecast.pickup_offset,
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
                    held_controls: self
                        .hatch_pass
                        .map(|pass| pass.remaining(context.tick, context.simulation_step)),
                    next_phase_tick: self
                        .hatch_pass
                        .and_then(|pass| pass.phase_tick(context.simulation_step))
                        .filter(|&tick| tick > context.tick),
                })
            });
    }

    pub(in crate::npc) fn finish_close_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &ContactForecast<'_>,
        ordinary: (f64, f64),
    ) -> (f64, f64) {
        let ship = context.ship;
        let target = forecast.target();
        if let Some(pass) = self.hatch_pass.take()
            && let Some((controls, _)) = pass.verify(context, forecast, f64::INFINITY)
        {
            self.hatch_pass = Some(pass);
            return controls.initial;
        }
        if context.tick < self.hatch_pass_retry {
            return forecast.guard_pickup_controls(ordinary, true);
        }
        self.hatch_pass_retry = context.tick + (0.7 / context.simulation_step).round() as u64;
        if forecast
            .predict(ordinary.0, ordinary.1, 1.3, 0.0)
            .is_some_and(|path| forecast.reliable_pickup(&path, ordinary, 1.55))
        {
            return ordinary;
        }
        let mut best = None;
        let mut tried = SmallVec::<[_; 24]>::new();
        let mut consider =
            |best: &mut Option<(f64, HeldControls)>, controls: HeldControls, default_horizon| {
                let horizon = best.map_or(default_horizon, |(seconds, _)| seconds);
                // Clamped thrust and turn can produce the same pass. A faster
                // catch shortens the next simulation, so include its horizon.
                if controls.after.is_none() {
                    let key = (control_bits(controls.initial), horizon.to_bits());
                    if tried.contains(&key) {
                        return;
                    }
                    tried.push(key);
                }
                if let Some(path) = forecast.held_motion(controls, horizon)
                    && best.is_none_or(|(seconds, _)| path.seconds < seconds)
                    && forecast.reliable_held_pickup(&path, controls, horizon + 0.25)
                {
                    *best = Some((path.seconds, controls));
                }
            };
        let (approach, turn) = forecast.pickup_controls();
        let limit = approach_thrust_limit(ship, context.rules, context.obstacles, 1.0)
            .min(forecast.pickup_thrust_limit());
        for heading in [
            turn,
            0.0,
            turn - 0.22,
            turn + 0.22,
            turn - 0.45,
            turn + 0.45,
        ] {
            let heading = pickup_turn(ship, heading);
            for thrust in [0.0, approach.min(limit), limit * 0.5, limit] {
                let thrust = crate::npc::shared::steering::restart_thrust(ship, thrust);
                consider(&mut best, HeldControls::constant((thrust, heading)), 1.4);
            }
        }
        if best.is_none() && (ship.velocity - target.velocity).length_squared() <= 18.0_f64.powi(2)
        {
            // Pivot while coasting, then feed the side hatch along the new
            // bearing. Only use the sequence if it reaches the physical catch.
            for turn in [-0.55, -0.32, 0.32, 0.55] {
                for delay in [0.4, 0.6] {
                    for drive in [limit.min(0.34), limit.min(0.65)] {
                        let controls = HeldControls {
                            initial: (0.0, turn),
                            after: Some((delay, (drive, 0.0))),
                        };
                        consider(&mut best, controls, 2.0);
                    }
                }
            }
        }
        if let Some((seconds, controls)) = best {
            self.hatch_pass = Some(HatchPass::new(target.id, controls, seconds, context));
            controls.initial
        } else {
            forecast.guard_pickup_controls(ordinary, true)
        }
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
