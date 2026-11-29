//! Choose reachable cutting faces from the current asteroid outlines.
use super::seam_route::ore_entrances;
use super::targets::{SearchBeam, TargetAttempt};
use super::{
    Asteroid, DrillApproach, MinerEnvironment, Movement, ShipMotion, Vector, rotate_point,
};
use crate::gameplay::collision_world::ColliderPart;
use crate::npc::perception::{
    Obstacle, ObstacleGeometry, clear_segment, closest_point_on_segment, crosses_ray,
    physical_bounds, segment_crossing, segment_distance_squared,
};
use crate::npc::route::plan_route;
use crate::npc::steering::heading_error;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::simulation::game_object::GameObject;
use crate::specs::{Catalog, Point};
use crate::utilities::vector_math::RotValue;
use std::collections::HashMap;

fn edges(rock: &Asteroid) -> impl Iterator<Item = (Vector, Vector)> {
    let points = &rock.outline().points;
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&[ax, ay], &[bx, by])| (Vector::new(ax, ay), Vector::new(bx, by)))
}

fn nearest_face(rock: &Asteroid, point: Vector) -> Option<Vector> {
    edges(rock)
        .map(|(a, b)| closest_point_on_segment(point, a, b))
        .min_by(|a, b| {
            a.distance_squared(point)
                .total_cmp(&b.distance_squared(point))
        })
}

fn contains(rock: &Asteroid, point: Vector) -> bool {
    edges(rock).fold(false, |inside, (a, b)| inside ^ crosses_ray(point, a, b))
}

pub(super) fn near_catch_terrain(position: Vector, radius: f64, rock: &Asteroid) -> bool {
    let object = &rock.object;
    if object.dead || position.distance_squared(object.position) > (object.radius + radius).powi(2)
    {
        return false;
    }
    let local = rotate_point(position - object.position, -object.rotation);
    contains(rock, local)
        || nearest_face(rock, local)
            .is_some_and(|face| local.distance_squared(face) < radius * radius)
}

pub(super) fn pickup_pocket_wall<'a>(
    ship: ShipMotion,
    rocks: impl Iterator<Item = &'a Asteroid>,
) -> Option<i64> {
    let reach = ship.model_radius * 1.25;
    rocks
        .filter(|rock| {
            !rock.object.dead
                && rock.object.decay == 0.0
                && ship.position.distance_squared(rock.object.position)
                    < (rock.object.radius + reach).powi(2)
        })
        .filter_map(|rock| {
            let object = &rock.object;
            let position = rotate_point(ship.position - object.position, -object.rotation);
            let face = nearest_face(rock, position)?;
            let gap = face.distance_squared(position);
            (gap < reach.powi(2)).then_some((gap, object.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

pub(super) fn pickup_coast_seconds<'a>(
    ship: &GameObject,
    rocks: impl Iterator<Item = &'a Asteroid>,
) -> f64 {
    let speed = ship.velocity.length_squared();
    let gap = ship.radius * 1.7;
    let drift = ship.position.add_scaled(ship.velocity, 0.35);
    if speed > 85.0_f64.powi(2) {
        // Preserve time to clear nearby rock. In open space the pilot can
        // start the next turn before the ship drifts past the other ore.
        let far_drift = ship.position.add_scaled(ship.velocity, 0.68);
        let close_to_rock = rocks.into_iter().any(|rock| {
            [ship.position, drift, far_drift]
                .into_iter()
                .any(|point| near_catch_terrain(point, gap, rock))
        });
        return if close_to_rock { 1.0 } else { 0.4 };
    }
    let mut seconds = 0.0;
    for rock in rocks {
        if near_catch_terrain(ship.position, gap, rock) {
            return 0.5;
        }
        // At the moment of the catch the wall can lie outside the nearby
        // radius, even though the ship's drift will carry it into the turn.
        if speed > 45.0_f64.powi(2) && near_catch_terrain(drift, gap, rock) {
            seconds = 1.0;
        }
    }
    seconds
}

fn cuttable_fragment(rock: &Asteroid, ship_radius: f64) -> bool {
    !rock.object.dead && rock.exposed_contents() && rock.object.radius <= ship_radius * 1.85
}

fn detached_triangle(rock: &Asteroid) -> bool {
    !rock.object.dead
        && rock.exposed_contents()
        && rock.object.id != rock.source_id
        && rock.outline().points.len() == 3
}

fn split_triangle(rock: &Asteroid, ship_radius: f64) -> bool {
    detached_triangle(rock) && rock.object.radius <= ship_radius * 1.85
}

pub(super) fn intact_split_triangle(rock: &Asteroid, ship_radius: f64) -> bool {
    solid_split_triangle(rock) && rock.object.radius <= ship_radius * 1.85
}

pub(super) fn solid_split_triangle(rock: &Asteroid) -> bool {
    detached_triangle(rock) && rock.object.decay == 0.0
}

#[derive(Clone, Copy)]
pub(super) struct CutPlan {
    item: i64,
    rock: i64,
    face: Vector,
    heading: f64,
    #[cfg(feature = "benchmark-fixtures")]
    opens_hatch: bool,
}

impl CutPlan {
    pub(super) fn targets(self, id: i64) -> bool {
        self.rock == id
    }

    pub(super) fn world_face(self, rock: &Asteroid) -> Vector {
        rock.object.position + rotate_point(self.face, rock.object.rotation)
    }
}

struct CutterApproach {
    score: f64,
    plan: CutPlan,
    heading: f64,
    contact: Vector,
    staging: Vector,
    face: Vector,
    on_line: bool,
    aligned: bool,
    detour: bool,
}

fn terrain_near(environment: &impl MinerEnvironment, point: Vector, reach: f64) -> Vec<Obstacle> {
    environment
        .asteroids()
        .filter(|rock| {
            !rock.object.dead
                && rock.object.position.distance_squared(point)
                    < (rock.object.radius + reach).powi(2)
        })
        .filter_map(|rock| {
            Some(Obstacle {
                entity_id: rock.object.id,
                inverse_rotation: Some(RotValue::new(-rock.object.rotation)),
                polygon: Some(ObstacleGeometry::new(&rock.outline().points, 0.0)?.into()),
                ..Obstacle::circle(rock.object.position, rock.object.radius)
            })
        })
        .collect()
}

fn route_distance(start: Vector, route: &[Vector]) -> f64 {
    std::iter::once(start)
        .chain(route.iter().copied())
        .zip(route.iter().copied())
        .map(|(from, to)| from.distance(to))
        .sum()
}

pub(super) fn survey_viewpoint(
    ship: ShipMotion,
    rock: &Asteroid,
    beam: &SearchBeam,
    remaining: impl Iterator<Item = Vector>,
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    let object = &rock.object;
    let outward = (ship.position - object.position).normalized();
    let unlit: Vec<_> = remaining
        .map(|point| object.position + rotate_point(point, object.rotation))
        .collect();
    let terrain = terrain_near(
        environment,
        object.position,
        object.radius + ship.radius * 4.0,
    );
    [0.0, -0.2, 0.2, -0.4, 0.4, -0.65, 0.65, -0.9, 0.9]
        .into_iter()
        .filter_map(|angle| {
            let direction = rotate_point(outward, angle);
            let local = rotate_point(direction, -object.rotation);
            let extent = rock
                .outline()
                .points
                .iter()
                .map(|&[x, y]| Vector::new(x, y).dot(local))
                .max_by(f64::total_cmp)?;
            let point = object
                .position
                .add_scaled(direction, extent + ship.radius * 1.18);
            let offset = point - ship.position;
            let travel = offset.length();
            if travel < ship.model_radius * 0.85
                || !clear_segment(ship.position, point, ship.radius + 1.0, &terrain, true)
            {
                return None;
            }
            let coverage = unlit
                .iter()
                .filter(|&&seam| {
                    let lead = seam - point;
                    beam.heading_for(lead.add_scaled(lead.normalized(), 10.0))
                        .is_some_and(|heading| {
                            let origin = point + rotate_point(beam.offset, heading);
                            environment.clear_view(origin, seam, object.id)
                        })
                })
                .count();
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            (coverage > 0).then_some((coverage, travel + turn * ship.radius, point))
        })
        .min_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.total_cmp(&b.1)))
        .map(|(_, _, point)| point)
}

pub(super) fn ore_viewpoint(
    ship: ShipMotion,
    known: &[(i64, Vector)],
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    let (_, farthest) = known.last()?;
    let reach = ship.model_radius;
    let terrain = terrain_near(
        environment,
        ship.position,
        ship.position.distance(*farthest) + reach * 4.0,
    );
    let radius = ship.radius;
    let mut candidates = Vec::new();
    for &(id, position) in known {
        for angle in 0..16 {
            let angle = f64::from(angle) * std::f64::consts::TAU / 16.0;
            let point = position + Vector::new(angle.cos(), angle.sin()) * (reach * 2.3);
            let offset = point - ship.position;
            if offset.length_squared() <= (reach * 1.5).powi(2)
                || !clear_segment(point, point, radius, &terrain, false)
                || !environment.clear_view(point, position, id)
                || environment.pirate_near(point, radius * 2.4)
            {
                continue;
            }
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs() * reach * 0.55;
            candidates.push((offset.length() + turn, turn, point));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, _, point)) = candidates
        .iter()
        .find(|&&(_, _, point)| clear_segment(ship.position, point, radius, &terrain, true))
    {
        return Some(*point);
    }
    candidates
        .into_iter()
        .take(3)
        .filter_map(|(_, turn, point)| {
            let route = plan_route(ship.position, point, radius, &terrain);
            let end = *route.last()?;
            (end.distance_squared(point) < reach.powi(2)
                && clear_segment(end, point, radius, &terrain, false))
            .then(|| {
                (
                    route_distance(ship.position, &route) + end.distance(point) + turn,
                    point,
                )
            })
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, point)| point)
}

fn hull_path_clear(
    hulls: &[Vec<Vector>],
    from: Vector,
    to: Vector,
    heading: f64,
    terrain: &[Obstacle],
    escape: bool,
) -> bool {
    let inverse = RotValue::new(-heading);
    hulls.iter().all(|outline| {
        let radius = outline
            .iter()
            .map(|point| point.length())
            .fold(0.0, f64::max);
        let offsets = outline.iter().map(|&point| rotate_point(point, heading));
        offsets.clone().zip(offsets.cycle().skip(1)).all(|(a, b)| {
            clear_segment(from + a, to + a, 1.0, terrain, escape)
                && clear_segment(to + a, to + b, 1.0, terrain, false)
        }) && terrain.iter().all(|rock| {
            if rock
                .position
                .distance_squared(closest_point_on_segment(rock.position, from, to))
                > (rock.radius + radius + 1.0).powi(2)
            {
                return true;
            }
            // A chip can fit between the moving hull vertices' tracks. Also
            // sweep the rock's vertices through the hull in its moving frame.
            let clear = |point| {
                let start = inverse.rotate(point - from);
                let end = inverse.rotate(point - to);
                let edges = outline
                    .iter()
                    .copied()
                    .zip(outline.iter().copied().cycle().skip(1));
                let inside = |position| {
                    edges
                        .clone()
                        .fold(false, |inside, (a, b)| inside ^ crosses_ray(position, a, b))
                };
                !inside(end)
                    && (escape && inside(start)
                        || edges
                            .clone()
                            .all(|(a, b)| segment_distance_squared(start, end, a, b) >= 1.0))
            };
            rock.polygon.as_ref().map_or_else(
                || clear(rock.position),
                |outline| {
                    let inverse = rock.inverse_rotation.unwrap_or_else(|| RotValue::new(0.0));
                    let rotation = RotValue {
                        sin: -inverse.sin,
                        cos: inverse.cos,
                    };
                    outline
                        .points()
                        .iter()
                        .all(|&point| clear(rock.position + rotation.rotate(point)))
                },
            )
        })
    })
}

fn hull_can_turn(
    ship: ShipMotion,
    hulls: &[Vec<Vector>],
    heading: f64,
    terrain: &[Obstacle],
) -> bool {
    let angle = heading_error(heading - ship.rotation);
    let steps = (angle.abs() / 0.18).ceil().max(1.0) as u32;
    let duration = angle.abs() / ship.maximum_turn_rate.max(0.1);
    (1..=steps).all(|step| {
        let progress = f64::from(step) / f64::from(steps);
        let position = ship.position.add_scaled(ship.velocity, duration * progress);
        hull_path_clear(
            hulls,
            position,
            position,
            ship.rotation + angle * progress,
            terrain,
            false,
        )
    })
}

fn hull_can_line_up_at_stage(
    ship: ShipMotion,
    hulls: &[Vec<Vector>],
    stage: Vector,
    approach: Vector,
    heading: f64,
    terrain: &[Obstacle],
) -> bool {
    let arrival = ShipMotion {
        position: stage,
        rotation: if approach.length_squared() > 16.0 {
            approach.y.atan2(approach.x)
        } else {
            ship.rotation
        },
        ..ship
    };
    hull_can_turn(arrival, hulls, heading, terrain)
}

fn local_outline(points: &[Point], offset: Vector) -> Vec<Vector> {
    points
        .iter()
        .map(|&[x, y]| offset + Vector::new(x, y))
        .collect()
}

#[derive(Clone, Copy)]
struct PickupLane {
    mouth: usize,
    contact: Vector,
    clears_hull: bool,
}

type HatchLayout = (Vec<Vec<Vector>>, Vec<(Vector, f64)>);

fn hatch_layout(craft: &Ship, ship: ShipMotion) -> HatchLayout {
    let mut hulls = Vec::new();
    let mut mouths = Vec::new();
    craft.craft.with_open_hatches(|hitboxes| {
        for hitbox in hitboxes {
            let offset = rotate_point(hitbox.pose.position - ship.position, -ship.rotation);
            if hitbox.catches && hitbox.collides {
                mouths.push((offset, hitbox.radius));
            } else if hitbox.physical
                && let Some(outline) = hitbox.outline
            {
                hulls.push(local_outline(outline, offset));
            }
        }
    });
    (hulls, mouths)
}

fn pickup_lanes(
    hulls: &[Vec<Vector>],
    mouths: Vec<(Vector, f64)>,
    ship_radius: f64,
    item_radius: f64,
) -> Vec<PickupLane> {
    let mut lanes = Vec::new();
    for (index, (mouth, radius)) in mouths.into_iter().enumerate() {
        // The item's center enters the sensor, while the item's outline
        // still has to pass the solid door and the rest of the wing.
        let reach = (radius - 0.6).max(0.0);
        for side in [0.0, 0.53, 0.75, 0.92] {
            let offset = reach * side;
            let lead = (reach * reach - offset * offset).sqrt();
            let contact = mouth + Vector::new(lead, offset * mouth.y.signum());
            let entry = contact + Vector::new(ship_radius * 1.25, 0.0);
            let clears_hull = hulls.iter().all(|outline| {
                outline
                    .iter()
                    .copied()
                    .zip(outline.iter().copied().cycle().skip(1))
                    .all(|(a, b)| {
                        segment_distance_squared(entry, contact, a, b)
                            > (item_radius + 0.45).powi(2)
                    })
                    && !outline
                        .iter()
                        .copied()
                        .zip(outline.iter().copied().cycle().skip(1))
                        .fold(false, |inside, (a, b)| inside ^ crosses_ray(contact, a, b))
            });
            lanes.push(PickupLane {
                mouth: index,
                contact,
                clears_hull,
            });
        }
    }
    lanes
}

pub(super) struct PickupBatchRoute {
    pub(super) items: Vec<usize>,
    pub(super) entry: Vec<f64>,
    pub(super) legs: Vec<Vec<f64>>,
    pub(super) exit: Vec<f64>,
}

#[derive(Clone, Copy)]
struct PickupPose {
    item: usize,
    stage: Vector,
    catch: Vector,
    heading: f64,
    seconds: f64,
}

/// Estimate a whole pickup route from the hull poses that put an actual
/// cargo mouth on each item. The pickup pilot still checks each live pass.
pub(super) fn pickup_batch_route(
    ship: ShipMotion,
    craft: &Ship,
    batch: &[&GameObject],
    home: Vector,
    from_current_pose: bool,
    environment: &impl MinerEnvironment,
) -> Option<PickupBatchRoute> {
    let reach = ship.model_radius;
    let terrain = terrain_near(environment, ship.position, reach * 13.0);
    let (hulls, mouths) = hatch_layout(craft, ship);
    let (poses, accessible) = pickup_batch_poses(reach, batch, &hulls, &mouths, &terrain);
    if accessible == 0 || accessible == 1 && batch.len() != 2 {
        return None;
    }
    let turn_rate = ship.maximum_turn_rate.max(0.1);
    let leg = |from: Vector, heading: f64, to: &PickupPose| {
        let offset = to.stage - from;
        let distance = offset.length();
        let course = if distance > 6.0 {
            offset.y.atan2(offset.x)
        } else {
            to.heading
        };
        let turn = heading_error(course - heading).abs() + heading_error(to.heading - course).abs();
        let around = !clear_segment(from, to.stage, ship.radius * 0.85, &terrain, true);
        distance / 58.0 + turn / turn_rate * 1.45 + to.seconds + f64::from(around) * 3.0
    };
    let reachable: Vec<_> = if from_current_pose {
        poses
            .iter()
            .map(|pose| {
                clear_segment(ship.position, pose.stage, ship.radius, &terrain, true)
                    || ship.position.distance_squared(pose.catch) < (reach * 1.6).powi(2)
                        && heading_error(pose.heading - ship.rotation).abs() < 0.45
                        && hull_path_clear(
                            &hulls,
                            ship.position,
                            pose.catch,
                            pose.heading,
                            &terrain,
                            true,
                        )
            })
            .collect()
    } else {
        Vec::new()
    };
    let has_open_leg = reachable.iter().any(|&clear| clear);
    if accessible == 1 && !has_open_leg {
        return None;
    }
    let entry = poses
        .iter()
        .enumerate()
        .map(|(index, to)| {
            if has_open_leg && !reachable[index] {
                return f64::INFINITY;
            }
            let course = (to.stage - ship.position).normalized();
            let drift = (ship.velocity.length() - ship.velocity.dot(course))
                / (ship.drag.max(0.01) * ship.maximum_speed.max(1.0));
            leg(ship.position, ship.rotation, to) + drift
        })
        .collect();
    let legs = poses
        .iter()
        .map(|from| {
            poses
                .iter()
                .map(|to| leg(from.catch, from.heading, to))
                .collect()
        })
        .collect();
    let exit = poses
        .iter()
        .map(|from| {
            let offset = home - from.catch;
            let turn = heading_error(offset.y.atan2(offset.x) - from.heading).abs();
            offset.length() / 175.0 + turn / turn_rate
        })
        .collect();
    Some(PickupBatchRoute {
        items: poses.iter().map(|pose| pose.item).collect(),
        entry,
        legs,
        exit,
    })
}

fn pickup_batch_poses(
    reach: f64,
    batch: &[&GameObject],
    hulls: &[Vec<Vector>],
    mouths: &[(Vector, f64)],
    terrain: &[Obstacle],
) -> (Vec<PickupPose>, usize) {
    let middle = batch
        .iter()
        .fold(Vector::ZERO, |sum, item| sum + item.position)
        * (1.0 / batch.len() as f64);
    let mut poses = Vec::new();
    let mut accessible = 0;
    for (index, item) in batch.iter().enumerate() {
        let nearby: Vec<_> = terrain
            .iter()
            .filter(|rock| {
                rock.position.distance_squared(item.position) < (rock.radius + reach * 3.5).powi(2)
            })
            .cloned()
            .collect();
        let lanes = pickup_lanes(hulls, mouths.to_vec(), reach, item.radius);
        let mut directions: [Option<(f64, PickupPose)>; 8] = [None; 8];
        for heading in hatch_bearings(&nearby, item.position, reach) {
            let quadrant =
                (heading.rem_euclid(std::f64::consts::TAU) / std::f64::consts::FRAC_PI_2) as usize;
            let forward = Vector::new(heading.cos(), heading.sin());
            for lane in &lanes {
                let catch = item.position - rotate_point(lane.contact, heading);
                let stage = catch.add_scaled(forward, -reach * 0.85);
                let opening = if lane.clears_hull { 0.0 } else { 0.45 };
                let score = stage.distance(middle) + opening * reach;
                let direction =
                    &mut directions[quadrant.min(3) * 2 + usize::from(lane.contact.y > 0.0)];
                if direction.is_some_and(|(previous, _)| score >= previous)
                    || !hull_path_clear(hulls, stage, catch, heading, &nearby, false)
                {
                    continue;
                }
                *direction = Some((
                    score,
                    PickupPose {
                        item: index,
                        stage,
                        catch,
                        heading,
                        seconds: reach * 0.85 / 36.0 + opening,
                    },
                ));
            }
        }
        if directions.iter().all(Option::is_none) {
            // Leave a wedged piece for the ordinary clearance planner. It
            // need not invalidate the approaches to the rest of the batch.
            continue;
        }
        accessible += 1;
        poses.extend(directions.into_iter().flatten().map(|(_, pose)| pose));
    }
    (poses, accessible)
}

pub(super) fn collectable_ore(
    ship: ShipMotion,
    craft: &Ship,
    batch: &[&GameObject],
    environment: &impl MinerEnvironment,
) -> usize {
    let reach = ship.model_radius;
    let terrain = terrain_near(environment, ship.position, reach * 13.0);
    let (hulls, mouths) = hatch_layout(craft, ship);
    let (_, accessible) = pickup_batch_poses(reach, batch, &hulls, &mouths, &terrain);
    accessible
}

fn hatch_bearings(terrain: &[Obstacle], item: Vector, radius: f64) -> Vec<f64> {
    let mut bearings: Vec<_> = (0..16)
        .map(|index| f64::from(index) * std::f64::consts::TAU / 16.0)
        .collect();
    let mut faces = Vec::new();
    for rock in terrain {
        let Some(outline) = &rock.polygon else {
            continue;
        };
        let inverse = rock.inverse_rotation.unwrap_or_else(|| RotValue::new(0.0));
        let local = inverse.rotate(item - rock.position);
        let rotation = -inverse.sin.atan2(inverse.cos);
        let points = outline.points();
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let edge = b - a;
            let distance = local.distance_squared(closest_point_on_segment(local, a, b));
            if edge.length_squared() > 0.01 && distance < (radius * 1.5).powi(2) {
                faces.push((distance, edge.y.atan2(edge.x) + rotation));
            }
        }
    }
    faces.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    // A real hatch can pass along a wall at an angle between the regular
    // bearings. Test both directions along the closest faces.
    for (_, angle) in faces {
        for heading in [angle, angle + std::f64::consts::PI] {
            if bearings
                .iter()
                .all(|&other| heading_error(heading - other).abs() > 0.09)
            {
                bearings.push(heading);
            }
        }
        if bearings.len() >= 24 {
            break;
        }
    }
    bearings
}

/// Rank fragments by the hatch entry their removal would open. Check every
/// obstacle along that entry so clearing the nearest rock has a useful end.
fn fragments_blocking_hatches(
    ship: ShipMotion,
    item: &Movement,
    craft: &Ship,
    environment: &impl MinerEnvironment,
) -> Vec<i64> {
    let radius = ship.model_radius;
    let terrain = terrain_near(environment, item.position, radius * 4.0);
    if !terrain.iter().any(|obstacle| {
        environment
            .asteroid(obstacle.entity_id)
            .is_some_and(|rock| cuttable_fragment(rock, radius))
    }) {
        return Vec::new();
    }
    let item_radius = environment
        .item(item.ignore_id)
        .map_or(0.0, |object| object.radius);
    let (hulls, mouths) = hatch_layout(craft, ship);
    let lanes = pickup_lanes(&hulls, mouths, radius, item_radius);
    let mut scores: HashMap<i64, f64> = HashMap::new();
    let predicted = item.position.add_scaled(item.velocity, 0.7);
    for angle in hatch_bearings(&terrain, predicted, radius) {
        let direction = Vector::new(angle.cos(), angle.sin());
        for lane in &lanes {
            let catch = predicted - rotate_point(lane.contact, angle);
            let stage = catch.add_scaled(direction, -radius * 1.1);
            let mut blockers = Vec::new();
            let mut cost = ship.position.distance(stage)
                + heading_error(angle - ship.rotation).abs() * radius * 0.5
                + if lane.clears_hull { 0.0 } else { radius };
            for obstacle in &terrain {
                if obstacle.position.distance_squared(stage)
                    > (obstacle.radius + radius * 3.0).powi(2)
                    || hull_path_clear(
                        &hulls,
                        stage,
                        catch,
                        angle,
                        std::slice::from_ref(obstacle),
                        false,
                    )
                {
                    continue;
                }
                let rock = environment
                    .asteroid(obstacle.entity_id)
                    .filter(|rock| cuttable_fragment(rock, radius));
                let Some(rock) = rock.filter(|_| blockers.len() < 3) else {
                    blockers.clear();
                    break;
                };
                cost += radius + rock.object.health.max(0.0);
                blockers.push(obstacle.entity_id);
            }
            for id in blockers {
                let best = scores.entry(id).or_insert(f64::INFINITY);
                *best = best.min(cost);
            }
        }
    }
    let mut ranked: Vec<_> = scores.into_iter().collect();
    ranked.sort_unstable_by(|(a, a_score), (b, b_score)| {
        a_score.total_cmp(b_score).then_with(|| a.cmp(b))
    });
    ranked.into_iter().map(|(id, _)| id).collect()
}

/// Find which solid segment prevents an otherwise open approach to a hatch.
/// Use the installed hatch geometry and leave other rocks in the scene.
fn pickup_opening_segments(
    ship: ShipMotion,
    item: &Movement,
    craft: &Ship,
    item_radius: f64,
    rock: &Asteroid,
    terrain: &[Obstacle],
) -> Vec<usize> {
    let Some(segments) = rock.segments().filter(|parts| parts.len() > 1) else {
        return Vec::new();
    };
    let radius = ship.model_radius;
    if !near_catch_terrain(item.position, radius * 1.6, rock) {
        return Vec::new();
    }
    let body = &rock.object;
    let outside: Vec<_> = terrain
        .iter()
        .filter(|other| other.entity_id != body.id)
        .cloned()
        .collect();
    let pieces: Vec<_> = segments
        .iter()
        .enumerate()
        .filter_map(|(index, part)| {
            let polygon = ObstacleGeometry::new(&part.outline.points, 0.0)?;
            Some((
                index,
                Obstacle {
                    inverse_rotation: Some(RotValue::new(-body.rotation)),
                    polygon: Some(polygon.into()),
                    ..Obstacle::circle(body.position, body.radius)
                },
            ))
        })
        .collect();
    let (hulls, mouths) = hatch_layout(craft, ship);
    let lanes = pickup_lanes(&hulls, mouths, radius, item_radius);
    let target = item.position.add_scaled(item.velocity, 0.6);
    let mut scores = vec![f64::INFINITY; segments.len()];
    let mut open = f64::INFINITY;
    for heading in hatch_bearings(terrain, target, radius) {
        let direction = Vector::new(heading.cos(), heading.sin());
        for lane in &lanes {
            let catch = target - rotate_point(lane.contact, heading);
            let stage = catch.add_scaled(direction, -radius * 1.1);
            if !hull_path_clear(&hulls, stage, catch, heading, &outside, false) {
                continue;
            }
            let mut blockers = pieces.iter().filter(|(_, obstacle)| {
                !hull_path_clear(
                    &hulls,
                    stage,
                    catch,
                    heading,
                    std::slice::from_ref(obstacle),
                    false,
                )
            });
            let cost = ship.position.distance(stage)
                + heading_error(heading - ship.rotation).abs() * radius * 0.6
                + if lane.clears_hull { 0.0 } else { radius * 0.5 };
            if let Some((index, _)) = blockers.next() {
                if blockers.next().is_none() {
                    scores[*index] = scores[*index].min(cost + segments[*index].health.max(0.0));
                }
            } else {
                open = open.min(cost);
            }
        }
    }
    scores
        .iter()
        .enumerate()
        .filter_map(|(index, &cost)| (cost < open - radius * 0.4).then_some(index))
        .collect()
}

fn reachable_cut(
    ship: ShipMotion,
    item: &Movement,
    craft: &Ship,
    rock: &Asteroid,
    environment: &impl MinerEnvironment,
    previous: Option<CutPlan>,
    direct_staging: bool,
) -> Option<(Movement, CutPlan)> {
    route_to_cut(
        ship,
        item,
        craft,
        rock,
        environment,
        (previous, None),
        direct_staging,
    )
}

fn route_to_cut(
    ship: ShipMotion,
    item: &Movement,
    craft: &Ship,
    rock: &Asteroid,
    environment: &impl MinerEnvironment,
    (previous, rejected): (Option<CutPlan>, Option<CutPlan>),
    direct_staging: bool,
) -> Option<(Movement, CutPlan)> {
    let mut tool = None;
    let mut hulls = Vec::new();
    craft.craft.with_hitboxes(|hitboxes| {
        for hitbox in hitboxes {
            let offset = rotate_point(hitbox.pose.position - ship.position, -ship.rotation);
            match hitbox.user_data.part {
                ColliderPart::DrillTip { mount, .. } => {
                    if let Some(module) = &craft.craft.mounts[mount].module {
                        let damage_rate = module.spec.damage * module.spec.damage_steps_per_second;
                        tool = Some((offset, hitbox.radius, damage_rate));
                    }
                }
                ColliderPart::Hull(index) if !craft.craft.hulls[index].plan.disable_physics => {
                    if let Some(outline) = hitbox.outline {
                        hulls.push(local_outline(outline, offset));
                    }
                }
                _ => {}
            }
        }
    });
    let (tip, tip_radius, damage_rate) = tool?;
    let item_radius = environment
        .item(item.ignore_id)
        .map_or(0.0, |item| item.radius);
    let terrain = terrain_near(environment, item.position, ship.model_radius * 6.0);
    let object = &rock.object;
    let local_item = rotate_point(item.position - object.position, -object.rotation);
    let mut cuts = Vec::new();
    let opening_segments = if item.collect {
        pickup_opening_segments(ship, item, craft, item_radius, rock, &terrain)
    } else {
        Vec::new()
    };
    let entrances = (!item.collect)
        .then(|| ore_entrances(rock.segments()?, local_item, damage_rate))
        .flatten()
        .filter(|entrances| !entrances.is_empty())
        .unwrap_or_else(|| {
            let work = object.health.max(0.0) / damage_rate.max(1.0) * 50.0;
            edges(rock).map(|(a, b)| (a, b, work)).collect()
        });
    for (a, b, excavation) in entrances {
        let near_item = closest_point_on_segment(local_item, a, b);
        if item.collect && near_item.distance(local_item) > ship.model_radius * 1.9 {
            continue;
        }
        let edge = b - a;
        let midpoint = (a + b) * 0.5;
        let opens_hatch = !opening_segments.is_empty()
            && rock.segments().is_some_and(|parts| {
                opening_segments.iter().any(|&index| {
                    let points = &parts[index].outline.points;
                    points
                        .iter()
                        .zip(points.iter().cycle().skip(1))
                        .any(|(&a, &b)| {
                            let a = Vector::new(a[0], a[1]);
                            let b = Vector::new(b[0], b[1]);
                            midpoint.distance_squared(closest_point_on_segment(midpoint, a, b))
                                < 1e-6
                        })
                })
            });
        let mut inward = Vector::new(-edge.y, edge.x).normalized();
        if !contains(rock, midpoint.add_scaled(inward, 1.0)) {
            inward = inward * -1.0;
        }
        for face in [
            near_item,
            (near_item + (a + b) * 0.5) * 0.5,
            (a * 3.0 + b) * 0.25,
            (a + b * 3.0) * 0.25,
        ] {
            let work = if item.collect {
                face.distance(local_item) * 1.3 - f64::from(opens_hatch) * ship.model_radius * 2.4
            } else {
                excavation + face.distance(local_item) * 1.15
            };
            let face = object.position + rotate_point(face, object.rotation);
            for angle in [0.0, -0.4, 0.4, -0.8, 0.8] {
                let direction = rotate_point(inward, object.rotation + angle);
                let heading = direction.y.atan2(direction.x);
                let contact = face - rotate_point(tip, heading);
                let relative = ship.position - contact;
                // Use the nearest point on the cutting line in a small pocket.
                // An arbitrary staging distance can put the turn behind another chip.
                let staging_distance = if relative.length_squared()
                    < (ship.model_radius * 4.0).powi(2)
                {
                    let minimum =
                        if (ship.velocity - object.velocity).length_squared() > 34.0_f64.powi(2) {
                            0.85
                        } else {
                            0.58
                        };
                    (-relative.dot(direction))
                        .clamp(ship.model_radius * minimum, ship.model_radius * 1.35)
                } else {
                    ship.model_radius * 1.1
                };
                let staging = contact.add_scaled(direction, -staging_distance);
                let on_line = relative.cross(direction).abs() < ship.model_radius * 0.48
                    && relative.dot(direction) <= tip_radius
                    && relative.dot(direction) >= -ship.model_radius * 2.0
                    && (ship.velocity - object.velocity).cross(direction).abs() < 14.0;
                let cut = CutPlan {
                    item: item.ignore_id,
                    rock: object.id,
                    face: rotate_point(face - object.position, -object.rotation),
                    heading: heading_error(heading - object.rotation),
                    #[cfg(feature = "benchmark-fixtures")]
                    opens_hatch,
                };
                if rejected.is_some_and(|failed| {
                    failed.rock == cut.rock
                        && failed.face.distance_squared(cut.face)
                            < (ship.model_radius * 0.65).powi(2)
                        && heading_error(failed.heading - cut.heading).abs() < 0.6
                }) {
                    continue;
                }
                let heading = if on_line {
                    let aim = face - ship.position;
                    aim.y.atan2(aim.x)
                } else {
                    heading
                };
                let contact = face - rotate_point(tip, heading);
                let turn = heading_error(heading - ship.rotation).abs();
                let aligned = on_line && turn < 0.35;
                let side = direction.cross(item.position - face).abs();
                if item.collect
                    && side < item_radius + tip_radius
                    && (item.position - staging).dot(direction) > 0.0
                    && (item.position - face).dot(direction) < tip_radius
                {
                    continue;
                }
                let distance = if on_line {
                    0.0
                } else {
                    ship.position.distance(staging)
                };
                let continuation = previous.is_some_and(|previous| {
                    previous.rock == cut.rock
                        && previous.face.distance_squared(cut.face) < 5.0_f64.powi(2)
                        && heading_error(previous.heading - cut.heading).abs() < 0.2
                });
                let detour =
                    !on_line && !clear_segment(ship.position, staging, ship.radius, &terrain, true);
                let route = if detour { ship.model_radius * 1.8 } else { 0.0 };
                let score = work + distance + route + turn * 21.0
                    - if continuation {
                        ship.model_radius * 2.0
                    } else {
                        0.0
                    };
                cuts.push(CutterApproach {
                    score,
                    plan: cut,
                    heading,
                    contact,
                    staging,
                    face,
                    on_line,
                    aligned,
                    detour,
                });
            }
        }
    }
    cuts.sort_unstable_by(|a, b| a.score.total_cmp(&b.score));
    let mut checked_routes = 0;
    let mut checked_straights = 0;
    let mut best = None;
    for CutterApproach {
        score,
        plan,
        heading,
        contact,
        staging,
        face,
        on_line,
        aligned,
        detour,
    } in cuts
    {
        if best.as_ref().is_some_and(|(cost, _, _)| score > *cost) {
            break;
        }
        let from = if on_line { ship.position } else { staging };
        // Sweep the real hull to the pose where the installed horn reaches
        // the face. A visible face can still be behind a wing or tank.
        if !hull_path_clear(&hulls, from, contact, heading, &terrain, on_line)
            || on_line && !aligned && !hull_can_turn(ship, &hulls, heading, &terrain)
        {
            continue;
        }
        let mut direct_stage = false;
        if detour && checked_straights < 8 {
            let offset = staging - ship.position;
            let course = offset.y.atan2(offset.x);
            if offset.length_squared() < (ship.model_radius * 4.0).powi(2)
                && (ship.velocity - object.velocity).length_squared() < 44.0_f64.powi(2)
                && heading_error(course - ship.rotation).abs() < 0.30
            {
                checked_straights += 1;
                direct_stage = [ship.rotation, course].into_iter().all(|angle| {
                    hull_path_clear(&hulls, ship.position, staging, angle, &terrain, true)
                });
            }
        }
        let mut cost = score;
        let mut transit = staging - ship.position;
        if detour && !direct_stage {
            if direct_staging {
                continue;
            }
            if checked_routes >= 4 {
                continue;
            }
            checked_routes += 1;
            let route = plan_route(ship.position, staging, ship.radius, &terrain);
            if route
                .last()
                .is_none_or(|end| end.distance(staging) > ship.radius * 0.3)
            {
                continue;
            }
            let travel = route_distance(ship.position, &route);
            if let [.., previous, last] = route.as_slice() {
                transit = *last - *previous;
            }
            let detour_distance = travel - ship.position.distance(staging);
            cost += (detour_distance - ship.model_radius * 1.8).max(0.0);
        }
        if !on_line
            && ship.position.distance_squared(staging) < (ship.model_radius * 3.0).powi(2)
            && !hull_can_line_up_at_stage(
                ShipMotion {
                    velocity: object.velocity,
                    ..ship
                },
                &hulls,
                staging,
                transit,
                heading,
                &terrain,
            )
        {
            continue;
        }
        let point = if on_line { face } else { staging };
        let offset = point - object.position;
        let approach_speed = (!on_line).then(|| {
            (10.0 + ship.position.distance(staging) * 0.48).min(if item.collect {
                33.0
            } else {
                45.0
            })
        });
        let movement = Movement {
            position: point,
            velocity: object.velocity + Vector::new(-offset.y, offset.x) * object.spin,
            ignore_id: if aligned { object.id } else { 0 },
            target_id: if aligned { item.ignore_id } else { object.id },
            drilling: aligned,
            staged_cut: !on_line,
            direct_stage,
            approach_speed,
            arrival_heading: (!on_line).then_some(heading),
            waiting: on_line && !aligned,
            ..Movement::default()
        };
        if best
            .as_ref()
            .is_none_or(|(previous, _, _)| cost < *previous)
        {
            best = Some((cost, movement, plan));
        }
    }
    best.map(|(_, movement, plan)| (movement, plan))
}

fn pickup_walls<'a>(
    rocks: impl Iterator<Item = &'a Asteroid>,
    item: &Movement,
    width: f64,
) -> Option<(&'a Asteroid, &'a Asteroid)> {
    let lead = 0.7;
    let future_item = item.position.add_scaled(item.velocity, lead);
    let mut faces = Vec::new();
    for rock in rocks.filter(|rock| {
        !rock.object.dead
            && item.position.distance_squared(rock.object.position)
                < (rock.object.radius + width).powi(2)
    }) {
        let object = &rock.object;
        let local = rotate_point(item.position - object.position, -object.rotation);
        let future_rotation = object.rotation + object.spin * lead;
        let future_local = rotate_point(
            future_item - object.position.add_scaled(object.velocity, lead),
            -future_rotation,
        );
        for (a, b) in edges(rock) {
            let offset = closest_point_on_segment(local, a, b) - local;
            if offset.length_squared() >= width * width {
                continue;
            }
            let future_offset = closest_point_on_segment(future_local, a, b) - future_local;
            faces.push((
                rock,
                rotate_point(offset, object.rotation),
                rotate_point(future_offset, future_rotation),
            ));
        }
    }
    let pinches = |a: Vector, b: Vector| {
        let (a_distance, b_distance) = (a.length(), b.length());
        a_distance + b_distance < width && a.dot(b) < -0.65 * a_distance * b_distance
    };
    let mut best = None;
    let mut gap = width;
    for (index, &(left, a, future_a)) in faces.iter().enumerate() {
        for &(right, b, future_b) in &faces[..index] {
            let span = a.length() + b.length();
            // A loose item already moving out of the gap can be collected.
            if span < gap && pinches(a, b) && pinches(future_a, future_b) {
                best = Some((left, right));
                gap = span;
            }
        }
    }
    best
}

pub(super) fn pickup_route_cost(
    ship: ShipMotion,
    item: &Movement,
    environment: &impl MinerEnvironment,
) -> f64 {
    let distance = ship.position.distance(item.position);
    if distance > ship.model_radius * 6.0 {
        return distance;
    }
    let width = ship.model_radius * 1.65;
    let pinched = pickup_walls(environment.asteroids(), item, width).is_some();
    let obscured = !environment.clear_view(ship.position, item.position, item.ignore_id);
    // Prefer taking a loose piece first when another pickup needs a cut.
    distance
        + if pinched || obscured {
            ship.model_radius * 3.0
        } else {
            0.0
        }
}

/// Prefer a short, checked cut through a loose triangle in the pickup lane.
pub(super) fn quick_pickup_cut(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    damage_rate: f64,
    environment: &impl MinerEnvironment,
) -> Option<(i64, Vector, Input)> {
    let reach = ship.model_radius;
    if damage_rate <= 0.0
        || ship.position.distance_squared(item.position) > (reach * 3.5).powi(2)
        || item.velocity.length_squared() > 24.0_f64.powi(2)
    {
        return None;
    }
    let mut chips: Vec<_> = environment
        .asteroids()
        .filter(|rock| split_triangle(rock, reach) && rock.object.health <= damage_rate * 1.4)
        .filter_map(|rock| {
            let face = first_cut(ship.position, ship.radius, item.position, rock)?;
            let offset = face - ship.position;
            let gap = offset.length();
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            (gap < reach * 2.1 && turn < 1.1).then_some((
                gap / 40.0 + turn + rock.object.health / damage_rate,
                rock.object.id,
                face,
            ))
        })
        .collect();
    chips.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    chips.into_iter().take(2).find_map(|(_, id, face)| {
        let input = environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
        Some((id, face, input))
    })
}

/// Compare a hatch pass with breaking a solid triangle left by a split.
pub(super) fn split_pickup_cut(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    nearby_pickups: &[Movement],
    damage_rate: f64,
    pickup_seconds: Option<f64>,
    environment: &impl MinerEnvironment,
) -> Option<(i64, Vector, Input)> {
    let reach = ship.model_radius;
    if damage_rate <= 0.0
        || pickup_seconds.is_some_and(|seconds| seconds < 1.15)
        || ship.position.distance_squared(item.position) > (reach * 4.0).powi(2)
        || (ship.velocity - item.velocity).length_squared() > 35.0_f64.powi(2)
    {
        return None;
    }
    let nearby: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            intact_split_triangle(rock, reach)
                && near_catch_terrain(item.position, reach * 1.25, rock)
                && near_catch_terrain(ship.position, reach * 2.4, rock)
        })
        .collect();
    if nearby.is_empty() {
        return None;
    }
    let craft = environment.ship(ship_id)?;
    let horn_reach = horn_position(craft)?.distance(ship.position);
    let blocked_lanes = std::cell::OnceCell::new();
    let mut candidates: Vec<_> = nearby
        .into_iter()
        .filter_map(|rock| {
            let body = &rock.object;
            let direct = first_cut(ship.position, ship.radius, item.position, rock);
            let shared = nearby_pickups.iter().any(|other| {
                other.ignore_id != item.ignore_id
                    && near_catch_terrain(other.position, reach * 0.65, rock)
            });
            if direct.is_none()
                && !blocked_lanes
                    .get_or_init(|| fragments_blocking_hatches(ship, item, craft, environment))
                    .contains(&body.id)
            {
                return None;
            }
            let face = direct.or_else(|| {
                let local = rotate_point(ship.position - body.position, -body.rotation);
                nearest_face(rock, local)
                    .map(|face| body.position + rotate_point(face, body.rotation))
            })?;
            let offset = face - ship.position;
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            let feed = (offset.length() - horn_reach).max(0.0) / 30.0;
            let cost = feed + turn / ship.maximum_turn_rate.max(0.1) + body.health / damage_rate;
            let budget =
                pickup_seconds.map_or(3.4, |seconds| seconds + if shared { 0.8 } else { 0.35 });
            (cost <= budget && turn < 1.4).then_some((cost, body.id, face))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates.into_iter().take(3).find_map(|(_, id, face)| {
        let input = environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
        Some((id, face, input))
    })
}

pub(super) fn pickup_transit_cut(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    environment: &impl MinerEnvironment,
    can_cut: impl Fn(&Asteroid) -> bool,
) -> Option<(i64, Vector, DrillApproach)> {
    let reach = ship.model_radius;
    let offset = item.position - ship.position;
    if offset.length_squared() <= (reach * 4.0).powi(2)
        || ship.velocity.length_squared() > 32.0_f64.powi(2)
    {
        return None;
    }
    let horn = horn_position(environment.ship(ship_id)?)?;
    let mut faces: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            let object = &rock.object;
            !object.dead
                && object.id != rock.source_id
                && object.decay == 0.0
                && object.radius <= reach * 2.15
                && rock.outline().points.len() <= 4
                && can_cut(rock)
        })
        .filter_map(|rock| {
            if !rock_blocks_approach(ship, item.position, rock) {
                return None;
            }
            let object = &rock.object;
            let local = rotate_point(horn - object.position, -object.rotation);
            let face = object.position + rotate_point(nearest_face(rock, local)?, object.rotation);
            let gap = ship.position.distance_squared(face);
            (gap <= (reach * 3.1).powi(2)).then_some((gap, rock.object.id, face))
        })
        .collect();
    faces.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    faces.into_iter().take(2).find_map(|(_, id, face)| {
        let drill = environment.verified_drill_approach(
            ship_id,
            ship,
            id,
            face,
            Some(item.ignore_id),
            None,
        )?;
        Some((id, face, drill))
    })
}

pub(super) fn rock_blocks_approach(ship: ShipMotion, target: Vector, rock: &Asteroid) -> bool {
    let object = &rock.object;
    let radius = ship.radius * 0.75;
    let offset = target - ship.position;
    let end = ship.position.add_scaled(
        offset.normalized(),
        offset.length().min(ship.model_radius * 4.2),
    );
    if object.dead
        || closest_point_on_segment(object.position, ship.position, end)
            .distance_squared(object.position)
            > (object.radius + radius).powi(2)
    {
        return false;
    }
    let local = |point| rotate_point(point - object.position, -object.rotation);
    let (from, to) = (local(ship.position), local(end));
    edges(rock).any(|(a, b)| segment_distance_squared(from, to, a, b) < radius.powi(2))
}

/// Open room for nearby pickups while the horn is already at a solid edge.
pub(super) fn pickup_triangle_within_horn_reach(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    source: i64,
    damage_rate: f64,
    pickup_seconds: Option<f64>,
    environment: &impl MinerEnvironment,
) -> Option<(i64, Vector, Input)> {
    let reach = ship.model_radius;
    if damage_rate <= 0.0
        || pickup_seconds.is_some_and(|seconds| seconds < 1.15)
        || ship.position.distance_squared(item.position) > (reach * 3.0).powi(2)
        || (ship.velocity - item.velocity).length_squared() > 30.0_f64.powi(2)
        || !item
            .next_positions
            .iter()
            .any(|point| ship.position.distance_squared(*point) < (reach * 3.8).powi(2))
    {
        return None;
    }
    let craft = environment.ship(ship_id)?;
    let horn = horn_position(craft)?;
    let budget = pickup_seconds.map_or(2.6, |seconds| seconds + 0.35);
    let mut cuts: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            rock.source_id == source
                && intact_split_triangle(rock, reach)
                && near_catch_terrain(item.position, reach * 2.35, rock)
        })
        .filter_map(|rock| {
            let (id, face) = rock_near_horn(craft, reach * 0.34, std::iter::once(rock))?;
            let offset = face - ship.position;
            let angle = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            let seconds = rock.object.health / damage_rate
                + horn.distance(face) / 30.0
                + angle / ship.maximum_turn_rate.max(0.1);
            (seconds <= budget && angle < 0.85).then_some((seconds, id, face))
        })
        .collect();
    cuts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    cuts.into_iter().take(2).find_map(|(_, id, face)| {
        let input = environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
        Some((id, face, input))
    })
}

pub(super) fn finish_pickup_split(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    triangles: [i64; 2],
    damage_rate: f64,
    pickup_seconds: Option<f64>,
    environment: &impl MinerEnvironment,
) -> Option<((i64, Vector, Input), bool)> {
    let reach = ship.model_radius;
    let item_distance = ship.position.distance_squared(item.position);
    let beyond_hatch_range = item_distance > (reach * 3.3).powi(2);
    if damage_rate <= 0.0
        || pickup_seconds.is_some_and(|seconds| seconds < 1.15)
        || beyond_hatch_range && (pickup_seconds.is_some() || item_distance > (reach * 5.0).powi(2))
    {
        return None;
    }
    let pieces = triangles.map(|id| environment.asteroid(id).filter(|r| !r.object.dead));
    let pair_intact = pieces.iter().all(Option::is_some);
    let craft = environment.ship(ship_id)?;
    let horn = horn_position(craft)?;
    let horn_reach = horn.distance(ship.position);
    let budget = pickup_seconds.map_or(3.3, |seconds| seconds + 0.75);
    let blocked_lanes = std::cell::OnceCell::new();
    let mut reachable = Vec::new();
    for rock in pieces.into_iter().flatten().filter(|rock| {
        near_catch_terrain(item.position, reach * 1.9, rock)
            && near_catch_terrain(ship.position, reach * 2.2, rock)
    }) {
        let body = &rock.object;
        if pair_intact
            && first_cut(ship.position, ship.radius, item.position, rock).is_none()
            && !blocked_lanes
                .get_or_init(|| fragments_blocking_hatches(ship, item, craft, environment))
                .contains(&body.id)
        {
            continue;
        }
        // Both triangles came from the wall we cut. Check the actual horn
        // and the bow-side face before opening the hatches between them.
        for from in [horn, ship.position] {
            let local = rotate_point(from - body.position, -body.rotation);
            let Some(face) = nearest_face(rock, local)
                .map(|face| body.position + rotate_point(face, body.rotation))
            else {
                continue;
            };
            if beyond_hatch_range && horn.distance_squared(face) > (reach * 0.48).powi(2) {
                continue;
            }
            let offset = face - ship.position;
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            let feed = (offset.length() - horn_reach).max(0.0) / 30.0;
            let cost = feed + turn / ship.maximum_turn_rate.max(0.1) + body.health / damage_rate;
            if cost <= budget && turn <= 1.2 {
                reachable.push((cost, body.id, face));
            }
        }
    }
    if pair_intact {
        reachable.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    reachable.into_iter().find_map(|(_, id, face)| {
        let input = environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
        Some(((id, face, input), pair_intact))
    })
}

/// Intersect the ship's approach corridor with actual rock edges. Prefer a detour
/// around a large obstacle unless it blocks the final approach to a pickup.
pub(super) fn blocking_face(
    position: Vector,
    radius: f64,
    movement: &Movement,
    rock: &Asteroid,
) -> Option<Vector> {
    if let Some(face) = blocking_edge(position, radius, movement, rock) {
        return Some(face);
    }
    // A foreground wall can stop the bow within drilling range while the
    // intended ore face is still too far away to switch the horn on.
    if movement.drilling && position.distance(movement.position) <= radius * 5.0 {
        return first_cut(position, radius, movement.position, rock)
            .filter(|face| position.distance(*face) <= radius * 2.0);
    }
    None
}

fn blocking_edge(
    position: Vector,
    radius: f64,
    movement: &Movement,
    rock: &Asteroid,
) -> Option<Vector> {
    let obj = &rock.object;
    let delta = movement.position - position;
    let clearance = radius * 0.75;
    let near_pickup =
        movement.collect && obj.position.distance(movement.position) < obj.radius + clearance;
    if !near_pickup
        && ((obj.position - position).dot(delta) < 0.0
            || position.distance(obj.position) > obj.radius + radius * 5.0)
    {
        return None;
    }
    let closest = closest_point_on_segment(obj.position, position, movement.position);
    if obj.position.distance(closest) > obj.radius + clearance {
        return None;
    }
    let local = |point| rotate_point(point - obj.position, -obj.rotation);
    let (from, to) = (local(position), local(movement.position));
    let course = (to - from).normalized();
    let inside = near_pickup && contains(rock, to);
    if movement.collect {
        if !near_pickup {
            return None;
        }
        let relative = rotate_point(movement.velocity - obj.velocity, -obj.rotation);
        let lead = (delta.length() / 50.0).clamp(0.75, 1.5);
        let arrival = rotate_point(to.add_scaled(relative, lead), -obj.spin * lead);
        let face = nearest_face(rock, to)?;
        let separation = to - face;
        if !inside && separation.length() > radius * 0.3 && separation.dot(course) <= 0.0 {
            return None;
        }
        // A released pickup needs room for the item itself to leave the
        // face. The side hatch can intercept it while the hull is still clear.
        if arrival.distance(to) > radius * 0.1 {
            let gap = nearest_face(rock, arrival)?.distance(arrival);
            if !contains(rock, arrival)
                && gap > radius * 0.25
                && (inside || gap > separation.length() + 1.0)
            {
                return None;
            }
        }
    }
    edges(rock)
        .filter_map(|(a, b)| {
            let gap = segment_distance_squared(from, to, a, b);
            let at_item = closest_point_on_segment(to, a, b) - to;
            // Side hatches need room for the bow to pass the item.
            let blocked_pickup = inside
                || near_pickup
                    && at_item.length() < clearance
                    && at_item.dot(course) <= radius * 0.5;
            if gap >= clearance.powi(2)
                || !blocked_pickup && (movement.collect || obj.radius > radius || gap > 1.0)
            {
                return None;
            }
            let face = closest_point_on_segment(from, a, b);
            Some(
                obj.position
                    + rotate_point(
                        face.add_scaled((face - from).normalized(), 4.0),
                        obj.rotation,
                    ),
            )
        })
        .min_by(|a, b| {
            position
                .distance_squared(*a)
                .total_cmp(&position.distance_squared(*b))
        })
}

fn first_cut(
    position: Vector,
    radius: f64,
    destination: Vector,
    rock: &Asteroid,
) -> Option<Vector> {
    let obj = &rock.object;
    let reach = radius * 0.6;
    if closest_point_on_segment(obj.position, position, destination).distance_squared(obj.position)
        > (obj.radius + reach).powi(2)
    {
        return None;
    }
    let local = |p| rotate_point(p - obj.position, -obj.rotation);
    let (from, to) = (local(position), local(destination));
    let delta = to - from;
    let course = delta.normalized();
    let length = delta.length();
    let in_course = |&face: &Vector| {
        let along = (face - from).dot(course);
        along > 0.0
            && along + reach <= length
            && closest_point_on_segment(face, from, to).distance_squared(face) <= reach.powi(2)
    };
    let closer = |a: &Vector, b: &Vector| {
        from.distance_squared(*a)
            .total_cmp(&from.distance_squared(*b))
    };
    let face = edges(rock)
        .map(|(a, b)| closest_point_on_segment(from, a, b))
        .filter(in_course)
        .min_by(closer)
        .or_else(|| {
            // A slanted edge can cross the flight line at its far end even
            // when its closest point to the ship is well off to one side.
            let end = from.add_scaled(course, (length - reach).max(0.0));
            let leg = end - from;
            edges(rock)
                .flat_map(|(a, b)| {
                    let crossing = segment_crossing(from, end, a, b, 1e-9)
                        .map(|fraction| from.add_scaled(leg, fraction));
                    [a, b, closest_point_on_segment(end, a, b)]
                        .into_iter()
                        .chain(crossing)
                })
                .filter(in_course)
                .min_by(closer)
        })?;
    Some(
        obj.position
            + rotate_point(
                face.add_scaled((face - from).normalized(), 4.0),
                obj.rotation,
            ),
    )
}

fn wall_before_pickup(ship: ShipMotion, item: &Movement, rock: &Asteroid) -> Option<Vector> {
    let radius = ship.model_radius;
    let object = &rock.object;
    if object.radius <= radius * 1.85 {
        return None;
    }
    let local = |point| rotate_point(point - object.position, -object.rotation);
    let from = local(ship.position);
    let to = local(item.position);
    let ray = to - from;
    let length = ray.length();
    if length > radius * 5.5 || contains(rock, from) || contains(rock, to) {
        return None;
    }
    let mut crossings: Vec<_> = edges(rock)
        .filter_map(|(a, b)| {
            segment_crossing(from, to, a, b, 1e-8).filter(|fraction| (0.0..1.0).contains(fraction))
        })
        .collect();
    crossings.sort_unstable_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let [entry, exit] = crossings.as_slice() else {
        return None;
    };
    let depth = (exit - entry) * length;
    // Drill through the near wall only if the other side opens beside the
    // item. A cut on a different wall can leave the same pocket blocked.
    if !(radius * 2.35..=radius * 2.85).contains(&((1.0 - entry) * length))
        || entry * length > radius * 2.4
        || depth > radius * 2.0
        || (1.0 - exit) * length > radius * 0.9
    {
        return None;
    }
    Some(
        ship.position
            .add_scaled(item.position - ship.position, *entry),
    )
}

fn pickup_lip_face(ship: ShipMotion, item: &Movement, rock: &Asteroid) -> Option<(f64, Vector)> {
    let reach = ship.model_radius;
    if rock.object.radius <= reach * 1.85
        || !near_catch_terrain(item.position, reach * 0.8, rock)
        || !near_catch_terrain(ship.position, reach * 3.1, rock)
    {
        return None;
    }
    let face = first_cut(ship.position, ship.radius, item.position, rock)?;
    let offset = face - ship.position;
    let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
    (face.distance_squared(item.position) < (reach * 1.9).powi(2) && turn < 1.25)
        .then_some((offset.length() + turn * reach, face))
}

pub(super) fn cut_hatch_lane_fragment(
    ship_id: i64,
    ship: ShipMotion,
    item: &Movement,
    entry: &Movement,
    damage_rate: f64,
    source: i64,
    environment: &impl MinerEnvironment,
) -> Option<PickupCut> {
    let reach = ship.model_radius;
    if ship.position.distance_squared(item.position) > (reach * 4.6).powi(2)
        || (ship.velocity - item.velocity).length_squared() > 43.0_f64.powi(2)
        || damage_rate <= 0.0
        || !item
            .next_positions
            .iter()
            .any(|&point| point.distance_squared(item.position) < (reach * 2.9).powi(2))
        || entry.approach_speed.is_none_or(|speed| speed < 25.0)
    {
        return None;
    }
    let craft = environment.ship(ship_id)?;
    let horn = horn_position(craft)?;
    let mut faces: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            let body = &rock.object;
            rock.source_id == source
                && body.id != source
                && !body.dead
                && body.decay == 0.0
                && near_catch_terrain(item.position, reach * 1.45, rock)
                && near_catch_terrain(ship.position, reach * 2.45, rock)
                && rock
                    .segments()
                    .is_some_and(|parts| (2..=5).contains(&parts.len()))
        })
        .filter_map(|rock| {
            let (id, face) = rock_near_horn(craft, reach, std::iter::once(rock))?;
            let blocks_hatch_lane = [entry.position, item.position]
                .into_iter()
                .any(|point| first_cut(ship.position, ship.radius, point, rock).is_some());
            (blocks_hatch_lane && face.distance_squared(item.position) < (reach * 1.65).powi(2))
                .then_some((horn.distance_squared(face), id, face))
        })
        .collect();
    faces.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    faces.into_iter().take(2).find_map(|(_, id, face)| {
        // One section can open the approach. Check what the installed horn
        // will touch and how long that section will take to cut.
        let drill = environment.verified_drill_approach(
            ship_id,
            ship,
            id,
            face,
            Some(item.ignore_id),
            None,
        )?;
        let section = environment.asteroid(id)?.segments()?.get(drill.segment?)?;
        (section.health / damage_rate <= 1.1).then(|| PickupCut {
            movement: Movement {
                position: face,
                ignore_id: id,
                drilling: true,
                controls: Some(drill.input()),
                ..Movement::default()
            },
            approach: Some(drill),
        })
    })
}

fn paired_triangle_faces(
    ship: ShipMotion,
    stage: Vector,
    approach_speed: f64,
    damage_rate: f64,
    detour_seconds: f64,
    [a, b]: [&Asteroid; 2],
) -> Option<[(i64, Vector); 2]> {
    if a.source_id != b.source_id
        || ![a, b]
            .into_iter()
            .all(|rock| intact_split_triangle(rock, ship.model_radius))
    {
        return None;
    }
    let first = first_cut(ship.position, ship.radius, stage, a)?;
    let second = first_cut(ship.position, ship.radius, stage, b)?;
    let mut faces = [(a.object.id, first), (b.object.id, second)];
    faces.sort_by(|(_, a), (_, b)| {
        ship.position
            .distance_squared(*a)
            .total_cmp(&ship.position.distance_squared(*b))
    });
    let feed = (ship.position.distance(faces[0].1) - ship.model_radius).max(0.0) / approach_speed;
    let cut_time = (a.object.health + b.object.health) / damage_rate + feed + 0.7;
    (cut_time < detour_seconds + 1.0).then_some(faces)
}

/// Cut beside the pickup when it lies between the drill and the rock.
fn clearance_drill_face(ship: ShipMotion, rock: &Asteroid, pickup: Vector, face: Vector) -> Vector {
    let from = ship.position;
    let course = (face - from).normalized();
    let margin = ship.radius * 0.75;
    let clearance = |point| closest_point_on_segment(pickup, from, point).distance(pickup);
    if (pickup - face).dot(course) > 0.0 || clearance(face) >= margin {
        return face;
    }
    let side = Vector::new(-course.y, course.x) * (margin * 1.5);
    let score = |point: Vector| point.distance(face) + (margin - clearance(point)).max(0.0) * 6.0;
    let mut best = face;
    for point in [face + side, face - side] {
        let local = rotate_point(point - rock.object.position, -rock.object.rotation);
        if let Some(edge) = nearest_face(rock, local) {
            let point = rock.object.position + rotate_point(edge, rock.object.rotation);
            if score(point) < score(best) {
                best = point;
            }
        }
    }
    best
}

pub(super) fn cut_approach(
    ship: ShipMotion,
    movement: &Movement,
    rock: &Asteroid,
    face: Vector,
    environment: &impl MinerEnvironment,
) -> Movement {
    let aim = rotate_point(face - rock.object.position, -rock.object.rotation);
    let face = rock.object.position + drill_face(rock, ship.position, aim);
    let face = if movement.collect {
        clearance_drill_face(ship, rock, movement.position, face)
    } else {
        face
    };
    // Fragments can overlap. Cut the nearer surface if it blocks the drill.
    let (rock, face) = if ship.position.distance(face) < ship.radius * 5.0 {
        environment
            .asteroids()
            .filter(|r| !r.object.dead)
            .filter_map(|r| first_cut(ship.position, ship.radius, face, r).map(|point| (r, point)))
            .min_by(|a, b| {
                ship.position
                    .distance_squared(a.1)
                    .total_cmp(&ship.position.distance_squared(b.1))
            })
            .unwrap_or((rock, face))
    } else {
        (rock, face)
    };
    let object = &rock.object;
    let offset = face - object.position;
    Movement {
        position: face,
        target_id: if movement.collect {
            movement.ignore_id
        } else {
            0
        },
        velocity: object.velocity + Vector::new(-offset.y, offset.x) * object.spin,
        ignore_id: object.id,
        drilling: true,
        ..Movement::default()
    }
}

/// Aim into an exposed face. Aiming straight at buried ore can pin a wing
/// against a concave fragment while the drill points through empty space.
pub(super) fn drill_face(rock: &Asteroid, position: Vector, ore: Vector) -> Vector {
    let object = &rock.object;
    let local = rotate_point(position - object.position, -object.rotation);
    let mut best = f64::INFINITY;
    let mut aim = ore;
    for (a, b) in edges(rock) {
        let face = closest_point_on_segment(local * 0.85 + ore * 0.15, a, b);
        let score = local.distance(face) + face.distance(ore) * 0.8;
        if score < best {
            best = score;
            aim = face.add_scaled((face - local).normalized(), 4.0);
        }
    }
    rotate_point(aim, object.rotation)
}

pub(super) fn seam_depth(rock: &Asteroid, ore: Vector) -> f64 {
    nearest_face(rock, ore).map_or(0.0, |face| ore.distance(face))
}

/// Find a nearby split triangle whose removal could reopen a shallow cut.
pub(super) fn split_shortcuts_to_seam<'a>(
    ship: ShipMotion,
    rock: &Asteroid,
    direct_face: Vector,
    stage: Vector,
    ore: Vector,
    fragments: impl Iterator<Item = &'a Asteroid>,
) -> Vec<(i64, Vector)> {
    let radius = ship.model_radius;
    let gap = ship.position.distance(direct_face);
    let distance_to_stage = ship.position.distance(stage);
    // A split triangle by a deeper face can still be worth cutting when
    // the planned setup is much farther away. Check the horn before committing.
    let depth_limit = if distance_to_stage > gap + radius * 3.0 {
        2.85
    } else {
        1.25
    };
    if gap > radius * 3.6
        || distance_to_stage < gap + radius * 1.65
        || direct_face.distance(ore) > radius * depth_limit
        || ship.velocity.length_squared() > 30.0_f64.powi(2)
    {
        return Vec::new();
    }
    let mut candidates: Vec<_> = fragments
        .filter(|fragment| {
            fragment.source_id == rock.source_id
                && intact_split_triangle(fragment, radius)
                && rock_blocks_approach(ship, direct_face, fragment)
        })
        .filter_map(|fragment| {
            let object = &fragment.object;
            let local = rotate_point(ship.position - object.position, -object.rotation);
            let face =
                object.position + rotate_point(nearest_face(fragment, local)?, object.rotation);
            let offset = face - ship.position;
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            let cost = offset.length() + turn * radius + object.health * 0.7;
            (offset.length_squared() <= (radius * 2.6).powi(2)).then_some((cost, object.id, face))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates
        .into_iter()
        .take(2)
        .map(|(_, id, face)| (id, face))
        .collect()
}

pub(super) fn seam_blockers<'a>(
    ship: ShipMotion,
    rock: &Asteroid,
    ore: Vector,
    approach: Option<(Vector, Vector)>,
    fragments: impl Iterator<Item = &'a Asteroid>,
) -> Vec<(i64, Vector)> {
    let Some(face) = nearest_face(rock, ore) else {
        return Vec::new();
    };
    let object = &rock.object;
    let outward = rotate_point((face - ore).normalized(), object.rotation);
    let face = object.position + rotate_point(face, object.rotation);
    let seam = object.position + rotate_point(ore, object.rotation);
    let staging = face.add_scaled(outward, ship.model_radius * 3.6);
    // Follow a planned cutting lane. A chord from the ship to ore on the
    // other side of a concave body can cross fragments the route bypasses.
    let fallback = [
        (staging, face),
        (ship.position, face),
        (ship.position, seam),
    ];
    let legs = approach
        .as_ref()
        .map_or(fallback.as_slice(), std::slice::from_ref);
    let width = ship.model_radius * 0.93;
    let mut candidates: Vec<_> = fragments
        .filter(|fragment| {
            let body = &fragment.object;
            body.id != object.id
                && cuttable_fragment(fragment, ship.model_radius)
                && body.position.distance_squared(ship.position)
                    < (body.radius + ship.model_radius * 4.6).powi(2)
        })
        .filter_map(|fragment| {
            let body = &fragment.object;
            let local = |point| rotate_point(point - body.position, -body.rotation);
            let obstructs = legs.iter().any(|&(from, to)| {
                let (start, end) = (local(from), local(to));
                closest_point_on_segment(Vector::ZERO, start, end).length_squared()
                    < (body.radius + width).powi(2)
                    && edges(fragment)
                        .any(|(a, b)| segment_distance_squared(start, end, a, b) < width.powi(2))
            });
            if !obstructs {
                return None;
            }
            let cut_face = nearest_face(fragment, local(ship.position))?;
            let point = body.position + rotate_point(cut_face, body.rotation);
            let distance = ship.position.distance(point);
            (distance < ship.model_radius * 4.6).then_some((
                distance + body.health * 0.35,
                body.id,
                point,
            ))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates
        .into_iter()
        .take(3)
        .map(|(_, id, face)| (id, face))
        .collect()
}

pub(super) fn stage_seam_blocker(
    ship: ShipMotion,
    craft: &Ship,
    fragment: &Asteroid,
    face: Vector,
    environment: &impl MinerEnvironment,
) -> Option<Movement> {
    let target = Movement {
        position: face,
        ..Movement::default()
    };
    let (mut movement, _) =
        reachable_cut(ship, &target, craft, fragment, environment, None, false)?;
    movement.approach_speed = movement.approach_speed.map(|speed| speed.min(32.0));
    Some(movement)
}

pub(super) fn stage_fragment_cut(
    ship: ShipMotion,
    craft: &Ship,
    rock: &Asteroid,
    environment: &impl MinerEnvironment,
    previous: Option<CutPlan>,
    rejected: Option<CutPlan>,
) -> Option<(Movement, CutPlan)> {
    let body = &rock.object;
    let local_ship = rotate_point(ship.position - body.position, -body.rotation);
    let local_face = nearest_face(rock, local_ship)?;
    let target = Movement {
        position: body.position + rotate_point(local_face, body.rotation),
        ..Default::default()
    };
    route_to_cut(
        ship,
        &target,
        craft,
        rock,
        environment,
        (previous, rejected),
        false,
    )
}

pub(super) fn nearby_seam_faces(
    ship: ShipMotion,
    craft: &Ship,
    rock: &Asteroid,
    ore: Vector,
    staged_face: Vector,
    stage: Option<Vector>,
    environment: &impl MinerEnvironment,
) -> Vec<Vector> {
    let Some(tip) = horn_position(craft) else {
        return Vec::new();
    };
    let damage_rate = craft
        .craft
        .mounts
        .iter()
        .filter_map(|mount| mount.module.as_ref())
        .find(|module| module.spec.behavior == "hornDrill")
        .map_or(1.0, |module| {
            module.spec.damage * module.spec.damage_steps_per_second
        });
    let object = &rock.object;
    let tip = rotate_point(tip - object.position, -object.rotation);
    let edges = rock
        .segments()
        .and_then(|segments| ore_entrances(segments, ore, damage_rate))
        .unwrap_or_else(|| edges(rock).map(|(a, b)| (a, b, 0.0)).collect());
    let work = edges
        .iter()
        .map(|&(_, _, cost)| cost)
        .fold(f64::INFINITY, f64::min);
    let approach_cost = stage.map_or(0.0, |stage| {
        let distance = ship.position.distance(stage);
        let terrain = terrain_near(
            environment,
            (ship.position + stage) * 0.5,
            distance * 0.5 + ship.radius * 2.0,
        );
        if clear_segment(ship.position, stage, ship.radius, &terrain, true) {
            return distance;
        }
        let route = plan_route(ship.position, stage, ship.radius, &terrain);
        if route
            .last()
            .is_some_and(|end| end.distance(stage) < ship.radius * 0.3)
        {
            route_distance(ship.position, &route)
        } else {
            distance + ship.model_radius * 3.5
        }
    });
    // A usable face can justify one or two extra segments when the shallow
    // entrance would require flying around the rock and its loose fragments.
    let allowance = ship.model_radius * 2.6 + approach_cost.min(ship.model_radius * 6.3);
    let mut candidates: Vec<_> = edges
        .into_iter()
        .filter(|&(_, _, cost)| cost < work + allowance)
        .filter_map(|(a, b, cost)| {
            let point = (closest_point_on_segment(tip, a, b) * 0.85) + (a + b) * 0.075;
            let face = object.position + rotate_point(point, object.rotation);
            let offset = face - ship.position;
            let turn = heading_error(offset.y.atan2(offset.x) - ship.rotation).abs();
            (offset.length_squared() < (ship.model_radius * 3.15).powi(2)
                && face.distance_squared(staged_face) > 7.0_f64.powi(2)
                && turn < 1.1)
                .then_some((
                    tip.distance(point) + turn * ship.model_radius + (cost - work) * 0.55,
                    face,
                ))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    candidates
        .into_iter()
        .take(3)
        .map(|(_, face)| face)
        .collect()
}

/// A shallow entry can be quicker than drilling across the whole asteroid.
pub(super) fn shallow_ore_approach(
    ship: ShipMotion,
    craft: &Ship,
    rock: &Asteroid,
    ore: Vector,
    direct: &Movement,
    environment: &impl MinerEnvironment,
    previous: Option<CutPlan>,
) -> Option<(Movement, CutPlan)> {
    let object = &rock.object;
    let seam = object.position + rotate_point(ore, object.rotation);
    let depth = seam.distance(direct.position);
    let face = nearest_face(rock, ore)?;
    if !rock.exposed_contents()
        && depth < ore.distance(face) + ship.model_radius * 0.3
        && ship.position.distance(direct.position) < ship.model_radius * 2.0
    {
        return None;
    }
    let target = Movement {
        position: seam,
        ..Movement::default()
    };
    reachable_cut(ship, &target, craft, rock, environment, previous, false)
}

/// Score a visible working face by the space available for the hull and
/// hatches. Ore and its value are still unknown until the search light sees it.
pub(super) fn survey_face_penalty(
    ship: ShipMotion,
    rock: &Asteroid,
    environment: &impl MinerEnvironment,
) -> f64 {
    let object = &rock.object;
    let from = ship.position - object.position;
    let outward = from.normalized();
    let local = rotate_point(outward * object.radius * 1.5, -object.rotation);
    let Some(face) = nearest_face(rock, local) else {
        return 0.0;
    };
    let face = object.position + rotate_point(face, object.rotation);
    let staging = face.add_scaled(outward, ship.radius * 1.6);
    let cross = Vector::new(-outward.y, outward.x);
    let width = ship.radius * 1.35;
    let reach = ship.radius * 3.0;
    let mut north = reach;
    let mut south = reach;
    for other in environment.asteroids().filter(|other| {
        !other.object.dead
            && other.object.id != object.id
            && other.object.position.distance_squared(staging)
                < (other.object.radius + reach * 1.8).powi(2)
    }) {
        let object = &other.object;
        let gap = |point| {
            let local = rotate_point(point - object.position, -object.rotation);
            if contains(other, local) {
                0.0
            } else {
                nearest_face(other, local).map_or(reach, |face| local.distance(face))
            }
        };
        north = north.min(gap(staging.add_scaled(cross, width)));
        south = south.min(gap(staging.add_scaled(cross, -width)));
    }
    (reach - north.max(south)) * 1.1 + (width - north.min(south)).max(0.0) * 0.6
}

/// Leave a cutting pocket on a short open leg before taking the route home.
pub(super) fn return_flank(
    ship: ShipMotion,
    home: Vector,
    previous: Option<Vector>,
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    if ship.position.distance(home) < ship.radius * 12.0 || ship.velocity.length() > 40.0 {
        return None;
    }
    let shorter = reachable_flank(ship, home, previous, ship.radius * 2.7, environment);
    // Exit the pocket only as far as needed to open a flight path home.
    if shorter.is_some_and(|position| {
        !departure_blocked(ShipMotion { position, ..ship }, home, environment)
    }) {
        return shorter;
    }
    reachable_flank(ship, home, previous, ship.radius * 5.1, environment).or(shorter)
}

pub(super) fn departure_blocked(
    ship: ShipMotion,
    destination: Vector,
    environment: &impl MinerEnvironment,
) -> bool {
    let direction = (destination - ship.position).normalized();
    let reach = ship.radius * 7.0;
    let end = ship.position.add_scaled(direction, reach);
    let terrain = terrain_near(environment, ship.position, reach + ship.radius);
    !clear_segment(ship.position, end, ship.radius * 0.9, &terrain, true)
}

pub(super) fn return_bypass(
    ship: ShipMotion,
    home: Vector,
    pirate: &GameObject,
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    let homeward = (home - ship.position).normalized();
    let delta = pirate.position - ship.position;
    if pirate.dead
        || !(ship.model_radius * 2.5..ship.model_radius * 11.0).contains(&delta.length())
        || delta.dot(homeward) < ship.radius * 2.0
        || delta.cross(homeward).abs() > ship.radius + pirate.radius
        || pirate.velocity.dot(delta.normalized()) >= -20.0
    {
        return None;
    }
    let terrain = terrain_near(environment, ship.position, ship.model_radius * 20.0);
    let crossing = pirate.position.add_scaled(pirate.velocity, 0.65);
    let separation = ship.radius + pirate.radius + ship.model_radius;
    [-1.6, -1.3, -1.0, -0.7, 0.7, 1.0, 1.3, 1.6]
        .into_iter()
        .flat_map(|turn| {
            let direction = rotate_point(homeward, turn);
            [11.5, 8.0].map(move |reach| {
                (
                    direction,
                    ship.position
                        .add_scaled(direction, ship.model_radius * reach),
                )
            })
        })
        .filter(|&(_, point)| {
            closest_point_on_segment(crossing, ship.position, point).distance_squared(crossing)
                > separation.powi(2)
                && clear_segment(ship.position, point, ship.radius + 5.0, &terrain, true)
        })
        .map(|(direction, point)| {
            let rejoin = point.add_scaled((home - point).normalized(), ship.model_radius * 7.5);
            let blocked = !clear_segment(point, rejoin, ship.radius + 5.0, &terrain, false);
            let turn = heading_error(direction.y.atan2(direction.x) - ship.rotation).abs();
            let distance =
                ship.position.distance(point) + point.distance(home) - ship.position.distance(home);
            (
                distance + turn * ship.model_radius + f64::from(blocked) * ship.model_radius * 8.0,
                point,
            )
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, point)| point)
}

pub(super) fn return_bypass_rejoin(
    ship: ShipMotion,
    home: Vector,
    pirate: &GameObject,
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    let radius = ship.model_radius;
    if pirate.dead || ship.position.distance_squared(pirate.position) > (radius * 11.0).powi(2) {
        return None;
    }
    let terrain = terrain_near(environment, ship.position, radius * 21.0);
    let crossing = pirate.position.add_scaled(pirate.velocity, 0.65);
    bypass_rejoin(ship, home, crossing, pirate.radius, &terrain)
}

fn bypass_rejoin(
    ship: ShipMotion,
    home: Vector,
    crossing: Vector,
    pirate_radius: f64,
    terrain: &[Obstacle],
) -> Option<Vector> {
    let radius = ship.model_radius;
    if ship.velocity.length_squared() > (ship.maximum_speed * 0.42).powi(2) {
        return None;
    }
    let homeward = (home - ship.position).normalized();
    let side = homeward.cross(ship.position - crossing).signum();
    let separation = ship.radius + pirate_radius + radius;
    let margin = ship.radius + 5.0;
    [0.35, 0.6, 0.85, 1.1, 1.35]
        .into_iter()
        .flat_map(|angle| {
            let bearing = rotate_point(homeward, angle * side);
            let turn = heading_error(bearing.y.atan2(bearing.x) - ship.rotation).abs();
            let coast = ship.position.add_scaled(
                ship.velocity,
                (turn / ship.maximum_turn_rate.max(0.1)).min(0.8),
            );
            [6.0, 8.0, 10.0]
                .map(move |reach| (coast, coast.add_scaled(bearing, reach * radius), turn))
        })
        .filter(|&(coast, point, _)| {
            let rejoin = point.add_scaled((home - point).normalized(), radius * 7.5);
            closest_point_on_segment(crossing, coast, point).distance_squared(crossing)
                > separation.powi(2)
                && clear_segment(ship.position, coast, margin, terrain, true)
                && clear_segment(coast, point, margin, terrain, true)
                && clear_segment(point, rejoin, margin, terrain, false)
        })
        .min_by(|&(_, a, turn_a), &(_, b, turn_b)| {
            let cost = |point: Vector, turn| {
                ship.position.distance(point) + point.distance(home) + turn * radius
            };
            cost(a, turn_a).total_cmp(&cost(b, turn_b))
        })
        .map(|(_, point, _)| point)
}

pub(super) fn fragment_across_exit(
    ship: ShipMotion,
    exit: Vector,
    environment: &impl MinerEnvironment,
) -> Option<(i64, Vector)> {
    let ray = (exit - ship.position).normalized();
    let end = ship.position.add_scaled(ray, ship.model_radius * 4.2);
    environment
        .asteroids()
        .filter(|rock| {
            !rock.object.dead
                && rock.exposed_contents()
                && rock.object.radius < ship.model_radius * 1.2
        })
        .filter_map(|rock| {
            let face = first_cut(ship.position, ship.radius, end, rock)?;
            let gap = ship.position.distance_squared(face);
            (gap < (ship.model_radius * 2.6).powi(2)).then_some((gap, rock.object.id, face))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, id, face)| (id, face))
}

pub(super) fn escape_fragments(
    ship: ShipMotion,
    destination: Vector,
    clearing_drill_detour: bool,
    environment: &impl MinerEnvironment,
) -> Vec<(i64, Vector)> {
    let direction = (destination - ship.position).normalized();
    let mut cuts: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            let object = &rock.object;
            !object.dead
                && rock.exposed_contents()
                && (object.radius <= ship.model_radius * 1.2
                    || clearing_drill_detour && split_triangle(rock, ship.model_radius))
                && ship.position.distance_squared(object.position)
                    < (object.radius + ship.model_radius * 2.8).powi(2)
        })
        .filter_map(|rock| {
            let object = &rock.object;
            let local = rotate_point(ship.position - object.position, -object.rotation);
            let face = object.position + rotate_point(nearest_face(rock, local)?, object.rotation);
            let delta = face - ship.position;
            let bearing = delta.normalized();
            let turn = heading_error(delta.y.atan2(delta.x) - ship.rotation).abs();
            let score = delta.length() + turn * 12.0 + object.health * 0.45
                - bearing.dot(direction) * ship.model_radius;
            Some((score, object.id, face))
        })
        .collect();
    cuts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    cuts.into_iter()
        .take(4)
        .map(|(_, id, face)| (id, face))
        .collect()
}

fn horn_position(ship: &Ship) -> Option<Vector> {
    let mut horn = None;
    ship.craft.with_hitboxes(|hitboxes| {
        horn = hitboxes.iter().find_map(|shape| {
            matches!(shape.user_data.part, ColliderPart::DrillTip { .. })
                .then_some(shape.pose.position)
        });
    });
    horn
}

pub(super) fn rock_near_horn<'a>(
    ship: &Ship,
    margin: f64,
    rocks: impl Iterator<Item = &'a Asteroid>,
) -> Option<(i64, Vector)> {
    let tip = horn_position(ship)?;
    rocks
        .filter(|rock| {
            let object = &rock.object;
            !object.dead && tip.distance_squared(object.position) < (object.radius + margin).powi(2)
        })
        .filter_map(|rock| {
            let object = &rock.object;
            let local = rotate_point(tip - object.position, -object.rotation);
            let face = nearest_face(rock, local)?;
            let gap = local.distance_squared(face);
            (gap < margin.powi(2)).then_some((
                gap,
                object.id,
                object.position + rotate_point(face, object.rotation),
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, id, face)| (id, face))
}

pub(super) fn reachable_flank(
    ship: ShipMotion,
    target: Vector,
    previous: Option<Vector>,
    reach: f64,
    environment: &impl MinerEnvironment,
) -> Option<Vector> {
    let rocks: Vec<_> = environment
        .asteroids()
        .filter(|rock| {
            let object = &rock.object;
            !object.dead && object.position.distance(ship.position) <= object.radius + reach
        })
        .map(|rock| {
            let object = &rock.object;
            Obstacle {
                velocity: object.velocity,
                spin: object.spin,
                inverse_rotation: Some(RotValue::new(-object.rotation)),
                polygon: ObstacleGeometry::new(&rock.outline().points, 2.0).map(Into::into),
                ..Obstacle::circle(object.position, object.radius)
            }
        })
        .collect();
    let radius = ship.radius * 0.9;
    let mut chosen = None;
    let mut best = f64::INFINITY;
    for index in 0..16 {
        let bearing = f64::from(index) * std::f64::consts::TAU / 16.0;
        let turn = heading_error(bearing - ship.rotation).abs();
        let coast = ship.position.add_scaled(
            ship.velocity,
            (turn / ship.maximum_turn_rate.max(0.1)).min(1.5),
        );
        let direction = Vector::new(bearing.cos(), bearing.sin());
        let end = coast.add_scaled(direction, reach);
        if previous.is_some_and(|before| before.dot(direction) > 0.9)
            || environment.pirate_near(coast.add_scaled(direction, reach * 0.55), ship.radius * 2.4)
        {
            continue;
        }
        if !clear_segment(ship.position, coast, radius, &rocks, true)
            || !clear_segment(coast, end, radius, &rocks, true)
        {
            continue;
        }
        let exit_angle = (end - target).normalized().dot(direction);
        let onward = end.add_scaled((target - end).normalized(), reach * 0.75);
        let more_room = clear_segment(end, onward, radius, &rocks, false);
        let cost = turn * 30.0
            + end.distance(target)
            + exit_angle * 20.0
            + if more_room { 0.0 } else { reach };
        if cost < best {
            chosen = Some(end);
            best = cost;
        }
    }
    chosen
}

/// Keep the same pickup when a wing is pinned. Move aside for a new hatch or
/// drill approach once neither the relative pose nor the cut has progressed.
#[derive(Default)]
pub(super) struct PickupApproach {
    id: i64,
    offset: Vector,
    checked: f64,
    pub rock: Option<i64>,
    progress: Option<(i64, u64, f64)>,
    detour: Option<(Vector, Vector, f64)>,
    cut: Option<CutPlan>,
    cut_attempt: TargetAttempt,
    cut_backoff: HashMap<i64, f64>,
    hatch_entry: Option<HatchEntry>,
    failed_hatch: Option<(HatchEntry, f64)>,
    hatch_route_retry: f64,
    hatch_route: Option<(i64, Vector, f64)>,
    fragment_in_reach: Option<(i64, i64)>,
    passage: Option<(i64, f64, Vec<i64>)>,
    recovery: PickupRecovery,
    closest: f64,
    approached: f64,
    last_flank: Vector,
}

#[derive(Clone, Copy)]
struct HatchEntry {
    item: i64,
    mouth: usize,
    angle: f64,
    lane: Vector,
    stage: Vector,
    gap: f64,
    turn: f64,
    started: f64,
}

#[derive(Default)]
struct PickupRecovery {
    item: i64,
    closest: f64,
    progress_at: f64,
    route_leg: Option<PickupRouteLeg>,
    flank: Vector,
    exit: Option<(Vector, f64)>,
    cutting: Option<(i64, f64)>,
    attempts: u8,
}

#[derive(Clone, Copy)]
struct PickupRouteLeg {
    point: Vector,
    gap: f64,
    started_at: f64,
}

pub(super) struct PickupCut {
    pub(super) movement: Movement,
    pub(super) approach: Option<DrillApproach>,
}

impl PickupApproach {
    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn hatch_opening_cut(&self) -> Option<(i64, i64, Vector)> {
        self.cut
            .filter(|cut| cut.opens_hatch)
            .map(|cut| (cut.item, cut.rock, cut.face))
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn recorded_hatch_route(&self) -> serde_json::Value {
        serde_json::json!({
            "entry": self.hatch_entry.map(|entry| serde_json::json!({
                "item": entry.item,
                "mouth": entry.mouth,
                "angle": entry.angle,
                "contact": entry.lane,
                "stage": entry.stage,
                "gap": entry.gap,
                "turn": entry.turn,
                "startedAt": entry.started,
            })),
            "detour": self.hatch_route.map(|(item, stage, distance)| serde_json::json!({
                "item": item,
                "stage": stage,
                "distance": distance,
            })),
            "blockedEntry": self.failed_hatch.map(|(entry, until)| (entry.item, entry.mouth, entry.angle, until)),
            "replanAt": self.hatch_route_retry,
            "progressAt": self.recovery.progress_at,
            "flank": self.detour.map(|(point, pickup, until)| serde_json::json!({
                "point": point,
                "pickup": pickup,
                "until": until,
            })),
            "routeLeg": self.recovery.route_leg.map(|leg| serde_json::json!({
                "point": leg.point,
                "gap": leg.gap,
                "startedAt": leg.started_at,
            })),
        })
    }

    pub fn record_progress(&mut self, now: f64) {
        self.recovery.progress_at = now;
        self.recovery.route_leg = None;
        self.recovery.attempts = 0;
        self.failed_hatch = None;
    }

    pub fn abandon_hatch_route(&mut self, now: f64, item: i64) {
        if let Some(entry) = self.hatch_entry.take().filter(|entry| entry.item == item) {
            self.failed_hatch = Some((entry, now + 8.0));
        }
        self.hatch_route = None;
        self.hatch_route_retry = now;
        self.recovery.route_leg = None;
    }

    pub fn observe_hatch_route(
        &mut self,
        now: f64,
        ship: ShipMotion,
        waypoint: Option<Vector>,
    ) -> bool {
        let recovery = &mut self.recovery;
        let previous = recovery.route_leg.take();
        let Some(waypoint) = waypoint.filter(|&point| point != ship.position) else {
            return false;
        };
        let moved = previous.is_some_and(|leg| {
            leg.gap - ship.position.distance(leg.point) > ship.model_radius * 0.15
        });
        if moved {
            // A checked route can lead away from the item and its staging
            // point before it rounds the wall. Moving along it is progress.
            recovery.progress_at = now;
        }
        let leg = previous
            .filter(|leg| !moved && leg.point.distance_squared(waypoint) <= 6.0_f64.powi(2))
            .unwrap_or(PickupRouteLeg {
                point: waypoint,
                gap: ship.position.distance(waypoint),
                started_at: now,
            });
        recovery.route_leg = Some(leg);
        now - leg.started_at >= 1.0
    }

    fn started_cut(&mut self, id: i64, now: f64) {
        if self.recovery.cutting.is_none_or(|(rock, _)| rock != id) {
            self.recovery.cutting = Some((id, now + 1.8));
        }
    }

    pub fn exhausted(&self) -> bool {
        self.recovery.attempts >= 3
    }

    pub fn stage_transit_fragment(
        &mut self,
        now: f64,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        damage_rate: f64,
        environment: &impl MinerEnvironment,
    ) -> Option<PickupCut> {
        let reach = ship.model_radius;
        if !((reach * 4.0).powi(2)..=(reach * 9.0).powi(2))
            .contains(&ship.position.distance_squared(item.position))
            || item.velocity.length_squared() > 20.0_f64.powi(2)
        {
            return None;
        }
        let (rock, face) = environment
            .asteroids()
            .filter(|rock| !rock.object.dead)
            .filter_map(|rock| {
                let face = first_cut(ship.position, ship.radius, item.position, rock)?;
                Some((rock, face))
            })
            .min_by(|(a, face_a), (b, face_b)| {
                ship.position
                    .distance_squared(*face_a)
                    .total_cmp(&ship.position.distance_squared(*face_b))
                    .then_with(|| a.object.id.cmp(&b.object.id))
            })?;
        let object = &rock.object;
        if !intact_split_triangle(rock, reach)
            || object.health > damage_rate * 1.1
            || face.distance_squared(item.position) > (reach * 2.4).powi(2)
            || self
                .cut_backoff
                .get(&object.id)
                .is_some_and(|&until| now < until)
        {
            return None;
        }
        // Reach the face by a clear leg before comparing detours around the
        // whole field. The same installed horn and item guards apply here.
        let craft = environment.ship(ship_id)?;
        let previous = self.cut.filter(|cut| cut.item == item.ignore_id);
        let (mut movement, plan) =
            reachable_cut(ship, item, craft, rock, environment, previous, true)?;
        if self.cut_attempt.stalled(
            object.id,
            ship.position,
            movement.position,
            object.health,
            rock.segment_state_revision(),
            now,
        ) {
            self.cut_backoff.insert(object.id, now + 8.0);
            self.cut_attempt = TargetAttempt::default();
            self.cut = None;
            return None;
        }
        let approach = if movement.drilling {
            let checked = environment.verified_drill_approach(
                ship_id,
                ship,
                object.id,
                movement.position,
                Some(item.ignore_id),
                None,
            )?;
            movement.controls = Some(checked.input());
            Some(checked)
        } else {
            None
        };
        self.cut = Some(plan);
        Some(PickupCut { movement, approach })
    }

    /// A wall beside two pieces can block both hatch approaches even with
    /// an open line to the nearer item. Make room before trying the turn.
    pub fn cut_pickup_pocket(
        &mut self,
        now: f64,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        environment: &impl MinerEnvironment,
        allow_staging: bool,
    ) -> Option<PickupCut> {
        let reach = ship.model_radius;
        // A shared wall can block several pickups even when the selected
        // piece is near the middle of the pocket. Look farther across the
        // wall in that case, with the same checked horn approach.
        let cluster = item
            .next_positions
            .iter()
            .filter(|&&position| item.position.distance_squared(position) < (reach * 3.1).powi(2))
            .take(2)
            .count()
            == 2;
        let radius = if cluster { 4.1 } else { 3.2 };
        let maximum_relative_speed: f64 = if cluster { 44.0 } else { 36.0 };
        if ship.position.distance_squared(item.position) >= (reach * radius).powi(2)
            || (ship.velocity - item.velocity).length_squared() >= maximum_relative_speed.powi(2)
        {
            return None;
        }
        let craft = environment.ship(ship_id)?;
        let mut walls: Vec<_> = environment
            .asteroids()
            .filter(|rock| {
                rock.object.decay == 0.0
                    && rock.outline().points.len() >= 4
                    && !self
                        .cut_backoff
                        .get(&rock.object.id)
                        .is_some_and(|&until| now < until)
                    && near_catch_terrain(
                        ship.position,
                        reach * if cluster { 2.75 } else { 2.15 },
                        rock,
                    )
                    && near_catch_terrain(
                        item.position,
                        reach * if cluster { 1.15 } else { 0.56 },
                        rock,
                    )
                    && item.next_positions.iter().any(|&position| {
                        let nearby = if cluster { 3.1 } else { 2.3 };
                        item.position.distance_squared(position) < (reach * nearby).powi(2)
                            && near_catch_terrain(
                                position,
                                reach * if cluster { 1.12 } else { 0.92 },
                                rock,
                            )
                    })
            })
            .collect();
        walls.sort_unstable_by(|a, b| {
            ship.position
                .distance_squared(a.object.position)
                .total_cmp(&ship.position.distance_squared(b.object.position))
                .then_with(|| a.object.id.cmp(&b.object.id))
        });
        for rock in walls.into_iter().take(2) {
            let object = &rock.object;
            let previous = self.cut.filter(|cut| cut.item == item.ignore_id);
            // The closest face to the installed horn may already open the
            // hatch lane from here. Check it before moving around the wall.
            let direct = rock_near_horn(craft, reach * 0.55, std::iter::once(rock))
                .filter(|(_, face)| {
                    face.distance_squared(item.position)
                        <= (reach * if cluster { 1.95 } else { 1.0 }).powi(2)
                })
                .and_then(|(id, face)| {
                    let approach = environment.verified_drill_approach(
                        ship_id,
                        ship,
                        id,
                        face,
                        Some(item.ignore_id),
                        None,
                    )?;
                    Some((
                        Movement {
                            position: face,
                            ignore_id: id,
                            drilling: true,
                            controls: Some(approach.input()),
                            ..Movement::default()
                        },
                        approach,
                    ))
                });
            let (mut movement, plan, mut approach) = if let Some((movement, approach)) = direct {
                (movement, None, Some(approach))
            } else if allow_staging
                && let Some((movement, plan)) =
                    reachable_cut(ship, item, craft, rock, environment, previous, true)
            {
                (movement, Some(plan), None)
            } else {
                continue;
            };
            if ship.position.distance_squared(movement.position) > (reach * 2.35).powi(2) {
                continue;
            }
            if movement.drilling && movement.controls.is_none() {
                let Some(drill) = environment.verified_drill_approach(
                    ship_id,
                    ship,
                    object.id,
                    movement.position,
                    Some(item.ignore_id),
                    None,
                ) else {
                    continue;
                };
                movement.controls = Some(drill.input());
                approach = Some(drill);
            }
            if self.cut_attempt.stalled(
                object.id,
                ship.position,
                movement.position,
                object.health,
                rock.segment_state_revision(),
                now,
            ) {
                self.cut_backoff.insert(object.id, now + 8.0);
                self.cut_attempt = TargetAttempt::default();
                continue;
            }
            self.cut = plan;
            return Some(PickupCut { movement, approach });
        }
        None
    }

    /// An open sightline to ore can still run too close to a protruding wall
    /// for the hull to pass. Check that lip before trying a longer loop.
    pub fn cut_pickup_lip(
        &mut self,
        now: f64,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        environment: &impl MinerEnvironment,
    ) -> Option<Movement> {
        let reach = ship.model_radius;
        if ship.position.distance_squared(item.position) > (reach * 5.0).powi(2)
            || !environment.clear_view(ship.position, item.position, item.ignore_id)
        {
            return None;
        }
        let mut lips: Vec<_> = environment
            .asteroids()
            .filter_map(|rock| {
                let (cost, face) = pickup_lip_face(ship, item, rock)?;
                Some((cost, rock.object.id, face))
            })
            .collect();
        lips.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        lips.into_iter().take(2).find_map(|(_, id, face)| {
            let input = environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
            self.started_cut(id, now);
            Some(Movement {
                position: face,
                ignore_id: id,
                drilling: true,
                controls: Some(input),
                ..Movement::default()
            })
        })
    }

    pub fn recover(
        &mut self,
        now: f64,
        ship: ShipMotion,
        item: &Movement,
        environment: &impl MinerEnvironment,
    ) -> Option<Movement> {
        let distance = ship.position.distance(item.position);
        let recovery = &mut self.recovery;
        if recovery.item != item.ignore_id {
            *recovery = PickupRecovery {
                item: item.ignore_id,
                closest: distance,
                progress_at: now,
                ..PickupRecovery::default()
            };
            self.hatch_route_retry = now;
            self.hatch_route = None;
        }
        if distance > ship.model_radius * 3.8
            && !environment.asteroids().any(|rock| {
                near_catch_terrain(ship.position, ship.model_radius * 1.75, rock)
                    || rock_blocks_approach(ship, item.position, rock)
            })
        {
            // While crossing open space, the ship may still be turning or
            // carrying speed from another catch. Let the flight pilot finish
            // that approach before looking for a way out of a pocket.
            recovery.exit = None;
            recovery.closest = distance;
            recovery.progress_at = now;
            recovery.attempts = 0;
            return None;
        }
        if let Some((position, until)) = recovery.exit {
            if now < until && ship.position.distance(position) > ship.radius * 0.8 {
                return Some(Movement {
                    position,
                    target_id: item.ignore_id,
                    protected_pickup: Some(item.ignore_id),
                    approach_speed: Some(52.0),
                    escape_terrain: true,
                    ..Movement::default()
                });
            }
            recovery.exit = None;
            recovery.closest = recovery.closest.min(distance);
            recovery.progress_at = now;
        }
        if distance + ship.model_radius * 0.3 < recovery.closest {
            recovery.closest = distance;
            recovery.progress_at = now;
            recovery.attempts = 0;
        }
        if let Some(entry) = self
            .hatch_entry
            .as_mut()
            .filter(|entry| entry.item == item.ignore_id)
        {
            let gap = ship.position.distance(entry.stage);
            let turn = heading_error(entry.angle - ship.rotation).abs();
            if gap + ship.model_radius * 0.15 < entry.gap || turn + 0.19 < entry.turn {
                entry.gap = entry.gap.min(gap);
                entry.turn = entry.turn.min(turn);
                recovery.progress_at = now;
            }
        }
        if ship.velocity.length() > 40.0
            || now - recovery.progress_at < 3.5
            || self.cut.is_some()
            || recovery.cutting.is_some_and(|(_, until)| now < until)
        {
            return None;
        }
        recovery.progress_at = now;
        recovery.attempts = recovery.attempts.saturating_add(1);
        let position = [2.7, 5.1].into_iter().find_map(|distance| {
            reachable_flank(
                ship,
                item.position,
                Some(recovery.flank),
                ship.radius * distance,
                environment,
            )
        })?;
        recovery.flank = (position - ship.position).normalized();
        recovery.exit = Some((position, now + 6.0));
        self.cut = None;
        self.cut_attempt = TargetAttempt::default();
        self.abandon_hatch_route(now, item.ignore_id);
        Some(Movement {
            position,
            target_id: item.ignore_id,
            protected_pickup: Some(item.ignore_id),
            approach_speed: Some(52.0),
            escape_terrain: true,
            ..Movement::default()
        })
    }

    /// A clear sightline through a pocket does not guarantee hull clearance.
    pub fn cut(
        &mut self,
        now: f64,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        craft: &Ship,
        environment: &impl MinerEnvironment,
    ) -> Option<PickupCut> {
        let previous = self.cut.take().filter(|cut| cut.item == item.ignore_id);
        if ship.position.distance_squared(item.position) > (ship.model_radius * 6.0).powi(2) {
            return None;
        }
        let width = ship.model_radius * 1.65;
        let walls = pickup_walls(environment.asteroids(), item, width);
        if self
            .passage
            .as_ref()
            .is_none_or(|(id, until, _)| *id != item.ignore_id || now >= *until)
        {
            self.passage = Some((
                item.ignore_id,
                now + 0.7,
                fragments_blocking_hatches(ship, item, craft, environment),
            ));
        }
        let ranked = self
            .passage
            .as_ref()
            .map_or(&[][..], |(_, _, ranked)| ranked.as_slice());
        let mut fragments: Vec<_> = environment
            .asteroids()
            .filter(|rock| {
                let object = &rock.object;
                cuttable_fragment(rock, ship.model_radius)
                    && (near_catch_terrain(item.position, width * 1.15, rock)
                        || ranked.contains(&object.id))
            })
            .map(|rock| {
                let distance = first_cut(ship.position, ship.radius, item.position, rock)
                    .map_or_else(
                        || rock.object.position.distance(ship.position) + width,
                        |point| ship.position.distance(point),
                    );
                (distance, rock)
            })
            .collect();
        let rank = |rock: &Asteroid| {
            ranked
                .iter()
                .position(|&id| id == rock.object.id)
                .unwrap_or(usize::MAX)
        };
        fragments
            .sort_unstable_by(|a, b| rank(a.1).cmp(&rank(b.1)).then_with(|| a.0.total_cmp(&b.0)));
        let mut candidates: Vec<_> = fragments
            .into_iter()
            .map(|(_, rock)| (rock, true))
            .collect();
        if let Some((left, right)) = walls {
            let left_first = previous.map_or(left.object.radius <= right.object.radius, |cut| {
                left.object.id == cut.rock
                    || right.object.id != cut.rock && left.object.radius <= right.object.radius
            });
            let (first, second) = if left_first {
                (left, right)
            } else {
                (right, left)
            };
            for wall in [first, second] {
                if !candidates
                    .iter()
                    .any(|(rock, _)| rock.object.id == wall.object.id)
                {
                    candidates.push((wall, false));
                }
            }
        }
        let mut blocking: Vec<_> = environment
            .asteroids()
            .filter(|rock| !rock.object.dead)
            .filter(|rock| {
                !candidates
                    .iter()
                    .any(|(known, _)| known.object.id == rock.object.id)
            })
            .filter_map(|rock| {
                let face = blocking_face(ship.position, ship.radius, item, rock)?;
                Some((ship.position.distance_squared(face), rock))
            })
            .collect();
        blocking.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        candidates.extend(blocking.into_iter().map(|(_, rock)| (rock, true)));
        let preferred = self
            .fragment_in_reach
            .take()
            .filter(|(target, _)| *target == item.ignore_id);
        let in_reach = |rock: &Asteroid| {
            ship.position.distance_squared(rock.object.position)
                < (rock.object.radius + ship.model_radius * 3.2).powi(2)
        };
        let cuts = candidates
            .iter()
            .filter(|(rock, _)| preferred.is_some_and(|(_, id)| rock.object.id == id))
            .chain(
                candidates
                    .iter()
                    .filter(|(rock, _)| {
                        in_reach(rock) && preferred.is_none_or(|(_, id)| rock.object.id != id)
                    })
                    .take(6),
            );
        let horn = horn_position(craft).unwrap_or(ship.position);
        // The installed horn can already reach a wall at the pickup even
        // when the standard staging approach runs around the asteroid.
        for &(rock, _) in cuts {
            let object = &rock.object;
            let nearest = [horn, ship.position]
                .into_iter()
                .filter_map(|from| {
                    nearest_face(rock, rotate_point(from - object.position, -object.rotation))
                })
                .map(|face| (object.position + rotate_point(face, object.rotation), false));
            let through_wall = wall_before_pickup(ship, item, rock).map(|face| (face, true));
            let mut last = None;
            for (face, across_wall) in nearest.chain(through_wall) {
                if !across_wall
                    && last.is_some_and(|previous: Vector| previous.distance_squared(face) < 1.0)
                {
                    continue;
                }
                last = Some(face);
                if (across_wall
                    || face.distance_squared(item.position) < (ship.model_radius * 2.35).powi(2))
                    && let Some(approach) = environment.verified_drill_approach(
                        ship_id,
                        ship,
                        object.id,
                        face,
                        Some(item.ignore_id),
                        None,
                    )
                {
                    self.started_cut(object.id, now);
                    self.fragment_in_reach = Some((item.ignore_id, object.id));
                    return Some(PickupCut {
                        movement: Movement {
                            position: face,
                            ignore_id: object.id,
                            drilling: true,
                            controls: Some(approach.input()),
                            ..Movement::default()
                        },
                        approach: Some(approach),
                    });
                }
            }
        }
        self.cut_backoff.retain(|_, until| now < *until);
        for (rock, direct) in candidates {
            if self.cut_backoff.contains_key(&rock.object.id) {
                continue;
            }
            if let Some((mut movement, plan)) =
                reachable_cut(ship, item, craft, rock, environment, previous, direct)
            {
                if self.cut_attempt.stalled(
                    rock.object.id,
                    ship.position,
                    movement.position,
                    rock.object.health,
                    rock.segment_state_revision(),
                    now,
                ) {
                    self.cut_backoff.insert(rock.object.id, now + 8.0);
                    self.cut_attempt = TargetAttempt::default();
                    continue;
                }
                let mut approach = None;
                if movement.drilling {
                    approach = environment.verified_drill_approach(
                        ship_id,
                        ship,
                        rock.object.id,
                        movement.position,
                        Some(item.ignore_id),
                        None,
                    );
                    movement.controls = approach.map(DrillApproach::input);
                    if movement.controls.is_some() {
                        self.started_cut(rock.object.id, now);
                    }
                    let still =
                        (ship.velocity - rock.object.velocity).length_squared() < 12.0_f64.powi(2);
                    let biting = craft
                        .craft
                        .mounts
                        .iter()
                        .filter_map(|mount| mount.module.as_ref())
                        .any(|module| {
                            module.spec.behavior == "hornDrill"
                                && module.parts.iter().any(|part| part.biting)
                        });
                    if movement.controls.is_none() && still && !biting {
                        self.cut_backoff.insert(rock.object.id, now + 2.0);
                        self.cut_attempt = TargetAttempt::default();
                        continue;
                    }
                }
                self.cut = Some(plan);
                return Some(PickupCut { movement, approach });
            }
        }
        None
    }

    pub fn hatch_approach(
        &mut self,
        now: f64,
        ship: ShipMotion,
        item: &Movement,
        craft: &Ship,
        catalog: &Catalog,
        environment: &impl MinerEnvironment,
    ) -> Option<Movement> {
        if ship.position.distance_squared(item.position) > (ship.model_radius * 7.0).powi(2) {
            return None;
        }
        let terrain = terrain_near(environment, item.position, ship.model_radius * 4.0);
        if !terrain
            .iter()
            .any(|rock| rock.distance(item.position) < ship.model_radius * 1.5)
        {
            return None;
        }
        let previous = self
            .hatch_entry
            .filter(|entry| entry.item == item.ignore_id);
        let failed = self
            .failed_hatch
            .filter(|(entry, until)| entry.item == item.ignore_id && now < *until);
        let drifted_past_stage = previous.is_some_and(|entry| {
            ship.position.distance(entry.stage) > entry.gap + ship.model_radius * 0.4
        });
        let flight_radius = if (drifted_past_stage || failed.is_some())
            && (ship.velocity - item.velocity).length_squared() < 32.0_f64.powi(2)
        {
            // A failed approach needs a new route the shared pilot can
            // fly from this pose. Match its physical navigation envelope.
            physical_bounds(craft, false, catalog.simulation.linear_slop).0
                + catalog.npc_movement.clearance_distance
        } else {
            ship.radius
        };
        let (hulls, mouths) = hatch_layout(craft, ship);
        let item_radius = environment
            .item(item.ignore_id)
            .map_or(0.0, |object| object.radius);
        let lanes = pickup_lanes(&hulls, mouths, ship.model_radius, item_radius);
        let mut best = None;
        let mut around = Vec::new();
        let bearings = hatch_bearings(&terrain, item.position, ship.model_radius);
        for angle in bearings
            .into_iter()
            .chain(previous.map(|entry| entry.angle))
            .chain([ship.rotation])
        {
            let direction = Vector::new(angle.cos(), angle.sin());
            for lane in &lanes {
                if failed.is_some_and(|(entry, _)| {
                    lane.mouth == entry.mouth && heading_error(angle - entry.angle).abs() < 0.45
                }) {
                    // The ship already backed away from this line. Try the
                    // other hatch or bring the hull in at a different angle.
                    continue;
                }
                let catch = item.position.add_scaled(item.velocity, 0.6)
                    - rotate_point(lane.contact, angle);
                let offset = ship.position - catch;
                let entering = offset.cross(direction).abs() < 7.0
                    && (-ship.model_radius * 2.0..=2.0).contains(&offset.dot(direction))
                    && hull_can_turn(ship, &hulls, angle, &terrain);
                let stage = catch.add_scaled(direction, -ship.model_radius * 1.1);
                let from = if entering { ship.position } else { stage };
                if !hull_path_clear(&hulls, from, catch, angle, &terrain, entering) {
                    continue;
                }
                let turn = heading_error(angle - ship.rotation).abs();
                let same = previous.filter(|entry| {
                    heading_error(entry.angle - angle).abs() < 0.1
                        && entry.lane.distance_squared(lane.contact) < 0.01
                });
                let held = same.is_some_and(|entry| now - entry.started < 6.0);
                let distance = ship.position.distance(from);
                let score = distance
                    + turn * 24.0
                    + if lane.clears_hull {
                        0.0
                    } else {
                        ship.model_radius * 0.35
                    }
                    + same.map_or(0.0, |_| if held { -40.0 } else { 40.0 });
                let entry = HatchEntry {
                    item: item.ignore_id,
                    mouth: lane.mouth,
                    angle,
                    lane: lane.contact,
                    stage: if entering { catch } else { stage },
                    gap: same.map_or(
                        ship.position.distance(if entering { catch } else { stage }),
                        |entry| entry.gap,
                    ),
                    turn: same.map_or(turn, |entry| entry.turn),
                    started: if held { same.unwrap().started } else { now },
                };
                let travel = stage - ship.position;
                let staged = ShipMotion {
                    velocity: item.velocity,
                    ..ship
                };
                let can_line_up = !entering
                    && distance <= ship.model_radius * 4.0
                    && hull_can_line_up_at_stage(staged, &hulls, stage, travel, angle, &terrain);
                let clear_stage = can_line_up
                    && clear_segment(ship.position, stage, flight_radius, &terrain, true);
                let narrow_stage = !entering
                    && !clear_stage
                    && can_line_up
                    && distance < ship.model_radius * 3.0
                    && {
                        let heading = travel.y.atan2(travel.x);
                        heading_error(heading - ship.rotation).abs() < 0.4
                            && [ship.rotation, heading].into_iter().all(|heading| {
                                hull_path_clear(
                                    &hulls,
                                    ship.position,
                                    stage,
                                    heading,
                                    &terrain,
                                    true,
                                )
                            })
                    };
                if entering || clear_stage || narrow_stage {
                    if best.as_ref().is_some_and(|(cost, _, _)| score >= *cost) {
                        continue;
                    }
                    let lining_up = entering && turn > 0.3;
                    let movement = Movement {
                        position: if lining_up {
                            ship.position.add_scaled(direction, 100.0)
                        } else if entering {
                            catch
                        } else {
                            stage
                        },
                        velocity: item.velocity,
                        waiting: lining_up,
                        ignore_id: item.ignore_id,
                        direct_stage: narrow_stage,
                        escape_terrain: narrow_stage,
                        approach_speed: Some(if entering { 16.0 } else { 57.0 }),
                        arrival_heading: (!entering).then_some(angle),
                        ..Movement::default()
                    };
                    best = Some((score, movement, entry));
                } else {
                    around.push((score, stage, entry));
                }
            }
        }
        if best.is_none() && !around.is_empty() {
            around.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let check = now >= self.hatch_route_retry;
            if check {
                self.hatch_route_retry = now + 0.8;
                self.hatch_route = None;
            }
            let mut checked_by_mouth = HashMap::<usize, Vec<(Vector, f64)>>::new();
            for (score, stage, entry) in around {
                let distance = if check {
                    let checked = checked_by_mouth.entry(entry.mouth).or_default();
                    if checked.len() >= 5
                        || checked.iter().any(|&(other, heading)| {
                            stage.distance_squared(other) < (ship.model_radius * 0.3).powi(2)
                                && heading_error(entry.angle - heading).abs() < 0.22
                        })
                    {
                        continue;
                    }
                    checked.push((stage, entry.angle));
                    let route = plan_route(ship.position, stage, flight_radius, &terrain);
                    let Some(last) = route.last() else { continue };
                    if last.distance(stage) >= 5.0 {
                        continue;
                    }
                    let previous = route.iter().rev().nth(1).copied().unwrap_or(ship.position);
                    if !hull_can_line_up_at_stage(
                        ShipMotion {
                            velocity: item.velocity,
                            ..ship
                        },
                        &hulls,
                        stage,
                        stage - previous,
                        entry.angle,
                        &terrain,
                    ) {
                        continue;
                    }
                    route_distance(ship.position, &route)
                } else if let Some((_, _, distance)) =
                    self.hatch_route.filter(|&(item, goal, _)| {
                        item == entry.item && goal.distance_squared(stage) < 5.0_f64.powi(2)
                    })
                {
                    distance
                } else {
                    continue;
                };
                if distance < ship.model_radius * 7.0 {
                    let cost = score + distance - ship.position.distance(stage);
                    if best.as_ref().is_none_or(|(score, _, _)| cost < *score) {
                        best = Some((
                            cost,
                            Movement {
                                position: stage,
                                velocity: item.velocity,
                                ignore_id: item.ignore_id,
                                approach_speed: Some(42.0),
                                arrival_heading: Some(entry.angle),
                                ..Movement::default()
                            },
                            entry,
                        ));
                        self.hatch_route = Some((entry.item, stage, distance));
                    }
                }
            }
        }
        let (_, movement, entry) = best?;
        self.hatch_entry = Some(entry);
        self.cut = None;
        self.recovery.cutting = None;
        Some(movement)
    }

    pub fn cut_hatch_shortcut(
        &self,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        entry: &Movement,
        damage_rate: f64,
        environment: &impl MinerEnvironment,
    ) -> Option<((i64, Vector, Input), &'static str)> {
        let (id, stage, route) = self.hatch_route?;
        let distance = ship.position.distance(stage);
        if id != item.ignore_id
            || stage != entry.position
            || damage_rate <= 0.0
            || route - distance < ship.model_radius * 0.4
        {
            return None;
        }
        let speed = entry.approach_speed?.max(1.0);
        let time_saved = (route - distance) / speed;
        let center = (ship.position + stage) * 0.5;
        let terrain = terrain_near(environment, center, distance * 0.5 + ship.radius);
        let blockers: Vec<_> = terrain
            .iter()
            .filter(|rock| {
                !clear_segment(
                    ship.position,
                    stage,
                    ship.radius,
                    std::iter::once(*rock),
                    true,
                )
            })
            .collect();
        if let [a, b] = blockers.as_slice() {
            let faces = paired_triangle_faces(
                ship,
                stage,
                speed,
                damage_rate,
                time_saved,
                [
                    environment.asteroid(a.entity_id)?,
                    environment.asteroid(b.entity_id)?,
                ],
            )?;
            // Replan after the first triangle breaks. The other piece may
            // have moved or the ore may already fit through an installed hatch.
            return faces.into_iter().find_map(|(id, face)| {
                let input =
                    environment.verified_cut(ship_id, ship, id, face, Some(item.ignore_id))?;
                Some((
                    (id, face, input),
                    "Starting a shortcut through two intact triangles",
                ))
            });
        }
        let mut candidates: Vec<_> = terrain
            .iter()
            .filter_map(|obstacle| {
                let rock = environment.asteroid(obstacle.entity_id)?;
                if !cuttable_fragment(rock, ship.model_radius) {
                    return None;
                }
                let face = first_cut(ship.position, ship.radius, stage, rock)?;
                let cut_time = rock.object.health.max(0.0) / damage_rate;
                let feed_time = ship.position.distance(face) / speed;
                let triangle = split_triangle(rock, ship.model_radius);
                let long_detour = route - distance >= ship.model_radius;
                let allowance = if triangle { 0.45 } else { -0.6 };
                ((triangle || long_detour) && cut_time + feed_time < time_saved + allowance)
                    .then_some((rock.object.id, face, cut_time + feed_time - allowance))
            })
            .collect();
        candidates.sort_unstable_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        candidates.into_iter().find_map(|(rock, face, _)| {
            // Only cut a chip that opens the actual entry corridor. Other
            // asteroids can make the longer approach worthwhile.
            if blockers.iter().any(|other| other.entity_id != rock) {
                return None;
            }
            let input =
                environment.verified_cut(ship_id, ship, rock, face, Some(item.ignore_id))?;
            Some((
                (rock, face, input),
                "Drilling a shortcut to the hatch approach",
            ))
        })
    }

    pub fn waypoint(
        &mut self,
        now: f64,
        ship_id: i64,
        ship: ShipMotion,
        item: &Movement,
        environment: &impl MinerEnvironment,
    ) -> Option<Vector> {
        let offset = ship.position - item.position;
        let distance = offset.length();
        let distant = distance > ship.radius * 5.0;
        let progress = self.rock.take().and_then(|id| {
            environment
                .asteroid(id)
                .map(|r| (id, r.segment_state_revision(), r.object.health))
        });
        if self.id != item.ignore_id {
            self.id = item.ignore_id;
            self.offset = offset;
            self.checked = now;
            self.closest = distance;
            self.approached = now;
            self.progress = None;
            self.detour = None;
            self.last_flank = Vector::ZERO;
        }
        if self.closest - distance > ship.radius * 0.25 {
            self.closest = distance;
            self.approached = now;
        }
        let blocked = now - self.approached > 12.0 && !distant;
        if distant
            && (self.detour.is_some() || now - self.checked >= 2.0)
            && !environment
                .asteroids()
                .any(|rock| rock_blocks_approach(ship, item.position, rock))
        {
            // Hand back to the normal navigator as soon as the next leg
            // toward the item is open. A flank may still be useful locally
            // once the ship reaches the pickup and can line up a hatch.
            self.detour = None;
            self.checked = now;
            self.offset = offset;
            return None;
        }
        if let Some((point, pickup, until)) = self.detour {
            if now < until
                && pickup.distance(item.position) < ship.radius * 0.5
                && point.distance(ship.position) > ship.radius * 0.5
            {
                return Some(point);
            }
            self.detour = None;
            self.checked = now;
            self.offset = offset;
        }
        let approach_progress = if distant {
            self.offset.length() - distance
        } else {
            offset.distance(self.offset)
        };
        if approach_progress > ship.radius * 0.25 || progress != self.progress {
            self.checked = now;
            self.offset = offset;
            self.progress = progress;
        }
        let stalled = now - self.checked >= 2.0;
        if !(stalled || blocked) || (ship.velocity - item.velocity).length() > 8.0 {
            return None;
        }
        let radial = offset.normalized();
        let side = Vector::new(-radial.y, radial.x);
        // Approach from the flank with a clear view of the pickup. Backing
        // away along the original bearing leads straight back into the pinch.
        let orbit = distance.clamp(ship.radius * 2.0, ship.radius * 4.0);
        // A blocked transit needs a way around the local obstacle before the
        // ship can plan its hatch approach on the other side of the field.
        let origin = if distant {
            ship.position
        } else {
            item.position
        };
        let point = |sign| origin + (side * sign + radial * 0.25) * orbit;
        let reach = ship.radius + origin.distance(ship.position) + orbit;
        let rocks: Vec<_> = environment
            .asteroids()
            .filter(|rock| {
                let object = &rock.object;
                !object.dead && object.position.distance(origin) <= object.radius + reach
            })
            .map(|rock| {
                let object = &rock.object;
                Obstacle {
                    velocity: object.velocity,
                    inverse_rotation: Some(RotValue::new(-object.rotation)),
                    polygon: ObstacleGeometry::new(&rock.outline().points, 0.0).map(Into::into),
                    ..Obstacle::circle(object.position, object.radius)
                }
            })
            .collect();
        let item_radius = environment
            .item(item.ignore_id)
            .map_or(0.0, |object| object.radius);
        let mut pickup = Obstacle::circle(item.position, item_radius);
        pickup.velocity = item.velocity;
        let clearance = |point: Vector| {
            // The ship coasts while turning onto the flank. Sweep both legs
            // in each obstacle's moving frame, including the loose pickup.
            let course = point - ship.position;
            let turn = heading_error(course.y.atan2(course.x) - ship.rotation).abs()
                / ship.maximum_turn_rate.max(0.01);
            let coast = ship.position.add_scaled(ship.velocity, turn);
            let distance = coast.distance(point);
            let arrival = turn
                + (2.0 * distance / ship.acceleration.max(1.0))
                    .sqrt()
                    .max(distance / ship.maximum_speed.max(1.0));
            let reachable = rocks.iter().chain([&pickup]).all(|obstacle| {
                let at_turn = coast - obstacle.velocity * turn;
                let at_end = point - obstacle.velocity * arrival;
                let clear = |from: Vector, to: Vector| {
                    from.distance_squared(to) < 0.0001
                        || clear_segment(from, to, ship.radius, [obstacle], true)
                };
                clear(ship.position, at_turn) && clear(at_turn, at_end)
            });
            let gap = rocks
                .iter()
                .map(|rock| rock.distance(point))
                .fold(ship.radius * 4.0, f64::min);
            let sight = if gap > ship.radius
                && environment.clear_view(point, item.position, item.ignore_id)
            {
                orbit
            } else {
                0.0
            };
            (reachable, gap + sight)
        };
        let left = point(1.0);
        let right = point(-1.0);
        if blocked {
            // Progress cutting one fragment may leave the item inaccessible.
            // Try entering from a side with room to bring a real hatch past it.
            let mut centers = Vec::new();
            if let Some(hull) = environment.ship(ship_id) {
                crate::npc::collection::collection_centers(hull, &mut centers);
            }
            let mut alternative = None;
            for step in 1..8 {
                let outward = rotate_point(radial, f64::from(step) * std::f64::consts::FRAC_PI_4);
                let approach = item.position.add_scaled(outward, orbit);
                if outward.dot(self.last_flank) > 0.9 || !clearance(approach).0 {
                    continue;
                }
                let heading = (-outward.y).atan2(-outward.x);
                let room = centers.iter().any(|&hatch| {
                    let intercept = item.position - rotate_point(hatch, heading);
                    clear_segment(approach, intercept, ship.radius, &rocks, false)
                });
                let cost = approach.distance_squared(ship.position);
                if room && alternative.is_none_or(|(_, _, best)| cost < best) {
                    alternative = Some((approach, outward, cost));
                }
            }
            self.approached = now;
            self.closest = distance;
            if let Some((approach, outward, _)) = alternative {
                self.last_flank = outward;
                self.detour = Some((approach, item.position, now + 6.0));
                return Some(approach);
            }
        }
        if !stalled {
            return None;
        }
        let (mut chosen, mut best) = (left, clearance(left));
        let right_score = clearance(right);
        if right_score > best {
            (chosen, best) = (right, right_score);
        }
        if !best.0 {
            // A pickup against a concave face can block both flank entries.
            // Step out of the pocket far enough to turn onto a new approach.
            for reach in [ship.radius * 2.0, ship.radius] {
                for direction in [radial, radial + side, radial - side] {
                    let exit = ship.position.add_scaled(direction.normalized(), reach);
                    let score = clearance(exit);
                    if score.0 && score > best {
                        (chosen, best) = (exit, score);
                    }
                }
                if best.0 {
                    break;
                }
            }
        }
        if best.0 {
            self.detour = Some((chosen, item.position, now + 6.0));
            Some(chosen)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::asteroid::AsteroidProperties;
    use crate::simulation::asteroid_geometry::AsteroidOutlines;
    use crate::simulation::game_object::ObjectProperties;
    use crate::simulation::polygon::ShapeOutline;
    use crate::specs::Catalog;

    #[test]
    fn hatch_approaches_follow_a_wall_between_the_regular_bearings() {
        let angle = 0.18;
        let rock = Obstacle {
            inverse_rotation: Some(RotValue::new(-angle)),
            polygon: Some(
                ObstacleGeometry::new(
                    &[[-70.0, -10.0], [70.0, -10.0], [70.0, 10.0], [-70.0, 10.0]],
                    0.0,
                )
                .unwrap()
                .into(),
            ),
            ..Obstacle::circle(Vector::ZERO, 71.0)
        };
        let item = rotate_point(Vector::new(0.0, 26.0), angle);
        let bearings = hatch_bearings(&[rock], item, 40.0);
        for direction in [angle, angle + std::f64::consts::PI] {
            assert!(
                bearings
                    .iter()
                    .any(|&bearing| heading_error(bearing - direction).abs() < 1e-6)
            );
        }
    }

    #[test]
    fn small_fragment_inside_the_hull_sweep_blocks_that_approach() {
        let hull = vec![
            Vector::new(-10.0, -8.0),
            Vector::new(10.0, -8.0),
            Vector::new(10.0, 8.0),
            Vector::new(-10.0, 8.0),
        ];
        let rock = Obstacle {
            polygon: Some(
                ObstacleGeometry::new(&[[-2.0, -2.0], [2.0, -2.0], [0.0, 2.0]], 0.0)
                    .unwrap()
                    .into(),
            ),
            ..Obstacle::circle(Vector::new(50.0, 0.0), 3.0)
        };
        assert!(!hull_path_clear(
            &[hull],
            Vector::ZERO,
            Vector::new(100.0, 0.0),
            0.0,
            &[rock],
            false
        ));
    }

    fn rock(id: i64, points: Vec<[f64; 2]>) -> Asteroid {
        Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    radius: Some(145.0),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &Catalog::load().unwrap(),
            &mut AsteroidOutlines::default(),
        )
    }

    #[test]
    fn a_cut_can_open_a_real_hatch_lane_without_removing_the_whole_rock() {
        use crate::simulation::asteroid_geometry::AsteroidSegment;
        use crate::simulation::running_world::RunningWorld;
        use crate::simulation::world::EntityKind;
        use std::sync::Arc;

        let catalog = Arc::new(Catalog::load().unwrap());
        let mut running = RunningWorld::new(25.0, Arc::clone(&catalog));
        let ship_id = running
            .world
            .spawn_player_ship(1, "mustang", ObjectProperties::default())
            .unwrap();
        let EntityKind::Ship(ship) = &running.world.entity(ship_id).unwrap().model else {
            panic!("Mustang did not spawn");
        };
        let motion = ShipMotion::from_ship(ship, &catalog, ship.craft.object.radius);
        let rectangle = |left, right| ShapeOutline {
            points: vec![[left, -42.0], [right, -42.0], [right, 42.0], [left, 42.0]],
            edges: None,
        };
        let position = Vector::new(110.0, 0.0);
        let wall = Asteroid::new(
            3,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(125.0),
                    shape_outline: Some(rectangle(-32.0, 112.0)),
                    ..Default::default()
                },
                segments: Some(
                    [rectangle(-32.0, 40.0), rectangle(40.0, 112.0)]
                        .map(|outline| AsteroidSegment {
                            outline,
                            health: 25.0,
                            max_health: 25.0,
                            mass: 1000.0,
                            contents: Vec::new(),
                        })
                        .to_vec(),
                ),
                ..Default::default()
            },
            &catalog,
            &mut AsteroidOutlines::default(),
        );
        let pickup = Movement::pickup(4, position, Vector::ZERO);
        assert_eq!(
            pickup_opening_segments(motion, &pickup, ship, 8.0, &wall, &[]),
            [0]
        );
        let barrier = Obstacle::circle(position, 100.0);
        assert!(pickup_opening_segments(motion, &pickup, ship, 8.0, &wall, &[barrier]).is_empty());
    }

    #[test]
    fn a_slanted_fragment_edge_can_cross_a_pickup_leg_beyond_its_nearest_point() {
        let mut fragment = rock(
            1,
            vec![
                [8.15750, -61.73750],
                [37.75208, 2.51859],
                [2.13198, 59.21891],
                [-43.08502, 2.51859],
            ],
        );
        fragment.object.position = Vector::new(-74.91928, -107.62460);
        fragment.object.rotation = -0.87206;
        fragment.object.radius = 62.27410;
        // This was the split fragment across the stock Mustang's route on
        // seed 25. Testing just the nearest point on each side missed it.
        let to = Vector::new(-176.82093, -126.93409).normalized() * 168.0;
        let face = first_cut(Vector::ZERO, 40.0, to, &fragment).expect("fragment crosses the leg");
        assert!(
            face.distance_squared(closest_point_on_segment(face, Vector::ZERO, to))
                < 25.0_f64.powi(2)
        );
    }

    #[test]
    fn a_bypass_can_continue_around_the_same_side_of_the_field() {
        let obstacle = |position, rotation: f64, radius, points: &[Point]| Obstacle {
            inverse_rotation: Some(RotValue::new(-rotation)),
            polygon: ObstacleGeometry::new(points, 2.0).map(Into::into),
            ..Obstacle::circle(position, radius)
        };
        let terrain = [
            obstacle(
                Vector::new(-3133.0, 2836.0),
                -2.3971,
                208.0,
                &[
                    [196.17, 0.0],
                    [128.92, 161.66],
                    [-42.45, 185.99],
                    [-172.73, 83.18],
                    [-165.01, -79.46],
                    [-47.41, -207.73],
                    [107.25, -134.49],
                ],
            ),
            obstacle(
                Vector::new(-3295.79, 2337.62),
                -1.4650,
                196.0,
                &[
                    [-137.95, -115.70],
                    [-82.90, -165.83],
                    [64.49, -129.16],
                    [100.89, -61.39],
                    [137.29, 6.38],
                    [98.36, 70.97],
                    [59.42, 135.56],
                    [-10.70, 152.53],
                    [-80.83, 169.51],
                    [-142.01, 126.37],
                    [-62.21, 87.94],
                    [-43.60, 6.38],
                    [-118.30, -29.60],
                    [-63.25, -79.73],
                ],
            ),
        ];
        let ship = ShipMotion {
            position: Vector::new(-3085.39, 2522.53),
            velocity: Vector::new(-80.46, 19.02),
            rotation: 2.9080,
            radius: 40.0,
            model_radius: 40.0,
            maximum_turn_rate: 3.0,
            maximum_speed: 255.0,
            ..Default::default()
        };
        let home = Vector::new(-3382.0, 6243.0);
        let pirate = Vector::new(-2936.60, 2694.29);
        let direct = ship
            .position
            .add_scaled((home - ship.position).normalized(), 280.0);
        assert!(!clear_segment(ship.position, direct, 36.0, &terrain, true));
        let point = bypass_rejoin(ship, home, pirate, 46.0, &terrain).unwrap();
        assert!(point.x < ship.position.x - 130.0);
        assert!(point.distance(home) < ship.position.distance(home));
        let onward = point.add_scaled((home - point).normalized(), 300.0);
        assert!(clear_segment(point, onward, 45.0, &terrain, false));
    }

    #[test]
    fn the_near_wall_leads_into_the_pocket_around_a_pickup() {
        let mut wall = rock(
            2,
            vec![
                [87.53, 135.50],
                [24.39, 157.31],
                [-25.11, 111.27],
                [-74.62, 65.24],
                [-71.16, 1.96],
                [-67.70, -61.31],
                [-20.91, -105.77],
                [25.87, -150.24],
                [94.29, -139.23],
                [43.05, -74.97],
                [60.23, 0.30],
                [-3.73, -30.51],
                [-7.19, 32.77],
                [42.31, 78.80],
            ],
        );
        wall.object.position = Vector::new(-3584.39, 2901.23);
        wall.object.rotation = 1.344;
        let ship = ShipMotion {
            position: Vector::new(-3732.86, 2817.93),
            model_radius: 40.0,
            ..Default::default()
        };
        let pickup = Movement::pickup(3, Vector::new(-3587.54, 2913.71), Vector::ZERO);
        let face = wall_before_pickup(ship, &pickup, &wall).unwrap();
        assert!(face.distance(Vector::new(-3672.9, 2857.4)) < 0.2);
        let exposed = Movement::pickup(3, Vector::new(-3732.0, 2690.0), Vector::ZERO);
        assert!(wall_before_pickup(ship, &exposed, &wall).is_none());
    }

    #[test]
    fn coast_after_a_catch_when_the_ship_is_drifting_toward_a_wall() {
        use crate::simulation::running_world::RunningWorld;
        use crate::simulation::update_world::WorldStepOptions;
        use crate::simulation::world::EntityKind;
        use std::sync::Arc;

        // A catch beside a wall on trip three of the seed 25 recording.
        let mut wall = rock(
            2,
            vec![
                [62.88, 167.22],
                [-7.25, 184.20],
                [11.37, 102.63],
                [-40.14, 38.04],
                [-189.54, -33.91],
                [-134.49, -84.04],
                [-79.45, -134.17],
                [-5.75, -115.84],
                [67.95, -97.50],
                [104.35, -29.73],
                [140.75, 38.04],
                [101.82, 102.63],
            ],
        );
        wall.object.position = Vector::new(-3370.94, 2289.34);
        wall.object.rotation = -1.6967;
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut running = RunningWorld::new(25.0, Arc::clone(&catalog));
        wall.object.id = running.world.ids.entity();
        let id = running
            .world
            .spawn_player_ship(
                1,
                "mustang",
                ObjectProperties {
                    position: Vector::new(-3230.75, 2355.21),
                    velocity: Vector::new(23.04, -74.50),
                    rotation: -1.3581,
                    spin: -0.3018,
                    ..Default::default()
                },
            )
            .unwrap();
        let EntityKind::Ship(ship) = &mut running.world.entity_mut(id).unwrap().model else {
            panic!("Mustang did not spawn");
        };
        let object = &ship.craft.object;
        let start = object.position;
        assert!(!near_catch_terrain(
            object.position,
            1.7 * object.radius,
            &wall
        ));
        let coast = pickup_coast_seconds(object, [&wall].into_iter());
        assert_eq!(coast, 1.0);
        let mut fast = object.clone();
        fast.velocity = fast.velocity * 1.4;
        assert_eq!(pickup_coast_seconds(&fast, [&wall].into_iter()), 1.0);
        assert_eq!(pickup_coast_seconds(&fast, std::iter::empty()), 0.4);
        let mut away = object.clone();
        away.velocity = -away.velocity;
        assert_eq!(pickup_coast_seconds(&away, [&wall].into_iter()), 0.0);
        ship.craft.set_module_active("cargoHatch", true);
        ship.craft.update_modules(1.0, 1.0, Some(0));
        running
            .world
            .add_entity(EntityKind::Asteroid(Box::new(wall)), false);
        let ticks = (coast / catalog.simulation.simulation_step).round() as usize;
        let mut events = Vec::new();
        for _ in 0..ticks {
            running.update(WorldStepOptions::default(), &mut events);
        }
        let EntityKind::Ship(ship) = &running.world.entity(id).unwrap().model else {
            panic!("Mustang did not survive the coast");
        };
        assert_eq!(ship.total_repair_cost(), 0.0);
        assert!(ship.craft.object.position.distance(start) > 40.0);
    }

    #[test]
    fn two_intact_siblings_can_share_a_shortcut_into_the_hatch_lane() {
        let triangle = |id, x| {
            let mut fragment = rock(id, vec![[-20.0, -20.0], [-20.0, 20.0], [30.0, 0.0]]);
            fragment.source_id = 1;
            fragment.object.position = Vector::new(x, 0.0);
            fragment.object.radius = 30.0;
            fragment.object.health = 32.0;
            fragment
        };
        let first = triangle(2, 70.0);
        let mut second = triangle(3, 112.0);
        let motion = ShipMotion {
            position: Vector::ZERO,
            radius: 35.0,
            model_radius: 40.0,
            ..ShipMotion::default()
        };
        let stage = Vector::new(195.0, 0.0);
        let poses = |second: &Asteroid, detour| {
            paired_triangle_faces(motion, stage, 42.0, 30.0, detour, [second, &first])
        };
        let [near, far] = poses(&second, 5.0).unwrap();
        assert_eq!((near.0, far.0), (2, 3));
        assert!(poses(&second, 0.5).is_none());
        second.object.decay = 6.0;
        assert!(poses(&second, 5.0).is_none());
    }

    #[test]
    fn a_detached_triangle_beside_the_bow_blocks_the_ore_approach() {
        // The approach and outlines from the seed 25 stall at 13:12.
        let mut ore_body = rock(
            1,
            vec![
                [-96.27, -131.03],
                [-37.47, -195.16],
                [-13.76, -91.29],
                [63.57, -54.67],
                [108.03, 12.57],
                [74.40, 93.40],
                [53.18, 186.40],
                [-11.28, 105.57],
                [-76.42, 54.16],
                [-72.56, -27.16],
            ],
        );
        ore_body.object.position = Vector::new(-3126.71, 2812.47);
        ore_body.object.rotation = 1.4397;
        let mut triangle = rock(2, vec![[35.40, 47.87], [-47.10, 8.13], [11.70, -56.00]]);
        triangle.object.position = Vector::new(-3082.28, 2648.92);
        triangle.object.rotation = 2.5617;
        triangle.object.radius = 60.0;
        let ship = ShipMotion {
            position: Vector::new(-2968.77, 2582.02),
            model_radius: 40.0,
            ..ShipMotion::default()
        };
        let ore = rotate_point(
            Vector::new(-3080.03, 2826.40) - ore_body.object.position,
            -ore_body.object.rotation,
        );
        let blockers = seam_blockers(
            ship,
            &ore_body,
            ore,
            None,
            [&ore_body, &triangle].into_iter(),
        );
        assert_eq!(blockers.len(), 1);
        assert_eq!(blockers[0].0, triangle.object.id);
        assert!((80.0..90.0).contains(&ship.position.distance(blockers[0].1)));

        let clear_lane = (Vector::new(-3235.0, 2760.0), Vector::new(-3180.0, 2785.0));
        assert!(
            seam_blockers(
                ship,
                &ore_body,
                ore,
                Some(clear_lane),
                [&ore_body, &triangle].into_iter()
            )
            .is_empty()
        );
        let blocked_lane = (ship.position, triangle.object.position);
        assert_eq!(
            seam_blockers(
                ship,
                &ore_body,
                ore,
                Some(blocked_lane),
                [&ore_body, &triangle].into_iter()
            )[0]
            .0,
            triangle.object.id
        );
    }

    #[test]
    fn a_split_triangle_can_reopen_the_shorter_cut_to_a_seen_seam() {
        let parent = rock(
            1,
            vec![[-40.0, -60.0], [40.0, -60.0], [40.0, 60.0], [-40.0, 60.0]],
        );
        let mut triangle = rock(2, vec![[-24.0, -20.0], [24.0, 0.0], [-24.0, 20.0]]);
        triangle.source_id = parent.source_id;
        triangle.object.position = Vector::new(89.0, 9.0);
        triangle.object.radius = 32.0;
        let ship = ShipMotion {
            radius: 40.0,
            model_radius: 40.0,
            ..ShipMotion::default()
        };
        let direct = Vector::new(128.0, 0.0);
        let ore = Vector::new(149.0, 0.0);
        let stage = Vector::new(80.0, -195.0);
        let shortcut = |fragment: &Asteroid, stage| {
            split_shortcuts_to_seam(ship, &parent, direct, stage, ore, [fragment].into_iter())
        };
        assert_eq!(shortcut(&triangle, stage), [(2, Vector::new(65.0, 0.0))]);
        assert!(shortcut(&triangle, Vector::new(112.0, -23.0)).is_empty());
        triangle.object.decay = 3.0;
        assert!(shortcut(&triangle, stage).is_empty());
    }

    #[test]
    fn an_open_sightline_can_still_put_the_pickup_approach_beside_a_lip() {
        // Ore and the remaining large wall at 14:40 of the seed 25 run.
        let mut wall = rock(
            1,
            vec![
                [2.625644, -168.552351],
                [71.047173, -157.542290],
                [19.804651, -93.286200],
                [36.983659, -18.020049],
                [-26.980096, -48.823369],
                [-30.440622, 14.449774],
                [19.065157, 60.486041],
                [82.200660, 38.680277],
                [163.037766, 38.680277],
                [127.417661, 95.380603],
                [64.282158, 117.186366],
                [1.146654, 138.992130],
                [-48.359124, 92.955863],
                [-97.864902, 46.919596],
                [-94.404376, -16.353547],
                [-90.943850, -79.626690],
                [-44.159103, -124.089520],
            ],
        );
        wall.object.position = Vector::new(-3649.71884, 2926.33993);
        wall.object.rotation = 0.29048;
        wall.object.radius = 172.82151;
        let ship = ShipMotion {
            position: Vector::new(-3575.17281, 2939.91430),
            rotation: -3.05923,
            radius: 40.0,
            model_radius: 40.0,
            ..ShipMotion::default()
        };
        let mut item = Movement::pickup(2, Vector::new(-3657.38464, 2948.91314), Vector::ZERO);
        assert!(blocking_face(ship.position, ship.radius, &item, &wall).is_none());
        let (_, face) = pickup_lip_face(ship, &item, &wall).unwrap();
        assert!((35.0..47.0).contains(&ship.position.distance(face)));
        assert!((50.0..62.0).contains(&item.position.distance(face)));

        item.position.y += 100.0;
        assert!(pickup_lip_face(ship, &item, &wall).is_none());
    }

    #[test]
    fn the_horn_can_reach_a_blocking_wall_while_the_ore_is_farther_away() {
        // Record at 1:33 in the fitting-survey run. The chosen pickup wall
        // stopped the ship from lining up even though the tip was beside it.
        let mut wall = rock(
            1,
            vec![
                [-0.78, -153.18],
                [60.30, -134.72],
                [77.16, -60.83],
                [32.95, -5.39],
                [17.55, 62.09],
                [83.47, 57.96],
                [151.20, 57.96],
                [133.99, 121.31],
                [68.07, 125.44],
                [2.15, 129.57],
                [-49.64, 94.45],
                [-101.42, 59.32],
                [-102.94, -6.12],
                [-104.47, -71.56],
                [-52.63, -112.37],
            ],
        );
        wall.object.position = Vector::new(-2533.29, 3394.68);
        wall.object.rotation = 1.1445;
        wall.object.radius = 180.75;
        let catalog = Catalog::load().unwrap();
        let mut id = 0;
        let ship = Ship::new_player(
            2,
            "mustang",
            ObjectProperties {
                position: Vector::new(-2493.75, 3556.70),
                rotation: 2.9761,
                ..ObjectProperties::default()
            },
            &catalog,
            || {
                id -= 1;
                id
            },
        )
        .unwrap();
        let ore = Vector::new(-2567.23, 3442.72);
        let (wall_id, face) = rock_near_horn(&ship, 14.0, std::iter::once(&wall)).unwrap();
        assert_eq!(wall_id, wall.object.id);
        assert!((4.0..7.0).contains(&horn_position(&ship).unwrap().distance(face)));
        assert!(face.distance(ore) > ship.craft.object.radius * 2.35);
    }

    #[test]
    fn clear_a_pickup_pocket_until_the_item_has_room_to_leave() {
        // Outline and poses from the seed 25 pickup that trapped the Mustang.
        let rock = rock(
            1,
            vec![
                [46.0, -76.0],
                [86.0, -126.0],
                [136.0, -25.0],
                [81.0, 69.0],
                [-24.0, 104.0],
                [-117.0, 33.0],
                [-112.0, -82.0],
                [-68.0, -118.0],
                [-53.0, -53.0],
                [5.0, -25.0],
                [43.0, 22.0],
                [71.0, -25.0],
            ],
        );
        let ship = Vector::new(-5.0, -116.0);
        let mut item = Movement::pickup(2, Vector::new(14.0, -39.0), Vector::ZERO);
        assert!(
            edges(&rock).all(|(a, b)| segment_distance_squared(ship, item.position, a, b) > 0.0)
        );
        assert!(pickup_walls([&rock].into_iter(), &item, 66.0).is_some());
        assert!(pickup_walls([&rock].into_iter(), &item, 45.0).is_none());
        item.velocity.y = -90.0;
        assert!(pickup_walls([&rock].into_iter(), &item, 66.0).is_none());
    }
    #[test]
    fn detached_fragment_can_block_the_other_side_of_a_pickup() {
        let main = rock(
            1,
            vec![
                [-100.0, -35.0],
                [-20.0, -35.0],
                [-20.0, 35.0],
                [-100.0, 35.0],
            ],
        );
        let mut chip = rock(2, vec![[30.0, -18.0], [60.0, -24.0], [60.0, 24.0]]);
        chip.object.decay = 1.0;
        let item = Movement::pickup(3, Vector::ZERO, Vector::ZERO);

        assert!(pickup_walls([&main].into_iter(), &item, 66.0).is_none());
        assert!(pickup_walls([&chip].into_iter(), &item, 66.0).is_none());
        let (left, right) = pickup_walls([&main, &chip].into_iter(), &item, 66.0).unwrap();
        assert_ne!(left.object.id, right.object.id);
    }
}
#[test]
fn a_miner_rounding_a_wall_is_making_progress_toward_the_hatch() {
    let mut approach = PickupApproach::default();
    approach.recovery.progress_at = 97.4;
    let mut ship = ShipMotion {
        position: Vector::new(-2643.0, 3420.0),
        model_radius: 40.0,
        ..ShipMotion::default()
    };
    let wall_corner = Vector::new(-2664.0, 3451.5);
    assert!(!approach.observe_hatch_route(99.0, ship, Some(wall_corner)));
    assert_eq!(approach.recovery.progress_at, 97.4);
    ship.position = Vector::new(-2652.7, 3444.5);
    assert!(!approach.observe_hatch_route(100.0, ship, Some(wall_corner)));
    assert_eq!(approach.recovery.progress_at, 100.0);
    assert!(!approach.observe_hatch_route(100.9, ship, Some(wall_corner)));
    assert!(approach.observe_hatch_route(101.0, ship, Some(wall_corner)));
    approach.record_progress(101.0);
    assert!(!approach.observe_hatch_route(101.0, ship, Some(wall_corner)));
    assert!(!approach.observe_hatch_route(101.9, ship, Some(wall_corner)));
    assert!(!approach.observe_hatch_route(102.0, ship, Some(Vector::new(-2616.0, 3499.5))));
    assert_eq!(approach.recovery.progress_at, 101.0);
}
