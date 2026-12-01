//! Prepare the live flight scene and apply the shared pilot decisions.

use crate::npc::roles::miner::drilling::{find_drill_feed, guard_mining_pickup};
use crate::npc::roles::miner::retreat::{
    avoid_pursuer_line, avoid_retreat_traffic, evade_mining_projectiles,
};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::approach_pickup::{
    COLLECTION_APPROACH_TIME, PickupRequirement, collection_hatch_open, pickup_forecast,
};
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::docking::docking_station;
use crate::npc::shared::flight_recovery::{self};
use crate::npc::shared::forecast_contact::{ContactForecast, contact_forecast};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::{CaptureOptions, ObstacleSnapshot, physical_bounds};
use crate::npc::shared::pilot::{FlightContext, FlightTarget, Movement, Pilot};
use crate::npc::shared::ship_status::{as_ship, as_station};
use crate::protocol::{Input, StationDescription};
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::EntityKind;
use crate::utilities::vector::Vector;

impl WorldAccess<'_, '_> {
    pub(super) fn flight_input(
        &mut self,
        id: i64,
        pilot: &mut Pilot,
        movement: &Movement,
        area: Option<(Vector, f64)>,
        try_verified_pickup: bool,
    ) -> Input {
        let running = &*self.world.running;
        let context = flight_context(
            running,
            self.state.obstacles.entry(id).or_default(),
            id,
            movement,
        );
        let staged_pickup = !movement.collect
            && pilot.careful()
            && running
                .world
                .entity(movement.ignore_id)
                .is_some_and(|entity| {
                    let object = entity.model.object();
                    let ship = context.ship;
                    let close = ship.position.distance_squared(object.position)
                        <= (ship.radius * 4.0).powi(2);
                    // The working pose can be close even while the ore is
                    // outside the range for a routine hatch pass.
                    let stalled_near_stage = movement.arrival_heading.is_some()
                        && ship.position.distance_squared(movement.position)
                            <= (ship.model_radius * 3.7).powi(2)
                        && (ship.velocity - object.velocity).length_squared() < 8.0_f64.powi(2);
                    object.item && (close || stalled_near_stage)
                });
        let collect_nearby = staged_pickup
            || movement.collect
                && context.ship.position.distance(movement.position)
                    <= (context.ship.radius * 4.0)
                        .max(context.ship.maximum_speed * COLLECTION_APPROACH_TIME);
        let open_hatch = collection_hatch_open(context.ship, movement);
        let opening = staged_pickup || open_hatch;
        let mut forecast = None;
        if try_verified_pickup && pickup_in_range(running, id, movement) {
            forecast = pickup_forecast(running, context.ship, id, movement.ignore_id, true);
            if let Some(scene) = &mut forecast {
                let aim = (scene.pickup_center, scene.pickup_offset);
                if let Some((input, _)) =
                    verify_pickup(pilot, context, scene, movement, PickupRequirement::Any)
                {
                    return input;
                }
                // Candidate aims are provisional. Start steering from the
                // scene's default aim before selecting the pilot's preferred hatch.
                (scene.pickup_center, scene.pickup_offset) = aim;
            }
            if !opening || !collect_nearby {
                forecast = None;
            }
        }
        if forecast.is_none() && collect_nearby {
            forecast = pickup_forecast(running, context.ship, id, movement.ignore_id, opening);
        }
        if let Some(forecast) = &mut forecast {
            pilot.select_pickup_hatch(forecast);
        }
        let hatch_pass = movement.collect
            && context.ship.position.distance_squared(movement.position)
                <= (context.ship.radius * 2.7).powi(2)
            && (context.ship.velocity - movement.velocity).length_squared() <= 48.0_f64.powi(2);
        let controls = if let Some((origin, radius)) = area {
            pilot.steer_within_with_pickup(context, movement, origin, radius, forecast.as_ref())
        } else {
            pilot.steer_with_pickup(context, movement, forecast.as_ref())
        };
        let controls = if pilot.careful()
            && movement.drilling
            && !context.launching
            && movement.controls.is_none()
        {
            find_drill_feed(running, id, context, movement, controls)
        } else {
            controls
        };
        let guarded_flight = pilot.careful() || movement.collect;
        let controls = if guarded_flight
            && !context.launching
            && (!hatch_pass || movement.guard_collection_departure)
            && movement.controls.is_none()
        {
            movement
                .departure_station
                .filter(|_| {
                    pilot
                        .nominal_controls
                        .is_some_and(|input| input.thrust >= 0.98)
                })
                .and_then(|station| {
                    flight_recovery::verified_departure_thrust(
                        running, id, station, context, controls,
                    )
                })
                .or_else(|| {
                    (movement.reserve_station_envelope
                        && movement.evade_fire
                        && pilot
                            .nominal_controls
                            .is_some_and(|input| input.thrust >= 0.98)
                        && pilot.route_waypoint.is_none_or(|waypoint| {
                            waypoint.position.distance_squared(movement.position)
                                < context.ship.model_radius.powi(2)
                        }))
                    .then(|| {
                        flight_recovery::verified_station_approach(
                            running, id, context, movement, controls,
                        )
                    })
                    .flatten()
                })
                .unwrap_or_else(|| flight_recovery::protect_hull(running, id, context, controls))
        } else {
            controls
        };
        let approach_to_cut = pilot.careful()
            && movement.drilling
            && movement.controls.is_none()
            && (context.ship.radius * 2.0..context.ship.model_radius * 4.8)
                .contains(&context.ship.position.distance(movement.position));
        #[cfg(feature = "benchmark-fixtures")]
        let before_assisted_approach = controls;
        let steady_stage = if (movement.staged_cut
            || staged_pickup && movement.arrival_heading.is_some())
            && pilot.route_waypoint.is_none_or(|waypoint| {
                waypoint.position.distance_squared(movement.position)
                    <= (context.ship.model_radius * 0.45).powi(2)
            }) {
            flight_recovery::steady_stage(
                running,
                id,
                context,
                movement,
                controls,
                forecast.as_ref(),
            )
        } else {
            None
        };
        // A checked hatch approach can pass a wall that the navigation
        // envelope treats as solid. Test the short leg to its next waypoint
        // with the real hull and the loose ore still in the scene.
        let hatch_leg = steady_stage.is_none()
            && pilot.careful()
            && movement.arrival_heading.is_some()
            && !movement.collect
            && !movement.staged_cut
            && movement.controls.is_none()
            && context.ship.velocity.length_squared() < 12.0_f64.powi(2)
            && controls.0 < 0.045
            && pilot.route_waypoint.is_some_and(|waypoint| {
                let gap = context.ship.position.distance(waypoint.position);
                let radius = context.ship.model_radius;
                (radius * 1.2..=radius * 4.3).contains(&gap)
            })
            && running
                .world
                .entity(movement.ignore_id)
                .is_some_and(|entity| entity.model.object().item);
        let stalled_waypoint = if guarded_flight {
            false
        } else if movement.pass_distance == 0.0
            && movement.controls.is_none()
            && pilot.route_waypoint.is_some_and(|point| {
                point.position.distance_squared(movement.position)
                    > context.ship.model_radius.powi(2)
            })
        {
            pilot
                .waypoint_stall_duration(
                    context.tick as f64 * context.simulation_step,
                    context.ship,
                    movement,
                    controls.0,
                )
                .is_some_and(|seconds| seconds >= 1.0)
        } else {
            pilot.reset_waypoint_progress();
            false
        };
        let controls = if let Some(controls) = steady_stage {
            controls
        } else if movement.escape_terrain
            || movement.staged_cut
            || approach_to_cut
            || hatch_leg
            || stalled_waypoint
        {
            let guarded_movement = hatch_leg.then(|| Movement {
                protected_pickup: Some(movement.ignore_id),
                ..movement.clone()
            });
            flight_recovery::verify_waypoint_approach(
                running,
                id,
                context,
                guarded_movement.as_ref().unwrap_or(movement),
                pilot.route_waypoint.map(|waypoint| waypoint.position),
                stalled_waypoint,
                controls,
            )
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        let assisted_approach = ((approach_to_cut
            || movement.staged_cut && steady_stage.is_some())
            && controls != before_assisted_approach)
            .then_some(controls);
        let controls = if staged_pickup && let Some(forecast) = &forecast {
            forecast.guard_pickup_controls(controls, false)
        } else {
            controls
        };
        let aiming_at_rock = movement.waiting
            && crate::npc::shared::forecast_contact::sustained_clearance_turn(
                context.ship,
                controls,
            )
            && running
                .world
                .entity(movement.target_id)
                .is_some_and(|entity| matches!(entity.model, EntityKind::Asteroid(_)));
        let controls = if steady_stage.is_none()
            && pilot.careful()
            && (movement.protected_pickup.is_some()
                || movement.staged_cut
                || movement.drilling
                || aiming_at_rock
                || movement.avoid_deflecting_ore)
        {
            guard_mining_pickup(
                running,
                id,
                context.ship,
                movement.protected_pickup,
                movement.avoid_deflecting_ore,
                controls,
            )
        } else {
            controls
        };
        let controls =
            flight_recovery::recover_terrain_turn(running, id, pilot, context, movement, controls);
        let controls = if movement.evade_fire {
            let controls = avoid_pursuer_line(running, id, pilot, context, movement, controls);
            avoid_retreat_traffic(running, id, context, movement, controls)
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        let before_evasion = controls;
        let controls = if movement.evade_fire {
            evade_mining_projectiles(running, id, pilot, context, movement, controls)
        } else {
            controls
        };
        #[cfg(feature = "benchmark-fixtures")]
        {
            pilot.assisted_cut_approach = assisted_approach == Some(controls);
            pilot.evading_fire =
                controls != before_evasion || movement.evade_fire && pilot.pursuer_dodge.is_some();
            pilot.record_pickup_forecast(context, forecast.as_ref(), controls);
        }
        Input {
            thrust: controls.0,
            turn: controls.1,
            cargo_hatch: !pilot.terrain_turn_recovering() && open_hatch,
            ..Input::default()
        }
    }

    pub(in crate::npc) fn return_movement(
        &mut self,
        id: i64,
        home: &StationDescription,
        station_id: i64,
        guide: &mut DockingGuide,
    ) -> Movement {
        let running = &*self.world.running;
        let world = &running.world;
        let fallback = Movement {
            position: home.position,
            target_id: station_id,
            ..Movement::default()
        };
        let Some(station) = world.entity(station_id).and_then(as_station) else {
            return fallback;
        };
        let Some(ship) = world.entity(id).and_then(as_ship) else {
            return fallback;
        };
        let local = &ship.craft.object.local_movement;
        let context = flight_context(
            running,
            self.state.obstacles.entry(id).or_default(),
            id,
            &Movement {
                ignore_id: station_id,
                ..Movement::default()
            },
        );
        let Some(mut forecast) = contact_forecast(running, context.ship, id, station_id, true, &[])
        else {
            return fallback;
        };
        guide.movement(
            context,
            docking_station(station),
            (local.parent == Some(station_id)).then_some(local.rate),
            &mut forecast,
        )
    }
}
pub(crate) struct AttackContextOptions {
    pub ship_id: i64,
    pub target_id: i64,
    pub pass_distance: f64,
}

pub(crate) fn attack_context<'a>(
    running: &RunningWorld,
    snapshot: &'a mut ObstacleSnapshot,
    options: AttackContextOptions,
) -> FlightContext<'a> {
    flight_context(
        running,
        snapshot,
        options.ship_id,
        &Movement {
            target_id: options.target_id,
            pass_distance: options.pass_distance,
            ..Movement::default()
        },
    )
}

pub(super) fn pickup_in_range(running: &RunningWorld, id: i64, movement: &Movement) -> bool {
    running
        .world
        .entity(id)
        .and_then(as_ship)
        .is_some_and(|ship| {
            ship.craft.launching <= 0.0
                && ship
                    .craft
                    .object
                    .position
                    .distance_squared(movement.position)
                    <= (ship.craft.object.radius * 4.0).powi(2)
        })
}

pub(super) fn verify_pickup(
    pilot: &mut Pilot,
    context: FlightContext<'_>,
    forecast: &mut ContactForecast<'_>,
    movement: &Movement,
    requirement: PickupRequirement,
) -> Option<(Input, f64)> {
    let pickup = match requirement {
        PickupRequirement::Any => {
            pilot.verified_pickup(context, forecast, &movement.next_positions)
        }
        PickupRequirement::Within(seconds) => {
            pilot.verified_pickup_before(context, forecast, &movement.next_positions, seconds)
        }
    }?;
    let (thrust, turn) = pickup.controls;
    #[cfg(feature = "benchmark-fixtures")]
    pilot.record_pickup_forecast(context, Some(forecast), pickup.controls);
    Some((
        Input {
            thrust,
            turn,
            cargo_hatch: true,
            ..Input::default()
        },
        pickup.seconds,
    ))
}

pub(crate) fn flight_context<'a>(
    running: &RunningWorld,
    snapshot: &'a mut ObstacleSnapshot,
    id: i64,
    movement: &Movement,
) -> FlightContext<'a> {
    let world = &running.world;
    let catalog = &world.catalog;
    let rules = &catalog.simulation;
    let mut context = FlightContext {
        ship: ShipMotion::default(),
        rules: catalog.npc_movement,
        tick: world.tick,
        simulation_step: rules.simulation_step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    let Some(ship) = world.entity(id).and_then(as_ship) else {
        return context;
    };
    let slop = rules.linear_slop;
    let radius = physical_bounds(ship, false, slop).0;
    context.ship = ShipMotion::from_ship(ship, catalog, radius);
    context.launching = ship.craft.launching > 0.0;
    if movement.controls.is_some() || context.launching && !movement.waiting {
        return context;
    }
    context.target = world.entity(movement.target_id).map(|target| {
        let object = target.model.object();
        let is_ship = as_ship(target).is_some();
        FlightTarget {
            entity_id: object.id,
            position: object.position,
            velocity: object.velocity,
            radius: if is_ship {
                physical_bounds(target, false, slop).0.max(1.0)
            } else {
                object.radius
            },
            is_ship,
        }
    });
    let ignore_id = if !movement.waiting
        && context.target.is_some_and(|target| target.is_ship)
        && (movement.pass_distance > 0.0 || movement.follow_distance > 0.0)
    {
        movement.target_id
    } else {
        movement.ignore_id
    };
    context.obstacles = snapshot.capture(
        CaptureOptions {
            ship_id: id,
            ignore_id: if movement.drilling { 0 } else { ignore_id },
            target_id: movement.target_id,
            can_collect: !movement.drilling && ship.craft.cargo_contents.len() < ship.cargo_space,
            collecting: movement.collect,
            following: movement.follow_distance > 0.0,
            tick: world.tick,
            entity_count: world.entities.len(),
            simulation_step: rules.simulation_step,
            decision_interval: catalog.npc_movement.decision_interval,
            minimum_speed_squared: rules.motion.minimum_speed_squared,
            linear_slop: slop,
        },
        world.entities(),
        |entity| {
            if let EntityKind::Asteroid(asteroid) = &entity.model {
                Some((&asteroid.outline().points, asteroid.geometry_revision()))
            } else {
                None
            }
        },
    );
    context
}
