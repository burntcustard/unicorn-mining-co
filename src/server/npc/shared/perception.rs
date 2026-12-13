//! Cached local outlines and swept clearance used by NPC navigation.

use std::collections::HashMap;
use std::f64::consts::{PI, SQRT_2};
use std::sync::Arc;

use crate::collision::PolygonShape;
use crate::gameplay::collision_world::{ColliderPart, CollisionEntity, ObjectCollider};
use crate::gameplay::game_collisions::ColliderGeometry;
use crate::objects::ship::Ship;
use crate::simulation::world::{Entity, EntityKind};
use crate::specs::Point;
use crate::utilities::vector::Vector;
use crate::utilities::vector_math::RotValue;

#[derive(Clone, Debug)]
pub struct Obstacle {
    pub entity_id: i64,
    pub station: bool,
    pub asteroid: bool,
    pub position: Vector,
    pub velocity: Vector,
    pub acceleration: Vector,
    pub radius: f64,
    pub physical_radius: f64,
    pub spin: f64,
    pub inverse_rotation: Option<RotValue>,
    pub polygon: Option<Arc<ObstacleGeometry>>,
}

impl Obstacle {
    pub fn circle(position: Vector, radius: f64) -> Self {
        Self {
            entity_id: 0,
            station: false,
            asteroid: false,
            position,
            velocity: Vector::ZERO,
            acceleration: Vector::ZERO,
            radius,
            physical_radius: 0.0,
            spin: 0.0,
            inverse_rotation: None,
            polygon: None,
        }
    }

    /// Extrapolate observed tangential acceleration and turning without reversing after a stop.
    pub fn position_at(&self, mut seconds: f64) -> Vector {
        let speed = self.velocity.length();
        if speed < 1.0 {
            return self.position;
        }
        if self.acceleration.length_squared() == 0.0 {
            return self.position.add_scaled(self.velocity, seconds);
        }
        let direction = self.velocity * (1.0 / speed);
        let tangent = self.acceleration.dot(direction);
        let turn = self.velocity.cross(self.acceleration) / (speed * speed);
        if tangent < 0.0 {
            seconds = seconds.min(-speed / tangent);
        }
        if turn.abs() < 0.001 {
            return self.position.add_scaled(
                direction,
                speed * seconds + tangent * seconds * seconds * 0.5,
            );
        }
        let (sine, cosine) = (turn * seconds).sin_cos();
        let x = speed * sine / turn
            + tangent * (seconds * sine / turn + (cosine - 1.0) / (turn * turn));
        let y = speed * (1.0 - cosine) / turn
            + tangent * (-seconds * cosine / turn + sine / (turn * turn));
        self.position + (direction * x + Vector::new(-direction.y, direction.x) * y)
    }

    fn local(&self, point: Vector) -> Vector {
        let local = point - self.position;
        self.inverse_rotation
            .map_or(local, |rotation| rotation.rotate(local))
    }

    pub fn distance(&self, point: Vector) -> f64 {
        let local = self.local(point);
        self.polygon.as_ref().map_or_else(
            || local.length() - self.radius,
            |polygon| polygon.distance(local),
        )
    }

    pub(in crate::npc) fn distance_below(&self, point: Vector, limit: f64) -> Option<f64> {
        let local = self.local(point);
        let distance = if let Some(polygon) = &self.polygon {
            // Keep points on the padded outline's bounds for the exact edge test.
            let roundoff = polygon.radius.max(limit.abs()).max(1.0) * (16.0 * f64::EPSILON);
            let margin = polygon.padding + limit.max(0.0) + roundoff;
            if local.x < polygon.minimum.x - margin
                || local.x > polygon.maximum.x + margin
                || local.y < polygon.minimum.y - margin
                || local.y > polygon.maximum.y + margin
            {
                return None;
            }
            polygon.distance(local)
        } else {
            local.length() - self.radius
        };
        (distance < limit).then_some(distance)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MotionObservation {
    pub velocity: Vector,
    pub acceleration: Vector,
    pub tick: u64,
}

impl MotionObservation {
    pub fn acceleration_at(
        self,
        velocity: Vector,
        tick: u64,
        simulation_step: f64,
        decision_interval: f64,
    ) -> Vector {
        let dt = tick.wrapping_sub(self.tick) as f64 * simulation_step;
        if dt > 0.0 && dt <= decision_interval * 2.0 {
            (velocity - self.velocity) * (1.0 / dt)
        } else if dt == 0.0 {
            self.acceleration
        } else {
            Vector::ZERO
        }
    }
}

pub fn clear_segment<'a>(
    from: Vector,
    to: Vector,
    radius: f64,
    obstacles: impl IntoIterator<Item = &'a Obstacle>,
    escape: bool,
) -> bool {
    let left = from.x.min(to.x);
    let right = from.x.max(to.x);
    let top = from.y.min(to.y);
    let bottom = from.y.max(to.y);
    let direction = to - from;
    for object in obstacles {
        let reach = object.radius + radius;
        if object.position.x < left - reach
            || object.position.x > right + reach
            || object.position.y < top - reach
            || object.position.y > bottom + reach
            || point_segment_distance_squared(object.position, from, to) >= reach * reach
        {
            continue;
        }
        if object
            .polygon
            .as_ref()
            .is_some_and(|polygon| polygon.clear(object.local(from), object.local(to), radius))
        {
            continue;
        }
        if !escape {
            return false;
        }
        if object.polygon.is_none() {
            let offset = from - object.position;
            let initial = offset.length();
            if initial >= reach
                || offset.dot(direction) < 0.0
                || to.distance_squared(object.position) <= (initial + 0.01) * (initial + 0.01)
            {
                return false;
            }
            continue;
        }
        let initial = object.distance(from);
        if initial >= radius {
            return false;
        }
        let mut previous = initial;
        let steps = 2.max((direction.length() / 10.0_f64.max(radius * 0.25)).ceil() as usize);
        for step in 1..=steps {
            let distance = object.distance(from.add_scaled(direction, step as f64 / steps as f64));
            if distance < previous - 0.01 {
                return false;
            }
            previous = distance;
        }
        if previous <= initial + 0.01 {
            return false;
        }
    }
    true
}

pub(in crate::npc) fn point_segment_distance_squared(
    point: Vector,
    from: Vector,
    to: Vector,
) -> f64 {
    point.distance_squared(closest_point_on_segment(point, from, to))
}

pub(in crate::npc) fn closest_point_on_segment(point: Vector, from: Vector, to: Vector) -> Vector {
    let direction = to - from;
    let length = direction.length_squared();
    if length == 0.0 {
        return from;
    }
    let along = ((point - from).dot(direction) / length).clamp(0.0, 1.0);
    from.add_scaled(direction, along)
}

pub(in crate::npc) fn crosses_ray(point: Vector, from: Vector, to: Vector) -> bool {
    (from.y > point.y) != (to.y > point.y)
        && point.x < (to.x - from.x) * (point.y - from.y) / (to.y - from.y) + from.x
}

pub(in crate::npc) fn segment_crossing(
    a: Vector,
    b: Vector,
    c: Vector,
    d: Vector,
    tolerance: f64,
) -> Option<f64> {
    let (ab, cd) = (b - a, d - c);
    let denominator = ab.cross(cd);
    if denominator.abs() <= tolerance {
        return None;
    }
    let offset = c - a;
    let (u, v) = (
        offset.cross(cd) / denominator,
        offset.cross(ab) / denominator,
    );
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some(u)
}

pub(in crate::npc) fn segment_distance_squared(a: Vector, b: Vector, c: Vector, d: Vector) -> f64 {
    if segment_crossing(a, b, c, d, 0.0).is_some() {
        return 0.0;
    }
    point_segment_distance_squared(a, c, d)
        .min(point_segment_distance_squared(b, c, d))
        .min(point_segment_distance_squared(c, a, b))
        .min(point_segment_distance_squared(d, a, b))
}

#[derive(Debug)]
pub struct ObstacleGeometry {
    points: Vec<Vector>,
    minimum: Vector,
    maximum: Vector,
    radius: f64,
    inner_radius: f64,
    padding: f64,
}

impl ObstacleGeometry {
    pub fn new(points: &[Point], padding: f64) -> Option<Self> {
        if points.len() < 3 {
            return None;
        }
        let points: Vec<_> = points.iter().map(|&[x, y]| Vector::new(x, y)).collect();
        let mut shape = Self {
            points,
            minimum: Vector::new(f64::INFINITY, f64::INFINITY),
            maximum: Vector::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
            radius: 0.0,
            inner_radius: f64::INFINITY,
            padding: 0.0,
        };
        let mut area = 0.0;
        let mut previous = shape.points[shape.points.len() - 1];
        for &point in &shape.points {
            area += previous.x * point.y - previous.y * point.x;
            shape.minimum.x = shape.minimum.x.min(point.x);
            shape.minimum.y = shape.minimum.y.min(point.y);
            shape.maximum.x = shape.maximum.x.max(point.x);
            shape.maximum.y = shape.maximum.y.max(point.y);
            shape.radius = shape.radius.max(point.length_squared());
            shape.inner_radius = shape.inner_radius.min(point_segment_distance_squared(
                Vector::ZERO,
                previous,
                point,
            ));
            previous = point;
        }
        if area == 0.0 {
            return None;
        }
        shape.radius = shape.radius.sqrt();
        shape.inner_radius = if shape.distance(Vector::ZERO) >= 0.0 {
            0.0
        } else {
            shape.inner_radius.sqrt()
        };
        shape.padding = padding;
        shape.radius += padding;
        Some(shape)
    }

    pub fn radius(&self) -> f64 {
        self.radius
    }

    pub(in crate::npc) fn points(&self) -> &[Vector] {
        &self.points
    }

    pub fn distance(&self, point: Vector) -> f64 {
        let mut nearest = f64::INFINITY;
        let mut inside = false;
        let mut from = self.points[self.points.len() - 1];
        for &to in &self.points {
            nearest = nearest.min(point_segment_distance_squared(point, from, to));
            if crosses_ray(point, from, to) {
                inside = !inside;
            }
            from = to;
        }
        let distance = nearest.sqrt();
        (if inside { -distance } else { distance }) - self.padding
    }

    pub fn clear(&self, from: Vector, to: Vector, mut radius: f64) -> bool {
        radius += self.padding;
        if from.x.min(to.x) > self.maximum.x + radius
            || from.x.max(to.x) < self.minimum.x - radius
            || from.y.min(to.y) > self.maximum.y + radius
            || from.y.max(to.y) < self.minimum.y - radius
        {
            return true;
        }
        let inner = self.inner_radius + radius;
        if self.inner_radius > 0.0
            && point_segment_distance_squared(Vector::ZERO, from, to) < inner * inner
        {
            return false;
        }
        let mut inside = false;
        let mut a = self.points[self.points.len() - 1];
        for &b in &self.points {
            if segment_distance_squared(from, to, a, b) < radius * radius {
                return false;
            }
            if crosses_ray(from, a, b) {
                inside = !inside;
            }
            a = b;
        }
        !inside
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureOptions {
    pub ship_id: i64,
    pub ignore_id: i64,
    pub target_id: i64,
    pub can_collect: bool,
    pub collecting: bool,
    pub following: bool,
    pub tick: u64,
    pub entity_count: usize,
    pub simulation_step: f64,
    pub decision_interval: f64,
    pub minimum_speed_squared: f64,
    pub linear_slop: f64,
}

type ObstacleBounds = (f64, Option<Arc<ObstacleGeometry>>);

#[derive(PartialEq, Eq)]
struct CraftBoundsKey {
    incarnation: u64,
    collision_source: u64,
    position: [u64; 2],
    rotation: u64,
    linear_slop: u64,
}

struct CachedCraftBounds {
    key: CraftBoundsKey,
    bounds: ObstacleBounds,
}

#[derive(Default)]
pub(crate) struct ObstacleGeometryCache {
    asteroids: hashbrown::HashMap<(i64, u64, u64), Arc<ObstacleGeometry>>,
    craft: hashbrown::HashMap<i64, [Option<CachedCraftBounds>; 2]>,
    craft_tick: Option<u64>,
}

impl ObstacleGeometryCache {
    pub(in crate::npc) fn prepare(&mut self, tick: u64, entity_count: usize) {
        if self.craft_tick != Some(tick) {
            self.craft_tick = Some(tick);
            self.craft.clear();
        }
        if self.asteroids.len() > entity_count * 2 + 32 {
            self.asteroids.clear();
        }
    }

    fn asteroid_geometry(&mut self, entity: &Entity) -> Option<Arc<ObstacleGeometry>> {
        let EntityKind::Asteroid(asteroid) = &entity.model else {
            return None;
        };
        let token = asteroid
            .geometry_revision()
            .map(|revision| (asteroid.object.id, entity.incarnation, revision));
        if let Some(geometry) = token.and_then(|token| self.asteroids.get(&token)) {
            return Some(Arc::clone(geometry));
        }
        let geometry = Arc::new(ObstacleGeometry::new(&asteroid.outline().points, 0.0)?);
        if let Some(token) = token {
            self.asteroids.insert(token, Arc::clone(&geometry));
        }
        Some(geometry)
    }

    pub(in crate::npc) fn bounds(
        &mut self,
        entity: &Entity,
        precise: bool,
        linear_slop: f64,
    ) -> ObstacleBounds {
        let calculate = || {
            let (radius, polygon) = physical_bounds(entity, precise, linear_slop);
            (radius, polygon.map(Arc::new))
        };
        let Some(source) = entity
            .model
            .craft()
            .and_then(|craft| craft.tracked_collision_source())
        else {
            return calculate();
        };
        let object = entity.model.object();
        let key = CraftBoundsKey {
            incarnation: entity.incarnation,
            collision_source: source,
            position: [object.position.x.to_bits(), object.position.y.to_bits()],
            rotation: object.rotation.to_bits(),
            linear_slop: linear_slop.to_bits(),
        };
        let entry = &mut self.craft.entry(object.id).or_default()[usize::from(precise)];
        if let Some(cached) = entry.as_ref().filter(|cached| cached.key == key) {
            return cached.bounds.clone();
        }
        let bounds = calculate();
        *entry = Some(CachedCraftBounds {
            key,
            bounds: bounds.clone(),
        });
        bounds
    }
}

#[derive(Default)]
pub struct ObstacleSnapshot {
    objects: Vec<Obstacle>,
    motion: HashMap<i64, MotionObservation>,
}

impl ObstacleSnapshot {
    pub(in crate::npc) fn capture<'a>(
        &mut self,
        options: CaptureOptions,
        entities: impl IntoIterator<Item = &'a Entity>,
        geometry: &mut ObstacleGeometryCache,
    ) -> &[Obstacle] {
        self.objects.clear();
        let limit = options.entity_count * 2 + 32;
        if self.motion.len() > limit {
            self.motion.clear();
        }
        for entity in entities {
            let object = entity.object();
            if object.id == options.ship_id
                || object.id == options.ignore_id
                || object.dead
                || object.buried
                || object.item && options.can_collect
            {
                continue;
            }
            let station = object.kind == "station";
            let asteroid = object.kind == "asteroid";
            let mut obstacle = Obstacle {
                entity_id: object.id,
                station,
                asteroid,
                velocity: object.velocity,
                spin: object.spin,
                ..Obstacle::circle(object.position, object.radius)
            };
            if asteroid {
                if !object.physics {
                    continue;
                }
                obstacle.polygon = geometry.asteroid_geometry(entity);
            } else {
                let precise = station
                    && (options.collecting || object.id == options.target_id && options.following);
                let (radius, polygon) = geometry.bounds(entity, precise, options.linear_slop);
                if radius == 0.0 {
                    continue;
                }
                obstacle.radius = if station && !precise {
                    radius.max(object.radius)
                } else {
                    radius
                };
                obstacle.physical_radius = if station { radius } else { 0.0 };
                // A rotating station can yield a degenerate hull with a small
                // fallback box. Route pickups around the full station in that case.
                obstacle.polygon =
                    polygon.filter(|hull| !options.collecting || hull.radius() >= radius);
            }
            if let Some(polygon) = &obstacle.polygon {
                obstacle.radius = obstacle.radius.max(polygon.radius());
                let (sin, cos) = (-object.rotation).sin_cos();
                obstacle.inverse_rotation = Some(RotValue { sin, cos });
            }
            let previous = self.motion.get(&object.id).copied();
            if previous.is_some()
                || object.velocity.length_squared() >= options.minimum_speed_squared
            {
                obstacle.acceleration = previous.map_or(Vector::ZERO, |previous| {
                    previous.acceleration_at(
                        object.velocity,
                        options.tick,
                        options.simulation_step,
                        options.decision_interval,
                    )
                });
                self.motion.insert(
                    object.id,
                    MotionObservation {
                        velocity: object.velocity,
                        acceleration: obstacle.acceleration,
                        tick: options.tick,
                    },
                );
            }
            self.objects.push(obstacle);
        }
        &self.objects
    }
}

pub fn physical_bounds<E: CollisionEntity>(
    entity: &E,
    outline: bool,
    linear_slop: f64,
) -> (f64, Option<ObstacleGeometry>) {
    let object = entity.object();
    let (sin, cos) = (-object.rotation).sin_cos();
    let inverse = RotValue { sin, cos };
    let mut vertices = Vec::new();
    let mut radius = 0.0_f64;
    let mut padding = 0.0_f64;
    entity.with_colliders(|colliders| {
        for collider in colliders
            .iter()
            .filter(|collider| collider.collides && collider.physical)
        {
            let center = inverse.rotate(collider.pose.position - object.position);
            if let Some(points) = collider.outline.filter(|outline| !outline.is_empty()) {
                let margin = collider.collision_margin.unwrap_or(2.0 * linear_slop);
                padding = padding.max(SQRT_2 * margin);
                let angle = collider.pose.rotation - object.rotation;
                let (sin, cos) = angle.sin_cos();
                let rotation = RotValue { sin, cos };
                for &[x, y] in points {
                    let point = Vector::new(x, y);
                    let local = if angle == 0.0 {
                        point
                    } else {
                        rotation.rotate(point)
                    } + center;
                    radius = radius.max(local.length() + margin);
                    if outline {
                        vertices.push(local);
                    }
                }
            } else {
                radius = radius.max(center.length() + collider.radius);
                if outline {
                    let outer = collider.radius / (PI / 8.0).cos();
                    for index in 0..8 {
                        let angle = (f64::from(index) + 0.5) * PI / 4.0;
                        let (sin, cos) = angle.sin_cos();
                        vertices.push(center.add_scaled(Vector::new(cos, sin), outer));
                    }
                }
            }
        }
    });
    if !outline || vertices.len() < 3 {
        return (radius, None);
    }
    let hull = PolygonShape::new(&vertices, Some(0.0), linear_slop);
    let points: Vec<_> = hull
        .base
        .vertices()
        .iter()
        .map(|point| [point.x, point.y])
        .collect();
    (radius, ObstacleGeometry::new(&points, padding))
}

pub const SIGHT_RANGE: f64 = 1500.0;

pub fn can_see<'a, E: CollisionEntity<Collider = ObjectCollider> + 'a>(
    ship: &Ship,
    other: &Ship,
    same_world_and_resident: bool,
    entities: impl IntoIterator<Item = &'a E>,
) -> bool {
    let origin = &ship.craft.object;
    let target = &other.craft.object;
    if origin.id == target.id
        || !same_world_and_resident
        || target.dead
        || other.craft.docked_to.is_some()
        || other.craft.transit_time != 0.0
    {
        return false;
    }
    let distance = origin.position.distance_squared(target.position);
    if distance <= 1000.0 * 1000.0 {
        return true;
    }
    if distance > SIGHT_RANGE * SIGHT_RANGE {
        return false;
    }
    clear_sight(origin.position, target.position, target.id, entities)
}

pub(in crate::npc) fn clear_sight<'a, E: CollisionEntity<Collider = ObjectCollider> + 'a>(
    from: Vector,
    to: Vector,
    target_id: i64,
    entities: impl IntoIterator<Item = &'a E>,
) -> bool {
    let direction = to - from;
    let length_squared = direction.length_squared();
    // Bound the points produced by the same arithmetic used to project onto
    // the segment, including a rounded far endpoint.
    let end = from + direction;
    let left = from.x.min(end.x);
    let right = from.x.max(end.x);
    let top = from.y.min(end.y);
    let bottom = from.y.max(end.y);
    for entity in entities {
        let object = entity.object();
        let station = object.kind == "station";
        if object.id == target_id
            || object.dead
            || object.buried
            || !station && object.kind != "asteroid" && object.kind != "jumpGate"
        {
            continue;
        }
        let position = object.position;
        let radius_squared = object.radius * object.radius;
        let horizontal_gap = (left - position.x).max(position.x - right);
        if horizontal_gap > 0.0 && horizontal_gap * horizontal_gap > radius_squared {
            continue;
        }
        let vertical_gap = (top - position.y).max(position.y - bottom);
        if vertical_gap > 0.0 && vertical_gap * vertical_gap > radius_squared {
            continue;
        }
        let nearest = if length_squared == 0.0 {
            from
        } else {
            let fraction = ((position - from).dot(direction) / length_squared).clamp(0.0, 1.0);
            from.add_scaled(direction, fraction)
        };
        if position.distance_squared(nearest) > radius_squared {
            continue;
        }
        let mut blocked = false;
        entity.with_colliders(|colliders| {
            blocked = colliders.iter().any(|collider| {
                !collider.pickup_point
                    && (collider.physical
                        || station && matches!(collider.user_data.part, ColliderPart::Hull(_)))
                    && blocks_sight(from, to, collider)
            });
        });
        if blocked {
            return false;
        }
    }
    true
}

fn blocks_sight(from: Vector, to: Vector, collider: &ColliderGeometry<'_, ObjectCollider>) -> bool {
    let (sin, cos) = (-collider.pose.rotation).sin_cos();
    let rotation = RotValue { sin, cos };
    let from = rotation.rotate(from - collider.pose.position);
    let to = rotation.rotate(to - collider.pose.position);
    let Some(outline) = collider.outline.filter(|outline| !outline.is_empty()) else {
        return point_segment_distance_squared(Vector::ZERO, from, to)
            <= collider.radius * collider.radius;
    };
    let mut inside = false;
    for (index, &[x, y]) in outline.iter().enumerate() {
        let [next_x, next_y] = outline[(index + 1) % outline.len()];
        let start = Vector::new(x, y);
        let end = Vector::new(next_x, next_y);
        if segment_crossing(from, to, start, end, 1e-9).is_some() {
            return true;
        }
        if crosses_ray(from, start, end) {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AsteroidDescription;
    use crate::simulation::asteroid::Asteroid;
    use crate::simulation::world::World;
    use crate::specs::Catalog;

    #[test]
    fn sector_geometry_is_shared_without_sharing_pilot_motion_or_reused_ids() {
        let mut world = World::new(25.0, Arc::new(Catalog::load().unwrap()));
        let asteroid = Asteroid::from_generated(
            world.ids.entity(),
            &AsteroidDescription {
                radius: 25.0,
                point_count: 6,
                ..Default::default()
            },
            &world.catalog,
            &mut world.outlines,
        );
        let mut rock = world.make_entity(EntityKind::Asteroid(Box::new(asteroid)), true);
        let mut cache = ObstacleGeometryCache::default();
        let mut capture = |pilot: &mut ObstacleSnapshot, rock: &Entity, tick| {
            let options = CaptureOptions {
                tick,
                entity_count: 1,
                simulation_step: 0.25,
                decision_interval: 0.5,
                ..Default::default()
            };
            cache.prepare(tick, 1);
            pilot.capture(options, [rock], &mut cache)[0].clone()
        };
        let mut pilot = ObstacleSnapshot::default();
        let outline = capture(&mut pilot, &rock, 10).polygon.unwrap();
        rock.model.object_mut().velocity = Vector::new(4.0, 0.0);
        assert_eq!(
            capture(&mut pilot, &rock, 11).acceleration,
            Vector::new(16.0, 0.0)
        );
        let other = capture(&mut ObstacleSnapshot::default(), &rock, 11);
        assert_eq!(other.acceleration, Vector::ZERO);
        assert!(Arc::ptr_eq(&outline, &other.polygon.unwrap()));

        // A different incarnation can have the same ID and geometry revision.
        let replacement = world.make_entity(rock.model, true);
        let current = capture(&mut pilot, &replacement, 11).polygon.unwrap();
        assert!(!Arc::ptr_eq(&outline, &current));
    }

    #[test]
    fn distance_limit_preserves_rotated_outline_padding() {
        let mut rock = Obstacle::circle(Vector::new(390_000.0, -270_000.0), 1.0);
        let outline = [[-10.0, -2.0], [10.0, -2.0], [10.0, 2.0], [-10.0, 2.0]];
        rock.polygon = ObstacleGeometry::new(&outline, 3.0).map(Arc::new);
        rock.inverse_rotation = Some(RotValue::new(-PI / 2.0));
        for (y, gap) in [(0.0, -5.0), (13.0, 0.0), (14.0, 1.0), (1000.0, 987.0)] {
            let point = rock.position + Vector::new(0.0, y);
            assert_eq!(rock.distance(point), gap);
            assert_eq!(rock.distance_below(point, 0.0), (gap < 0.0).then_some(gap));
            assert_eq!(rock.distance_below(point, gap), None);
            assert_eq!(rock.distance_below(point, gap.next_up()), Some(gap));
        }
    }
}
