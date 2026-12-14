//! Shared search light geometry for illuminated asteroid seams.

use crate::objects::ship::Ship;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::asteroid_geometry::{AsteroidSegment, center_of};
use crate::simulation::geometry::rotate_point;
use crate::specs::{Catalog, Point};
use crate::utilities::vector::Vector;

pub(crate) struct SearchBeam {
    pub(crate) offset: Vector,
    reach: f64,
    spread: f64,
    corner: f64,
    pub(crate) active: bool,
}

fn first_light_crossing(
    origin: Vector,
    direction: Vector,
    outline: &[Point],
) -> Option<(f64, Vector)> {
    outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .filter_map(|(&a, &b)| {
            let start = Vector::new(a[0], a[1]);
            let edge = Vector::new(b[0], b[1]) - start;
            let denom = direction.cross(edge);
            if denom == 0.0 {
                return None;
            }
            let offset = start - origin;
            let along = offset.cross(direction) / denom;
            let distance = offset.cross(edge) / denom;
            ((0.0..=1.0).contains(&along) && distance >= 1e-4).then(|| {
                let normal = Vector::new(-edge.y, edge.x).normalized() * denom.signum();
                (distance, normal)
            })
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The cone gives the nominal footprint. The first face must admit the ray,
/// or a beam aimed along a shallow edge cannot reveal material inside it.
fn light_enters_rock(origin: Vector, seam: Vector, outline: &[Point], minimum_facing: f64) -> bool {
    let offset = seam - origin;
    let direction = offset.normalized();
    first_light_crossing(origin, direction, outline).is_some_and(|(distance, normal)| {
        distance <= offset.length() && -direction.dot(normal) >= minimum_facing
    })
}

impl SearchBeam {
    pub(crate) fn in_range(&self, origin: Vector, rock: &Asteroid) -> bool {
        !rock.object.dead
            && !rock.exposed_contents()
            && origin.distance_squared(rock.object.position)
                <= (self.reach + rock.object.radius).powi(2)
    }

    // Check range before asking for segments, which are generated lazily.
    pub(crate) fn illuminated<'a>(
        &'a self,
        origin: Vector,
        rotation: f64,
        rock: &'a Asteroid,
        catalog: &'a Catalog,
        clear_view: impl Fn(Vector, Vector, i64) -> bool + 'a,
    ) -> impl Iterator<Item = (Vector, &'a AsteroidSegment)> + 'a {
        let local_origin = rotate_point(origin - rock.object.position, -rock.object.rotation);
        let heading = rotation - rock.object.rotation;
        rock.segments()
            .into_iter()
            .flatten()
            .filter_map(move |part| {
                let local = center_of(&part.outline);
                let beam = rotate_point(local - local_origin, -heading);
                (inside_beam(beam, self.reach, self.spread, self.corner)
                    && light_enters_rock(
                        local_origin,
                        local,
                        &rock.outline().points,
                        catalog.simulation.minimum_asteroid_light_facing,
                    )
                    && clear_view(
                        origin,
                        rock.object.position + rotate_point(local, rock.object.rotation),
                        rock.object.id,
                    ))
                .then_some((local, part))
            })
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
            corner: light.spec.corner,
            active: beam.activation_progress > 0.5,
        })
    })
}

// The search light has straight sides and clipped corners at its far end.
fn inside_beam(point: Vector, reach: f64, spread: f64, corner: f64) -> bool {
    let shoulder = reach - corner;
    if point.x <= 0.0 || point.x > reach || shoulder <= 0.0 {
        return false;
    }
    let width = if point.x < shoulder {
        spread * point.x / shoulder
    } else {
        spread - (point.x - shoulder)
    };
    point.y.abs() <= width
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_search_light_reveals_ore_on_entry_and_leaves_grazing_faces_dark() {
        let catalog = Catalog::load().unwrap();
        let front = [[100.0, -50.0], [180.0, -50.0], [180.0, 50.0], [100.0, 50.0]];
        let tangent = [[-200.0, 20.0], [400.0, 20.0], [400.0, 30.0], [-200.0, 30.0]];
        let center = Vector::new(145.0, 25.0);
        assert!(inside_beam(center, 200.0, 45.0, 10.0));
        let facing = catalog.simulation.minimum_asteroid_light_facing;
        assert!(light_enters_rock(Vector::ZERO, center, &front, facing));
        assert!(!light_enters_rock(Vector::ZERO, center, &tangent, facing));
    }

    #[test]
    fn scan_uses_the_lamp_footprint_including_its_clipped_tip() {
        let lit = |x, y| inside_beam(Vector::new(x, y), 100.0, 12.0, 4.0);
        assert!(lit(48.0, 6.0));
        assert!(!lit(48.0, 6.1));
        assert!(lit(100.0, -8.0));
        assert!(!lit(100.0, -8.1));
        assert!(!lit(101.0, 0.0));
        assert!(!lit(-5.0, 0.0));
    }

    #[test]
    fn sweep_checks_range_from_the_installed_lamp() {
        let beam = SearchBeam {
            offset: Vector::new(15.0, -8.0),
            reach: 400.0,
            spread: 35.0,
            corner: 10.0,
            active: true,
        };
        let offset = Vector::new(320.0, 80.0);
        let heading = beam.heading_for(offset).unwrap();
        let point = rotate_point(offset, -heading) - beam.offset;
        assert!(point.y.abs() < 1e-8);
        assert!(inside_beam(point, beam.reach, beam.spread, beam.corner));
        assert!(beam.heading_for(Vector::new(435.0, 0.0)).is_none());
    }
}
