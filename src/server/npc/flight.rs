//! Persistent pilot decisions for arrivals, detours, and passing attacks.

use crate::protocol::Input;
use crate::simulation::game_object::GameObject;
use crate::simulation::geometry::rotate_point;
use crate::specs::NpcMovement;
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;

use super::collection::{
    COLLECTION_APPROACH_TIME, CollectionProgress, collect_controls, pickup_departure_time,
};
use super::contact_forecast::{ContactForecast, ContactPrediction, HeldControls, pickup_turn};
use super::perception::{MotionObservation, Obstacle, clear_segment};
use super::prediction::ShipMotion;
use super::route::{RouteOptions, RoutePlan};
use super::steering::{Avoidance, arrival_thrust, braking_controls, heading_error, turn_command};

#[derive(Clone, Debug, Default)]
pub struct Movement {
    pub next_positions: Vec<Vector>,
    pub collect: bool,
    pub guard_collection_departure: bool,
    pub protected_pickup: Option<i64>,
    pub avoid_deflecting_ore: bool,
    pub escape_terrain: bool,
    pub evade_fire: bool,
    pub hostile_pursuer: Option<i64>,
    pub staged_cut: bool,
    pub direct_stage: bool,
    pub drilling: bool,
    pub approach_speed: Option<f64>,
    pub arrival_heading: Option<f64>,
    pub position: Vector,
    pub velocity: Vector,
    pub follow_distance: f64,
    pub pass_distance: f64,
    pub ignore_id: i64,
    pub target_id: i64,
    pub waiting: bool,
    pub reserve_station_envelope: bool,
    pub departure_station: Option<i64>,
    pub controls: Option<Input>,
}

impl Movement {
    pub fn pickup(id: i64, position: Vector, velocity: Vector) -> Self {
        Self {
            position,
            velocity,
            ignore_id: id,
            collect: true,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
pub struct FlightTarget {
    pub entity_id: i64,
    pub position: Vector,
    pub velocity: Vector,
    pub radius: f64,
    pub is_ship: bool,
}

#[derive(Clone, Copy)]
pub struct FlightContext<'a> {
    pub ship: ShipMotion,
    pub rules: NpcMovement,
    pub tick: u64,
    pub simulation_step: f64,
    pub launching: bool,
    pub obstacles: &'a [Obstacle],
    pub target: Option<FlightTarget>,
}

#[derive(Clone, Copy, Debug)]
pub struct AttackOptions {
    pub pass_distance: f64,
    pub aim_tolerance: f64,
    pub weapon: AttackWeapon,
    pub aim_prediction_time: f64,
    pub can_fire: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum AttackWeapon {
    Beam {
        range: f64,
    },
    Projectile {
        speed: f64,
        cannon: bool,
    },
    #[default]
    None,
}

#[derive(Clone, Copy)]
struct AttackAim {
    offset: Vector,
    bearing_rate: f64,
    armed: bool,
    firing: bool,
}

#[derive(Clone, Copy)]
struct Pass {
    offset: Vector,
    direction: Vector,
    ends_at: u64,
}

#[derive(Clone, Copy)]
struct CombatTurn {
    direction: f64,
    change_at: u64,
    last_tick: u64,
    reversing: bool,
}

pub(super) struct TerrainTurn {
    pub(super) rock: i64,
    pub(super) direction: f64,
    position: Vector,
    heading: f64,
    pub(super) stage: Option<Vector>,
    since: u64,
    blocked: bool,
    pub(super) recovery: Option<((f64, f64), u64)>,
    pub(super) tried_recoveries: u8,
}

#[derive(Clone, Copy)]
#[cfg_attr(feature = "benchmark-fixtures", derive(serde::Serialize))]
pub(crate) struct RouteWaypoint {
    pub(super) position: Vector,
    #[cfg(feature = "benchmark-fixtures")]
    kind: &'static str,
}

#[cfg(feature = "benchmark-fixtures")]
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

#[cfg(feature = "benchmark-fixtures")]
#[derive(Default, Clone, Copy, serde::Serialize)]
pub(crate) struct ProjectileForecast {
    pub(super) tracked: usize,
    pub(super) projected: bool,
    pub(super) danger: bool,
    pub(super) clear_inputs: usize,
}

#[derive(Clone, Copy)]
struct HatchPass {
    item: i64,
    controls: HeldControls,
    starts_at: u64,
    ends_at: u64,
}

#[derive(Clone, Copy)]
struct HatchAim {
    center: Vector,
    offset: f64,
}

struct PickupCandidate {
    controls: HeldControls,
    seconds: f64,
    cost: f64,
    arrives: bool,
}

impl PickupCandidate {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        other
            .arrives
            .cmp(&self.arrives)
            .then_with(|| self.cost.total_cmp(&other.cost))
    }
}

fn pickup_exit_time(ship: ShipMotion, path: &ContactPrediction, next: &[Vector]) -> f64 {
    let future = &path.ship;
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

fn has_nearby_pickup(ship: ShipMotion, position: Vector, next: &[Vector]) -> bool {
    let range = (ship.model_radius * 8.0).powi(2);
    next.iter()
        .any(|&point| point.distance_squared(position) < range)
}

/// Search short arcs aimed at either physical hatch. The distance to a
/// hatch guides the search, but only a full safe catch is flown.
fn search_pickup_turns(
    context: FlightContext<'_>,
    forecast: &mut ContactForecast<'_>,
    limit: f64,
    destinations: &[Vector],
) -> Option<(Vector, PickupCandidate)> {
    let ship = context.ship;
    let drive = limit.clamp(0.22, 0.55);
    let interval = context.rules.decision_interval.max(context.simulation_step);
    let decision_time = |seconds: f64| (seconds / interval).round().max(1.0) * interval;
    let mut winner: Option<(Vector, PickupCandidate)> = None;
    for index in 0..forecast.centers().len() {
        let center = forecast.centers()[index];
        forecast.pickup_center = Some(center);
        let evaluate = |controls| {
            let path = forecast.held_motion(controls, 2.8)?;
            if !path.safe {
                return None;
            }
            let arrives = forecast.reliable_held_pickup(&path, controls, 2.8);
            let cost = if arrives {
                path.seconds
                    + 0.25 * pickup_departure_time(ship, &path.ship, destinations)
                    + 0.72 * pickup_exit_time(ship, &path, destinations)
                    - forecast.additional_pickup_savings(&path, destinations)
            } else {
                (path.closest_distance + 0.4 * path.distance) / ship.model_radius
            };
            Some(PickupCandidate {
                controls,
                cost: cost + path.pickup_impact * 0.06,
                seconds: path.seconds,
                arrives,
            })
        };
        let seeds = [-0.73, 0.0, 0.73].into_iter().flat_map(|turn| {
            [0.35, 0.75].map(move |delay| HeldControls {
                initial: (drive * 0.22, turn),
                after: Some((decision_time(delay), (drive * 0.6, turn * -0.32))),
            })
        });
        let Some(mut best) = seeds.filter_map(evaluate).min_by(PickupCandidate::compare) else {
            continue;
        };
        for step in [1.0, 0.5] {
            let HeldControls {
                initial: (first_drive, first_turn),
                after: Some((delay, (last_drive, last_turn))),
            } = best.controls
            else {
                break;
            };
            let perturb = [-step, step].into_iter().flat_map(|factor| {
                [
                    (
                        first_drive,
                        first_turn + factor * 0.4,
                        delay,
                        last_drive,
                        last_turn,
                    ),
                    (
                        first_drive,
                        first_turn,
                        delay + factor * 0.24,
                        last_drive,
                        last_turn,
                    ),
                    (
                        first_drive + factor * drive * 0.26,
                        first_turn,
                        delay,
                        last_drive,
                        last_turn,
                    ),
                    (
                        first_drive,
                        first_turn,
                        delay,
                        last_drive + factor * drive * 0.35,
                        last_turn,
                    ),
                    (
                        first_drive,
                        first_turn,
                        delay,
                        last_drive,
                        last_turn + factor * 0.38,
                    ),
                ]
                .map(|(first_drive, first_turn, delay, last_drive, last_turn)| {
                    HeldControls {
                        initial: (first_drive.clamp(0.0, drive), first_turn.clamp(-1.0, 1.0)),
                        after: Some((
                            decision_time(delay.clamp(0.2, 1.2)),
                            (last_drive.clamp(0.0, drive), last_turn.clamp(-1.0, 1.0)),
                        )),
                    }
                })
            });
            if let Some(path) = perturb
                .filter_map(evaluate)
                .min_by(PickupCandidate::compare)
                && path.compare(&best).is_lt()
            {
                best = path;
            }
        }
        if best.arrives
            && winner
                .as_ref()
                .is_none_or(|(_, previous)| best.compare(previous).is_lt())
        {
            winner = Some((center, best));
        }
    }
    winner
}

impl HatchPass {
    fn remaining(self, tick: u64, step: f64) -> HeldControls {
        let elapsed = tick.saturating_sub(self.starts_at) as f64 * step;
        self.controls.remaining(elapsed)
    }

    fn phase_tick(self, step: f64) -> Option<u64> {
        self.controls.phase_tick(self.starts_at, step)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProjectileDodge {
    pub controls: HeldControls,
    pub starts_at: u64,
    pub expires_at: u64,
}

#[derive(Clone, Copy)]
#[cfg_attr(feature = "benchmark-fixtures", derive(serde::Serialize))]
pub(crate) struct NominalControls {
    pub thrust: f64,
    pub turn: f64,
}

#[derive(Default)]
pub struct Pilot {
    careful: bool,
    pub(crate) route_waypoint: Option<RouteWaypoint>,
    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) pickup_forecast: Option<PickupForecast>,
    pub(crate) nominal_controls: Option<NominalControls>,
    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) assisted_cut_approach: bool,
    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) evading_fire: bool,
    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) projectile_forecast: Option<ProjectileForecast>,
    #[cfg(feature = "benchmark-fixtures")]
    pub(crate) terrain_turn_action: Option<&'static str>,
    scene: Vec<Obstacle>,
    avoidance: Avoidance,
    navigation: RoutePlan,
    passing: Option<Pass>,
    combat_turn: Option<CombatTurn>,
    pub(super) terrain_turn: Option<TerrainTurn>,
    pub(super) pursuer_dodge: Option<(i64, (f64, f64), u64)>,
    pub(super) projectile_dodge: Option<ProjectileDodge>,
    chase_until: u64,
    target_id: i64,
    target_motion: MotionObservation,
    collection: CollectionProgress,
    pickup_hatch: Option<(i64, HatchAim)>,
    hatch_pass: Option<HatchPass>,
    hatch_pass_retry: u64,
    pivot_retry: Option<(i64, u64)>,
}

impl Pilot {
    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn recorded_path(&self) -> Option<serde_json::Value> {
        self.navigation.recorded_path()
    }

    pub(super) fn stalled_terrain_turn(
        &mut self,
        context: FlightContext<'_>,
        rock: &GameObject,
        request: f64,
        stage: Option<Vector>,
    ) -> Option<&mut TerrainTurn> {
        let ship = context.ship;
        let position = rotate_point(ship.position - rock.position, -rock.rotation);
        let heading = heading_error(ship.rotation - rock.rotation);
        let stage = stage.map(|point| rotate_point(point - rock.position, -rock.rotation));
        let direction = request.signum();
        if self.terrain_turn.as_ref().is_some_and(|turn| {
            turn.rock == rock.id && turn.recovery.is_some_and(|(_, until)| context.tick < until)
        }) {
            return self.terrain_turn.as_mut();
        }
        if request.abs() < 0.075 {
            self.terrain_turn = None;
            return None;
        }
        let expired = self.terrain_turn.as_ref().is_none_or(|turn| {
            let moved = match (turn.stage, stage) {
                (Some(previous), Some(stage)) => {
                    previous.distance_squared(stage) > (ship.model_radius * 0.9).powi(2)
                        || turn.position.distance(previous) - position.distance(previous)
                            > ship.model_radius * 0.28
                }
                (None, None) => {
                    turn.position.distance_squared(position) > (ship.model_radius * 0.28).powi(2)
                }
                _ => true,
            };
            turn.rock != rock.id || moved || heading_error(heading - turn.heading).abs() > 0.16
        });
        if expired {
            self.terrain_turn = Some(TerrainTurn {
                rock: rock.id,
                direction,
                position,
                heading,
                stage,
                since: context.tick,
                blocked: false,
                recovery: None,
                tried_recoveries: 0,
            });
        }
        let turn = self.terrain_turn.as_mut()?;
        // Changing the requested side does not move a pinned hull. Track
        // the most recent request until recovery begins on this rock.
        if !turn.blocked {
            turn.direction = direction;
        }
        turn.blocked =
            context.tick.saturating_sub(turn.since) as f64 * context.simulation_step >= 1.0;
        turn.blocked.then_some(turn)
    }

    pub(super) fn terrain_turn_needs_cut(&self) -> bool {
        self.terrain_turn
            .as_ref()
            .is_some_and(|turn| turn.blocked && turn.recovery.is_none())
    }

    pub(super) fn terrain_turn_recovering(&self) -> bool {
        self.terrain_turn
            .as_ref()
            .is_some_and(|turn| turn.recovery.is_some())
    }
}

fn damped_turn(ship: ShipMotion, turn: f64) -> f64 {
    if ship.maximum_turn_rate <= 0.0 {
        return turn;
    }
    let current = (ship.spin / ship.maximum_turn_rate).clamp(-1.0, 1.0);
    let turn = turn.clamp(current - 0.35, current + 0.35);
    if turn.abs() < 0.02 { 0.0 } else { turn }
}

const TERRAIN_APPROACH_SPEED: f64 = 14.0;

pub(super) fn continuing_pickup_pass(ship: ShipMotion, offset: Vector, relative: Vector) -> bool {
    let direction = offset.normalized();
    offset.length_squared() <= (ship.radius * 3.8).powi(2)
        && relative.length_squared() <= 88.0_f64.powi(2)
        && relative.dot(direction) > 12.0
        && relative.cross(direction).abs() < 34.0
}

pub(super) fn approach_thrust_limit(
    ship: ShipMotion,
    rules: NpcMovement,
    obstacles: &[Obstacle],
    thrust: f64,
) -> f64 {
    limit_on_approach(ship, rules, obstacles, thrust, f64::INFINITY)
}

fn limit_on_approach(
    ship: ShipMotion,
    rules: NpcMovement,
    obstacles: &[Obstacle],
    thrust: f64,
    transit_lookahead: f64,
) -> f64 {
    if thrust <= 0.0 || ship.drag <= 0.0 || ship.acceleration <= 0.0 {
        return thrust;
    }
    let mut thrust = thrust;
    // Reserve the coast to the rock surface, including the next held input.
    // The same ship may approach at cruising speed or feed the drill in contact.
    let interval = rules.decision_interval;
    let forward = direction_of(ship.rotation);
    for obstacle in obstacles {
        let delta = obstacle.position - ship.position;
        if delta.dot(forward) <= 0.0 {
            continue;
        }
        let relative = ship.velocity - obstacle.velocity;
        let travel = relative.length() / ship.drag + ship.acceleration * interval / ship.drag;
        if delta.length() > obstacle.radius + ship.radius + travel + ship.model_radius {
            continue;
        }
        let clearance = (obstacle.distance(ship.position) - ship.radius).max(0.0);
        // The route and hull forecast already check the near turn. In open
        // transit, a much longer straight coast can point beyond that turn.
        let stopping_time = (1.0 / ship.drag).min(transit_lookahead);
        if obstacle.asteroid && obstacle.polygon.is_some() && clearance <= ship.model_radius * 1.5 {
            // The centre of a long or concave rock can lie ahead while its
            // actual wall stays beside the ship. Keep a moderate speed if
            // the whole braking leg clears the outline as it turns.
            let rotation_margin = obstacle.spin.abs() * stopping_time * obstacle.radius;
            let advance = relative + forward * (ship.acceleration * interval * thrust);
            let endpoint = ship.position.add_scaled(advance, stopping_time);
            if clearance > rotation_margin + 2.0
                && clear_segment(
                    ship.position,
                    endpoint,
                    ship.radius + rotation_margin + 2.0,
                    std::iter::once(obstacle),
                    false,
                )
            {
                let gain = (55.0 - relative.dot(forward)) / (ship.acceleration * interval);
                thrust = thrust.min(gain.clamp(0.0, 1.0));
                continue;
            }
        }
        if clearance > ship.model_radius * 1.5
            && clear_segment(
                ship.position,
                ship.position
                    + relative * stopping_time
                    + forward * (ship.acceleration * interval * stopping_time),
                ship.radius,
                std::iter::once(obstacle),
                true,
            )
        {
            continue;
        }
        let limit = if obstacle.asteroid || obstacle.station {
            TERRAIN_APPROACH_SPEED + clearance * ship.drag * 0.85
        } else {
            25.0 + (ship.maximum_speed - 25.0) * (clearance / (ship.model_radius * 1.5)).min(1.0)
        };
        let closing = relative.dot(delta.normalized()).max(0.0);
        thrust = thrust.min(((limit - closing) / (ship.acceleration * interval)).clamp(0.0, 1.0));
    }
    thrust
}

impl Pilot {
    pub(super) fn careful(&self) -> bool {
        self.careful
    }

    pub(super) fn held_pickup_target(&self, tick: u64) -> Option<i64> {
        self.hatch_pass
            .filter(|pass| tick < pass.ends_at)
            .map(|pass| pass.item)
    }

    pub(super) fn pickup_phase_due(&self, item: i64, tick: u64, step: f64) -> bool {
        self.hatch_pass.is_some_and(|pass| {
            pass.item == item && tick < pass.ends_at && pass.phase_tick(step) == Some(tick)
        })
    }

    pub(super) fn select_pickup_hatch(&mut self, forecast: &mut ContactForecast<'_>) {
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
    pub(super) fn verified_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        next_positions: &[Vector],
    ) -> Option<((f64, f64), f64)> {
        let ship = context.ship;
        let target = forecast.target();
        let offset = target.position - ship.position;
        let relative = ship.velocity - target.velocity;
        let nearby = offset.length_squared() <= (ship.radius * 2.7).powi(2)
            && relative.length_squared() <= 48.0_f64.powi(2);
        // Evaluate a ship already on a pickup pass before braking it to the
        // speed needed to pivot in place. Test the real hatch and hull at speed.
        let continuing_pass = continuing_pickup_pass(ship, offset, relative);
        let item = target.id;
        if let Some(pass) = self.hatch_pass
            && pass.item == item
            && context.tick < pass.ends_at
        {
            let controls = pass.remaining(context.tick, context.simulation_step);
            let remaining = (pass.ends_at - context.tick) as f64 * context.simulation_step;
            if let Some(path) = forecast.held_motion(controls, remaining)
                && forecast.reliable_held_pickup(&path, controls, remaining + 0.25)
            {
                self.select_pickup_hatch(forecast);
                return Some((controls.initial, path.seconds));
            }
            self.hatch_pass = None;
        }
        // A pass that was already checked can accelerate beyond the starting
        // envelope. Revalidate it before closing a hatch in front of the ore.
        if !nearby && !continuing_pass {
            return None;
        }
        if continuing_pass && !nearby {
            let spin = (ship.spin / ship.maximum_turn_rate.max(0.01)).clamp(-1.0, 1.0);
            for turn in [0.0, spin * 0.5, -0.09, 0.09] {
                let controls = HeldControls {
                    initial: (0.0, turn),
                    after: Some((context.rules.decision_interval * 2.0, (0.0, 0.0))),
                };
                let horizon = 2.5;
                if let Some(path) = forecast.held_motion(controls, horizon)
                    && forecast.reliable_held_pickup(&path, controls, horizon)
                {
                    self.hatch_pass = Some(HatchPass {
                        item,
                        controls,
                        starts_at: context.tick,
                        ends_at: context.tick
                            + ((path.seconds + 0.1) / context.simulation_step).ceil() as u64,
                    });
                    return Some((controls.initial, path.seconds));
                }
            }
        }
        let previous = self.pickup_hatch.filter(|(id, _)| *id == item);
        let limit = approach_thrust_limit(ship, context.rules, context.obstacles, 1.0)
            .min(forecast.pickup_thrust_limit());
        let followup = forecast.has_close_pickup_followup(next_positions);
        let slower_pass = has_nearby_pickup(ship, target.position, next_positions);
        struct Approach {
            cost: f64,
            aim: HatchAim,
            controls: (f64, f64),
            arrives: bool,
            seconds: f64,
        }
        let mut best: Option<Approach> = None;
        // The outboard edges of the throats leave room for ore to move
        // past a corner of the solid wing or door.
        for fraction in [0.0, 0.44, 0.72] {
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
                let first = usize::from(!slower_pass);
                for &controls in &controls[first..] {
                    let Some(path) = forecast.predict(controls.0, controls.1, 2.8, 0.0) else {
                        continue;
                    };
                    if !path.safe {
                        continue;
                    }
                    let switch = if previous.is_some_and(|(_, last)| {
                        last.center.distance_squared(center) > 0.01
                            || (last.offset - offset).abs() > 0.01
                    }) {
                        0.18
                    } else {
                        0.0
                    };
                    let arrives = forecast.reliable_pickup(&path, controls, 2.8);
                    let score = if arrives {
                        path.seconds
                            + 0.25 * pickup_departure_time(ship, &path.ship, next_positions)
                            + 0.72 * pickup_exit_time(ship, &path, next_positions)
                            - forecast.additional_pickup_savings(&path, next_positions)
                    } else {
                        10.0 + (path.closest_distance * 0.8 + path.distance * 0.2)
                            / ship.model_radius
                    } + switch
                        + path.pickup_impact * 0.04;
                    if best.as_ref().is_none_or(|best| {
                        arrives && !best.arrives || arrives == best.arrives && score < best.cost
                    }) {
                        best = Some(Approach {
                            cost: score,
                            aim: HatchAim { center, offset },
                            controls,
                            arrives,
                            seconds: path.seconds,
                        });
                    }
                }
            }
            // A fast center pass is usually enough. With another piece in
            // reach, also compare the outboard paths for a real second catch.
            if best
                .as_ref()
                .is_some_and(|best| best.arrives && (!followup || best.seconds <= 0.8))
            {
                break;
            }
        }
        if let Some(Approach {
            aim,
            controls,
            arrives,
            seconds,
            ..
        }) = best
            && (nearby || arrives)
        {
            forecast.pickup_center = Some(aim.center);
            forecast.pickup_offset = aim.offset;
            self.pickup_hatch = Some((item, aim));
            if arrives {
                self.hatch_pass = None;
                return Some((controls, seconds));
            }
        }
        if nearby {
            self.pivot_pickup(context, forecast, limit, next_positions)
        } else {
            None
        }
    }

    pub(super) fn verified_pickup_under(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        next_positions: &[Vector],
        seconds: f64,
    ) -> Option<((f64, f64), f64)> {
        let committed = (self.pickup_hatch, self.hatch_pass, self.pivot_retry);
        let catch = self
            .verified_pickup(context, forecast, next_positions)
            .filter(|&(_, duration)| duration < seconds);
        if catch.is_none() {
            (self.pickup_hatch, self.hatch_pass, self.pivot_retry) = committed;
        }
        catch
    }

    fn pivot_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &mut ContactForecast<'_>,
        limit: f64,
        next_positions: &[Vector],
    ) -> Option<((f64, f64), f64)> {
        let item = forecast.target();
        let ship = context.ship;
        let slower_pass = has_nearby_pickup(ship, item.position, next_positions);
        let near =
            ship.position.distance_squared(item.position) <= (ship.model_radius * 2.15).powi(2);
        // Close enough to sweep the mouth past the item even with some
        // drift. Each candidate still has to catch with a clear hull sweep.
        let speed_limit: f64 = if near { 40.0 } else { 22.0 };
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
        let mut best = None;
        // Try turning away from the ore as well as toward it. A clean pivot
        // can swing the opposite hatch into place without moving the bow.
        for turn in [-0.85, -0.45, 0.45, 0.85] {
            for delay in [0.35, 0.7] {
                let drives = [limit * 0.3, 0.0, limit * 0.6, limit];
                let first = usize::from(!slower_pass);
                for &drive in &drives[first..] {
                    let plan = HeldControls {
                        initial: (0.0, turn),
                        after: Some((delay, (drive, 0.0))),
                    };
                    let horizon =
                        best.map_or(2.6, |(_, seconds, _): (_, f64, _)| (seconds + 0.6).min(2.6));
                    let Some(path) = forecast.held_motion(plan, horizon) else {
                        continue;
                    };
                    let departure = pickup_departure_time(context.ship, &path.ship, next_positions);
                    let score = path.seconds
                        + path.pickup_impact * 0.06
                        + turn.abs() * 0.12
                        + departure * 0.25
                        + 0.72 * pickup_exit_time(ship, &path, next_positions)
                        - forecast.additional_pickup_savings(&path, next_positions);
                    if forecast.reliable_held_pickup(&path, plan, horizon + 0.25)
                        && best.is_none_or(|(cost, _, _)| score < cost)
                    {
                        best = Some((score, path.seconds, plan));
                    }
                }
            }
        }
        if let Some((_, seconds, controls)) = best {
            self.hatch_pass = Some(HatchPass {
                item: item.id,
                controls,
                starts_at: context.tick,
                ends_at: context.tick + ((seconds + 0.1) / context.simulation_step).ceil() as u64,
            });
            return Some((controls.initial, seconds));
        }
        let item = item.id;
        let (center, plan) = search_pickup_turns(context, forecast, limit, next_positions)?;
        forecast.pickup_center = Some(center);
        forecast.pickup_offset = 0.0;
        self.pickup_hatch = Some((
            item,
            HatchAim {
                center,
                offset: 0.0,
            },
        ));
        self.hatch_pass = Some(HatchPass {
            item,
            controls: plan.controls,
            starts_at: context.tick,
            ends_at: context.tick + ((plan.seconds + 0.1) / context.simulation_step).ceil() as u64,
        });
        Some((plan.controls.initial, plan.seconds))
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn verified_pickup_plan(&self) -> &'static str {
        if self.hatch_pass.is_some_and(|pass| {
            pass.controls.initial.0 == 0.0
                && pass.controls.initial.1.abs() < 0.1
                && pass
                    .controls
                    .after
                    .is_some_and(|(_, input)| input == (0.0, 0.0))
        }) {
            "Coasting through a tested hatch pass"
        } else if self.hatch_pass.is_some_and(|pass| {
            pass.controls
                .after
                .is_some_and(|(_, (_, turn))| turn.abs() > f64::EPSILON)
        }) {
            "Following a tested curve into the hatch"
        } else if self.hatch_pass.is_some() {
            "Following a tested pivot and catch"
        } else {
            "Following a tested hatch approach"
        }
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn record_pickup_forecast(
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

    fn finish_close_pickup(
        &mut self,
        context: FlightContext<'_>,
        forecast: &ContactForecast<'_>,
        ordinary: (f64, f64),
    ) -> (f64, f64) {
        let ship = context.ship;
        let target = forecast.target();
        if let Some(pass) = self.hatch_pass.take()
            && context.tick < pass.ends_at
            && pass.item == target.id
            && {
                let controls = pass.remaining(context.tick, context.simulation_step);
                let horizon = (pass.ends_at - context.tick) as f64 * context.simulation_step;
                forecast.held_motion(controls, horizon).is_some_and(|path| {
                    forecast.reliable_held_pickup(&path, controls, horizon + 0.25)
                })
            }
        {
            self.hatch_pass = Some(pass);
            return pass
                .remaining(context.tick, context.simulation_step)
                .initial;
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
                let thrust = super::steering::restart_thrust(ship, thrust);
                let controls = HeldControls {
                    initial: (thrust, heading),
                    after: None,
                };
                let horizon = best.map_or(1.4, |(seconds, _)| seconds);
                let Some(path) = forecast.held_motion(controls, horizon) else {
                    continue;
                };
                if forecast.reliable_held_pickup(&path, controls, horizon + 0.25)
                    && best.is_none_or(|(t, _)| path.seconds < t)
                {
                    best = Some((path.seconds, controls));
                }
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
                        let horizon = best.map_or(2.0, |(seconds, _)| seconds);
                        let Some(path) = forecast.held_motion(controls, horizon) else {
                            continue;
                        };
                        if forecast.reliable_held_pickup(&path, controls, horizon + 0.25)
                            && best.is_none_or(|(t, _)| path.seconds < t)
                        {
                            best = Some((path.seconds, controls));
                        }
                    }
                }
            }
        }
        if let Some((seconds, controls)) = best {
            self.hatch_pass = Some(HatchPass {
                item: target.id,
                controls,
                starts_at: context.tick,
                ends_at: context.tick + ((seconds + 0.1) / context.simulation_step).ceil() as u64,
            });
            controls.initial
        } else {
            forecast.guard_pickup_controls(ordinary, true)
        }
    }

    pub fn miner() -> Self {
        Self {
            careful: true,
            ..Self::default()
        }
    }

    pub fn steer(&mut self, context: FlightContext<'_>, destination: &Movement) -> (f64, f64) {
        self.steer_with_pickup(context, destination, None)
    }

    pub fn steer_with_pickup(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
        forecast: Option<&ContactForecast<'_>>,
    ) -> (f64, f64) {
        let (thrust, turn) = self.steer_with_aim(context, destination, forecast, None);
        self.nominal_controls = self.careful.then_some(NominalControls { thrust, turn });
        if self.careful && destination.guard_collection_departure {
            let ship = context.ship;
            let turn = damped_turn(ship, turn);
            let thrust = if (turn * ship.maximum_turn_rate).abs() > 1.0 {
                thrust.min(0.08)
            } else {
                thrust
            };
            self.hatch_pass = None;
            return (thrust, turn);
        }
        if self.careful
            && destination.collect
            && !context.launching
            && let Some(forecast) = forecast.filter(|forecast| {
                let ship = context.ship;
                let target = forecast.target();
                (forecast.rocks || forecast.precise_pickup)
                    && !forecast.centers().is_empty()
                    && ship.position.distance_squared(target.position)
                        <= (ship.radius * 2.3).powi(2)
                    && (ship.velocity - target.velocity).length_squared() <= 48.0_f64.powi(2)
            })
        {
            return self.finish_close_pickup(context, forecast, (thrust, turn));
        }
        self.hatch_pass = None;
        if self.careful && !context.launching && destination.collect {
            // A long pickup approach still needs room to brake before it
            // reaches the rocks. Only the final hatch pass uses unfiltered
            // contact-forecast controls.
            let ship = context.ship;
            let controls = (
                approach_thrust_limit(ship, context.rules, context.obstacles, thrust),
                damped_turn(ship, turn),
            );
            return forecast
                .filter(|forecast| {
                    forecast.precise_pickup
                        && ship.position.distance_squared(forecast.target().position)
                            < (ship.model_radius * 4.0).powi(2)
                })
                .map_or(controls, |forecast| {
                    let input = (controls.0.min(forecast.pickup_thrust_limit()), controls.1);
                    forecast
                        .guard_inbound_pickup(input)
                        .unwrap_or_else(|| forecast.guard_pickup_controls(input, true))
                });
        }
        // Hatch and docking forecasts score the actual thrust and turn.
        // Filtering either afterwards invalidates the predicted contact.
        if !self.careful
            || context.launching
            || destination.collect
            || destination.controls.is_some()
        {
            return (thrust, turn);
        }
        let ship = context.ship;
        let approach_in_transit = destination.drilling
            && ship.position.distance_squared(destination.position)
                > (ship.model_radius * 5.0).powi(2);
        let transit_time = if destination.reserve_station_envelope || approach_in_transit {
            0.9
        } else {
            f64::INFINITY
        };
        let mut thrust =
            limit_on_approach(ship, context.rules, context.obstacles, thrust, transit_time);
        if let Some(speed) = destination.approach_speed {
            let closing = (ship.velocity - destination.velocity).dot(direction_of(ship.rotation));
            let change = ship.acceleration * context.rules.decision_interval;
            if change > 0.0 {
                thrust = thrust.min(((speed - closing) / change).clamp(0.0, 1.0));
            }
        }
        let mut turn = damped_turn(ship, turn);
        // A stationary hull can still swing a wing into a nearby rock.
        if !destination.drilling
            && !clear_segment(
                ship.position,
                ship.position,
                ship.radius,
                context
                    .obstacles
                    .iter()
                    .filter(|o| o.asteroid && o.polygon.is_some()),
                false,
            )
        {
            turn = pickup_turn(ship, turn);
        }
        (thrust, turn)
    }

    fn steer_with_aim(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
        forecast: Option<&ContactForecast<'_>>,
        aim: Option<AttackAim>,
    ) -> (f64, f64) {
        self.route_waypoint = None;
        let ship = context.ship;
        if let Some(controls) = destination.controls {
            self.passing = None;
            return (controls.thrust, controls.turn);
        }
        if destination.waiting {
            self.passing = None;
            let offset = destination.position - ship.position;
            let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation);
            let turn = turn_command(angle, ship.maximum_turn_rate, 1.8);
            return self
                .avoidance
                .avoid(ship, context.rules, offset, 0.0, turn, context.obstacles);
        }
        if context.launching {
            return (1.0, 0.0);
        }
        if destination.drilling
            && ship.position.distance(destination.position) < ship.model_radius * 5.0
        {
            return self.drill_controls(context, destination);
        }
        let target = context
            .target
            .filter(|target| target.entity_id == destination.target_id);
        let ignore_id = if target.is_some_and(|target| target.is_ship)
            && (destination.pass_distance > 0.0 || destination.follow_distance > 0.0)
        {
            destination.target_id
        } else {
            destination.ignore_id
        };
        let mut scene = std::mem::take(&mut self.scene);
        scene.clear();
        scene.extend(
            context
                .obstacles
                .iter()
                .filter(|obstacle| ignore_id == 0 || obstacle.entity_id != ignore_id)
                .cloned(),
        );
        let result = self.steer_scene(context, destination, &mut scene, target, forecast, aim);
        self.scene = scene;
        result
    }

    fn drill_controls(&mut self, context: FlightContext<'_>, destination: &Movement) -> (f64, f64) {
        let ship = context.ship;
        let aim = destination.position - ship.position;
        let contact = aim.length_squared() <= (ship.model_radius * 1.8).powi(2);
        // Fractured rock moves across the drill's path. Feed the drill at low
        // relative speed in contact, but use the flight pilot to reach the face.
        self.scene.clear();
        self.scene.extend(
            context
                .obstacles
                .iter()
                .filter(|obstacle| {
                    (!obstacle.asteroid && obstacle.entity_id != destination.target_id)
                        || (!contact && obstacle.entity_id != destination.ignore_id)
                        || (ship.velocity - obstacle.velocity).length() > 30.0
                })
                .cloned(),
        );
        let relative = ship.velocity - destination.velocity;
        let direction = aim.normalized();
        let lateral = relative - direction * relative.dot(direction);
        let heading = aim - lateral * 0.35;
        let angle = heading_error(heading.y.atan2(heading.x) - ship.rotation);
        let gap = (aim.length() - ship.model_radius).max(0.0);
        let speed = (6.0 + gap * ship.drag).min(if contact { 24.0 } else { 65.0 });
        let thrust = if angle.abs() < 0.6 {
            ((speed - relative.dot(direction))
                / (ship.acceleration * context.rules.decision_interval))
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let turn = turn_command(angle, ship.maximum_turn_rate, 3.0);
        self.avoidance
            .avoid(ship, context.rules, heading, thrust, turn, &self.scene)
    }

    fn steer_scene(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
        obstacles: &mut Vec<Obstacle>,
        target_entity: Option<FlightTarget>,
        forecast: Option<&ContactForecast<'_>>,
        aim: Option<AttackAim>,
    ) -> (f64, f64) {
        self.collection.update(context, destination);
        if let Some(turn) = self.collection.wiggle(context, obstacles, forecast) {
            return (0.0, turn);
        }
        let (ship, rules) = (context.ship, context.rules);
        let (follow, pass, chasing) = self.combat_movement(context, destination);
        let target_acceleration = self.observe_target(context, destination);
        let target = if pass > 0.0 {
            self.attack_run(
                context,
                destination,
                target_entity.map_or(0.0, |target| target.radius),
            )
        } else {
            self.passing = None;
            destination.position
        };
        let distance = (target - ship.position).length();
        let mut direction = (target - ship.position).normalized();
        let target_direction = direction;
        let mut speed = ship
            .maximum_speed
            .min(0.0_f64.max(distance - follow) * ship.drag);
        if pass > 0.0 {
            speed = ship.maximum_speed;
        }
        let mut route_target = target;
        if chasing
            && self.passing.is_none()
            && !clear_segment(
                ship.position,
                target,
                ship.radius + rules.clearance_distance,
                obstacles.iter(),
                true,
            )
        {
            let radius = target_entity.map_or(ship.radius, |target| target.radius);
            route_target = intercept_position(context, destination, radius, obstacles);
        }
        let (waypoint, detour) = if destination.direct_stage {
            (route_target, false)
        } else {
            self.navigation.waypoint(
                RouteOptions {
                    position: ship.position,
                    target: route_target,
                    ship_radius: ship.radius,
                    minimum_speed_squared: ship.minimum_speed_squared,
                    simulation_step: context.simulation_step,
                    tick: context.tick,
                    rules,
                },
                obstacles,
            )
        };
        let mut velocity = destination.velocity;
        let bend = (detour && self.careful)
            .then(|| {
                let offset = waypoint - ship.position;
                let gap = offset.length();
                let room = gap + ship.model_radius * 0.6;
                if destination.collect
                    && (ship.model_radius * 0.6..ship.model_radius * 5.0).contains(&gap)
                {
                    return Some((room, Vector::ZERO));
                }
                if destination.drilling {
                    let onward = self
                        .navigation
                        .onward_leg(waypoint, ship.radius + rules.clearance_distance)?;
                    let alignment = offset.normalized().dot(onward);
                    // Leave room to turn across the next leg of a sharp
                    // bend while keeping cruise speed on straighter legs.
                    return (alignment < 0.8)
                        .then_some((room, onward * (ship.maximum_speed * alignment.max(0.0))));
                }
                None
            })
            .flatten();
        if route_target != target && !detour {
            direction = (waypoint - ship.position).normalized();
        }
        if detour {
            direction = (waypoint - ship.position).normalized();
            speed = ship.maximum_speed.min(speed + velocity.length());
            if let Some((gap, onward)) = bend {
                speed = speed.min(gap * ship.drag + onward.dot(direction).max(0.0));
            }
            velocity = Vector::ZERO;
        }
        if !destination.collect
            && aim.is_none()
            && pass == 0.0
            && !detour
            && distance <= follow + 5.0
            && velocity.length_squared() < ship.minimum_speed_squared
            && (ship.velocity - velocity).length() < 3.0
        {
            return self
                .avoidance
                .avoid(ship, rules, direction, 0.0, 0.0, obstacles);
        }
        // The miner can cruise to distant ore with the same obstacle-aware
        // steering it uses in transit. Set up the hatch once it is close.
        let collecting = destination.collect
            && (!self.careful || distance < ship.model_radius * 5.0)
            && (!detour || distance < ship.radius * 3.0)
            && distance < ship.maximum_speed * COLLECTION_APPROACH_TIME;
        if collecting {
            let Some(forecast) = forecast.filter(|forecast| !forecast.centers().is_empty()) else {
                return (0.0, 0.0);
            };
            return collect_controls(
                &mut self.avoidance,
                ship,
                rules,
                destination,
                obstacles,
                forecast,
            );
        }
        self.route_waypoint = Some(RouteWaypoint {
            position: waypoint,
            #[cfg(feature = "benchmark-fixtures")]
            kind: if !detour {
                "target"
            } else if waypoint == ship.position {
                "hold"
            } else {
                "detour"
            },
        });
        let tracking = aim
            .filter(|aim| !detour && self.passing.is_none() && aim.offset.length_squared() > 0.0);
        let repositioning =
            !detour && aim.is_some_and(|aim| aim.armed && (!aim.firing || tracking.is_none()));
        let (mut heading, mut thrust, mut turn) = if let Some(aim) = tracking {
            let angle = heading_error(aim.offset.y.atan2(aim.offset.x) - ship.rotation);
            let thrust = if ship.acceleration <= 0.0
                || !repositioning && (angle.abs() >= 1.3 || distance <= follow)
            {
                0.0
            } else if repositioning || pass > 0.0 {
                1.0
            } else {
                arrival_thrust(
                    ship,
                    rules,
                    target_direction,
                    destination.velocity,
                    target_acceleration,
                    distance - follow,
                )
            };
            (aim.offset, thrust, aim_turn(ship, angle, aim.bearing_rate))
        } else {
            let relative = ship.velocity - velocity;
            let lateral = relative - direction * relative.dot(direction);
            let mut heading = velocity + (direction * 80.0_f64.max(speed) - lateral * 1.2);
            let mut desired = velocity + direction * speed;
            if chasing && !detour {
                let wanted = velocity.dot(direction) + (distance - follow) * ship.drag;
                desired = direction * wanted.min(ship.maximum_speed).max(0.0);
            }
            let mut acceleration =
                desired * ship.drag + (desired - ship.velocity) * (1.0 / rules.response_time);
            if chasing && !detour {
                acceleration += target_acceleration;
            }
            if detour || follow > 0.0 && acceleration.dot(direction) > 0.0 {
                heading = acceleration;
            }
            let mut angle = heading_error(heading.y.atan2(heading.x) - ship.rotation);
            let mut thrust = 0.0;
            if ship.acceleration > 0.0 && (repositioning || angle.abs() < 1.65) {
                thrust = 1.0;
                if !repositioning && (!detour && pass == 0.0 || detour && follow > 0.0) {
                    thrust = arrival_thrust(
                        ship,
                        rules,
                        target_direction,
                        destination.velocity,
                        target_acceleration,
                        distance - follow,
                    );
                }
            }
            if detour {
                thrust *= 0.0_f64.max(angle.cos());
                if let Some((gap, onward)) = bend {
                    thrust = thrust.min(arrival_thrust(
                        ship,
                        rules,
                        direction,
                        onward,
                        Vector::ZERO,
                        gap,
                    ));
                }
            }
            if !repositioning
                && follow > 0.0
                && let Some((braking_heading, braking_thrust)) = braking_controls(
                    ship,
                    rules,
                    acceleration,
                    target_direction,
                    destination.velocity,
                )
            {
                heading = braking_heading;
                thrust = braking_thrust;
                angle = heading_error(heading.y.atan2(heading.x) - ship.rotation);
            }
            (
                heading,
                thrust,
                turn_command(angle, ship.maximum_turn_rate, 1.8),
            )
        };
        if let Some(target) = target_entity
            && target.is_ship
            && (destination.pass_distance > 0.0 || follow > 0.0)
        {
            obstacles.push(Obstacle {
                entity_id: target.entity_id,
                velocity: target.velocity,
                acceleration: target_acceleration,
                ..Obstacle::circle(target.position, target.radius)
            });
        }
        if aim.is_some()
            && let Some(direction) = self.reverse_combat_turn(context, destination.target_id, turn)
        {
            heading = direction_of(ship.rotation + direction * 1.4);
            turn = direction;
            thrust = 1.0;
        } else if tracking.is_some() && ship.maximum_turn_rate > 0.0 {
            // Brake toward sharp changes in the target bearing before countersteering.
            turn = damped_turn(ship, turn);
        }
        self.avoidance
            .avoid(ship, rules, heading, thrust, turn, obstacles)
    }

    pub fn steer_within(
        &mut self,
        context: FlightContext<'_>,
        movement: &Movement,
        center: Vector,
        radius: f64,
    ) -> (f64, f64) {
        self.steer_within_with_pickup(context, movement, center, radius, None)
    }

    pub fn steer_within_with_pickup(
        &mut self,
        context: FlightContext<'_>,
        movement: &Movement,
        center: Vector,
        radius: f64,
        forecast: Option<&ContactForecast<'_>>,
    ) -> (f64, f64) {
        let control = self.steer_with_pickup(context, movement, forecast);
        if context.launching {
            return control;
        }
        let ship = context.ship;
        let interval = context.rules.decision_interval;
        let travel =
            (ship.velocity.length() + ship.acceleration * interval) * (interval + 1.0 / ship.drag);
        let interior = radius - travel;
        if interior > 0.0 && ship.position.distance_squared(center) < interior * interior {
            return control;
        }
        let stopping = self
            .avoidance
            .stopping_position(ship, context.rules, control.0, control.1);
        if stopping.distance_squared(center) <= radius * radius {
            return control;
        }
        let (mut thrust, turn) = self.steer(
            context,
            &Movement {
                position: center,
                ..Movement::default()
            },
        );
        if direction_of(ship.rotation).dot(center - ship.position) <= 0.0 {
            thrust = 0.0;
        }
        (thrust, turn)
    }

    pub fn attack(
        &mut self,
        mut context: FlightContext<'_>,
        target: FlightTarget,
        options: AttackOptions,
    ) -> (f64, f64, bool) {
        let ship = context.ship;
        let target_offset = target.position - ship.position;
        let distance_squared = target_offset.length_squared();
        let distance = distance_squared.sqrt();
        let relative_velocity = target.velocity - ship.velocity;
        let mut offset = target_offset;
        let mut pass_distance = options.pass_distance;
        let mut follow_distance = 0.0;
        let mut tolerance = options.aim_tolerance;
        match options.weapon {
            AttackWeapon::Beam { range } => {
                pass_distance = 0.0;
                let clearance = ship.radius + target.radius + context.rules.clearance_distance;
                follow_distance = (range * 0.32).max(clearance);
                let angular_width = target.radius.atan2(distance);
                tolerance = tolerance.max((angular_width + 0.12).clamp(0.20, 0.40));
            }
            AttackWeapon::Projectile { speed, cannon } if speed > 0.0 => {
                // Solve |target_offset + relative_velocity * flight| = speed * flight.
                let along = target_offset.dot(relative_velocity);
                let across = target_offset.cross(relative_velocity);
                let denominator =
                    (speed * speed * distance_squared - across * across).sqrt() - along;
                let flight = if denominator > 0.0 {
                    distance_squared / denominator
                } else {
                    (distance / speed).min(options.aim_prediction_time)
                };
                offset = offset.add_scaled(relative_velocity, flight);
                if cannon {
                    tolerance = tolerance.max(0.20);
                }
            }
            _ => {}
        }
        if self.target_id != target.entity_id {
            self.combat_turn = None;
        }
        let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation);
        let bearing_rate = offset.cross(relative_velocity) / offset.length_squared().max(1.0);
        let fire = options.can_fire && angle.abs() <= tolerance;
        context.target = Some(target);
        let (thrust, turn) = self.steer_with_aim(
            context,
            &Movement {
                position: target.position,
                velocity: target.velocity,
                pass_distance,
                follow_distance,
                target_id: target.entity_id,
                ..Movement::default()
            },
            None,
            Some(AttackAim {
                offset,
                bearing_rate,
                armed: !matches!(options.weapon, AttackWeapon::None),
                firing: fire,
            }),
        );
        (thrust, turn, fire)
    }

    fn reverse_combat_turn(
        &mut self,
        context: FlightContext<'_>,
        target_id: i64,
        turn: f64,
    ) -> Option<f64> {
        let tick = context.tick;
        let ticks = |seconds: f64| (seconds / context.simulation_step).ceil() as u64;
        let recent = self.combat_turn.filter(|previous| {
            tick.saturating_sub(previous.last_tick) <= ticks(context.rules.decision_interval * 2.0)
        });
        if let Some(mut previous) =
            recent.filter(|previous| previous.reversing && tick < previous.change_at)
        {
            previous.last_tick = tick;
            self.combat_turn = Some(previous);
            return Some(previous.direction);
        }
        if turn.abs() < 0.06 {
            self.combat_turn = None;
            return None;
        }
        let direction = turn.signum();
        if let Some(mut previous) =
            recent.filter(|previous| !previous.reversing && previous.direction == direction)
        {
            previous.last_tick = tick;
            if tick >= previous.change_at {
                previous.reversing = true;
                previous.direction = -direction;
                previous.change_at = tick + ticks(1.0);
                self.passing = None;
            }
            self.combat_turn = Some(previous);
            return previous.reversing.then_some(previous.direction);
        }
        let seed = context.ship.position.x.to_bits()
            ^ context.ship.position.y.to_bits().rotate_left(21)
            ^ (target_id as u64).rotate_left(43)
            ^ tick.rotate_left(11);
        let mut random = SeededRandom::new(f64::from((seed ^ (seed >> 32)) as u32));
        self.combat_turn = Some(CombatTurn {
            direction,
            change_at: tick + ticks(3.5 + 2.5 * random.next_float()),
            last_tick: tick,
            reversing: false,
        });
        None
    }

    fn observe_target(&mut self, context: FlightContext<'_>, destination: &Movement) -> Vector {
        let mut acceleration = Vector::ZERO;
        if self.target_id == destination.target_id {
            acceleration = self.target_motion.acceleration_at(
                destination.velocity,
                context.tick,
                context.simulation_step,
                context.rules.decision_interval,
            );
            let length = acceleration.length();
            if length > context.ship.acceleration {
                acceleration = acceleration * (context.ship.acceleration / length);
            }
        }
        self.target_id = destination.target_id;
        self.target_motion = MotionObservation {
            velocity: destination.velocity,
            tick: context.tick,
            ..MotionObservation::default()
        };
        acceleration
    }

    fn combat_movement(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
    ) -> (f64, f64, bool) {
        if destination.pass_distance == 0.0 || self.target_id != destination.target_id {
            self.chase_until = 0;
            self.passing = None;
        }
        if destination.pass_distance == 0.0 {
            return (
                destination.follow_distance,
                destination.pass_distance,
                false,
            );
        }
        let ship = context.ship;
        let speed = destination.velocity.length();
        let away = destination
            .velocity
            .dot(destination.position - ship.position)
            > speed * destination.pass_distance * 2.0;
        if speed > ship.maximum_speed * 0.25 && away
            || self.chase_until != 0 && speed > ship.maximum_speed * 0.1
        {
            self.chase_until =
                context.tick + (context.rules.prediction_time / context.simulation_step) as u64;
        }
        if context.tick > self.chase_until {
            self.chase_until = 0;
        }
        if self.chase_until == 0 {
            (
                destination.follow_distance,
                destination.pass_distance,
                false,
            )
        } else {
            (destination.pass_distance * 2.0, 0.0, true)
        }
    }

    fn attack_run(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
        target_radius: f64,
    ) -> Vector {
        let ship = context.ship;
        if let Some(passing) = self.passing {
            let end = destination.position + passing.offset;
            let remaining = end - ship.position;
            if context.tick >= passing.ends_at
                || remaining.length() < 60.0
                || remaining.dot(passing.direction) < 0.0
                || ship.position.distance(destination.position) > 450.0
            {
                self.passing = None;
            } else {
                return end;
            }
        }
        let offset = destination.position - ship.position;
        let mut direction = offset.normalized();
        let drift = ship.velocity - destination.velocity;
        let closing = drift.dot(direction);
        let clearance = ship.radius + target_radius + context.rules.clearance_distance;
        if closing >= 0.0 && offset.length() < clearance + closing * 0.40 {
            if direction.length_squared() == 0.0 {
                direction = direction_of(ship.rotation);
            }
            let mut side = Vector::new(-direction.y, direction.x);
            if drift.dot(side) < 0.0 {
                side = side * -1.0;
            }
            let turn_radius = if ship.maximum_turn_rate > 0.0 {
                ship.velocity.length() / ship.maximum_turn_rate
            } else {
                0.0
            };
            let lateral = destination.pass_distance.max(clearance) + turn_radius * 0.5;
            let offset = direction * (140.0_f64.max(turn_radius * 0.75)) + side * lateral;
            let end = destination.position + offset;
            self.passing = Some(Pass {
                offset,
                direction: (end - ship.position).normalized(),
                ends_at: context.tick + (1.8 / context.simulation_step).ceil() as u64,
            });
            return end;
        }
        destination.position
    }
}

fn aim_turn(ship: ShipMotion, angle: f64, bearing_rate: f64) -> f64 {
    if ship.maximum_turn_rate <= 0.0 {
        return 0.0;
    }
    let desired_rate = bearing_rate + angle * 3.5;
    (desired_rate / ship.maximum_turn_rate).clamp(-1.0, 1.0)
}

pub fn intercept_position(
    context: FlightContext<'_>,
    target: &Movement,
    radius: f64,
    obstacles: &[Obstacle],
) -> Vector {
    let ship = context.ship;
    let lead = (context.rules.response_time * 2.0)
        .min(ship.position.distance(target.position) / ship.maximum_speed.max(1.0));
    let interval = context.rules.decision_interval;
    let mut elapsed = interval.min(lead);
    let mut position = target.position;
    while elapsed > 0.0 {
        let next = target.position.add_scaled(target.velocity, elapsed);
        if !clear_segment(position, next, radius, obstacles, false) {
            break;
        }
        position = next;
        if elapsed == lead {
            break;
        }
        elapsed = (elapsed + interval).min(lead);
    }
    position
}

pub(super) fn direction_of(angle: f64) -> Vector {
    let (sin, cos) = angle.sin_cos();
    Vector::new(cos, sin)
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
