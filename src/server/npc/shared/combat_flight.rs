//! Aim weapons and fly pursuit and attack passes.

use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{FlightContext, FlightTarget, Movement, Pilot, direction_of};
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::shared::steering::heading_error;
use crate::objects::craft::CargoObject;
use crate::objects::ship::Ship;
use crate::protocol::SimulationEvent;
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;

/// Damaged entity and responsible pilot. Ordinary hull contact has no shooter.
pub(in crate::npc) fn hit(event: &SimulationEvent) -> Option<(i64, i64)> {
    match *event {
        SimulationEvent::CollisionEvent { b, by, damage, .. } if by != 0 && damage[1] > 0.0 => {
            Some((b, by))
        }
        SimulationEvent::LaserDamage {
            target_id,
            by,
            damage,
            ..
        }
        | SimulationEvent::DrillDamage {
            target_id,
            by,
            damage,
            ..
        } if damage > 0.0 => Some((target_id, by)),
        _ => None,
    }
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
pub(super) struct AttackAim {
    pub(super) offset: Vector,
    pub(super) bearing_rate: f64,
    pub(super) armed: bool,
    pub(super) firing: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Pass {
    offset: Vector,
    direction: Vector,
    ends_at: u64,
}

#[derive(Clone, Copy)]
pub(super) struct CombatTurn {
    direction: f64,
    change_at: u64,
    last_tick: u64,
    reversing: bool,
}
impl Pilot {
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

    pub(super) fn reverse_combat_turn(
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

    pub(super) fn combat_movement(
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

    pub(super) fn attack_run(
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
pub(super) fn aim_turn(ship: ShipMotion, angle: f64, bearing_rate: f64) -> f64 {
    if ship.maximum_turn_rate <= 0.0 {
        return 0.0;
    }
    let desired_rate = bearing_rate + angle * 3.5;
    (desired_rate / ship.maximum_turn_rate).clamp(-1.0, 1.0)
}

pub(crate) fn attack_weapon(ship: &Ship) -> AttackWeapon {
    let mut weapon = AttackWeapon::None;
    for module in intact_modules(ship) {
        let spec = &module.spec;
        if spec.behavior == "beam" && spec.reach > 0.0 {
            return AttackWeapon::Beam { range: spec.reach };
        }
        if matches!(weapon, AttackWeapon::None)
            && spec.behavior == "weapon"
            && spec.projectile.speed > 0.0
            && spec.ammo.is_none_or(|ammo| {
                ship.craft.cargo_contents.iter().any(|entry| {
                    matches!(entry, CargoObject::Item(item) if item.object.resource == Some(ammo)
                        && item.rounds.is_some_and(|rounds| rounds > 0))
                })
            })
        {
            weapon = AttackWeapon::Projectile {
                speed: spec.projectile.speed,
                cannon: matches!(
                    module.definition_id.as_str(),
                    "autogun" | "autogunTurret" | "cannonSm"
                ),
            };
        }
    }
    weapon
}
