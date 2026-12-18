//! Respond to pirate threats and fly the miner home.

use smallvec::SmallVec;

use crate::npc::shared::approach_pickup::PickupRequirement;
use crate::npc::shared::combat_flight::{AttackWeapon, attack_weapon};
use crate::npc::shared::flight_recovery::{PROJECTILE_EVASION_TIME, distinct_inputs, passing_turn};
use crate::npc::shared::forecast_contact::{
    ContactPrediction, HeldControls, MAX_PROJECTILE_FORECASTS, contact_forecast,
};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::{SIGHT_RANGE, clear_sight};
use crate::npc::shared::pilot::{FlightContext, Movement, Pilot, ProjectileDodge};
use crate::npc::shared::ship_status::{as_ship, as_station};
use crate::npc::shared::steering::heading_error;
use crate::objects::projectile::Projectile;
use crate::protocol::Input;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::{EntityKind, World};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::clearance;
use super::controller::{
    Activity, Controller, DEMAND_PICKUP_GRACE, MinerEnvironment, PocketEscape,
};
use super::ore_selection::wanted_pickup;

pub(super) struct DemandPickup {
    pub(super) item: Option<i64>,
    pub(super) deadline: f64,
    pub(super) caught: u8,
}

#[derive(Clone, Copy)]
pub(super) struct ReturnBypass {
    pub(super) point: Vector,
    pub(super) until: f64,
    pub(super) can_rejoin: bool,
}

impl Controller {
    fn fly_retreat_waypoint(
        &mut self,
        environment: &mut impl MinerEnvironment,
        position: Vector,
    ) -> Input {
        self.fly_to(
            environment,
            Movement {
                position,
                escape_terrain: true,
                evade_fire: true,
                hostile_pursuer: self.attack_warning,
                ..Movement::default()
            },
            None,
        )
    }

    pub(in crate::npc) fn receive_cargo_demand(&mut self, pirate: i64, now: f64) {
        if !self.state.cargo_demanded
            && !matches!(self.state.activity, Activity::Docked | Activity::Stranded)
        {
            self.state.cargo_demanded = true;
            self.state.cargo_demand_from = Some(pirate);
            self.interrupted_pickup_cut =
                self.state.target_id.zip(self.clearing_rock).filter(|_| {
                    self.state.activity == Activity::Clearing
                        && self.clearing_pickup_velocity.is_some()
                        && !self.input.horn_drill
                });
            if self.state.activity == Activity::Collecting && self.input.cargo_hatch {
                self.demand_pickup = Some(DemandPickup {
                    item: self.state.target_id,
                    deadline: now + DEMAND_PICKUP_GRACE,
                    caught: 0,
                });
            }
            self.think_after = 0.0;
        }
    }

    pub(in crate::npc) fn receive_attack_warning(&mut self, pirate: i64) {
        if self.state.cargo_demand_from == Some(pirate)
            && (self.state.activity == Activity::Returning || self.demand_pickup.is_some())
        {
            self.demand_pickup = None;
            self.attack_warning = Some(pirate);
            self.think_after = 0.0;
        }
    }

    pub(super) fn checked_demand_pickup<E: MinerEnvironment>(
        &mut self,
        ship: ShipMotion,
        preferred: Option<i64>,
        remaining: f64,
        catalog: &Catalog,
        environment: &mut E,
    ) -> Option<(Movement, Input)> {
        let mut verify = |pickup: Movement, environment: &mut E| {
            let (input, _) = environment.verified_pickup(
                self.ship_id,
                &mut self.pilot,
                &pickup,
                PickupRequirement::Within(remaining),
            )?;
            Some((pickup, input))
        };
        if let Some(item) = preferred.and_then(|id| environment.item(id))
            && wanted_pickup(item, catalog)
            && let Some(catch) = verify(
                Movement::pickup(item.id, item.position, item.velocity),
                environment,
            )
        {
            return Some(catch);
        }
        let reach = ship.model_radius * 3.8;
        let mut nearby: Vec<_> = environment
            .live_items()
            .filter_map(|item| {
                let distance = ship.position.distance_squared(item.position);
                (Some(item.id) != preferred
                    && distance < reach.powi(2)
                    && wanted_pickup(item, catalog)
                    && environment.clear_view(ship.position, item.position, item.id))
                .then(|| {
                    (
                        distance,
                        Movement::pickup(item.id, item.position, item.velocity),
                    )
                })
            })
            .collect();
        nearby.sort_unstable_by(|(left, a), (right, b)| {
            left.total_cmp(right)
                .then_with(|| a.ignore_id.cmp(&b.ignore_id))
        });
        nearby
            .into_iter()
            .take(3)
            .find_map(|(_, pickup)| verify(pickup, environment))
    }

    pub(super) fn return_home(
        &mut self,
        now: f64,
        ship: ShipMotion,
        full: bool,
        environment: &mut impl MinerEnvironment,
    ) -> Input {
        self.state.activity = Activity::Returning;
        self.state.target_id = None;
        let home = self.state.home.position;
        let distance = ship.position.distance(home);
        if let Some(escape) = self.pocket_escape.take()
            && self.attack_warning.is_none()
            && let Some(input) = self.continue_pocket_escape(now, ship, escape, environment)
        {
            return input;
        }
        let first_turn = self.return_progress.is_none();
        let progress = self.return_progress.get_or_insert((distance, now));
        if progress.0 - distance > ship.radius * 0.8 {
            *progress = (distance, now);
        }
        if first_turn
            && self.state.cargo_demanded
            && let Some(pirate) = self
                .state
                .cargo_demand_from
                .and_then(|id| environment.ship(id))
            && let Some(point) =
                clearance::return_bypass(ship, home, &pirate.craft.object, environment)
        {
            self.return_bypass = Some(ReturnBypass {
                point,
                until: now + 6.5,
                can_rejoin: true,
            });
        }
        let bypass = self.return_bypass.take().and_then(|bypass| {
            let pirate = environment.ship(self.state.cargo_demand_from?)?;
            let pirate = &pirate.craft.object;
            let waypoint = bypass.point - ship.position;
            let keep_waypoint = if bypass.can_rejoin {
                // Leave the detour as soon as the pirate clears the route home.
                let homeward = (home - ship.position).normalized();
                let crossing = clearance::pirate_crossing(pirate) - ship.position;
                (pirate.position - ship.position).dot(homeward) > 0.0
                    && crossing.cross(homeward).abs()
                        < ship.radius + pirate.radius + ship.model_radius * 2.0
            } else {
                // Don't turn back to a rejoin point we just skimmed past.
                ship.velocity.dot(waypoint) > 0.0
                    || waypoint.length_squared() > (ship.model_radius * 2.0).powi(2)
            };
            if now < bypass.until
                && keep_waypoint
                && waypoint.length_squared() > (ship.model_radius * 1.3).powi(2)
            {
                return Some(bypass);
            }
            // Finish clearing this side of the field before rejoining the
            // route home. Turning straight back can cross the pirate again.
            if !bypass.can_rejoin || !clearance::departure_blocked(ship, home, environment) {
                return None;
            }
            let point = clearance::return_bypass_rejoin(ship, home, pirate, environment)?;
            Some(ReturnBypass {
                point,
                until: now + 5.0,
                can_rejoin: false,
            })
        });
        if let Some(bypass) = bypass {
            self.return_bypass = Some(bypass);
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some(if bypass.can_rejoin {
                    "Taking an open exit around the pirate"
                } else {
                    "Rejoining the route home beyond the pirate"
                });
            }
            return self.fly_retreat_waypoint(environment, bypass.point);
        }
        let mut previous = None;
        if let Some((point, direction, until)) = self.return_flank {
            let heading_home = ship.velocity.dot((home - ship.position).normalized())
                > ship.velocity.length() * 0.6;
            let can_head_home =
                heading_home && !clearance::departure_blocked(ship, home, environment);
            let stalled = now > until - 4.1
                && ship.velocity.length_squared() < 12.0_f64.powi(2)
                && self.input.thrust < 0.025
                && self.input.turn.abs() < 0.15;
            if now < until
                && ship.position.distance(point) > ship.radius * 1.35
                && !can_head_home
                && !stalled
            {
                return self.fly_retreat_waypoint(environment, point);
            }
            self.return_flank = None;
            previous = (stalled || now >= until).then_some(direction);
        }
        // A rock can deflect the ship sideways after the initial departure.
        // Recheck the exit when almost all remaining speed is across the route.
        let drifting_across = distance > ship.radius * 22.0
            && ship.velocity.length_squared() < 40.0_f64.powi(2)
            && ship.velocity.dot(home - ship.position).abs() <= distance;
        let stalled_on_route =
            now - progress.1 > 2.4 && ship.velocity.length_squared() < 18.0_f64.powi(2);
        if self.state.cargo_demanded
            && (previous.is_some()
                || stalled_on_route
                || (first_turn || drifting_across)
                    && clearance::departure_blocked(ship, home, environment))
        {
            *progress = (distance, now);
            if let Some(point) = clearance::return_flank(ship, home, previous, environment) {
                self.return_flank = Some((point, (point - ship.position).normalized(), now + 5.5));
                return self.fly_retreat_waypoint(environment, point);
            }
        }
        // A wide hull corridor may be blocked while there is still room
        // to turn and leave under power. Check that maneuver on the demand
        // so the pirate cannot use repeated attempts to close the gap.
        if self.state.cargo_demanded
            && first_turn
            && self.attack_warning.is_none()
            && self.checked_shot == 0
            && distance > ship.radius * 22.0
            && ship.velocity.length_squared() < 24.0_f64.powi(2)
            && clearance::departure_blocked(ship, home, environment)
            && let Some(rock) = clearance::pickup_pocket_wall(ship, environment.asteroids())
            && let Some((controls, destination)) =
                environment.verified_pocket_escape(self.ship_id, ship, rock, None, None)
            && !environment.pirate_near(destination, ship.radius * 2.4)
            && (destination - ship.position).dot((home - ship.position).normalized())
                > ship.model_radius * 0.2
        {
            return self.follow_pocket_escape(
                PocketEscape {
                    rock,
                    pickup: None,
                    started_at: now,
                    controls,
                },
                controls,
                destination,
            );
        }
        let mut movement = environment.return_movement(
            self.ship_id,
            &self.state.home,
            self.state.home_id,
            &mut self.docking,
        );
        movement.escape_terrain = self.state.cargo_demanded
            && movement.controls.is_none()
            && distance > ship.radius * 22.0;
        movement.evade_fire = self.state.cargo_demanded && distance > ship.model_radius * 6.0;
        movement.hostile_pursuer = self.attack_warning;
        // Compensate for drift from the last catch on the way home.
        // Leave the final approach to the station pilot.
        if full
            && movement.controls.is_none()
            && distance > self.state.home.radius + ship.model_radius * 7.0
        {
            movement.position -= ship.velocity * 0.8;
        }
        if movement.evade_fire && movement.controls.is_some() {
            movement.position = home;
        }
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.decision = movement.controls.is_none().then_some((
                movement.position,
                if movement.ignore_id != 0 {
                    movement.ignore_id
                } else {
                    movement.target_id
                },
            ));
        }
        let escape = movement.escape_terrain;
        let destination = movement.position;
        let input = environment.steer(self.ship_id, &mut self.pilot, movement, None);
        if escape
            && !full
            && !self.pilot.terrain_turn_recovering()
            && ship.velocity.length_squared() < 16.0_f64.powi(2)
        {
            let waypoint = self.pilot.route_waypoint.map(|point| point.position);
            let held = waypoint == Some(ship.position) || self.pilot.terrain_turn_needs_cut();
            if held || input.thrust < 0.025 && input.turn.abs() < 0.12 {
                // A blocked route can yield a hold even while avoidance
                // still requests thrust. The horn may already touch a wall
                // of the pocket, including a large concave remnant.
                let pocket_wall = held
                    .then(|| {
                        clearance::rock_near_horn(
                            environment.ship(self.ship_id)?,
                            ship.model_radius * 0.8,
                            environment.asteroids(),
                        )
                    })
                    .flatten();
                let exit = waypoint
                    .filter(|&point| point != ship.position)
                    .unwrap_or(destination);
                let candidates = pocket_wall
                    .into_iter()
                    .chain(clearance::fragment_across_exit(ship, exit, environment));
                for (rock, face) in candidates {
                    if let Some(mut drill) =
                        environment.verified_cut(self.ship_id, ship, rock, face, None)
                    {
                        self.clearing_rock = Some(rock);
                        drill.horn_drill = true;
                        #[cfg(feature = "benchmark-fixtures")]
                        {
                            self.decision = Some((face, rock));
                            self.pickup_plan = Some("Cutting rock out of the escape route");
                        }
                        return drill;
                    }
                }
            }
        }
        input
    }
}

pub(in crate::npc) fn incoming_projectiles(
    world: &World,
    position: Vector,
    velocity: Vector,
    radius: f64,
    owner: Option<i64>,
) -> impl Iterator<Item = (f64, &Projectile)> {
    world.entities().filter_map(move |entity| {
        let EntityKind::Projectile(shot) = &entity.model else {
            return None;
        };
        let object = &shot.object;
        if object.dead || owner.is_some() && owner == object.player_number {
            return None;
        }
        let offset = object.position - position;
        if offset.length_squared() > SIGHT_RANGE.powi(2) {
            return None;
        }
        let relative = object.velocity - velocity;
        let time = -offset.dot(relative) / relative.length_squared().max(1.0);
        ((0.0..=PROJECTILE_EVASION_TIME).contains(&time)
            && offset.add_scaled(relative, time).length_squared()
                < (radius + object.radius + 65.0).powi(2))
        .then_some((time, shot.as_ref()))
    })
}

pub(in crate::npc) fn evade_mining_projectiles(
    running: &RunningWorld,
    id: i64,
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let world = &running.world;
    let ship = context.ship;
    let Some(craft) = world.entity(id).and_then(as_ship) else {
        return controls;
    };
    let horizon = PROJECTILE_EVASION_TIME;
    let held = pilot.projectile_dodge.take();
    let follow_through = held.and_then(|dodge| {
        let elapsed = (context.tick - dodge.starts_at) as f64 * context.simulation_step;
        let pulse = dodge.controls.after?.0;
        let until = (dodge.expires_at - dodge.starts_at) as f64 * context.simulation_step
            + context.rules.decision_interval * 3.0;
        let pursuer = world.entity(movement.hostile_pursuer?).and_then(as_ship)?;
        let object = &pursuer.craft.object;
        (elapsed >= pulse
            && elapsed < until - context.simulation_step
            && movement.controls.is_none()
            && ship.position.distance_squared(movement.position)
                > (ship.model_radius * 14.0).powi(2)
            && !object.dead
            && pursuer.craft.docked_to.is_none()
            && pursuer.npc_state == "Fighting"
            && object.position.distance_squared(ship.position)
                <= world.catalog.pirate_spec.firing_distance.powi(2)
            && clear_sight(object.position, ship.position, id, world.entities()))
        .then_some((dodge, until - elapsed))
    });
    let mut threats: SmallVec<[_; MAX_PROJECTILE_FORECASTS]> = incoming_projectiles(
        world,
        ship.position,
        ship.velocity,
        ship.radius,
        craft.craft.object.player_number,
    )
    .collect();
    if threats.is_empty() && follow_through.is_none() {
        return controls;
    }
    let has_threats = !threats.is_empty();
    #[cfg(feature = "benchmark-fixtures")]
    if has_threats {
        pilot.projectile_forecast = Some(crate::npc::shared::pilot::ProjectileForecast {
            tracked: threats.len().min(MAX_PROJECTILE_FORECASTS),
            ..Default::default()
        });
    }
    threats.sort_unstable_by(|(a, shot_a), (b, shot_b)| {
        a.total_cmp(b)
            .then_with(|| shot_a.object.id.cmp(&shot_b.object.id))
    });
    let remaining = threats
        .iter()
        .take(MAX_PROJECTILE_FORECASTS)
        .next_back()
        .map_or(horizon, |(time, _)| (time + 0.12).min(horizon));
    let anchor = context
        .obstacles
        .iter()
        .filter(|object| {
            object.asteroid
                || object.station
                || world.entity(object.entity_id).and_then(as_ship).is_some()
        })
        .filter(|object| running.prepared_collision_body(object.entity_id).is_some())
        .min_by(|a, b| {
            a.distance(ship.position)
                .total_cmp(&b.distance(ship.position))
        })
        .map(|object| object.entity_id)
        .or_else(|| {
            // Docking can provide already verified controls without filling
            // the pilot's obstacle list. The station still has a collider.
            world
                .entities()
                .filter_map(as_station)
                .map(|station| &station.craft.object)
                .filter(|object| running.prepared_collision_body(object.id).is_some())
                .min_by(|a, b| {
                    a.position
                        .distance_squared(ship.position)
                        .total_cmp(&b.position.distance_squared(ship.position))
                })
                .map(|object| object.id)
        });
    let Some(mut forecast) = anchor.and_then(|target| {
        let docking =
            movement.controls.is_some() && world.entity(target).and_then(as_station).is_some();
        contact_forecast(running, ship, id, target, docking, &[])
    }) else {
        return controls;
    };
    forecast.avoid_projectiles(threats.into_iter().map(|(_, shot)| shot));
    let hold = |initial| HeldControls {
        initial,
        after: None,
    };
    let Some(baseline) = forecast.held_motion(hold(controls), horizon) else {
        return controls;
    };
    #[cfg(feature = "benchmark-fixtures")]
    if let Some(sample) = &mut pilot.projectile_forecast {
        sample.projected = true;
        sample.danger = baseline.projectile_hit;
    }
    if let Some(dodge) = held.filter(|dodge| has_threats && context.tick < dodge.expires_at) {
        let elapsed = (context.tick - dodge.starts_at) as f64 * context.simulation_step;
        let plan = dodge.controls.remaining(elapsed);
        // A different turn can put the hull back in front of the same
        // volley. Keep the checked maneuver while it still clears the shots.
        if forecast
            .held_motion(plan, horizon)
            .is_some_and(|path| path.safe)
        {
            pilot.projectile_dodge = Some(dodge);
            return plan.initial;
        }
    }
    if let Some((dodge, seconds)) = follow_through {
        // Avoid undoing the lateral departure as the pirate lines up its
        // next shot. Keep advancing while the checked lane stays clear.
        let plan = HeldControls {
            initial: (controls.0.max(0.7), 0.0),
            after: Some((seconds, controls)),
        };
        if forecast.held_motion(plan, horizon).is_some_and(|path| {
            path.safe
                && path.ship.position.distance(movement.position)
                    <= baseline.ship.position.distance(movement.position) + ship.model_radius
        }) {
            pilot.projectile_dodge = Some(dodge);
            return plan.initial;
        }
    }
    if !baseline.projectile_hit {
        return controls;
    }
    let initial_gap = ship.position.distance(movement.position);
    let interval = context.rules.decision_interval;
    // A turn while coasting may leave the hull on the shot's path. Give
    // the same collision forecast powered options even at zero throttle.
    let thrusts = [0.0, controls.0 * 0.6, controls.0, 0.35, 0.7, 1.0];
    #[cfg(feature = "benchmark-fixtures")]
    let mut accepted = 0;
    let choice = [-1.0, -0.7, -0.36, 0.0, 0.36, 0.7, 1.0]
        .into_iter()
        .flat_map(|turn| {
            thrusts
                .into_iter()
                .enumerate()
                .filter(|(index, thrust)| {
                    (*index < 3 || controls.0 < 0.35) && !thrusts[..*index].contains(thrust)
                })
                .map(move |(_, thrust)| (thrust, (controls.1 + turn).clamp(-1.0, 1.0)))
        })
        .flat_map(|input| [interval * 2.0, interval * 3.0].map(|delay| (input, delay)))
        .filter_map(|(input, delay)| {
            let plan = HeldControls {
                initial: input,
                after: Some((delay, controls)),
            };
            let path = forecast.held_motion(plan, horizon)?;
            let gain = initial_gap
                - path.ship.position.distance(movement.position)
                - (input.1 - controls.1).abs() * 18.0;
            #[cfg(feature = "benchmark-fixtures")]
            {
                accepted += usize::from(path.safe);
            }
            path.safe.then_some((gain, plan))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    #[cfg(feature = "benchmark-fixtures")]
    if let Some(sample) = &mut pilot.projectile_forecast {
        sample.clear_inputs = accepted;
    }
    if let Some((_, plan)) = choice {
        pilot.projectile_dodge = Some(ProjectileDodge {
            controls: plan,
            starts_at: context.tick,
            expires_at: context.tick + (remaining / context.simulation_step).ceil() as u64,
        });
        return plan.initial;
    }
    controls
}

pub(in crate::npc) fn traffic_clearance(
    ship: ShipMotion,
    other: &crate::simulation::game_object::GameObject,
) -> f64 {
    (ship.radius + other.radius + ship.model_radius * 0.52)
        .min(ship.position.distance(other.position) * 0.85)
}

pub(in crate::npc) fn avoid_pursuer_line(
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

/// Check the first few powered steps of a retreat for a closing ship.
pub(in crate::npc) fn avoid_retreat_traffic(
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
    let side = passing_turn(ship, forecast.target(), horizon);
    let turn = side * 0.35;
    let corrections = if ship.velocity.length_squared() >= (ship.maximum_speed * 0.75).powi(2) {
        // At speed a shallow correction is enough. Allow the crossing
        // ship to pass by shedding speed or holding the current heading.
        [(0.48, -turn), (0.48, turn), (0.48, 0.0), (0.0, 0.0)]
    } else {
        // At low speed keep the current bank if possible. If the hull
        // cannot clear the crossing, allow a hard turn in either direction.
        let bank = if ship.spin.abs() > 0.35 {
            ship.spin.signum()
        } else {
            side
        } * 0.65;
        let thrust = controls.0.max(0.48);
        [(0.0, bank), (0.48, bank), (thrust, side), (thrust, -side)]
    };
    // A small correction while coasting can let the other ship pass.
    let [a, b, c, d] = corrections;
    distinct_inputs([a, b, c, d, (0.0, 0.0), (0.0, turn), (controls.0, turn)])
        .filter(|&input| input != controls)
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
