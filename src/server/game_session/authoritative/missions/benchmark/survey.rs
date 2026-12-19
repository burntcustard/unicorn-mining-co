//! Fly to the marker and sweep the installed lamp from one edge of each rock to the other.

use super::super::{Input, Mission, Objective, SectorRuntime, Ship, Vector, World, ship_ref};
use crate::npc::shared::perception::{can_see, clear_sight};
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::steering::heading_error;
use crate::objects::modules::search_light::search_beams;
use crate::simulation::game_object::GameObject;
use crate::simulation::geometry::{direction_of, rotate_point};

#[derive(Default)]
pub(super) struct Surveyor {
    target: i64,
    side: f64,
    viewpoint: Option<Vector>,
    closest: f64,
    percent: usize,
    progress_at: f64,
}

impl Surveyor {
    pub(super) fn steer(
        &mut self,
        sector: &mut SectorRuntime,
        id: i64,
        mission: &Mission,
        pilot: &mut Pilot,
    ) -> Input {
        let Objective::Survey {
            required,
            scanned,
            arrived,
            targets,
            positions,
            coverage,
            ..
        } = &mission.objective
        else {
            unreachable!()
        };
        let world = &sector.running.world;
        let ship = world.entity(id).and_then(ship_ref).unwrap();
        let position = ship.craft.object.position;
        let visible = world.catalog.simulation.visible_range;
        let mut movement = Movement {
            position: mission.waypoint.unwrap(),
            ..Default::default()
        };
        let marked = required - scanned;
        if *arrived
            && let Some(rock) = targets
                .iter()
                .take(marked)
                .filter_map(|&id| world.entity(id))
                .map(|entity| entity.model.object())
                .filter(|rock| {
                    !rock.dead && position.distance_squared(rock.position) <= visible * visible
                })
                .min_by_key(|rock| {
                    (
                        rock.id != self.target,
                        position.distance(rock.position) as u64,
                    )
                })
        {
            let percent = coverage
                .percent()
                .filter(|_| coverage.current() == Some(rock.id));
            movement = self.scan(world, ship, rock, percent);
        } else if *arrived
            && let Some(&marker) = positions
                .iter()
                .take(marked)
                .min_by_key(|&&point| position.distance(point) as u64)
        {
            movement.position = marker;
        }
        let reach = world.catalog.module_specs["laserTurret"].reach;
        let pirate = world
            .entities()
            .filter_map(ship_ref)
            .find(|other| {
                let object = &other.craft.object;
                object.hostile
                    && position.distance_squared(object.position) < reach * reach
                    && can_see(ship, other, true, world.entities())
            })
            .map(|other| other.craft.object.id);
        movement.evade_fire = pirate.is_some();
        let mut controls = sector.npcs.benchmark_steer(
            &mut sector.running,
            &mut sector.regions,
            id,
            pilot,
            &movement,
            None,
        );
        controls.search_light = *arrived;
        controls.target_id = pirate;
        controls.laser_active = pirate.is_some();
        controls.fire = pirate.is_some();
        controls
    }

    fn scan(
        &mut self,
        world: &World,
        ship: &Ship,
        rock: &GameObject,
        percent: Option<usize>,
    ) -> Movement {
        let own = &ship.craft.object;
        let position = own.position;
        let now = world.tick as f64 * world.catalog.simulation.simulation_step;
        if rock.id != self.target {
            *self = Self {
                target: rock.id,
                closest: f64::INFINITY,
                progress_at: now,
                ..Self::default()
            };
        }
        let offset = rock.position - position;
        let distance = offset.length();
        let reach = world.catalog.module_specs["searchLight"].reach;
        let stand_off = (reach * 0.62).max(rock.radius + 70.0);
        let outward = -offset.normalized();
        let gap = self.viewpoint.map_or(distance - stand_off, |view| {
            position.distance(rock.position + view)
        });
        if gap + 15.0 < self.closest {
            self.closest = gap;
            self.progress_at = now;
        }
        if let Some(percent) = percent
            && percent > self.percent
        {
            self.percent = percent;
            self.progress_at = now;
        }

        // Orbit against the spin to bring a different face into view.
        // Keep flying to it even if the old face is still in range.
        if now - self.progress_at > 5.0 {
            let direction = self.viewpoint.unwrap_or(outward * stand_off);
            self.viewpoint = Some(rotate_point(direction, -rock.spin.signum() * 1.15));
            self.closest = f64::INFINITY;
            self.progress_at = now;
            self.side = 0.0;
        } else if gap < 55.0 {
            self.viewpoint = None;
        }

        let mut movement = Movement {
            target_id: rock.id,
            velocity: rock.velocity,
            position: rock.position + self.viewpoint.unwrap_or(outward * stand_off),
            ..Default::default()
        };
        if self.viewpoint.is_none()
            && distance < stand_off + 55.0
            && clear_sight(position, rock.position, rock.id, world.entities())
            && let Some(center) = search_beams(ship).find_map(|light| light.heading_for(offset))
        {
            let half_angle = (rock.radius / distance).min(1.0).asin() + 0.07;
            if self.side == 0.0 {
                self.side = heading_error(own.rotation - center).signum();
            }
            if heading_error(center + self.side * half_angle - own.rotation).abs() < 0.05 {
                self.side = -self.side;
            }
            movement.position = position + direction_of(center + self.side * half_angle) * distance;
            movement.waiting = true;
        }
        movement
    }
}
