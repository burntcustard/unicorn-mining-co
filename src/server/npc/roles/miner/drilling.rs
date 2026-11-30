//! Plan and hold verified feeds into asteroid cutting faces.

use crate::npc::shared::flight_recovery::nearby_loose_ore;
use crate::npc::shared::forecast_contact::HeldControls;
use crate::npc::shared::forecast_contact::{DrillContact, ForecastKind, ForecastSource};
use crate::npc::shared::forecast_contact::{add_pickup_neighbors, contact_forecast};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::FlightContext;
use crate::npc::shared::pilot::Movement;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::shared::steering::{heading_error, turn_command};
use crate::protocol::Input;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::geometry::rotate_point;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::EntityKind;
use crate::utilities::vector::Vector;

use super::controller::{Controller, MinerEnvironment};

pub(super) fn cut_feed_candidate(ship: ShipMotion, movement: &Movement) -> Option<(i64, Vector)> {
    (movement.drilling
        && movement.controls.is_none()
        && ship.position.distance_squared(movement.position) < (ship.model_radius * 3.2).powi(2)
        && (ship.velocity - movement.velocity).length_squared() < 12.0_f64.powi(2))
    .then_some((movement.ignore_id, movement.position))
}

pub(in crate::npc) const MAX_CUT_APPROACH_SPEED: f64 = 46.0;
#[derive(Clone, Copy)]
pub struct DrillApproach {
    pub controls: HeldControls,
    pub horizon: f64,
    pub(in crate::npc) segment: Option<usize>,
}

impl DrillApproach {
    pub(super) fn input(self) -> Input {
        Input {
            thrust: self.controls.initial.0,
            turn: self.controls.initial.1,
            ..Input::default()
        }
    }

    pub(super) fn remaining(self, elapsed: f64) -> Self {
        Self {
            controls: self.controls.remaining(elapsed),
            horizon: self.horizon - elapsed,
            ..self
        }
    }

    pub(super) fn reaches_seam(self, rock: &Asteroid, seam: Vector) -> bool {
        let Some(parts) = rock.segments() else {
            return self.segment.is_none();
        };
        self.segment
            .and_then(|index| parts.get(index))
            .is_some_and(|part| {
                crate::simulation::asteroid_geometry::center_of(&part.outline)
                    .distance_squared(seam)
                    < 1e-8
            })
    }
}

#[derive(Clone, Copy)]
pub(super) struct OreApproach {
    pub(super) rock: i64,
    pub(super) local_face: Vector,
    pub(super) started_at: f64,
    pub(super) drill: DrillApproach,
}

/// Choose a gentle feed when the real cutter is slipping off the mining face.
pub(in crate::npc) fn find_drill_feed(
    running: &RunningWorld,
    id: i64,
    context: FlightContext<'_>,
    movement: &Movement,
    controls: (f64, f64),
) -> (f64, f64) {
    let ship = context.ship;
    let Some(craft) = running.world.entity(id).and_then(as_ship) else {
        return controls;
    };
    if ship.position.distance_squared(movement.position) > (ship.model_radius * 1.7).powi(2)
        || (ship.velocity - movement.velocity).length_squared() > 20.0_f64.powi(2)
        || !craft.craft.module_active("hornDrill")
    {
        return controls;
    }
    let Some(forecast) = contact_forecast(running, ship, id, movement.ignore_id, false, &[]) else {
        return controls;
    };
    let horizon = context.rules.decision_interval * 3.0;
    let adequate = (horizon * 0.55 / context.simulation_step).ceil() as u32;
    let mut hits = forecast.drill_contact_ticks(controls, horizon).unwrap_or(0);
    if hits >= adequate {
        return controls;
    }
    let mut chosen = controls;
    let held = (craft.forward, craft.turn);
    if held != controls
        && intact_modules(craft).any(|module| {
            module.spec.behavior == "hornDrill" && module.parts.iter().any(|part| part.biting)
        })
        && let Some(contact) = forecast.drill_contact_ticks(held, horizon)
        && contact > hits + 2
    {
        if contact >= adequate {
            return held;
        }
        (chosen, hits) = (held, contact);
    }
    let current = ship.spin / ship.maximum_turn_rate.max(0.01);
    for (thrust, turn) in [
        (controls.0, controls.1 - 0.16),
        (controls.0, controls.1 + 0.16),
        (0.08, controls.1),
        (0.08, controls.1 - 0.18),
        (0.08, controls.1 + 0.18),
        (0.16, controls.1),
    ] {
        let next = (
            thrust,
            turn.clamp(current - 0.3, current + 0.3).clamp(-1.0, 1.0),
        );
        if let Some(contact) = forecast.drill_contact_ticks(next, horizon)
            && contact > hits + 2
        {
            chosen = next;
            hits = contact;
            if hits >= adequate {
                break;
            }
        }
    }
    chosen
}

pub(in crate::npc) fn guard_mining_pickup(
    running: &RunningWorld,
    id: i64,
    ship: ShipMotion,
    pickup: Option<i64>,
    allow_adjustment: bool,
    controls: (f64, f64),
) -> (f64, f64) {
    let Some(target) = nearby_loose_ore(running, ship, pickup) else {
        return controls;
    };
    let Some(craft) = running.world.entity(id).and_then(as_ship) else {
        return controls;
    };
    let Some(mut forecast) = contact_forecast(running, ship, id, target, false, &[]) else {
        return controls;
    };
    forecast.predict_hatch_closing(craft);
    forecast.protect_loose_ore(pickup, allow_adjustment);
    add_pickup_neighbors(running, &mut forecast);
    forecast.guard_clearance_controls(controls)
}

impl Controller {
    pub(super) fn follow_ore_approach(
        &mut self,
        now: f64,
        rock: &Asteroid,
        seam: Vector,
        face: Vector,
        drill: DrillApproach,
        hold: bool,
    ) -> Input {
        let object = &rock.object;
        self.state.asteroid_source = Some(rock.source_id);
        self.state.target_id = Some(object.id);
        self.ore_focus = Some((rock.source_id, rock.source_offset + seam));
        if hold {
            self.ore_approach = Some(OreApproach {
                rock: object.id,
                local_face: rotate_point(face - object.position, -object.rotation),
                started_at: now,
                drill,
            });
        }
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.decision = Some((face, object.id));
        }
        Input {
            horn_drill: true,
            search_light: !rock.exposed_contents(),
            ..drill.input()
        }
    }

    /// A wing can stop geometric steering even when the real hull can
    /// feed the horn into the face without damage.
    pub(super) fn try_cut_feed(
        &self,
        environment: &impl MinerEnvironment,
        ship: ShipMotion,
        probe: Option<(i64, Vector)>,
        protected_item: Option<i64>,
        input: &mut Input,
    ) -> bool {
        if input.thrust > 0.015 || input.turn.abs() >= 0.12 {
            return false;
        }
        let Some((rock, face)) = probe else {
            return false;
        };
        let Some(feed) = environment.verified_cut(self.ship_id, ship, rock, face, protected_item)
        else {
            return false;
        };
        input.thrust = feed.thrust;
        input.turn = feed.turn;
        true
    }
}

pub(in crate::npc) fn verified_drill_approach(
    running: &RunningWorld,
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
    if let Some(item) = nearby_loose_ore(running, ship, protected_item) {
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
        add_pickup_neighbors(running, &mut forecast);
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
                if let Some(contact) = forecast.drill_approach(controls, horizon, intended_face) {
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
