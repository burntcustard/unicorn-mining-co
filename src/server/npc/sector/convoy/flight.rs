//! Steer one transport and its formation using the ordinary flight and combat pilots.

use super::{Convoy, Order, SPACING, Ship, Wingman, WorldAccess, direction_of};
use crate::npc::sector::flight_context::AttackContextOptions;
use crate::npc::shared::combat_flight::{AttackOptions, attack_weapon, hit};
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::{Cruise, Movement};
use crate::protocol::{Input, SimulationEvent, StationDescription};
use crate::simulation::world::{EntityKind, World};
use crate::utilities::vector::Vector;
use smallvec::SmallVec;

impl Convoy {
    pub(in crate::npc::sector) fn hits(
        &mut self,
        access: &mut WorldAccess<'_, '_>,
        events: &[SimulationEvent],
    ) {
        let now = access.tick() as f64 * access.live().catalog.simulation.simulation_step;
        for (target, by) in events.iter().filter_map(hit) {
            if by == self.observer_id || self.wing.iter().any(|member| member.observer == by) {
                continue;
            }
            let Some(attacker) = access.live().player(by).map(|player| player.ship_id) else {
                continue;
            };
            if self.ambush {
                if target != self.ship_id && !self.wing_ids().any(|id| id == target) {
                    continue;
                }
                if !self.attackers.contains(&attacker) {
                    self.attackers.push(attacker);
                }
                self.combat = true;
                self.last_seen = now;
                self.think_after = 0.0;
            } else if target == self.ship_id {
                if now >= self.warn_after
                    && access.world.players.iter().any(|p| p.observer_id == by)
                {
                    self.warn_after = now + 5.0;
                    access.say(
                        self.ship_id,
                        "friendly",
                        &["Hey, watch where you’re aiming!".into()],
                        &[],
                    );
                }
            } else if let Some(pirate) = self.wing.iter_mut().find(|pirate| pirate.id == target) {
                pirate.attacker = Some(attacker);
                self.think_after = 0.0;
            }
        }
    }

    pub(in crate::npc::sector) fn update(&mut self, access: &mut WorldAccess<'_, '_>) -> bool {
        let now = access.tick() as f64 * access.live().catalog.simulation.simulation_step;
        if let Some(ship) = access.live_ship(self.ship_id) {
            self.position = ship.craft.object.position;
        }
        self.wing.retain(|member| {
            if access.live_ship(member.id).is_none() {
                access.remove(member.id, member.observer);
                return false;
            }
            true
        });
        if self
            .retire_at
            .is_some_and(|end| now >= end || self.wing.is_empty())
        {
            self.clear_wing(access);
            return false;
        }
        if now + 1e-9 >= self.think_after || self.order != self.last_order {
            self.think_after = now + access.live().catalog.npc_movement.decision_interval;
            self.last_order = self.order;
            if self.ambush {
                self.formation(access, now);
            } else {
                self.interception(access, now);
            }
        }
        // Held inputs are collected anew by the session on every tick.
        if !self.destroyed {
            access.set_input(self.observer_id, self.input);
        }
        for member in &self.wing {
            access.set_input(member.observer, member.input);
        }
        true
    }

    fn interception(&mut self, access: &mut WorldAccess<'_, '_>, now: f64) {
        self.wing.retain_mut(|pirate| {
            let target = pirate
                .attacker
                .filter(|&id| access.can_see(pirate.id, id))
                .unwrap_or(self.ship_id);
            if !access.can_see(pirate.id, target) {
                access.remove(pirate.id, pirate.observer);
                return false;
            }
            pirate.input = if now - self.last_seen < access.live().catalog.pirate_spec.attack_delay
            {
                Input {
                    autogun_active: true,
                    target_id: Some(target),
                    ..Default::default()
                }
            } else {
                pirate.attack(access, target)
            };
            true
        });
        self.combat = !self.wing.is_empty();
        self.input = self.travel(access, None);
    }

    fn formation(&mut self, access: &mut WorldAccess<'_, '_>, now: f64) {
        let target = self
            .attackers
            .iter()
            .filter_map(|&id| {
                let position = access.live_ship(id)?.craft.object.position;
                let distance = position.distance_squared(self.position);
                // Don't let the attacker lure guards away from the transport.
                (distance <= SIGHT_RANGE.powi(2)
                    && (access.can_see(self.ship_id, id)
                        || self.wing_ids().any(|guard| access.can_see(guard, id))))
                .then_some((id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if target.is_some() {
            self.last_seen = now;
        } else if self.combat && now - self.last_seen >= 30.0 {
            self.attackers.clear();
            self.combat = false;
            self.regrouping = true;
        }
        let destination = match self.order {
            Order::Loop(point) => point,
            _ => self.position + Vector::new(1.0, 0.0),
        };
        let course = (destination - self.position).normalized();
        if !self.combat {
            self.assign_slots(access, course);
        }
        let ship = access.live_ship(self.ship_id);
        let velocity = ship.map_or(Vector::ZERO, |ship| ship.craft.object.velocity);
        let top = ship.map_or(0.0, Ship::max_speed);
        let mut pace = top;
        let mut together = true;
        for member in &self.wing {
            let guard = access.live_ship(member.id).unwrap();
            if guard.stranded() || guard.craft.docked() {
                continue;
            }
            let offset = guard.craft.object.position - self.position;
            let error = course * member.offset - offset;
            let lag = error.dot(course);
            together &= error.length() < SPACING * 0.65;
            // Reserve enough speed to regain the slot. Ease off progressively
            // before a guard falls behind, including during a lateral detour.
            pace = pace.min(guard.max_speed() * 0.95);
            let delay = lag.max(offset.cross(course).abs() * 0.85);
            pace = pace.min((top - (delay - 30.0).max(0.0)).max(35.0));
            if member.offset > 0.0 {
                let speed = guard.craft.object.velocity.dot(offset.normalized());
                pace = pace.min((speed.max(0.0) + (offset.length() - 170.0) * 0.55).max(12.0));
            } else {
                pace = pace.min(((member.offset.abs() + 100.0 - offset.length()) * 3.0).max(12.0));
            }
        }
        if together {
            self.regrouping = false;
        }
        if access.live().entities().any(|e| {
            let object = e.model.object();
            object.kind == "station"
                && self.position.distance_squared(object.position) < 1400.0_f64.powi(2)
        }) {
            pace = pace.min(top * 0.5);
        }
        self.input = if self.combat || self.regrouping {
            Input {
                target_id: target.map(|(id, _)| id),
                autogun_active: self.combat,
                fire: target.is_some_and(|(_, distance)| {
                    distance <= access.live().catalog.pirate_spec.firing_distance.powi(2)
                }),
                shield_generator: true,
                ..Default::default()
            }
        } else {
            self.travel(access, Some(pace))
        };
        if let Some(ship) = access.live_ship_mut(self.ship_id) {
            ship.craft.object.hostile = self.combat;
            if self.combat || self.regrouping {
                ship.npc_state = if self.combat { "Fighting" } else { "Waiting" };
            }
        }
        let formation = Formation {
            transport: self.ship_id,
            center: self.position,
            course,
            velocity,
            destination,
            moving: !self.combat && !self.regrouping,
        };
        for member in &mut self.wing {
            let guard = access.live_ship_mut(member.id).unwrap();
            guard.craft.object.hostile = self.combat;
            let position = guard.craft.object.position;
            let max_speed = guard.max_speed();
            let rotation = guard.craft.object.rotation;
            member.input = if let Some((enemy, _)) = target
                && position.distance_squared(self.position) < (SIGHT_RANGE * 0.8).powi(2)
                && access.can_see(member.id, enemy)
            {
                member.attack(access, enemy)
            } else {
                let (mut movement, speed) =
                    formation.movement(member.offset, position, rotation, max_speed);
                movement.cruise = Some(cruise(access, position, speed, max_speed));
                member.pilot.careful = true;
                access.set_state(member.id, "Escorting");
                let mut input =
                    access.flight_input(member.id, &mut member.pilot, &movement, None, false);
                input.shield_generator = true;
                input.autogun_active = self.combat;
                input
            };
        }
    }

    // Sort by progress along the current route section. A change of course, detour,
    // or return from combat can put a different ship in the lead. Favor the
    // current side slightly to prevent repeated swaps while flying abreast.
    fn assign_slots(&mut self, access: &WorldAccess<'_, '_>, course: Vector) {
        let mut guards = SmallVec::<[(usize, f64); 2]>::new();
        for (i, member) in self.wing.iter().enumerate() {
            let guard = access.live_ship(member.id).unwrap();
            if !guard.stranded() && !guard.craft.docked() {
                let along = (guard.craft.object.position - self.position).dot(course);
                let bias = if self.regrouping {
                    0.0
                } else {
                    member.offset.signum() * 40.0
                };
                guards.push((i, along + bias));
            }
        }
        guards.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        let half = guards.len() / 2;
        let rear = half + usize::from(guards.len() % 2 == 1 && guards[half].1 < 0.0);
        for (rank, &(i, _)) in guards.iter().enumerate() {
            let slot = rank as f64 - rear as f64 + if rank < rear { 0.0 } else { 1.0 };
            self.wing[i].offset = slot * SPACING;
        }
    }

    fn travel(&mut self, access: &mut WorldAccess<'_, '_>, pace: Option<f64>) -> Input {
        let Some(ship) = access.live_ship(self.ship_id) else {
            return Input::default();
        };
        let mut input = Input {
            shield_generator: true,
            ..Default::default()
        };
        // The gate controls the ship during transit. Start timing progress
        // toward the exit once the pilot can steer again.
        if ship.craft.transit_time != 0.0 {
            return input;
        }
        let now = access.tick() as f64 * access.live().catalog.simulation.simulation_step;
        // A rotating bay can keep moving out of alignment while the transport
        // tries to stop. Give it ten seconds to settle, then twenty to try
        // a moving pass verified by the hull forecast before lining up again.
        let moving_pass = if let Order::Dock { position, .. } = self.order
            && self.position.distance_squared(position) < 900.0_f64.powi(2)
        {
            let elapsed = now - *self.approach_since.get_or_insert(now);
            elapsed % 30.0 >= 10.0
        } else {
            self.approach_since = None;
            false
        };
        self.docking.careful = access.state.careful_docking && !moving_pass;
        if let Some(departure) = self.docking.departure(now, ship.craft.launching) {
            return Input {
                shield_generator: true,
                ..departure
            };
        }
        let docking =
            matches!(self.order, Order::Dock {station,..} if ship.craft.docked_to == Some(station));
        if ship.craft.docked() || self.order == Order::Wait || ship.stranded() {
            input.launch = ship.craft.docked() && !docking && self.order != Order::Wait;
            access.set_state(
                self.ship_id,
                if ship.stranded() {
                    "Stranded"
                } else {
                    "Waiting"
                },
            );
            return input;
        }
        let top = ship.max_speed();
        let speed = if self.combat {
            top * 0.5
        } else {
            pace.unwrap_or(top).min(top * 0.9)
        };
        let mut movement = match self.order {
            // Use a fixed destination through distant fields. Start tracking the
            // rotating bay early enough to plan a detour on the final approach.
            Order::Dock { station, position }
                if self.position.distance_squared(position) > 6000.0_f64.powi(2) =>
            {
                Movement {
                    position,
                    target_id: station,
                    ..Movement::default()
                }
            }
            Order::Dock { station, position } => access.return_movement(
                self.ship_id,
                &StationDescription {
                    position,
                    ..Default::default()
                },
                station,
                &mut self.docking,
            ),
            Order::Gate(point) => gate_movement(access.live(), ship, point, false),
            Order::Fly(point) => gate_movement(access.live(), ship, point, true),
            Order::Loop(position) => Movement {
                position,
                // A stationary guard directly ahead at departure is about to
                // accelerate. Retain collision avoidance if the gap closes.
                ignore_id: self
                    .wing
                    .iter()
                    .find_map(|member| {
                        let guard = access.live_ship(member.id)?;
                        let offset = guard.craft.object.position - self.position;
                        (member.offset > 0.0
                            && !guard.stranded()
                            && offset.dot((position - self.position).normalized()) > SPACING - 50.0)
                            .then_some(member.id)
                    })
                    .unwrap_or_default(),
                ..Default::default()
            },
            Order::Wait => unreachable!(),
        };
        if movement.controls.is_none() {
            movement.cruise = Some(cruise(access, self.position, speed, top));
        }
        access.set_state(self.ship_id, "Transporting");
        input = access.flight_input(self.ship_id, &mut self.pilot, &movement, None, false);
        input.shield_generator = true;
        input
    }
}

struct Formation {
    transport: i64,
    center: Vector,
    course: Vector,
    velocity: Vector,
    destination: Vector,
    moving: bool,
}

impl Formation {
    fn movement(
        &self,
        spacing: f64,
        position: Vector,
        rotation: f64,
        max_speed: f64,
    ) -> (Movement, f64) {
        let course = self.course;
        let velocity = self.velocity;
        let slot = self.center.add_scaled(course, spacing);
        let offset = position - self.center;
        let forward = offset.dot(course);
        let mut movement = Movement {
            position: slot,
            ..Default::default()
        };
        let speed = if !self.moving {
            max_speed
        } else if spacing > 0.0 && offset.length() > spacing + 75.0 && forward > 0.0 {
            // Separated by a bend, wait for the transport or turn
            // back onto its line rather than following a parallel path.
            (offset.length() - spacing - 75.0).clamp(0.0, 120.0)
        } else if spacing > 0.0 && forward > 0.0 {
            // The lead guard needs to see the same detours as the
            // transport, well beyond its current formation position.
            let drift = offset.cross(course).abs();
            movement.position = if drift < 85.0 {
                self.destination
            } else {
                slot.add_scaled(course, 150.0)
            };
            (velocity.dot(course) + (spacing - forward) * 0.9).max((drift - 85.0).clamp(0.0, 75.0))
        } else if spacing < 0.0 && forward < 0.0 {
            movement.position = self.center;
            movement.velocity = velocity;
            if -forward > SPACING - 55.0 && velocity.length() > 30.0 {
                movement.ignore_id = self.transport;
            }
            let following = velocity.dot(-offset.normalized());
            (following + (offset.length() + spacing) * 0.65).max(0.0)
        } else {
            max_speed
        };
        // When an obstacle forces the guard away from the convoy,
        // leave room to turn back before accelerating around it.
        let speed = if self.moving
            && offset.length() > spacing.abs() + 40.0
            && offset.dot(direction_of(rotation)) > 0.0
        {
            speed.min(60.0)
        } else {
            speed
        };
        (movement, speed)
    }
}

impl Wingman {
    fn attack(&mut self, access: &mut WorldAccess<'_, '_>, target: i64) -> Input {
        let weapon = attack_weapon(access.live_ship(self.id).unwrap());
        let rules = &access.live().catalog.pirate_spec;
        let pass_distance = rules.pass_distance;
        let mut options = AttackOptions {
            weapon,
            pass_distance,
            aim_tolerance: rules.aim_tolerance,
            aim_prediction_time: rules.aim_prediction_time,
            can_fire: false,
        };
        let range = rules.firing_distance;
        let context = access.state.attack_context(
            access.world.running,
            AttackContextOptions {
                ship_id: self.id,
                target_id: target,
                pass_distance,
            },
        );
        let Some(enemy) = context.target else {
            return Input::default();
        };
        options.can_fire = context.ship.position.distance_squared(enemy.position) < range * range;
        self.pilot.careful = false;
        let (thrust, turn, fire) = self.pilot.attack(context, enemy, options);
        access.set_state(self.id, "Fighting");
        Input {
            thrust,
            turn,
            fire,
            target_id: Some(target),
            shield_generator: true,
            laser_active: true,
            autogun_active: true,
            ..Default::default()
        }
    }
}

fn cruise(access: &mut WorldAccess<'_, '_>, position: Vector, speed: f64, top: f64) -> Cruise {
    let reach = access.live().catalog.region_generation.field_search_margin;
    let field = access
        .world
        .regions
        .procedural
        .fields(position, reach)
        .iter()
        .any(|field| position.distance_squared(field.position) <= field.radius.powi(2));
    let thrust = if field { 0.75 } else { 1.0 };
    Cruise {
        speed: speed.min(top * thrust),
        thrust,
        // Leave room to adjust formation around a bend.
        clearance: 23.0,
    }
}

fn gate_movement(world: &World, ship: &Ship, destination: Vector, leaving: bool) -> Movement {
    let position = ship.craft.object.position;
    let mut movement = Movement {
        position: destination,
        ..Default::default()
    };
    for id in world.portal_ids() {
        let Some(EntityKind::Portal(gate)) = world.entity(id).map(|entity| &entity.model) else {
            continue;
        };
        if gate.gate.is_none() {
            continue;
        }
        let center = gate.object.position;
        let offset = position - center;
        if leaving {
            if offset.length() < 650.0 {
                movement.ignore_id = id;
                break;
            }
        } else if center == destination {
            let (sin, cos) = gate.object.rotation.sin_cos();
            let axis = Vector::new(-sin, cos);
            let approach = center.add_scaled(axis, 460.0 * offset.dot(axis).signum());
            // Turn toward the opening while waiting so the first burst of
            // thrust doesn't carry a stationary ship across the entrance.
            if position.distance(approach) < 35.0 {
                let facing = direction_of(ship.craft.object.rotation);
                movement.waiting = gate.opening < 1.0 || offset.normalized().dot(facing) > -0.98;
                movement.ignore_id = id;
            } else if gate.opening < 1.0 || offset.cross(axis).abs() > 95.0 {
                movement.position = approach;
            } else {
                movement.ignore_id = id;
            }
            break;
        }
    }
    movement
}
