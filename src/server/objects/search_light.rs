//! Shared search light geometry for directly lit objects and buried ore.

use crate::collision::Aabb;
use crate::gameplay::collision_world::{ColliderPart, CollisionEntity};
use crate::objects::ship::Ship;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::asteroid_geometry::{AsteroidSegment, buried_item_rotation, center_of};
use crate::simulation::geometry::{direction_of, rotate_point};
use crate::simulation::world::{EntityKind, World};
use crate::specs::{Catalog, Point};
use crate::utilities::vector::Vector;
use crate::utilities::vector_math::RotValue;
use std::cell::LazyCell;
use std::f64::consts::TAU;

pub(crate) mod coverage;
mod prism;
use prism::{Hits, Polygon, Surface};

fn rotation(angle: f64) -> RotValue {
    let (sin, cos) = angle.sin_cos();
    RotValue { sin, cos }
}

fn transform(points: &[Point], center: Vector, angle: f64) -> Vec<Vector> {
    let rotation = rotation(angle);
    points
        .iter()
        .map(|&[x, y]| center + rotation.rotate(Vector::new(x, y)))
        .collect()
}

pub(crate) struct SearchBeam {
    pub(crate) offset: Vector,
    reach: f64,
    spread: f64,
    pub(crate) active: bool,
}

pub(crate) struct Illumination {
    ship_position: Vector,
    rotation: f64,
    offset: Vector,
    hits: Hits,
}

impl Illumination {
    pub(crate) fn reaches(&self, rock: &Asteroid) -> bool {
        !rock.exposed_contents()
            && self
                .hits
                .slices
                .iter()
                .any(|slice| slice.rock == rock.object.id)
    }

    pub(crate) fn hits(&self, target: &EntityKind) -> bool {
        match target {
            EntityKind::Asteroid(rock) => self.reaches(rock),
            _ => self.hits.objects.contains(&target.object().id),
        }
    }

    fn lamp_coordinates(&self, rock: &Asteroid) -> impl Fn(Vector) -> Vector {
        let object = &rock.object;
        let to_world = rotation(object.rotation);
        let to_ship = rotation(-self.rotation);
        move |local| {
            let position = object.position + to_world.rotate(local);
            to_ship.rotate(position - self.ship_position) - self.offset
        }
    }

    fn contains(&self, rock: i64, point: Vector) -> bool {
        self.hits
            .slices
            .iter()
            .filter(|slice| slice.rock == rock)
            .map(|slice| slice.winding(point))
            .sum::<i32>()
            != 0
    }

    // A partial obstruction can split one illuminated rock into several strips.
    pub(crate) fn rock_ids(&self) -> impl Iterator<Item = i64> + '_ {
        let slices = &self.hits.slices;
        slices.iter().enumerate().filter_map(|(i, slice)| {
            (!slices[..i].iter().any(|earlier| earlier.rock == slice.rock)).then_some(slice.rock)
        })
    }

    pub(crate) fn illuminated<'a>(
        &'a self,
        rock: &'a Asteroid,
        catalog: &'a Catalog,
    ) -> impl Iterator<Item = (Vector, &'a AsteroidSegment)> + 'a {
        let object = &rock.object;
        let project = self.lamp_coordinates(rock);
        rock.segments()
            .into_iter()
            .flatten()
            .filter_map(move |part| {
                let local = center_of(&part.outline);
                let point = project(local);
                let visible = self.contains(object.id, point)
                    || part.contents.iter().enumerate().any(|(index, &resource)| {
                        let Some(shape) = catalog.item_silhouettes.get(resource as usize) else {
                            return false;
                        };
                        let outline = LazyCell::new(|| {
                            let angle = buried_item_rotation(&part.outline, index)
                                + object.rotation
                                - self.rotation;
                            transform(&shape.points, point, angle)
                        });
                        self.hits.slices.iter().any(|slice| {
                            slice.rock == object.id
                                && slice.overlaps(point, shape.radius, || &outline)
                        })
                    });
                visible.then_some((local, part))
            })
    }
}

impl SearchBeam {
    pub(crate) fn maximum_distance(&self) -> f64 {
        self.offset.length() + self.reach.hypot(self.spread)
    }

    pub(crate) fn trace(&self, ship: &Ship, world: &World) -> Illumination {
        let owner = &ship.craft.object;
        let lens = owner.position + rotate_point(self.offset, owner.rotation);
        let to_ship = rotation(-owner.rotation);
        let local = |p| to_ship.rotate(p - owner.position) - self.offset;
        let range = self.reach.hypot(self.spread);
        let bounds = Aabb {
            lower_bound: Vector::new(0.0, -self.spread),
            upper_bound: Vector::new(range, self.spread),
        };
        let near = |p: Vector, radius: f64| {
            p.x >= -radius && p.x <= range + radius && p.y.abs() <= self.spread + radius
        };
        let rules = &world.catalog.simulation;
        let filter = world.catalog.item_specs["amethyst"].resource;
        let mut polygons = Vec::new();
        let mut hull = Vec::new();
        for entity in world.entities() {
            let object = entity.model.object();
            if object.dead
                || object.buried
                || !object.physics
                || (object.item && object.resource == Some(filter))
                || object.position.distance_squared(lens) > (range * 2.0 + object.radius).powi(2)
            {
                continue;
            }
            if let EntityKind::Asteroid(rock) = &entity.model {
                // The cached extent includes rounded vertices outside the
                // nominal radius. Fragments still need their exact polygon.
                let center = local(object.position);
                if rock
                    .uncut_extent()
                    .is_some_and(|radius| !near(center, radius))
                {
                    continue;
                }
                let points = transform(
                    &rock.outline().points,
                    center,
                    object.rotation - owner.rotation,
                );
                let polygon = Polygon::new(Surface::Asteroid(object.id), points);
                if polygon.bounds.overlaps(bounds) {
                    polygons.push(polygon);
                }
                continue;
            }
            entity.with_colliders(|colliders| {
                for collider in colliders {
                    if !collider.physical
                        || collider.pickup_point
                        || collider.user_data.dock_segment
                    {
                        continue;
                    }
                    let center = local(collider.pose.position);
                    if !near(center, collider.radius) {
                        continue;
                    }
                    let angle = collider.pose.rotation - owner.rotation;
                    let points = match collider.outline.filter(|points| !points.is_empty()) {
                        Some(points) => transform(points, center, angle),
                        None => (0..32)
                            .map(|i| {
                                center
                                    + rotate_point(
                                        direction_of(f64::from(i) * TAU / 32.0) * collider.radius,
                                        angle,
                                    )
                            })
                            .collect(),
                    };
                    let mut inside = false;
                    if object.id == owner.id {
                        let mut crossings = Vec::new();
                        for (i, &a) in points.iter().enumerate() {
                            let b = points[(i + 1) % points.len()];
                            if (a.y > 0.0) != (b.y > 0.0) {
                                let x = a.x - (b.x - a.x) * a.y / (b.y - a.y);
                                if x > 0.0 {
                                    inside = !inside;
                                }
                                crossings.push(x);
                            }
                        }
                        if matches!(collider.user_data.part, ColliderPart::Hull(_)) {
                            crossings.sort_by(f64::total_cmp);
                            for &[start, end] in crossings.as_chunks::<2>().0 {
                                hull.push((start, end, polygons.len()));
                            }
                        }
                    }
                    let surface = if object.id == owner.id {
                        Surface::LampShip
                    } else {
                        Surface::Object(object.id)
                    };
                    polygons.push(Polygon::new(
                        surface,
                        if inside { Vec::new() } else { points },
                    ));
                }
            });
        }
        // Ignore the connected housing around an embedded lens, including
        // adjacent hull segments, until the centerline reaches open space.
        hull.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut exit: f64 = 0.0;
        for (start, end, index) in hull {
            if end <= 0.0 {
                continue;
            }
            let limit = if exit == 0.0 {
                0.0
            } else {
                exit + rules.search_light_inset
            };
            if start > limit {
                break;
            }
            exit = exit.max(end);
            polygons[index].points.clear();
        }
        polygons.retain(|p| !p.points.is_empty() && p.bounds.overlaps(bounds));
        Illumination {
            ship_position: owner.position,
            rotation: owner.rotation,
            offset: self.offset,
            hits: prism::trace_beam(&polygons, self.reach, self.spread, rules),
        }
    }

    pub(crate) fn heading_for(&self, offset: Vector) -> Option<f64> {
        let distance = offset.length();
        if distance <= self.offset.y.abs() {
            return None;
        }
        let offset_angle = (self.offset.y / distance).asin();
        let projected = distance * offset_angle.cos() - self.offset.x;
        (projected > 0.0 && projected < self.reach - 2.0)
            .then(|| offset.y.atan2(offset.x) - offset_angle)
    }
}

pub(crate) fn search_beams(ship: &Ship) -> impl Iterator<Item = SearchBeam> + '_ {
    ship.craft.mounts.iter().filter_map(|mount| {
        let light = mount.module.as_ref().filter(|module| {
            module.spec.behavior == "searchLight"
                && mount.health >= 1.0
                && ship.craft.hulls[mount.hull].present
        })?;
        let beam = light.parts.last()?;
        Some(SearchBeam {
            offset: beam.position,
            reach: light.spec.reach,
            spread: light.spec.spread,
            active: beam.activation_progress > 0.5,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sweep_checks_range_from_the_installed_lamp() {
        let beam = SearchBeam {
            offset: Vector::new(15.0, -8.0),
            reach: 400.0,
            spread: 35.0,
            active: true,
        };
        let offset = Vector::new(320.0, 80.0);
        let heading = beam.heading_for(offset).unwrap();
        let point = rotate_point(offset, -heading) - beam.offset;
        assert!(point.y.abs() < 1e-8);
        assert!(point.x > 0.0 && point.x < beam.reach);
        assert!(beam.heading_for(Vector::new(435.0, 0.0)).is_none());
    }
}
