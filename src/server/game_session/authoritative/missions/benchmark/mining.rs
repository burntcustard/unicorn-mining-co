//! Keep cutting a rock after it splits, even while the station miner's pilot
//! lines up the player's hatch with loose ore trapped among the fragments.

use super::super::{EntityKind, Input, Mission, Objective, SectorRuntime, Vector, ship_ref};
use crate::npc::shared::pilot::{Movement, Pilot};

pub(super) struct Miner {
    pilot: Pilot,
    next: u64,
    input: Input,
    prospect: Option<Vector>,
    last_haul: Option<(usize, u64)>,
    source: i64,
}

impl Default for Miner {
    fn default() -> Self {
        Self {
            pilot: Pilot::miner(),
            next: 0,
            input: Input::default(),
            prospect: None,
            last_haul: None,
            source: 0,
        }
    }
}

impl Miner {
    pub(super) fn input(&mut self, sector: &mut SectorRuntime, id: i64, job: &Mission) -> Input {
        let world = &sector.running.world;
        if world.tick < self.next
            && self
                .input
                .target_id
                .is_none_or(|id| world.entity(id).is_some())
        {
            return self.input;
        }
        let ship = world.entity(id).and_then(ship_ref).unwrap();
        let position = ship.craft.object.position;
        let catalog = &world.catalog;
        self.next = world.tick
            + (catalog.npc_movement.decision_interval / catalog.simulation.simulation_step).round()
                as u64;
        let range = catalog.simulation.visible_range;
        let reach = catalog.module_specs["laserTurret"].reach;
        // Another miner may work the same field or a pickup may be trapped.
        // If the hold stops filling, fly to a different visible gold field.
        let mut field = job.waypoint.unwrap_or(position);
        if let Objective::Fetch { resource, .. } = job.objective {
            let held = ship.craft.cargo_contents.len();
            let (count, since) = self.last_haul.get_or_insert((held, world.tick));
            if *count != held {
                *since = world.tick;
                *count = held;
            }
            let current = self.prospect.get_or_insert(field);
            if (world.tick - *since) as f64 * catalog.simulation.simulation_step > 150.0 {
                *since = world.tick;
                if let Some(next) = sector
                    .regions
                    .procedural
                    .fields(position, 48000.0)
                    .into_iter()
                    .filter(|f| {
                        f.resource == resource
                            && f.position.distance(*current) > 5000.0
                            && f.position.distance(position) > 5000.0
                    })
                    .min_by_key(|f| f.position.distance(position) as u64)
                {
                    *current = next.position;
                    self.source = 0;
                }
            }
            field = *current;
            if field != job.waypoint.unwrap_or(position) && field.distance(position) > 4500.0 {
                self.input = sector.npcs.benchmark_steer(
                    &mut sector.running,
                    &mut sector.regions,
                    id,
                    &mut self.pilot,
                    &Movement {
                        position: field,
                        ..Movement::default()
                    },
                    None,
                );
                return self.input;
            }
        }
        let pickup = match &job.objective {
            Objective::Fetch {
                mined, resource, ..
            } => mined
                .iter()
                .filter_map(|id| world.entity(*id))
                .map(|entity| entity.model.object())
                .filter(|o| {
                    !o.dead
                        && !o.buried
                        && o.resource == Some(*resource)
                        && o.position.distance(position) < range
                })
                .min_by_key(|o| o.position.distance(position) as u64),
            _ => None,
        };
        let rock = world
            .entities()
            .filter_map(|entity| {
                let EntityKind::Asteroid(rock) = &entity.model else {
                    return None;
                };
                let object = &rock.object;
                if object.dead || object.decay != 0.0 || object.position.distance(position) > range
                {
                    return None;
                }
                let eligible = match &job.objective {
                    Objective::Fetch { resource, .. } => object.resource == Some(*resource),
                    Objective::Clear { targets, .. } => {
                        targets.binary_search(&rock.source_id).is_ok()
                    }
                    _ => false,
                };
                eligible.then_some(rock)
            })
            .min_by_key(|rock| {
                let object = &rock.object;
                (
                    rock.source_id != self.source,
                    (object.position.distance(position) + object.radius * 8.0) as u64,
                )
            });
        let mut movement = Movement {
            position: field,
            ..Movement::default()
        };
        let mut target = None;
        if let Some(rock) = rock {
            self.source = rock.source_id;
            let object = &rock.object;
            let offset = position - object.position;
            movement.position = object.position + offset.normalized() * (object.radius + 170.0);
            movement.velocity = object.velocity;
            if offset.length() < reach {
                target = Some(object.id);
            }
        }
        if let Some(ore) = pickup {
            movement = Movement::pickup(ore.id, ore.position, ore.velocity);
        }
        if let Some(pirate) = world
            .entities()
            .filter_map(ship_ref)
            .map(|s| &s.craft.object)
            .find(|o| o.hostile && !o.dead && o.position.distance(position) < reach)
        {
            movement.evade_fire = true;
            target = Some(pirate.id);
        }
        let controls = sector.npcs.benchmark_steer(
            &mut sector.running,
            &mut sector.regions,
            id,
            &mut self.pilot,
            &movement,
            None,
        );
        self.input = Input {
            target_id: target,
            laser_active: target.is_some(),
            fire: target.is_some(),
            ..controls
        };
        self.input
    }
}
