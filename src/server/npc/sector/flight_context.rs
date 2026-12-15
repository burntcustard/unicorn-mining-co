//! Prepare the live flight scene and apply the shared pilot decisions.

use crate::npc::roles::miner::drilling::{find_drill_feed, guard_mining_pickup};
use crate::npc::roles::miner::retreat::{
    avoid_pursuer_line, avoid_retreat_traffic, evade_mining_projectiles,
};
use crate::npc::sector::world_access::{WorldAccess, WorldAccessState};
use crate::npc::shared::approach_pickup::{
    COLLECTION_APPROACH_TIME, PickupRequirement, collection_hatch_open, pickup_forecast,
};
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::docking::docking_station;
use crate::npc::shared::flight_recovery::{self};
use crate::npc::shared::forecast_contact::{ContactForecast, contact_forecast};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::{CaptureOptions, ObstacleGeometryCache, ObstacleSnapshot};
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
        let context = self.state.flight_context(running, id, movement);
        let ship = context.ship;
        let pickup = if !movement.collect && pilot.careful() {
            running
                .world
                .entity(movement.ignore_id)
                .map(|entity| entity.model.object())
                .filter(|object| object.item)
        } else {
            None
        };
        // The working pose can be close even when the ore is outside hatch range.
        let staged_pickup = pickup.is_some_and(|object| {
            ship.position.distance_squared(object.position) <= (ship.radius * 4.0).powi(2)
                || movement.arrival_heading.is_some()
                    && ship.position.distance_squared(movement.position)
                        <= (ship.model_radius * 3.7).powi(2)
                    && (ship.velocity - object.velocity).length_squared() < 8.0_f64.powi(2)
        });
        let collect_nearby = staged_pickup
            || movement.collect
                && ship.position.distance(movement.position)
                    <= (ship.radius * 4.0).max(ship.maximum_speed * COLLECTION_APPROACH_TIME);
        let open_hatch = collection_hatch_open(ship, movement);
        let opening = staged_pickup || open_hatch;
        let mut forecast = None;
        if try_verified_pickup && pickup_in_range(running, id, movement) {
            forecast = pickup_forecast(running, ship, id, movement.ignore_id, true);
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
            forecast = pickup_forecast(running, ship, id, movement.ignore_id, opening);
        }
        if let Some(forecast) = &mut forecast {
            pilot.select_pickup_hatch(forecast);
        }
        let mut controls = if let Some((origin, radius)) = area {
            pilot.steer_within_with_pickup(context, movement, origin, radius, forecast.as_ref())
        } else {
            pilot.steer_with_pickup(context, movement, forecast.as_ref())
        };
        let drill = pilot.careful() && movement.drilling && movement.controls.is_none();
        if drill && !context.launching {
            controls = find_drill_feed(running, id, context, movement, controls);
        }
        let guarded_flight = pilot.careful() || movement.collect;
        let hatch_pass = movement.collect
            && ship.position.distance_squared(movement.position) <= (ship.radius * 2.7).powi(2)
            && (ship.velocity - movement.velocity).length_squared() <= 48.0_f64.powi(2);
        if guarded_flight
            && !context.launching
            && (!hatch_pass || movement.guard_collection_departure)
            && movement.controls.is_none()
        {
            controls = guard_flight(running, id, context, movement, pilot, controls);
        }
        let approach_to_cut = drill
            && (ship.radius * 2.0..ship.model_radius * 4.8)
                .contains(&ship.position.distance(movement.position));
        #[cfg(feature = "benchmark-fixtures")]
        let before_assisted_approach = controls;
        let steady_stage = if (movement.staged_cut
            || staged_pickup && movement.arrival_heading.is_some())
            && pilot.route_waypoint.is_none_or(|waypoint| {
                waypoint.position.distance_squared(movement.position)
                    <= (ship.model_radius * 0.45).powi(2)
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
            && pickup.is_some()
            && movement.arrival_heading.is_some()
            && !movement.staged_cut
            && movement.controls.is_none()
            && ship.velocity.length_squared() < 12.0_f64.powi(2)
            && controls.0 < 0.045
            && pilot.route_waypoint.is_some_and(|waypoint| {
                (ship.model_radius * 1.2..=ship.model_radius * 4.3)
                    .contains(&ship.position.distance(waypoint.position))
            });
        // A conservative convoy can run out of room to turn at a bend.
        // Check a pivot with the real hull after it has stopped making
        // progress, except when deliberately waiting or lining up to dock.
        let cruising = movement.cruise.is_some_and(|cruise| cruise.speed >= 10.0)
            && !movement.reserve_station_envelope;
        let stalled_waypoint = if guarded_flight && !cruising {
            false
        } else if movement.pass_distance == 0.0
            && movement.controls.is_none()
            && (cruising
                || pilot.route_waypoint.is_some_and(|point| {
                    point.position.distance_squared(movement.position) > ship.model_radius.powi(2)
                }))
        {
            pilot
                .waypoint_stall_duration(
                    context.tick as f64 * context.simulation_step,
                    ship,
                    movement,
                    controls.0,
                )
                .is_some_and(|seconds| {
                    seconds
                        >= if cruising {
                            context.rules.prediction_time
                        } else {
                            1.0
                        }
                })
        } else {
            pilot.reset_waypoint_progress();
            false
        };
        if let Some(stage) = steady_stage {
            controls = stage;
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
            controls = flight_recovery::verify_waypoint_approach(
                running,
                id,
                context,
                guarded_movement.as_ref().unwrap_or(movement),
                pilot.route_waypoint.map(|waypoint| waypoint.position),
                stalled_waypoint,
                controls,
            );
        }
        #[cfg(feature = "benchmark-fixtures")]
        let assisted_approach = ((approach_to_cut
            || movement.staged_cut && steady_stage.is_some())
            && controls != before_assisted_approach)
            .then_some(controls);
        if staged_pickup && let Some(forecast) = &forecast {
            controls = forecast.guard_pickup_controls(controls, false);
        }
        let aiming_at_rock = movement.waiting
            && crate::npc::shared::forecast_contact::sustained_clearance_turn(ship, controls)
            && running
                .world
                .entity(movement.target_id)
                .is_some_and(|entity| matches!(entity.model, EntityKind::Asteroid(_)));
        if steady_stage.is_none()
            && pilot.careful()
            && (movement.protected_pickup.is_some()
                || movement.staged_cut
                || movement.drilling
                || aiming_at_rock
                || movement.avoid_deflecting_ore)
        {
            controls = guard_mining_pickup(
                running,
                id,
                ship,
                movement.protected_pickup,
                movement.avoid_deflecting_ore,
                controls,
            );
        }
        controls =
            flight_recovery::recover_terrain_turn(running, id, pilot, context, movement, controls);
        if movement.evade_fire {
            controls = avoid_pursuer_line(running, id, pilot, context, movement, controls);
            controls = avoid_retreat_traffic(running, id, context, movement, controls);
        }
        #[cfg(feature = "benchmark-fixtures")]
        let before_evasion = controls;
        if movement.evade_fire {
            controls = evade_mining_projectiles(running, id, pilot, context, movement, controls);
        }
        #[cfg(feature = "benchmark-fixtures")]
        {
            pilot.assisted_cut_approach = assisted_approach == Some(controls);
            pilot.evading_fire =
                controls != before_evasion || movement.evade_fire && pilot.pursuer_dodge.is_some();
        }
        #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
        pilot.record_pickup_forecast(context, forecast.as_ref(), controls);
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
        let context = self.state.flight_context(
            running,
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

impl WorldAccessState {
    pub(in crate::npc) fn flight_context(
        &mut self,
        running: &RunningWorld,
        id: i64,
        movement: &Movement,
    ) -> FlightContext<'_> {
        flight_context(
            running,
            self.obstacles.entry(id).or_default(),
            &mut self.obstacle_geometry,
            id,
            movement,
        )
    }

    pub(in crate::npc) fn attack_context(
        &mut self,
        running: &RunningWorld,
        options: AttackContextOptions,
    ) -> FlightContext<'_> {
        attack_context(
            running,
            self.obstacles.entry(options.ship_id).or_default(),
            &mut self.obstacle_geometry,
            options,
        )
    }
}

pub(crate) fn attack_context<'a>(
    running: &RunningWorld,
    snapshot: &'a mut ObstacleSnapshot,
    geometry: &mut ObstacleGeometryCache,
    options: AttackContextOptions,
) -> FlightContext<'a> {
    flight_context(
        running,
        snapshot,
        geometry,
        options.ship_id,
        &Movement {
            target_id: options.target_id,
            pass_distance: options.pass_distance,
            ..Movement::default()
        },
    )
}

fn guard_flight(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    pilot: &Pilot,
    controls: (f64, f64),
) -> (f64, f64) {
    if pilot
        .nominal_controls
        .is_some_and(|input| input.thrust >= 0.98)
    {
        if let Some(station) = movement.departure_station
            && let Some(input) =
                flight_recovery::verified_departure_thrust(running, id, station, context, controls)
        {
            return input;
        }
        if movement.reserve_station_envelope
            && movement.evade_fire
            && pilot.route_waypoint.is_none_or(|waypoint| {
                waypoint.position.distance_squared(movement.position)
                    < context.ship.model_radius.powi(2)
            })
            && let Some(input) =
                flight_recovery::verified_station_approach(running, id, context, movement, controls)
        {
            return input;
        }
    }
    let horizon = if movement.cruise.is_some() { 2.25 } else { 1.4 };
    flight_recovery::protect_hull(running, id, context, controls, horizon)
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
    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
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
    geometry: &mut ObstacleGeometryCache,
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
    if movement.cruise.is_some() {
        // A convoy needs some margin on bends for the rotation of the rocks
        // and for formation corrections while a navigation input is held.
        context.rules.clearance_distance += 23.0;
    }
    let Some(entity) = world.entity(id) else {
        return context;
    };
    let Some(ship) = as_ship(entity) else {
        return context;
    };
    geometry.prepare(world.tick, world.entities.len());
    let slop = rules.linear_slop;
    let radius = geometry.bounds(entity, false, slop).0;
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
                geometry.bounds(target, false, slop).0.max(1.0)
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
        geometry,
    );
    context
}
