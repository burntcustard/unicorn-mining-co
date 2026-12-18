//! Recover blocked turns and verify close flight controls against real contacts.

use crate::npc::shared::forecast_contact::{ContactForecast, ContactPrediction, HeldControls};
use crate::npc::shared::forecast_contact::{ForecastKind, ForecastSource};
use crate::npc::shared::forecast_contact::{add_pickup_neighbors, contact_forecast};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::closest_point_on_segment;
use crate::npc::shared::perception::{Obstacle, clear_segment};
use crate::npc::shared::pilot::TerrainTurn;
use crate::npc::shared::pilot::{FlightContext, Movement, Pilot, direction_of};
use crate::npc::shared::ship_status::{as_ship, as_station};
use crate::npc::shared::steering::{heading_error, turn_command};
use crate::simulation::game_object::GameObject;
use crate::simulation::geometry::rotate_point;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::EntityKind;
use crate::specs::NpcMovement;
use crate::utilities::vector::Vector;

// The station forecast tests the real hull. Keep normal braking for other obstacles.
fn station_thrust_limit(context: FlightContext<'_>, station: i64) -> f64 {
    let others = context
        .obstacles
        .iter()
        .filter(|obstacle| obstacle.entity_id != station);
    limit_on_approach(context.ship, context.rules, others, 1.0, f64::INFINITY)
}

/// Restore cruise thrust once the installed hull clears the real station.
pub(in crate::npc) fn verified_departure_thrust(
    running: &RunningWorld,
    id: i64,
    station: i64,
    context: FlightContext<'_>,
    ordinary: (f64, f64),
) -> Option<(f64, f64)> {
    let ship = context.ship;
    if ordinary.0 >= 0.98
        || ordinary.1.abs() >= 0.35
        || ship.velocity.length_squared() < (ship.maximum_speed * 0.65).powi(2)
    {
        return None;
    }
    if station_thrust_limit(context, station) < 1.0 {
        return None;
    }
    let forecast = contact_forecast(running, ship, id, station, false, &[])?;
    let input = (1.0, ordinary.1);
    let powered = HeldControls::coast_after(input, context.rules.decision_interval * 2.0);
    forecast.held_motion(powered, 1.4)?.safe.then_some(input)
}

pub(in crate::npc) fn verified_station_approach(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    ordinary: (f64, f64),
) -> Option<(f64, f64)> {
    let ship = context.ship;
    let route = (movement.position - ship.position).normalized();
    if ordinary.0 >= 0.85
        || ordinary.1.abs() >= 0.22
        || ship.velocity.dot(route) < ship.maximum_speed * 0.4
        || direction_of(ship.rotation).dot(route) < 0.985
        || ship.drag <= 0.0
    {
        return None;
    }
    let station = running
        .world
        .entity(movement.target_id)
        .and_then(as_station)?;
    let object = &station.craft.object;
    let gap = object.position.distance(ship.position) - object.radius;
    if !(ship.model_radius * 5.0..ship.model_radius * 16.0).contains(&gap) {
        return None;
    }
    let limit = station_thrust_limit(context, object.id);
    if limit - ordinary.0 <= 0.12 {
        return None;
    }
    let forecast = contact_forecast(running, ship, id, object.id, false, &[])?;
    // Keep boarding speed only while the ship can still coast to a stop
    // outside the moving hull if the bay fails to line up.
    std::iter::once(limit)
        .chain([0.65, 0.4].into_iter().filter(|&power| power < limit))
        .filter(|&power| power - ordinary.0 > 0.12)
        .find_map(|power| {
            let input = (power, ordinary.1);
            let plan = HeldControls::coast_after(input, context.rules.decision_interval);
            let path = forecast.held_motion(plan, 1.6).filter(|path| path.safe)?;
            let start = path.ship.position - path.target.position;
            let stop = start.add_scaled(path.ship.velocity - path.target.velocity, 1.0 / ship.drag);
            let clearance = closest_point_on_segment(Vector::ZERO, start, stop).length();
            (clearance > object.radius + ship.radius).then_some(input)
        })
}

pub(in crate::npc) fn recover_terrain_turn(
    running: &RunningWorld,
    id: i64,
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    if context.launching || movement.controls.is_some() {
        pilot.terrain_turn = None;
        return controls;
    }
    let pickup = movement.protected_pickup.or_else(|| {
        running
            .world
            .entity(movement.ignore_id)
            .filter(|entity| entity.model.object().item)
            .map(|entity| entity.model.object().id)
    });
    let requested = if controls.1.abs() < 0.075 {
        pilot
            .nominal_controls
            .map_or(controls.1, |input| input.turn)
    } else {
        controls.1
    };
    if requested.abs() < 0.075 && pilot.terrain_turn.is_none() {
        return controls;
    }
    // The pickup staging guard can veto a turn before a wing reaches
    // the rock. Still recognize a stall in that approach corridor.
    let staged_hatch = !movement.collect
        && !movement.staged_cut
        && movement.arrival_heading.is_some()
        && pickup.is_some();
    let seam_detour = movement.staged_cut
        && movement.protected_pickup.is_none()
        && movement.target_id != 0
        && (ship.model_radius * 4.0..ship.model_radius * 7.5)
            .contains(&ship.position.distance(movement.position))
        && pilot.route_waypoint.is_some_and(|waypoint| {
            waypoint.position.distance_squared(movement.position) > ship.model_radius.powi(2)
        });
    let staged_cut = movement.staged_cut
        && !movement.drilling
        && (seam_detour
            || movement.protected_pickup.is_some()
                && ship.position.distance_squared(movement.position)
                    < (ship.model_radius * 3.0).powi(2));
    let direct_cut = movement.drilling
        && pickup.is_none()
        && movement.ignore_id != 0
        && ship.position.distance_squared(movement.position) < (ship.model_radius * 2.1).powi(2);
    let aligning_cut = staged_cut || direct_cut;
    let guarded_approach = (staged_hatch || aligning_cut && controls.0 < 0.025)
        && controls.1.abs() < 0.075
        && requested.abs() >= 0.65;
    let anchor = pilot.terrain_turn.as_ref().map(|turn| turn.rock);
    let recovering_cut = aligning_cut
        && pilot
            .terrain_turn
            .as_ref()
            .is_some_and(|turn| turn.stage.is_some());
    let close = ship.radius * 1.1;
    let corridor = close.max(ship.model_radius * 2.25);
    let terrain = context
        .obstacles
        .iter()
        .filter(|obstacle| obstacle.asteroid && obstacle.polygon.is_some())
        .filter_map(|obstacle| {
            let recovering = (staged_hatch || recovering_cut)
                && Some(obstacle.entity_id) == anchor
                && pilot.terrain_turn_recovering();
            let guarded =
                guarded_approach && (!direct_cut || obstacle.entity_id == movement.ignore_id);
            let reach = if guarded || recovering {
                corridor
            } else {
                close
            };
            obstacle
                .distance_below(ship.position, reach)
                .map(|gap| (obstacle, gap))
        })
        .min_by(|(a, a_gap), (b, b_gap)| {
            (Some(a.entity_id) != anchor)
                .cmp(&(Some(b.entity_id) != anchor))
                .then_with(|| a_gap.total_cmp(b_gap))
                .then_with(|| a.entity_id.cmp(&b.entity_id))
        });
    let Some((rock, gap)) =
        terrain.and_then(|(obstacle, gap)| Some((running.world.entity(obstacle.entity_id)?, gap)))
    else {
        pilot.terrain_turn = None;
        return controls;
    };
    let rock = rock.model.object();
    let offset = ship.position - rock.position;
    let surface_velocity = rock.velocity + Vector::new(-offset.y, offset.x) * rock.spin;
    if ship.velocity.length_squared() > 38.0_f64.powi(2)
        && (ship.velocity - surface_velocity).length_squared() > 38.0_f64.powi(2)
    {
        pilot.terrain_turn = None;
        return controls;
    }
    // Outside the usual contact envelope, coasting away from the drill line
    // is no progress toward the stage. Leave close-contact recovery intact.
    let cut_stage = (guarded_approach && aligning_cut && gap >= close).then(|| {
        // The detour's intermediate waypoint can change while a wing is
        // still pinned. Track progress toward the actual drill stage.
        if seam_detour {
            movement.position
        } else {
            pilot
                .route_waypoint
                .map_or(movement.position, |waypoint| waypoint.position)
        }
    });
    if pilot
        .stalled_terrain_turn(context, rock, requested, cut_stage)
        .is_none()
    {
        return controls;
    }
    #[cfg(feature = "benchmark-fixtures")]
    {
        pilot.terrain_turn_action = Some("Turn blocked by rock");
    }
    let Some(mut forecast) = contact_forecast(running, ship, id, rock.id, false, &[]) else {
        return controls;
    };
    if let Some(craft) = running.world.entity(id).and_then(as_ship) {
        forecast.predict_hatch_closing(craft);
    }
    if let Some(item) =
        nearby_loose_ore(running, ship, pickup).and_then(|id| running.world.entity(id))
    {
        let object = item.model.object();
        forecast.track_ore_near_cut(
            ForecastSource {
                object,
                kind: ForecastKind::GameObject,
                prepared: running.prepared_collision_body(object.id),
            },
            Some(object.id),
        );
        add_pickup_neighbors(running, &mut forecast);
    }
    let safe = |input, seconds| {
        forecast
            .held_motion(HeldControls::constant(input), seconds)
            .filter(|path| path.safe)
    };
    let turn = pilot.terrain_turn.as_mut().expect("blocked turn");
    let previous = turn.recovery.take();
    if let Some((input, until)) = previous
        && context.tick < until
        && safe(input, 0.4).is_some()
    {
        turn.recovery = Some((input, until));
        #[cfg(feature = "benchmark-fixtures")]
        {
            pilot.terrain_turn_action = Some(terrain_turn_action(input.1, turn.direction));
        }
        return input;
    }
    let direction = turn.direction;
    let start = rotate_point(ship.position - rock.position, -rock.rotation);
    let heading = heading_error(ship.rotation - rock.rotation);
    let gain = |path: &ContactPrediction| {
        let end = rotate_point(
            path.ship.position - path.target.position,
            -path.target.rotation,
        );
        let rotation = heading_error(path.ship.rotation - path.target.rotation - heading);
        end.distance(start) + (rotation.abs() - rotation * direction * 0.35) * ship.model_radius
    };
    let candidates = [
        (0.0, -direction * 0.46),
        (0.0, -direction * 0.68),
        (0.10, -direction * 0.46),
        (0.18, -direction * 0.55),
        (0.13, 0.0),
        (0.23, 0.0),
        (0.15, direction * 0.42),
    ];
    let chosen = candidates
        .into_iter()
        .enumerate()
        .filter(|(index, _)| turn.tried_recoveries & (1 << index) == 0)
        .filter_map(|(index, input)| {
            let path = safe(input, 0.8)?;
            let motion = gain(&path);
            // The live ship has already tried the original turn. Compare
            // alternate motion with the observed stall, not that forecast.
            (motion > ship.model_radius * 0.12).then_some((
                guarded_approach && gap >= close && input.1 * direction < 0.0,
                motion,
                index,
                input,
            ))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
        .or_else(|| {
            // An item beside the bow can rule out a full swing even when
            // there is clearance to edge the hull around it.
            let index = candidates.len();
            let input = (0.0, -direction * 0.17);
            if pickup.is_none() || turn.tried_recoveries & (1 << index) != 0 {
                return None;
            }
            let motion = gain(&safe(input, 0.8)?);
            (motion > ship.model_radius * 0.12).then_some((false, motion, index, input))
        });
    if let Some((_, _, index, input)) = chosen {
        turn.tried_recoveries |= 1 << index;
        turn.recovery = Some((
            input,
            context.tick + (0.8 / context.simulation_step).ceil() as u64,
        ));
        #[cfg(feature = "benchmark-fixtures")]
        {
            pilot.terrain_turn_action = Some(terrain_turn_action(input.1, turn.direction));
        }
        return input;
    }
    controls
}

#[cfg(feature = "benchmark-fixtures")]
fn terrain_turn_action(turn: f64, blocked_direction: f64) -> &'static str {
    if turn * blocked_direction < 0.0 {
        "Reversing a blocked turn"
    } else {
        "Moving clear of a blocked turn"
    }
}

/// Bring the hull to a working pose for the horn or an installed hatch.
pub(in crate::npc) fn steady_stage(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    ordinary: (f64, f64),
    pickup: Option<&ContactForecast<'_>>,
) -> Option<(f64, f64)> {
    let heading = movement.arrival_heading?;
    let ship = context.ship;
    let offset = movement.position - ship.position;
    let relative = ship.velocity - movement.velocity;
    if context.launching || relative.length_squared() > 70.0_f64.powi(2) {
        return None;
    }
    // An aligned hull just outside the usual staging range can still
    // advance safely into a hatch lane that the wider avoidance circle vetoes.
    let gap = offset.length();
    if gap > ship.model_radius * 2.8 {
        let forecast = pickup?;
        let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation);
        let speed_squared = relative.length_squared();
        let reach = if speed_squared < 8.0_f64.powi(2) {
            3.65
        } else {
            3.25
        };
        if gap > ship.model_radius * reach
            || ordinary.0 >= 0.045
            || speed_squared >= 18.0_f64.powi(2)
            || angle.abs() >= 0.32
        {
            return None;
        }
        let turn = turn_command(angle, ship.maximum_turn_rate, 1.65).clamp(-0.3, 0.3);
        let input = (0.4, turn);
        let controls = HeldControls::coast_after(input, context.rules.decision_interval * 4.0);
        let horizon = 1.45;
        let path = forecast.held_motion(controls, horizon)?;
        let destination = movement.position.add_scaled(movement.velocity, horizon);
        return (path.safe
            && path.pickup_impact <= 8.0
            && path.ship.position.distance(destination) < gap - ship.model_radius * 0.08)
            .then_some(input);
    }
    let mut cutting;
    let forecast = if let Some(pickup) = pickup {
        pickup
    } else {
        cutting = contact_forecast(running, ship, id, movement.target_id, false, &[])?;
        let craft = running.world.entity(id).and_then(as_ship)?;
        cutting.predict_hatch_closing(craft);
        if let Some(item) = nearby_loose_ore(running, ship, movement.protected_pickup) {
            let source = running.world.entity(item)?.model.object();
            cutting.track_ore_near_cut(
                ForecastSource {
                    object: source,
                    kind: ForecastKind::GameObject,
                    prepared: running.prepared_collision_body(item),
                },
                movement.protected_pickup,
            );
            add_pickup_neighbors(running, &mut cutting);
        }
        &cutting
    };
    let horizon = 1.25;
    let destination = movement.position.add_scaled(movement.velocity, horizon);
    let final_heading = heading
        + if pickup.is_none() {
            forecast.target().spin * horizon
        } else {
            0.0
        };
    let score = |path: &ContactPrediction| {
        if pickup.is_some() && path.arrived && path.pickup_impact <= 8.0 {
            return (path.seconds - horizon) * ship.model_radius;
        }
        path.ship.position.distance(destination)
            + heading_error(path.ship.rotation - final_heading).abs() * ship.model_radius * 0.6
            + (path.ship.velocity - movement.velocity).length() * 0.42
            + path.ship.spin.abs() * 4.0
    };
    let ordinary_path = forecast
        .coast_motion(ordinary, horizon)
        .filter(|path| path.safe);
    let best_ordinary = ordinary_path.as_ref().map_or(f64::INFINITY, score);
    let interval = context.rules.decision_interval;
    let turn_on = |bearing| {
        turn_command(
            heading_error(bearing - ship.rotation),
            ship.maximum_turn_rate,
            1.65,
        )
        .clamp(-0.76, 0.76)
    };
    let translation = offset - relative * 0.48;
    let transit_turn = turn_on(translation.y.atan2(translation.x));
    let arrival_turn = turn_on(final_heading);
    let forward = direction_of(ship.rotation);
    let drive = movement.approach_speed.map_or(0.22, |speed| {
        ((speed - relative.dot(forward)) / (ship.acceleration * interval).max(1.0)).clamp(0.0, 0.30)
    });
    // The steering limits can give several headings the same turn.
    let turns = [ordinary.1, transit_turn, arrival_turn, 0.0];
    let staged = turns
        .into_iter()
        .enumerate()
        .filter(|(i, turn)| !turns[..*i].contains(turn))
        .flat_map(|(_, turn)| {
            std::iter::once((0.0, turn)).chain((drive != 0.0).then_some((drive, turn)))
        })
        .filter_map(|input| {
            let plan = HeldControls::coast_after(input, interval * 2.0);
            let path = forecast.held_motion(plan, horizon)?;
            let cost = score(&path) + (input.1 - ordinary.1).abs() * 2.0;
            (path.safe && cost + 3.0 < best_ordinary).then_some((
                cost,
                input,
                path.ship.position.distance(destination),
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let closing = staged.map_or_else(
        || {
            ordinary_path.map_or(f64::INFINITY, |path| {
                path.ship.position.distance(destination)
            })
        },
        |(_, _, gap)| gap,
    );
    let line_up_cut = movement.staged_cut
        && relative.length_squared() < 24.0_f64.powi(2)
        && heading_error(heading - ship.rotation).abs() < 0.32
        && offset.cross(direction_of(heading)).abs() > ship.model_radius * 0.95;
    let regain_hatch_line = pickup.is_some()
        && relative.length_squared() < 34.0_f64.powi(2)
        && gap >= ship.model_radius * 1.4
        && relative.dot(offset) < -3.0 * gap;
    // A ship can face the final catch heading while drifting out of the
    // hatch lane. Check the turn toward the lane before settling for a coast.
    let pivot = transit_turn.abs() >= 0.65 && (regain_hatch_line || ordinary.1.abs() < 0.075);
    if (line_up_cut || regain_hatch_line)
        && ordinary.0 < 0.045
        && (ordinary.1.abs() >= 0.65 || pivot)
        && closing >= gap - ship.model_radius * 0.2
        && let Some(input) =
            stage_translation(context, movement, forecast, translation, regain_hatch_line)
    {
        return Some(input);
    }
    staged.map(|(_, input, _)| input)
}

fn stage_translation(
    context: FlightContext<'_>,
    movement: &Movement,
    forecast: &ContactForecast<'_>,
    translation: Vector,
    protect_pickup: bool,
) -> Option<(f64, f64)> {
    let ship = context.ship;
    let angle = heading_error(translation.y.atan2(translation.x) - ship.rotation);
    let rate = ship.maximum_turn_rate * 0.76;
    if rate <= 0.0 {
        return None;
    }
    // Project the forward path as well as the pivot. Turning to face the
    // final working heading can leave the ship drifting away from its lane.
    let alternate = angle - angle.signum() * std::f64::consts::TAU;
    [angle, alternate]
        .into_iter()
        .filter_map(|angle| {
            let pivot = angle.abs() / rate;
            if !(context.simulation_step..=1.9).contains(&pivot) {
                return None;
            }
            let input = (0.0, angle.signum() * 0.76);
            let horizon = pivot + if protect_pickup { 1.2 } else { 0.9 };
            let drive = if protect_pickup { 0.33 } else { 0.24 };
            let controls = HeldControls {
                initial: input,
                after: Some((pivot, (drive, 0.0))),
            };
            let path = forecast.held_motion(controls, horizon)?;
            let destination = movement.position.add_scaled(movement.velocity, horizon);
            let closed = ship.position.distance(movement.position)
                - path.ship.position.distance(destination);
            let progressing = if protect_pickup {
                closed > 0.0
                    && path.pickup_impact <= 8.0
                    && (path.ship.velocity - movement.velocity)
                        .dot((destination - path.ship.position).normalized())
                        > 12.0
            } else {
                closed > ship.model_radius * 0.35
            };
            (path.safe && progressing).then_some((closed - pivot * ship.model_radius * 0.25, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, input)| input)
}

// max_by favors the last equal score. Keep the last occurrence of each
// input when steering or cruise limits collapse several choices into one.
pub(in crate::npc) fn distinct_inputs<T: Copy + PartialEq, const N: usize>(
    values: [T; N],
) -> impl Iterator<Item = T> {
    values
        .into_iter()
        .enumerate()
        .filter_map(move |(i, value)| (!values[i + 1..].contains(&value)).then_some(value))
}

pub(super) fn waypoint_inputs(
    turn: f64,
    desired: f64,
    thrust: [f64; 3],
) -> impl Iterator<Item = (f64, f64)> {
    let turns = [turn, desired, desired - 0.18, desired + 0.18].map(|turn| turn.clamp(-1.0, 1.0));
    distinct_inputs(turns)
        .flat_map(move |turn| distinct_inputs(thrust).map(move |power| (power, turn)))
}

pub(in crate::npc) fn verify_waypoint_approach(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    waypoint: Option<Vector>,
    stalled_waypoint: bool,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    let waypoint =
        waypoint.filter(|point| point.distance_squared(ship.position) > 10.0_f64.powi(2));
    let destination = waypoint.unwrap_or(movement.position);
    let course = destination - ship.position;
    // A stage beyond the current bend can need the same checked pivot as
    // an escape. Nearby cutting poses still use the staging controls.
    let detour_to_cut = movement.staged_cut
        && ship.position.distance_squared(movement.position) > (ship.model_radius * 4.0).powi(2)
        && waypoint.is_some_and(|point| {
            point.distance_squared(movement.position) > ship.model_radius.powi(2)
        });
    let can_pivot = movement.escape_terrain || detour_to_cut || stalled_waypoint;
    let angle = heading_error(course.y.atan2(course.x) - ship.rotation);
    if context.launching
        || controls.0 > 0.045
        || ship.velocity.length_squared() > 32.0_f64.powi(2)
        || course.length_squared()
            < if movement.staged_cut || waypoint.is_some() {
                10.0_f64.powi(2)
            } else {
                ship.radius.powi(2)
            }
        || !can_pivot && angle.abs() > 0.85
    {
        return controls;
    }
    let world = &running.world;
    let target = (movement.drilling && movement.ignore_id != 0)
        .then_some(movement.ignore_id)
        .or_else(|| {
            context
                .obstacles
                .iter()
                .filter_map(|obstacle| {
                    let gap = obstacle.distance_below(ship.position, ship.radius * 3.8)?;
                    (obstacle.asteroid
                        || world.entity(obstacle.entity_id).and_then(as_ship).is_some())
                    .then_some((obstacle, gap))
                })
                .min_by(|(a, a_gap), (b, b_gap)| {
                    // Include the pursuing craft as the target if it is nearby.
                    // The forecast already includes the neighboring asteroids.
                    a.asteroid
                        .cmp(&b.asteroid)
                        .then_with(|| a_gap.total_cmp(b_gap))
                })
                .map(|(obstacle, _)| obstacle.entity_id)
        });
    let Some(mut forecast) =
        target.and_then(|target| contact_forecast(running, ship, id, target, false, &[]))
    else {
        return controls;
    };
    if let Some(pickup) = movement.protected_pickup
        && nearby_loose_ore(running, ship, Some(pickup)).is_some()
        && let Some(craft) = world.entity(id).and_then(as_ship)
        && let Some(item) = world.entity(pickup).map(|entity| entity.model.object())
        && let Some(prepared) = running.prepared_collision_body(pickup)
    {
        forecast.predict_hatch_closing(craft);
        forecast.track_ore_near_cut(
            ForecastSource {
                object: item,
                kind: ForecastKind::GameObject,
                prepared: Some(prepared),
            },
            Some(pickup),
        );
        add_pickup_neighbors(running, &mut forecast);
    }
    let desired = turn_command(angle, ship.maximum_turn_rate, 1.8);
    let direction = course.normalized();
    let horizon = 1.35;
    let progress = |prediction: &ContactPrediction| {
        course.length() - prediction.ship.position.distance(destination)
            + direction.dot(prediction.ship.velocity) * 0.3
    };
    let baseline = forecast
        .coast_motion(controls, horizon)
        .as_ref()
        .map_or(0.0, progress);
    let thrust = if movement.staged_cut {
        [0.08, 0.16, 0.25]
    } else if stalled_waypoint {
        // A low tap may never overcome the simulation's minimum speed.
        // Compare full departure thrust with smaller bursts against the hull.
        let cap = movement.cruise.map_or(1.0, |limit| {
            limit.thrust_limit(ship, context.rules.decision_interval)
        });
        [0.25 * cap, 0.5 * cap, cap]
    } else {
        [0.12, 0.23, 0.36]
    };
    let feed = waypoint_inputs(controls.1, desired, thrust)
        .filter(|&input| angle.abs() <= 0.85 && input != controls)
        .filter_map(|input| {
            let path = forecast.coast_motion(input, horizon)?;
            let gain = progress(&path) - input.1.abs() * 1.5;
            (path.safe && gain > baseline + 3.0).then_some((gain, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, input)) = feed {
        return input;
    }
    if !can_pivot || angle.abs() < 0.25 || ship.maximum_turn_rate <= 0.0 {
        return controls;
    }
    // A stalled ship can have clearance to rotate the long way onto a
    // waypoint. Test both turns, including the forward path after the turn.
    let interval = context.rules.decision_interval.max(context.simulation_step);
    let spin = ship.spin / ship.maximum_turn_rate;
    [angle, angle - angle.signum() * std::f64::consts::TAU]
        .into_iter()
        .flat_map(|turn| {
            let duration = turn.abs() / (ship.maximum_turn_rate * 0.8);
            [-0.10, 0.14].map(move |change| {
                let delay = ((duration + change) / interval).round().max(1.0) * interval;
                (turn.signum() * 0.8, delay)
            })
        })
        .filter(|(_, delay)| *delay <= 1.8)
        .filter_map(|(turn, delay)| {
            let input = (0.0, turn);
            let plan = HeldControls {
                initial: input,
                after: Some((delay, (0.16, 0.0))),
            };
            let path = forecast.held_motion(plan, delay + 0.75)?;
            let gain = progress(&path) - delay * 4.0 - (spin - turn).abs() * 2.0;
            (path.safe && gain > baseline + 2.0).then_some((gain, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(controls, |(_, input)| input)
}

/// Bank toward the space on our side of the closest pass. For a
/// head-on encounter either side works, so continue the current turn.
pub(in crate::npc) fn passing_turn(ship: ShipMotion, other: &GameObject, horizon: f64) -> f64 {
    let offset = ship.position - other.position;
    let relative = ship.velocity - other.velocity;
    let gap = closest_point_on_segment(Vector::ZERO, offset, offset.add_scaled(relative, horizon));
    let side = direction_of(ship.rotation).cross(gap);
    if side.abs() < 1.0 {
        ship.spin.signum()
    } else {
        side.signum()
    }
}

pub(super) fn hull_alternatives((thrust, turn): (f64, f64)) -> impl Iterator<Item = (f64, f64)> {
    let right = (turn + 0.55).clamp(-1.0, 1.0);
    let left = (turn - 0.55).clamp(-1.0, 1.0);
    let inputs = [
        (thrust, turn),
        (thrust * 0.5, turn),
        (0.0, turn),
        (thrust * 0.5, turn * 0.4),
        (0.0, turn * 0.4),
        (0.0, 0.0),
        (0.0, right),
        (0.0, left),
        (0.3, right),
        (0.3, left),
    ];
    // The original input has already failed. Try each alternative once
    // in order, since the first safe maneuver wins.
    inputs
        .into_iter()
        .enumerate()
        .skip(1)
        .filter_map(move |(i, input)| (!inputs[..i].contains(&input)).then_some(input))
}

pub(in crate::npc) fn protect_hull(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    controls: (f64, f64),
    horizon: f64,
) -> (f64, f64) {
    let motion = context.ship;
    let forward = direction_of(motion.rotation);
    let ahead = motion.position
        + motion.velocity * horizon
        + forward * (motion.acceleration * controls.0 * context.rules.decision_interval * horizon);
    let nearby = context
        .obstacles
        .iter()
        .filter(|obstacle| {
            (obstacle.asteroid
                || obstacle.station
                || running
                    .world
                    .entity(obstacle.entity_id)
                    .and_then(as_ship)
                    .is_some_and(|ship| !ship.craft.object.dead && ship.craft.docked_to.is_none()))
                && closest_point_on_segment(
                    obstacle.position,
                    motion.position,
                    ahead - obstacle.velocity * horizon,
                )
                .distance_squared(obstacle.position)
                    <= (obstacle.radius + motion.radius + 10.0).powi(2)
        })
        .min_by(|a, b| {
            a.distance(motion.position)
                .total_cmp(&b.distance(motion.position))
        });
    let Some(forecast) = nearby
        .and_then(|obstacle| contact_forecast(running, motion, id, obstacle.entity_id, false, &[]))
    else {
        return controls;
    };
    let Some(mut least_damage) = forecast
        .coast_motion(controls, horizon)
        .filter(|path| !path.safe)
    else {
        return controls;
    };
    let mut best = controls;
    for input in hull_alternatives(controls) {
        let Some(path) = forecast.coast_motion(input, horizon) else {
            continue;
        };
        if path.safe {
            return input;
        }
        if path.collision_damage < least_damage.collision_damage
            || path.collision_damage == least_damage.collision_damage
                && path.seconds > least_damage.seconds + context.rules.decision_interval * 0.5
        {
            (best, least_damage) = (input, path);
        }
    }
    best
}

impl Pilot {
    pub(in crate::npc) fn reset_waypoint_progress(&mut self) {
        self.waypoint_progress = None;
    }

    pub(in crate::npc) fn waypoint_stall_duration(
        &mut self,
        now: f64,
        ship: ShipMotion,
        movement: &Movement,
        thrust: f64,
    ) -> Option<f64> {
        if movement.waiting
            || thrust >= 0.06
            || ship.velocity.length_squared() > 14.0_f64.powi(2)
            || ship.position.distance_squared(movement.position) < (ship.model_radius * 2.5).powi(2)
        {
            self.reset_waypoint_progress();
            return None;
        }
        Some(waypoint_progress_duration(
            &mut self.waypoint_progress,
            now,
            ship.position,
        ))
    }

    pub(in crate::npc) fn stalled_terrain_turn(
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

    pub(in crate::npc) fn terrain_turn_needs_cut(&self) -> bool {
        self.terrain_turn
            .as_ref()
            .is_some_and(|turn| turn.blocked && turn.recovery.is_none())
    }

    pub(in crate::npc) fn terrain_turn_recovering(&self) -> bool {
        self.terrain_turn
            .as_ref()
            .is_some_and(|turn| turn.recovery.is_some())
    }
}

pub(in crate::npc) fn waypoint_progress_duration(
    progress: &mut Option<(Vector, f64)>,
    now: f64,
    position: Vector,
) -> f64 {
    let progress = progress.get_or_insert((position, now));
    if progress.0.distance_squared(position) > 14.0_f64.powi(2) {
        *progress = (position, now);
    }
    now - progress.1
}

pub(super) fn damped_turn(ship: ShipMotion, turn: f64) -> f64 {
    if ship.maximum_turn_rate <= 0.0 {
        return turn;
    }
    let current = (ship.spin / ship.maximum_turn_rate).clamp(-1.0, 1.0);
    let turn = turn.clamp(current - 0.35, current + 0.35);
    if turn.abs() < 0.02 { 0.0 } else { turn }
}

const TERRAIN_APPROACH_SPEED: f64 = 14.0;

pub(super) fn approach_thrust_limit(
    ship: ShipMotion,
    rules: NpcMovement,
    obstacles: &[Obstacle],
    thrust: f64,
) -> f64 {
    limit_on_approach(ship, rules, obstacles, thrust, f64::INFINITY)
}

pub(super) fn limit_on_approach<'a>(
    ship: ShipMotion,
    rules: NpcMovement,
    obstacles: impl IntoIterator<Item = &'a Obstacle>,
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
            // the whole braking path clears the outline as it turns.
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
pub(in crate::npc) fn nearby_loose_ore(
    running: &RunningWorld,
    ship: ShipMotion,
    pickup: Option<i64>,
) -> Option<i64> {
    running
        .world
        .entities()
        .filter_map(|entity| match &entity.model {
            EntityKind::Item(item) if item.object.mined || pickup == Some(item.object.id) => {
                Some(&item.object)
            }
            _ => None,
        })
        .filter_map(|item| {
            let relative_speed = (ship.velocity - item.velocity).length().min(110.0);
            let reach = item.radius + ship.radius + relative_speed * 1.3 + ship.acceleration * 0.08;
            let distance = ship.position.distance_squared(item.position);
            (!item.dead && !item.buried && distance < reach.powi(2)).then_some((distance, item.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

/// Look far enough ahead to dodge a projectile on the current escape course.
pub(in crate::npc) const PROJECTILE_EVASION_TIME: f64 = 1.2;
