use super::{
    ForecastKind, ForecastSource, Host, SIGHT_RANGE, add_mining_pickup_neighbors, as_ship,
    as_station, attack_weapon, collection_centers, contact_forecast,
    contact_forecast_with_terrain_reach, flight_context, intact_modules, nearby_mining_pickup,
    physical_bounds,
};
use crate::npc::contact_forecast::{
    ContactForecast, ContactPrediction, DrillContact, HeldControls,
};
use crate::npc::flight::{AttackWeapon, FlightContext, Movement, Pilot, direction_of};
use crate::npc::miner::{
    Activity, Controller, DrillApproach, MAX_CUT_APPROACH_SPEED, MinerEnvironment,
    POCKET_ESCAPE_SECONDS, State,
};
use crate::npc::perception::{clear_sight, closest_point_on_segment, segment_distance_squared};
use crate::npc::prediction::ShipMotion;
use crate::npc::steering::{heading_error, turn_command};
use crate::objects::ship::Ship;
use crate::objects::station::Station;
use crate::protocol::{Input, StationDescription};
use crate::simulation::asteroid::Asteroid;
use crate::simulation::geometry::rotate_point;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::EntityKind;
use crate::specs::{Catalog, Miner};
use crate::utilities::tick_timer::{TickTimerOptions, tick_due};
use crate::utilities::vector::Vector;

/// Restore cruise thrust once the installed hull clears the real station.
pub(super) fn verified_departure_thrust(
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
    // Only replace the station's envelope with its actual collision geometry.
    let other_obstacles: Vec<_> = context
        .obstacles
        .iter()
        .filter(|obstacle| obstacle.entity_id != station)
        .cloned()
        .collect();
    if crate::npc::flight::approach_thrust_limit(ship, context.rules, &other_obstacles, 1.0) < 1.0 {
        return None;
    }
    let forecast = contact_forecast(running, ship, id, station, false, &[])?;
    let input = (1.0, ordinary.1);
    let powered = HeldControls {
        initial: input,
        after: Some((context.rules.decision_interval * 2.0, (0.0, 0.0))),
    };
    forecast.held_motion(powered, 1.4)?.safe.then_some(input)
}

pub(super) fn verified_station_approach(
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
    let others: Vec<_> = context
        .obstacles
        .iter()
        .filter(|obstacle| obstacle.entity_id != object.id)
        .cloned()
        .collect();
    let limit = crate::npc::flight::approach_thrust_limit(ship, context.rules, &others, 1.0);
    let forecast = contact_forecast(running, ship, id, object.id, false, &[])?;
    // Keep boarding speed only while the ship can still coast to a stop
    // outside the moving hull if the bay fails to line up.
    std::iter::once(limit)
        .chain([0.65, 0.4].into_iter().filter(|&power| power < limit))
        .filter(|&power| power - ordinary.0 > 0.12)
        .find_map(|power| {
            let input = (power, ordinary.1);
            let plan = HeldControls {
                initial: input,
                after: Some((context.rules.decision_interval, (0.0, 0.0))),
            };
            let path = forecast.held_motion(plan, 1.6).filter(|path| path.safe)?;
            let start = path.ship.position - path.target.position;
            let stop = start.add_scaled(path.ship.velocity - path.target.velocity, 1.0 / ship.drag);
            let clearance = closest_point_on_segment(Vector::ZERO, start, stop).length();
            (clearance > object.radius + ship.radius).then_some(input)
        })
}

pub(super) fn traffic_clearance(
    ship: ShipMotion,
    other: &crate::simulation::game_object::GameObject,
) -> f64 {
    (ship.radius + other.radius + ship.model_radius * 0.52)
        .min(ship.position.distance(other.position) * 0.85)
}

pub(super) fn avoid_pursuer_line(
    running: &RunningWorld,
    id: i64,
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    movement: &Movement,
    ordinary: (f64, f64),
) -> (f64, f64) {
    let held = pilot.pursuer_dodge.take();
    let Some(pirate) = movement.hostile_pursuer else {
        return ordinary;
    };
    let ship = context.ship;
    let goal = movement.position;
    let distance = ship.position.distance(goal);
    if movement.controls.is_some() || distance <= ship.model_radius * 14.0 {
        return ordinary;
    }
    let world = &running.world;
    let Some(pursuer) = world.entity(pirate).and_then(as_ship) else {
        return ordinary;
    };
    let object = &pursuer.craft.object;
    let offset = ship.position - object.position;
    let line = offset.normalized();
    let rules = &world.catalog.pirate_spec;
    let hold = context.rules.decision_interval * 3.0;
    let hold_ticks = (hold / context.simulation_step).round().max(1.0) as u64;
    let continuing =
        held.filter(|&(attacker, _, until)| attacker == pirate && context.tick < until);
    let follow_through = held.filter(|&(attacker, _, until)| {
        attacker == pirate
            && (until..until + hold_ticks).contains(&context.tick)
            && pursuer.npc_state == "Fighting"
    });
    let aim = heading_error(line.y.atan2(line.x) - object.rotation);
    let escape_speed = ship.velocity.length();
    let aiming_at_escape = aim.abs() <= rules.aim_tolerance * 1.7;
    // A warned ship can leave the firing line while the attacker is still
    // turning and the escape route has only just opened.
    let turning_into_aim = object.spin.abs() > 0.5
        && (0.0..=hold + context.simulation_step).contains(&(aim / object.spin));
    let aligned = ship.velocity.normalized().dot(line) >= 0.9
        && (aiming_at_escape && escape_speed >= ship.maximum_speed * 0.75
            || turning_into_aim && escape_speed >= ship.model_radius);
    if object.dead
        || pursuer.craft.docked_to.is_some()
        || pursuer.craft.transit_time != 0.0
        || offset.length_squared() > rules.firing_distance.powi(2)
        || continuing.is_none() && follow_through.is_none() && !aligned
        || !matches!(attack_weapon(pursuer), AttackWeapon::Projectile { .. })
        || !clear_sight(object.position, ship.position, id, world.entities())
    {
        return ordinary;
    }
    let Some(forecast) = contact_forecast(running, ship, id, pirate, false, &[]) else {
        return ordinary;
    };
    let horizon = 1.25;
    let project = |input, after| {
        forecast
            .held_motion(
                HeldControls {
                    initial: input,
                    after,
                },
                horizon,
            )
            .filter(|path| path.safe)
    };
    if let Some((_, input, until)) = continuing {
        let remaining = (until - context.tick) as f64 * context.simulation_step;
        if project(input, Some((remaining, ordinary))).is_some() {
            pilot.pursuer_dodge = Some((pirate, input, until));
            return input;
        }
    }
    if let Some((_, bank, until)) = follow_through {
        let remaining = (until + hold_ticks - context.tick) as f64 * context.simulation_step;
        // Ease out of the bank while still moving sideways. Turning straight
        // back onto the route can give the pursuer a clear second shot.
        let input = (ordinary.0.max(bank.0), bank.1 * 0.4);
        if project(input, Some((remaining, ordinary)))
            .is_some_and(|path| path.ship.position.distance(goal) + 20.0 < distance)
        {
            pilot.pursuer_dodge = Some((pirate, bank, until));
            return input;
        }
    }
    if !aligned {
        return ordinary;
    }
    let Some(base) = project(ordinary, None) else {
        return ordinary;
    };
    let lateral = |path: &ContactPrediction| {
        (path.ship.position - path.target.position)
            .cross(line)
            .abs()
    };
    let base_gap = base.ship.position.distance(goal);
    let base_lateral = lateral(&base);
    if base_lateral >= ship.model_radius || distance - base_gap < 20.0 {
        return ordinary;
    }
    // Respond to the spoken attack warning while there is still room to
    // change course. At cruise speed a shot can arrive before a turn moves
    // the hull sideways far enough.
    let departure = [-0.6, -0.4, -0.25, 0.25, 0.4, 0.6]
        .into_iter()
        .filter_map(|turn| {
            let input = (ordinary.0.max(0.65), (ordinary.1 + turn).clamp(-1.0, 1.0));
            let path = project(input, Some((hold, ordinary)))?;
            let extra_gap = path.ship.position.distance(goal) - base_gap;
            let clearance = lateral(&path) - base_lateral;
            (clearance >= ship.model_radius * 0.55 && extra_gap <= ship.model_radius)
                .then_some((clearance - extra_gap * 0.8 - turn.abs() * 8.0, input))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, input)) = departure {
        let until = context.tick + hold_ticks;
        pilot.pursuer_dodge = Some((pirate, input, until));
        return input;
    }
    ordinary
}

pub(super) fn recover_terrain_turn(
    running: &RunningWorld,
    id: i64,
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    if !pilot.careful() || context.launching || movement.controls.is_some() {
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
        .map(|obstacle| (obstacle, obstacle.distance(ship.position)))
        .filter(|(obstacle, gap)| {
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
            *gap < reach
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
        nearby_mining_pickup(running, ship, pickup).and_then(|id| running.world.entity(id))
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
        add_mining_pickup_neighbors(running, &mut forecast);
    }
    let safe = |input, seconds| {
        forecast
            .held_motion(
                HeldControls {
                    initial: input,
                    after: None,
                },
                seconds,
            )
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
pub(super) fn steady_stage(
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
        let controls = HeldControls {
            initial: input,
            after: Some((context.rules.decision_interval * 4.0, (0.0, 0.0))),
        };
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
        if let Some(item) = nearby_mining_pickup(running, ship, movement.protected_pickup) {
            let source = running.world.entity(item)?.model.object();
            cutting.track_ore_near_cut(
                ForecastSource {
                    object: source,
                    kind: ForecastKind::GameObject,
                    prepared: running.prepared_collision_body(item),
                },
                movement.protected_pickup,
            );
            add_mining_pickup_neighbors(running, &mut cutting);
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
    let staged = [ordinary.1, transit_turn, arrival_turn, 0.0]
        .into_iter()
        .flat_map(|turn| [(0.0, turn), (drive, turn)])
        .filter_map(|input| {
            let plan = HeldControls {
                initial: input,
                after: Some((interval * 2.0, (0.0, 0.0))),
            };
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
        && (ship.model_radius * 1.4..=ship.model_radius * 2.8).contains(&offset.length())
        && relative.dot(offset.normalized()) < -3.0;
    // A vetoed turn still needs a tested pivot if the ship is off the cutting line.
    let stalled_cut_turn = line_up_cut && ordinary.1.abs() < 0.075 && transit_turn.abs() >= 0.65;
    if (line_up_cut || regain_hatch_line)
        && ordinary.0 < 0.045
        && (ordinary.1.abs() >= 0.65 || stalled_cut_turn)
        && closing >= offset.length() - ship.model_radius * 0.2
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
    // Project the forward leg as well as the pivot. Turning to face the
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

/// Look ahead through the first few powered steps of a retreat. Coasting
/// after the first step can miss a closing ship when the pilot keeps turning.
pub(super) fn avoid_retreat_traffic(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    if movement.controls.is_some() {
        return controls;
    }
    let ship = context.ship;
    let traffic = context
        .obstacles
        .iter()
        .filter(|obstacle| {
            obstacle.position.distance_squared(ship.position) < (ship.radius * 9.0).powi(2)
                && running
                    .world
                    .entity(obstacle.entity_id)
                    .and_then(as_ship)
                    .is_some_and(|other| other.craft.docked_to.is_none())
        })
        .min_by(|a, b| {
            a.position
                .distance_squared(ship.position)
                .total_cmp(&b.position.distance_squared(ship.position))
        });
    let Some(mut forecast) = traffic
        .and_then(|traffic| contact_forecast(running, ship, id, traffic.entity_id, false, &[]))
    else {
        return controls;
    };
    if let Some(craft) = running.world.entity(id).and_then(as_ship) {
        forecast.predict_hatch_closing(craft);
    }
    let horizon = 1.65;
    let powered = context.rules.decision_interval * 3.0;
    let margin = traffic_clearance(ship, forecast.target());
    let project = |input| {
        forecast.held_motion(
            HeldControls {
                initial: input,
                after: Some((powered, (0.0, 0.0))),
            },
            horizon,
        )
    };
    let Some(ordinary) = project(controls) else {
        return controls;
    };
    if ordinary.safe && ordinary.closest_centers >= margin {
        return controls;
    }
    let route = (movement.position - ship.position).normalized();
    [-1.0, -0.65, -0.35, 0.0, 0.35, 0.65, 1.0]
        .into_iter()
        .flat_map(|turn| [0.0, 0.25, 0.48, controls.0].map(|thrust| (thrust, turn)))
        .filter_map(|input| {
            let path = project(input).filter(|path| path.safe)?;
            let clear = path.closest_centers >= margin;
            if !clear && ordinary.safe && path.closest_centers < ordinary.closest_centers + 3.0 {
                return None;
            }
            let separation = path.ship.position.distance(path.target.position);
            let gain = (path.ship.position - ship.position).dot(route)
                + path.ship.velocity.dot(route) * 0.35
                + separation.min(ship.radius * 4.0) * 0.4
                - (input.1 - controls.1).abs() * 10.0;
            Some((
                clear,
                if clear { gain } else { path.closest_centers },
                input,
            ))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
        .map_or(controls, |(_, _, input)| input)
}

impl Host<'_, '_> {
    fn mining_observers(&self) -> impl Iterator<Item = Vector> {
        self.world
            .players
            .iter()
            .filter(|player| player.in_sector && player.connected)
            .filter_map(|player| {
                let ship = self.live_ship(player.ship_id)?;
                let object = &ship.craft.object;
                (!object.dead && object.player_number == Some(player.observer_id))
                    .then_some(object.position)
            })
    }

    pub(super) fn dispatch_miners(
        &mut self,
        catalog: &Catalog,
        miners: &mut Vec<Controller>,
        check_at: &mut u64,
    ) {
        let rules = &catalog.miner_spec;
        let timer = TickTimerOptions {
            tick: self.tick(),
            step: catalog.simulation.simulation_step,
            interval: rules.launch_interval,
            interval_max: 0.0,
        };
        if !tick_due(check_at, timer, || unreachable!()) {
            return;
        }
        let observers: Vec<_> = self.mining_observers().collect();
        // A miner only keeps a sector streaming while a player is in its area.
        // A disabled ship can be retired once it disappears from player view.
        miners.retain(|miner| {
            let nearby = self.live_ship(miner.ship_id).is_some_and(|ship| {
                let position = ship.craft.object.position;
                // Let the controller settle a completed delivery even if the player just left.
                (ship.craft.docked_to == Some(miner.state.home_id)
                    && miner.state.activity != Activity::Docked)
                    || observers.iter().any(|observer| {
                        position.distance_squared(*observer) <= SIGHT_RANGE.powi(2)
                            || (!matches!(
                                miner.state.activity,
                                Activity::Stranded | Activity::Docked
                            ) && miner.state.home.position.distance_squared(*observer)
                                <= rules.operating_radius.powi(2))
                    })
            });
            if !nearby {
                self.remove(miner.ship_id, miner.observer_id);
            }
            nearby
        });
        for position in observers {
            for home in self
                .world
                .regions
                .procedural
                .station_markers(position, SIGHT_RANGE)
            {
                let home_id = self.station_id(&home);
                if miners.iter().any(|miner| miner.state.home_id == home_id) {
                    continue;
                }
                if let Some(controller) = self.launch_miner(&home, home_id, rules) {
                    miners.push(controller);
                }
            }
        }
    }

    fn launch_miner(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Controller> {
        let prospect = self.home_prospect(home, home_id, rules)?;
        let state = State {
            home: home.clone(),
            home_id,
            prospect: Some(prospect),
            ..State::default()
        };
        let (ship, observer) =
            self.launch_from_station(&rules.ship, rules.name.clone(), home, home_id, |ship, _| {
                ship.npc_state = state.activity.label()
            })?;
        Some(Controller::restore(ship, observer, state))
    }

    fn home_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector> {
        let station = self.live().entity(home_id).and_then(as_station)?;
        if station.craft.object.dead
            || station.docking_bays.is_empty()
            || self.pirate_near(home.position, rules.threat_radius)
            || !self.departure_lane_clear(station, rules)
        {
            return None;
        }
        let sight = SIGHT_RANGE.min(rules.operating_radius);
        let nearby_rock = self
            .asteroids()
            .filter(|rock| !rock.object.dead)
            .map(|rock| rock.object.position)
            .filter(|position| position.distance_squared(home.position) <= sight.powi(2))
            .min_by(|a, b| {
                a.distance_squared(home.position)
                    .total_cmp(&b.distance_squared(home.position))
            });
        nearby_rock.or_else(|| {
            let catalog = &self.world.running.world.catalog;
            self.world.regions.procedural.mining_field(
                home.position,
                rules.operating_radius,
                rules.item_filter.as_deref(),
                catalog,
            )
        })
    }

    fn departure_lane_clear(&self, station: &Station, rules: &Miner) -> bool {
        let world = self.live();
        let Some(spec) = world.catalog.ship_specs.get(&rules.ship) else {
            return false;
        };
        let radius = spec.radius;
        let slop = world.catalog.simulation.linear_slop;
        let origin = &station.craft.object;
        let distance = physical_bounds(station, false, slop).0 + radius;
        // Normal launch controls commit to a bay bearing before the miner can steer.
        let crossing_time = 1.0;
        !world.entities().filter_map(as_ship).any(|ship| {
            let other = &ship.craft.object;
            if other.dead {
                return false;
            }
            if let Some(dock) = ship.craft.docked_to {
                return dock == origin.id
                    && other
                        .player_number
                        .and_then(|observer| self.world.inputs.get(&observer))
                        .is_some_and(|frame| {
                            frame.input.launch || frame.changes.iter().any(|step| step.input.launch)
                        });
            }
            let velocity = other.velocity - origin.velocity;
            let reach = distance + radius + other.radius + velocity.length() * crossing_time;
            if origin.position.distance_squared(other.position) > reach.powi(2) {
                return false;
            }
            let clearance = radius + physical_bounds(ship, false, slop).0 + 2.0 * slop;
            let end = other.position.add_scaled(velocity, crossing_time);
            station.docking_bays.iter().any(|bay| {
                let exit = origin
                    .position
                    .add_scaled(direction_of(origin.rotation + bay), distance);
                segment_distance_squared(origin.position, exit, other.position, end)
                    < clearance.powi(2)
            })
        })
    }
}

impl MinerEnvironment for Host<'_, '_> {
    fn approaching_shot(&self, ship: &Ship, checked: i64) -> Option<i64> {
        let object = &ship.craft.object;
        if !self.pirate_near(object.position, SIGHT_RANGE) {
            return None;
        }
        super::incoming_projectiles(
            self.live(),
            object.position,
            object.velocity,
            object.radius,
            object.player_number,
        )
        .map(|(_, shot)| shot.object.id)
        .filter(|&id| id > checked)
        .max()
    }

    fn verified_drill_approach(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        face: Vector,
        protected_item: Option<i64>,
        remaining: Option<DrillApproach>,
    ) -> Option<DrillApproach> {
        let aim = face - ship.position;
        let angle = heading_error(aim.y.atan2(aim.x) - ship.rotation);
        if aim.length_squared() > (ship.model_radius * 3.2).powi(2) {
            return None;
        }
        let running = &*self.world.running;
        let craft = running.world.entity(id).and_then(as_ship)?;
        let mut forecast = contact_forecast(running, ship, id, obstruction, false, &[])?;
        let relative = ship.velocity - forecast.target().velocity;
        let speed = relative.length_squared();
        let direction = aim.normalized();
        // Start checking the cut while the ship is already approaching on
        // the horn's line. A sideways or reversing approach still needs to
        // settle before the same collision forecast can find a useful feed.
        if remaining.is_none()
            && (speed > MAX_CUT_APPROACH_SPEED.powi(2)
                || speed > 34.0_f64.powi(2)
                    && (angle.abs() > 0.46
                        || relative.dot(direction) <= 0.0
                        || relative.cross(direction).abs() > 16.0))
        {
            return None;
        }
        if let Some(item) = nearby_mining_pickup(running, ship, protected_item) {
            forecast.predict_hatch_closing(craft);
            let object = running.world.entity(item)?.model.object();
            forecast.track_ore_near_cut(
                ForecastSource {
                    object,
                    kind: ForecastKind::GameObject,
                    prepared: running.prepared_collision_body(item),
                },
                protected_item,
            );
            add_mining_pickup_neighbors(running, &mut forecast);
        }
        let dt = running.world.catalog.simulation.simulation_step;
        let target = forecast.target();
        let EntityKind::Asteroid(rock) = &running.world.entity(obstruction)?.model else {
            return None;
        };
        let local_face =
            crate::simulation::geometry::rotate_point(face - target.position, -target.rotation);
        let required_ticks = |contact: DrillContact| {
            let health = contact
                .segment
                .and_then(|index| rock.segments()?.get(index))
                .map_or(rock.object.health, |part| part.health);
            (health / contact.damage_per_tick.max(0.01)).ceil().max(2.0)
        };
        let intended_face = |contact: DrillContact| {
            f64::from(contact.ticks) >= required_ticks(contact).min(6.0)
                && local_face.distance_squared(contact.local_point) < ship.model_radius.powi(2)
        };
        if let Some(remaining) = remaining {
            return forecast
                .drill_approach(remaining.controls, remaining.horizon, intended_face)
                .map(|_| remaining);
        }
        let score = |contact: DrillContact, horizon: f64, thrust: f64, turn: f64| {
            let cutting = f64::from(contact.ticks) * dt;
            let span = contact.last - contact.first + dt;
            let needed = required_ticks(contact) * dt;
            // Favour severing a segment over touching it early and
            // then losing the bite before doing enough work.
            let finish = contact.first + needed * span / cutting;
            let lost_bite = if cutting < needed {
                (horizon - contact.last).max(0.0) * 0.5
            } else {
                0.0
            };
            finish
                + lost_bite
                + (craft.forward - thrust).abs() * 0.16
                + (craft.turn - turn).abs() * 0.13
                + local_face.distance(contact.local_point) * 0.006
        };
        if angle.abs() < 1.0 {
            let turn = turn_command(angle, ship.maximum_turn_rate, 1.2);
            let horizon = if aim.length_squared() > (ship.model_radius * 2.1).powi(2) {
                1.8
            } else {
                1.25
            };
            let steady = [
                (craft.forward.min(0.26), craft.turn),
                (0.0, turn),
                (0.055, turn),
                (0.1, turn),
                (0.18, turn),
                (0.24, turn),
                (0.12, turn - 0.18),
                (0.12, turn + 0.18),
            ]
            .into_iter()
            .map(|(thrust, turn)| {
                (
                    HeldControls {
                        initial: (thrust, turn.clamp(-1.0, 1.0)),
                        after: None,
                    },
                    horizon,
                )
            });
            let interval = running.world.catalog.npc_movement.decision_interval;
            let past_horn_reach =
                angle.abs() < 0.46 && aim.length_squared() > (ship.model_radius * 1.75).powi(2);
            let (close_throttle, close_speed) = if protected_item.is_some() {
                (0.32, 10.0_f64)
            } else {
                (0.5, 18.0_f64)
            };
            let lined_up = angle.abs() < 0.25
                && speed < close_speed.powi(2)
                && aim.length_squared() > (ship.model_radius * 1.15).powi(2);
            // Build closure speed while there is room, then ease the horn
            // onto the face. A shorter pulse can also maintain a straight
            // bite as the surface moves away. The solver checks both phases.
            let pulses = [0.32, 0.5, 0.67]
                .into_iter()
                .filter(|&thrust| past_horn_reach || lined_up && thrust <= close_throttle)
                .flat_map(|thrust| {
                    [interval, interval * 2.0]
                        .into_iter()
                        .filter(move |&delay| past_horn_reach || delay == interval)
                        .map(move |delay| {
                            (
                                HeldControls {
                                    initial: (thrust, turn),
                                    after: Some((delay, (0.07, turn * 0.5))),
                                },
                                2.15,
                            )
                        })
                });
            let ready = steady
                .chain(pulses)
                .filter_map(|(controls, horizon)| {
                    let (thrust, turn) = controls.initial;
                    let contact = forecast.drill_approach(controls, horizon, intended_face)?;
                    Some((
                        score(contact, horizon, thrust, turn),
                        controls,
                        horizon,
                        contact.segment,
                    ))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, controls, horizon, segment)) = ready {
                return Some(DrillApproach {
                    controls,
                    horizon,
                    segment,
                });
            }
        }
        if angle.abs() > 0.22 && ship.maximum_turn_rate > 0.0 {
            // Try turning onto the fragment from the current position. A
            // wing can block the shortest pivot while the other turn fits.
            // Near the face, keep the horn's sideways sweep slow even if the
            // last cutting stroke has changed the rock's contact geometry.
            let close = aim.length_squared() < (ship.model_radius * 1.85).powi(2);
            let rate = (ship.maximum_turn_rate * 0.8).min(if close { 1.25 } else { f64::INFINITY });
            let alternate = angle - angle.signum() * std::f64::consts::TAU;
            for heading in [angle, angle * 0.83, alternate] {
                let delay = heading.abs() / rate;
                if delay > 1.6 {
                    continue;
                }
                let turn = heading.signum() * (rate / ship.maximum_turn_rate);
                for thrust in [0.13, 0.22] {
                    let controls = HeldControls {
                        initial: (0.0, turn),
                        after: Some((delay, (thrust, 0.0))),
                    };
                    let horizon = delay + 1.3;
                    if let Some(contact) = forecast.drill_approach(controls, horizon, intended_face)
                    {
                        return Some(DrillApproach {
                            controls,
                            horizon,
                            segment: contact.segment,
                        });
                    }
                }
            }
        }
        None
    }

    fn verified_pocket_escape(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        pickup: Option<Vector>,
        remaining: Option<(HeldControls, f64)>,
    ) -> Option<(HeldControls, Vector)> {
        let running = &*self.world.running;
        let craft = running.world.entity(id).and_then(as_ship)?;
        let interval = running.world.catalog.npc_movement.decision_interval;
        let coast_after_escape = interval * 3.0;
        let max_thrust = 0.45;
        let horizon = remaining.map_or(POCKET_ESCAPE_SECONDS, |(_, horizon)| horizon);
        let powered_seconds = if remaining.is_none() {
            (horizon - 3.0 * interval).max(0.0)
        } else {
            horizon
        };
        // The hull can still be moving quickly when the staged turn ends.
        // Include rock across the pocket and verify the subsequent drift.
        let reach = ship.velocity.length() * (horizon + coast_after_escape)
            + ship.acceleration
                * max_thrust
                * powered_seconds
                * (0.5 * powered_seconds + coast_after_escape);
        let mut forecast =
            contact_forecast_with_terrain_reach(running, ship, id, obstruction, false, &[], reach)?;
        forecast.predict_hatch_closing(craft);
        let nearby_ore = nearby_mining_pickup(running, ship, None);
        if let Some(item) = nearby_ore {
            let object = running.world.entity(item)?.model.object();
            forecast.track_ore_near_cut(
                ForecastSource {
                    object,
                    kind: ForecastKind::GameObject,
                    prepared: running.prepared_collision_body(item),
                },
                None,
            );
            forecast.protect_loose_ore(None, false);
            add_mining_pickup_neighbors(running, &mut forecast);
        }
        if let Some((controls, horizon)) = remaining {
            let path = forecast.held_motion_then_coast(controls, horizon, coast_after_escape)?;
            return path.safe.then_some((controls, path.ship.position));
        }
        let coast = if nearby_ore.is_some() {
            forecast.record_loose_ore_positions();
            Some(forecast.coast_motion((0.0, 0.0), horizon)?)
        } else {
            None
        };
        let maximum_ore_shift = ship.model_radius * 0.2;
        let safe = |path: &ContactPrediction| {
            path.safe
                && coast
                    .as_ref()
                    .filter(|ordinary| ordinary.safe)
                    .is_none_or(|ordinary| {
                        ordinary.ore_positions.len() == path.ore_positions.len()
                            && ordinary.ore_positions.iter().zip(&path.ore_positions).all(
                                |(before, after)| {
                                    before.distance_squared(*after) < maximum_ore_shift.powi(2)
                                },
                            )
                    })
        };
        let away = (ship.position - forecast.target().position).normalized();
        let thrusts: &[f64] = if pickup.is_some() {
            &[0.15, 0.25, max_thrust]
        } else {
            &[0.25, max_thrust]
        };
        // Some pockets have room to turn and move in two steps even when a
        // straight corridor for the full hull is blocked from the start.
        [-1.0, -0.78, -0.5, 0.5, 0.78, 1.0]
            .into_iter()
            .flat_map(|turn| {
                [3.0, 4.0, 5.0, 6.0, 7.0]
                    .into_iter()
                    .flat_map(move |delay| {
                        thrusts.iter().map(move |&thrust| HeldControls {
                            initial: (0.0, turn),
                            after: Some((delay * interval, (thrust, 0.0))),
                        })
                    })
            })
            .filter_map(|controls| {
                let path =
                    forecast.held_motion_then_coast(controls, horizon, coast_after_escape)?;
                let offset = path.ship.position - ship.position;
                let clearance = offset.dot(away);
                let score = if let Some(pickup) = pickup {
                    // Leave room to turn toward the hatch without spending
                    // the next leg slowing down and retracing the escape.
                    let to_pickup = pickup - path.ship.position;
                    let speed_away = -path.ship.velocity.dot(to_pickup.normalized());
                    clearance.min(ship.model_radius * 1.2) * 0.45
                        - to_pickup.length()
                        - speed_away.max(0.0) * 0.75
                } else {
                    offset.length() + clearance * 0.55
                };
                (safe(&path)
                    && clearance > ship.model_radius * 0.4
                    && offset.length_squared() > (ship.model_radius * 0.9).powi(2))
                .then_some((score, controls, path.ship.position))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, controls, position)| (controls, position))
    }

    fn staging_hatches_would_deflect(
        &self,
        id: i64,
        ship: ShipMotion,
        item: i64,
        input: (f64, f64),
    ) -> bool {
        let running = &*self.world.running;
        let Some(craft) = running.world.entity(id).and_then(as_ship) else {
            return false;
        };
        let centers = collection_centers(running, id);
        let horizon = 1.45;
        let Some(mut forecast) = contact_forecast(running, ship, id, item, false, &centers) else {
            return false;
        };
        forecast.predict_hatch_opening(craft);
        add_mining_pickup_neighbors(running, &mut forecast);
        let plan = HeldControls {
            initial: input,
            after: Some((0.4, (0.0, 0.0))),
        };
        let Some(open) = forecast.held_motion(plan, horizon) else {
            return false;
        };
        if open.arrived || open.pickup_impact < 1.3 {
            return false;
        }
        // Closing the doors can still leave a hull segment in the ore's
        // path. Check that the same controls actually keep the ore in place.
        let Some(mut forecast) = contact_forecast(running, ship, id, item, false, &centers) else {
            return false;
        };
        forecast.predict_hatch_closing(craft);
        forecast.protect_loose_ore(Some(item), false);
        add_mining_pickup_neighbors(running, &mut forecast);
        forecast.held_motion(plan, horizon).is_some_and(|closed| {
            closed.safe
                && closed
                    .target
                    .position
                    .distance_squared(open.target.position)
                    > (ship.model_radius * 0.16).powi(2)
        })
    }

    fn verified_pickup(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        before: Option<f64>,
    ) -> Option<(Input, f64)> {
        let running = &*self.world.running;
        let craft = running.world.entity(id).and_then(as_ship)?;
        if craft
            .craft
            .object
            .position
            .distance_squared(movement.position)
            > (craft.craft.object.radius * 4.0).powi(2)
        {
            return None;
        }
        let context = flight_context(
            running,
            self.state.obstacles.entry(id).or_default(),
            id,
            movement,
        );
        let centers = collection_centers(running, id);
        let mut forecast = contact_forecast(
            running,
            context.ship,
            id,
            movement.ignore_id,
            false,
            &centers,
        )?;
        forecast.predict_hatch_opening(craft);
        add_mining_pickup_neighbors(running, &mut forecast);
        let (controls, seconds) = match before {
            Some(limit) => {
                pilot.verified_pickup_under(context, &mut forecast, &movement.next_positions, limit)
            }
            None => pilot.verified_pickup(context, &mut forecast, &movement.next_positions),
        }?;
        #[cfg(feature = "benchmark-fixtures")]
        pilot.record_pickup_forecast(context, Some(&forecast), controls);
        Some((
            Input {
                thrust: controls.0,
                turn: controls.1,
                cargo_hatch: true,
                ..Input::default()
            },
            seconds,
        ))
    }

    fn departure_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector> {
        if !self
            .mining_observers()
            .any(|observer| observer.distance_squared(home.position) <= SIGHT_RANGE.powi(2))
        {
            return None;
        }
        self.home_prospect(home, home_id, rules)
    }

    fn service_miner(
        &mut self,
        id: i64,
        credits: &mut f64,
        catalog: &Catalog,
    ) -> Option<(f64, f64)> {
        let home = self.live_ship(id)?.craft.docked_to?;
        let world = &mut self.world.running.world;
        let (ship, station) = world.entities.get_pair_mut(&id, &home)?;
        let (EntityKind::Ship(ship), EntityKind::Station(station)) =
            (&mut ship.model, &mut station.model)
        else {
            return None;
        };
        // Quote both transactions before spending the miner's balance.
        let repair = ship.total_repair_cost();
        if *credits < ship.refuel_cost() + repair {
            return None;
        }
        let before = *credits;
        ship.refuel_in_hangar(credits, station, catalog).ok()?;
        let after_fuel = *credits;
        if repair > 0.0 {
            ship.repair_in_hangar(credits, catalog).ok()?;
        }
        Some((before - after_fuel, after_fuel - *credits))
    }

    fn can_keep_mining(&self, id: i64) -> bool {
        self.live_ship(id).is_some_and(ready_to_mine)
    }

    fn asteroids(&self) -> impl Iterator<Item = &Asteroid> {
        self.live()
            .entities()
            .filter_map(|entity| match &entity.model {
                EntityKind::Asteroid(rock) => Some(rock.as_ref()),
                _ => None,
            })
    }

    fn asteroid(&self, id: i64) -> Option<&Asteroid> {
        match &self.live().entity(id)?.model {
            EntityKind::Asteroid(rock) => Some(rock),
            _ => None,
        }
    }

    fn clear_view(&self, from: Vector, to: Vector, id: i64) -> bool {
        crate::npc::perception::clear_sight(from, to, id, self.live().entities())
    }

    fn pirate_near(&self, position: Vector, radius: f64) -> bool {
        self.pirates.is_some_and(|pirates| {
            pirates.ship_ids().any(|id| {
                self.live_ship(id).is_some_and(|ship| {
                    let object = &ship.craft.object;
                    !object.dead
                        && ship.craft.docked_to.is_none()
                        && ship.craft.transit_time == 0.0
                        && object.position.distance_squared(position) <= radius * radius
                })
            })
        })
    }

    fn set_miner_state(&mut self, id: i64, activity: Activity) {
        self.set_state(id, activity.label());
    }
}

fn ready_to_mine(ship: &Ship) -> bool {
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
