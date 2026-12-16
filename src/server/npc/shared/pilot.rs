//! Persistent pilot decisions for arrivals, detours, and passing attacks.

use crate::npc::shared::approach_pickup::{
    COLLECTION_APPROACH_TIME, CollectionProgress, collect_controls,
};
use crate::npc::shared::approach_pickup::{HatchAim, HatchPass};
use crate::npc::shared::combat_flight::{AttackAim, CombatTurn, Pass, aim_turn};
use crate::npc::shared::flight_recovery::{approach_thrust_limit, damped_turn, limit_on_approach};
use crate::npc::shared::forecast_contact::{ContactForecast, HeldControls, pickup_turn};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::{MotionObservation, Obstacle, clear_segment};
use crate::npc::shared::route_waypoint::{RouteOptions, RoutePlan};
use crate::npc::shared::steering::{
    Avoidance, arrival_thrust, braking_controls, heading_error, turn_command,
};
use crate::protocol::Input;
use crate::specs::NpcMovement;
use crate::utilities::vector::Vector;

#[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
use crate::npc::shared::approach_pickup::PickupForecast;

#[derive(Clone, Copy, Debug)]
pub struct Cruise {
    pub speed: f64,
    pub thrust: f64,
    pub clearance: f64,
}

impl Cruise {
    pub(super) fn thrust_limit(self, ship: ShipMotion, interval: f64) -> f64 {
        if ship.acceleration <= 0.0 {
            return 0.0;
        }
        let delta = (self.speed - ship.velocity.length()) / interval;
        ((self.speed * ship.drag + delta) / ship.acceleration).clamp(0.0, self.thrust)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Movement {
    pub cruise: Option<Cruise>,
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
    // All pilots share route recovery until they reach a working pose or
    // their requested following distance.
    fn traveling(&self, ship: ShipMotion, distance: f64, follow: f64) -> bool {
        let approaching = self.collect
            || self.drilling
            || self.staged_cut
            || self.arrival_heading.is_some()
            || self.reserve_station_envelope;
        distance > follow + 5.0
            && (!approaching || distance > ship.model_radius * 5.0)
            && self.cruise.is_none_or(|limit| limit.speed >= 10.0)
    }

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

pub(in crate::npc) struct TerrainTurn {
    pub(in crate::npc) rock: i64,
    pub(in crate::npc) direction: f64,
    pub(in crate::npc) position: Vector,
    pub(in crate::npc) heading: f64,
    pub(in crate::npc) stage: Option<Vector>,
    pub(in crate::npc) since: u64,
    pub(in crate::npc) blocked: bool,
    pub(in crate::npc) recovery: Option<((f64, f64), u64)>,
    pub(in crate::npc) tried_recoveries: u8,
}

#[derive(Clone, Copy)]
#[cfg_attr(feature = "benchmark-fixtures", derive(serde::Serialize))]
pub(crate) struct RouteWaypoint {
    pub(in crate::npc) position: Vector,
    #[cfg(feature = "benchmark-fixtures")]
    kind: &'static str,
}

#[cfg(feature = "benchmark-fixtures")]
#[derive(Default, Clone, Copy, serde::Serialize)]
pub(crate) struct ProjectileForecast {
    pub(in crate::npc) tracked: usize,
    pub(in crate::npc) projected: bool,
    pub(in crate::npc) danger: bool,
    pub(in crate::npc) clear_inputs: usize,
}

#[derive(Clone, Copy)]
pub(in crate::npc) struct ProjectileDodge {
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
    pub(in crate::npc) careful: bool,
    pub(in crate::npc) waypoint_progress: Option<(Vector, f64)>,
    pub(crate) route_waypoint: Option<RouteWaypoint>,
    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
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
    pub(in crate::npc) scene: Vec<Obstacle>,
    pub(in crate::npc) avoidance: Avoidance,
    pub(in crate::npc) navigation: RoutePlan,
    pub(super) passing: Option<Pass>,
    pub(super) combat_turn: Option<CombatTurn>,
    pub(in crate::npc) terrain_turn: Option<TerrainTurn>,
    pub(in crate::npc) pursuer_dodge: Option<(i64, (f64, f64), u64)>,
    pub(in crate::npc) projectile_dodge: Option<ProjectileDodge>,
    pub(in crate::npc) chase_until: u64,
    pub(in crate::npc) target_id: i64,
    pub(in crate::npc) target_motion: MotionObservation,
    pub(in crate::npc) collection: CollectionProgress,
    pub(super) pickup_hatch: Option<(i64, HatchAim)>,
    pub(super) retry_pickup_search: [(i64, u64); 3],
    pub(super) hatch_pass: Option<HatchPass>,
    pub(in crate::npc) hatch_pass_retry: u64,
    pub(in crate::npc) pivot_retry: Option<(i64, u64)>,
}
impl Pilot {
    pub(in crate::npc) fn careful(&self) -> bool {
        self.careful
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
        // A hold or a directly controlled maneuver interrupts a route, even
        // if normal steering resumes on the very next decision.
        if self.route_waypoint.is_none() || destination.direct_stage {
            self.navigation.pause();
        }
        self.nominal_controls = Some(NominalControls { thrust, turn });
        if destination.guard_collection_departure {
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
        if destination.collect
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
        if !context.launching && destination.collect {
            // A long pickup approach still needs room to brake before it
            // reaches the rocks. Only the final hatch pass uses unfiltered
            // contact-forecast controls.
            let ship = context.ship;
            let controls = (
                approach_thrust_limit(ship, context.rules, context.obstacles, thrust),
                damped_turn(ship, turn),
            );
            // The broad avoidance circle can leave the miner creeping past
            // a chip. Check a short push and the ensuing coast with the hull.
            let push = (0.09, controls.1);
            if self.careful
                && controls.0 < 0.08
                && controls.1.abs() < 0.12
                && (ship.velocity - destination.velocity).length_squared() < 28.0_f64.powi(2)
                && let Some(scene) = forecast.filter(|scene| scene.precise_pickup)
                && (scene.target().position - ship.position).dot(direction_of(ship.rotation))
                    > ship.model_radius * 3.0
                && scene.avoids_bad_pickup_contact(push, 1.6)
            {
                return push;
            }
            return forecast
                .filter(|forecast| {
                    forecast.precise_pickup
                        && ship.position.distance_squared(forecast.target().position)
                            < (ship.model_radius * 4.0).powi(2)
                })
                .map_or(controls, |forecast| {
                    let item = forecast.target();
                    let offset = item.position - ship.position;
                    let drift = ship.velocity - item.velocity;
                    // At high sideways speed a gentle hatch turn carries us past the ore.
                    let input = if !forecast.rocks
                        && drift.cross(offset.normalized()).abs() > ship.maximum_speed * 0.5
                    {
                        (0.0, (controls.1 * 1.8).clamp(-1.0, 1.0))
                    } else {
                        (controls.0.min(forecast.pickup_thrust_limit()), controls.1)
                    };
                    forecast
                        .guard_inbound_pickup(input)
                        .unwrap_or_else(|| forecast.guard_pickup_controls(input, true))
                });
        }
        // Hatch and docking forecasts score the actual thrust and turn.
        // Filtering either afterwards invalidates the predicted contact.
        if !self.careful || context.launching || destination.controls.is_some() {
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
        // A paced ship may have to coast past a rotating edge while waiting
        // to accelerate. Keep the normal hull for unrestricted flight and docking.
        let mut envelope = ship;
        if destination.cruise.is_some()
            && self.navigation.traveling()
            && !destination.reserve_station_envelope
        {
            envelope.radius += 16.0;
        }
        let mut thrust = limit_on_approach(
            envelope,
            context.rules,
            context.obstacles,
            thrust,
            transit_time,
        );
        if let Some(speed) = destination.approach_speed {
            let closing = (ship.velocity - destination.velocity).dot(direction_of(ship.rotation));
            let change = ship.acceleration * context.rules.decision_interval;
            if change > 0.0 {
                thrust = thrust.min(((speed - closing) / change).clamp(0.0, 1.0));
            }
        }
        // Apply convoy pacing before the final hull forecast. A flight that
        // needs less thrust to stay in formation has a different coast path.
        if let Some(cruise) = destination.cruise {
            thrust = thrust.min(cruise.thrust_limit(ship, context.rules.decision_interval));
        }
        let mut turn = damped_turn(ship, turn);
        // Even a small turn throttles one engine. Let the miner run straight
        // between course corrections while there's still room to steer.
        if thrust == 1.0
            && turn.abs() < 0.13
            && ship.position.distance_squared(destination.position)
                > (ship.maximum_speed * 2.9).powi(2)
        {
            turn = 0.0;
        }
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

    pub(super) fn steer_with_aim(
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
        if ignore_id == 0
            || !context
                .obstacles
                .iter()
                .any(|obstacle| obstacle.entity_id == ignore_id)
        {
            self.scene.clear();
            return self.steer_scene(
                context,
                destination,
                context.obstacles,
                target,
                forecast,
                aim,
            );
        }
        let mut scene = std::mem::take(&mut self.scene);
        scene.clear();
        scene.extend(
            context
                .obstacles
                .iter()
                .filter(|obstacle| obstacle.entity_id != ignore_id)
                .cloned(),
        );
        let result = self.steer_scene(context, destination, &scene, target, forecast, aim);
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
        let obstacles = context.obstacles.iter().filter(|obstacle| {
            (!obstacle.asteroid && obstacle.entity_id != destination.target_id)
                || (!contact && obstacle.entity_id != destination.ignore_id)
                || (ship.velocity - obstacle.velocity).length() > 30.0
        });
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
            .avoid(ship, context.rules, heading, thrust, turn, obstacles)
    }

    fn steer_scene(
        &mut self,
        context: FlightContext<'_>,
        destination: &Movement,
        obstacles: &[Obstacle],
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
        let traveling = !destination.direct_stage && destination.traveling(ship, distance, follow);
        // Speed and thrust limits leave less room to correct a turn. Allow
        // for the held input when choosing a gap and braking for the bend.
        let paced = traveling && destination.cruise.is_some();
        let route_radius = if paced {
            ship.radius + ship.velocity.length() * rules.decision_interval * 0.5
        } else {
            ship.radius
        };
        let (waypoint, detour) = if destination.direct_stage {
            (route_target, false)
        } else {
            self.navigation.waypoint(
                RouteOptions {
                    position: ship.position,
                    target: route_target,
                    ship_radius: route_radius,
                    minimum_speed_squared: ship.minimum_speed_squared,
                    simulation_step: context.simulation_step,
                    tick: context.tick,
                    rules,
                    traveling,
                },
                obstacles,
            )
        };
        let mut velocity = destination.velocity;
        let bend = (detour && (self.careful || destination.collect))
            .then(|| {
                let offset = waypoint - ship.position;
                let gap = offset.length();
                let room = gap + ship.model_radius * 0.6;
                if destination.collect
                    && (ship.model_radius * 0.6..ship.model_radius * 5.0).contains(&gap)
                {
                    return Some((room, Vector::ZERO));
                }
                if destination.drilling || paced {
                    let onward = self
                        .navigation
                        .onward_direction(waypoint, route_radius + rules.clearance_distance)?;
                    let alignment = offset.normalized().dot(onward);
                    // Leave room to turn across the next section of a sharp
                    // bend while keeping cruise speed on straighter sections.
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
        // Cruise to distant items with the transit pilot and set up the
        // hatch once the ship reaches the pickup approach.
        let collecting = destination.collect
            && distance < ship.model_radius * 5.0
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
                // Cruise through shallow bends on the way to a prospect.
                // The bend and obstacle limits below still have the last say.
                if !self.careful
                    || destination.collect
                    || destination.drilling
                    || destination.reserve_station_envelope
                    || distance < ship.maximum_speed * 2.5
                    || angle.abs() > 1.0
                {
                    thrust *= 0.0_f64.max(angle.cos());
                }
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
        let target_obstacle = target_entity
            .filter(|target| target.is_ship && (destination.pass_distance > 0.0 || follow > 0.0))
            .map(|target| Obstacle {
                entity_id: target.entity_id,
                velocity: target.velocity,
                acceleration: target_acceleration,
                ..Obstacle::circle(target.position, target.radius)
            });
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
        self.avoidance.avoid(
            ship,
            rules,
            heading,
            thrust,
            turn,
            obstacles.iter().chain(target_obstacle.iter()),
        )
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

pub(in crate::npc) fn direction_of(angle: f64) -> Vector {
    let (sin, cos) = angle.sin_cos();
    Vector::new(cos, sin)
}
