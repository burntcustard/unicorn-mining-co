//! Fly to the survey marker, then sweep a lamp over the nearest marked rock.

use super::super::{Input, Mission, Objective, SectorRuntime, ship_ref};
use crate::npc::shared::perception::clear_sight;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::simulation::geometry::rotate_point;

pub(super) fn steer(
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
    } = &mission.objective
    else {
        unreachable!()
    };
    let world = &sector.running.world;
    let ship = world.entity(id).and_then(ship_ref).unwrap();
    let position = ship.craft.object.position;
    let mut movement = Movement {
        position: mission.waypoint.unwrap(),
        ..Default::default()
    };
    if *arrived
        && let Some(rock) = targets
            .iter()
            .take(required - scanned)
            .filter_map(|&id| world.entity(id))
            .map(|entity| entity.model.object())
            .filter(|rock| {
                !rock.dead
                    && position.distance(rock.position) <= world.catalog.simulation.visible_range
            })
            .min_by_key(|rock| position.distance(rock.position) as u64)
    {
        let offset = rock.position - position;
        movement.target_id = rock.id;
        movement.velocity = rock.velocity;
        if offset.length() < world.catalog.module_specs["searchLight"].reach
            && clear_sight(position, rock.position, rock.id, world.entities())
        {
            // Sweep the face without reading the asteroid's hidden seams.
            let time = world.tick as f64 * world.catalog.simulation.simulation_step;
            movement.position = position + rotate_point(offset, 0.23 * (time * 1.8).sin());
            movement.waiting = true;
        } else {
            movement.position = rock.position - offset.normalized() * (rock.radius + 130.0);
        }
    }
    let mut controls = sector.npcs.benchmark_steer(
        &mut sector.running,
        &mut sector.regions,
        id,
        pilot,
        &movement,
        None,
    );
    controls.search_light = *arrived;
    controls
}
