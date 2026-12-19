//! Lamp-local counterpart of client/utilities/prism.ts. Opaque objects
//! stop a ray. Only the first rock's interior can reveal buried items.

use crate::collision::Aabb;
use crate::simulation::geometry::direction_of;
use crate::specs::Simulation;
use crate::utilities::vector::Vector;
use smallvec::SmallVec;

#[derive(Clone, Copy)]
pub(super) enum Surface {
    Asteroid(i64),
    Object(i64),
    LampShip,
}

pub(super) struct Polygon {
    surface: Surface,
    pub bounds: Aabb,
    pub points: Vec<Vector>,
}

fn bounds_of(points: &[Vector]) -> Aabb {
    points.iter().fold(Aabb::EMPTY, |bounds, &point| {
        bounds.combine(Aabb {
            lower_bound: point,
            upper_bound: point,
        })
    })
}

impl Polygon {
    pub fn new(surface: Surface, points: Vec<Vector>) -> Self {
        let bounds = bounds_of(&points);
        Self {
            surface,
            bounds,
            points,
        }
    }

    // As in rayAt, skip edges when the ray misses either slab before
    // reaching the closest obstruction found so far.
    fn intersects(&self, dir: Vector, nearest: f64, inset: f64) -> bool {
        let low = self.bounds.lower_bound;
        let high = self.bounds.upper_bound;
        let near = (low.x / dir.x).max(0.0);
        let far = (high.x / dir.x).min(nearest);
        if far + inset < near {
            return false;
        }
        if dir.y == 0.0 {
            return low.y <= 0.0 && high.y >= 0.0;
        }
        let a = low.y / dir.y;
        let b = high.y / dir.y;
        a.min(b) <= far + inset && a.max(b) >= near - inset
    }
}

#[derive(Default)]
pub(super) struct Hits {
    pub objects: SmallVec<[i64; 4]>,
    pub slices: Vec<Slice>,
}

struct Crossing {
    distance: f64,
    normal: Vector,
    face: usize,
}

fn cross(points: &[Vector], from: Vector, dir: Vector, inset: f64) -> Option<Crossing> {
    let mut nearest = f64::INFINITY;
    let mut hit = None;
    for (face, &start) in points.iter().enumerate() {
        let edge = points[(face + 1) % points.len()] - start;
        let denom = dir.cross(edge);
        if denom == 0.0 {
            continue;
        }
        let offset = start - from;
        let along = offset.cross(dir) / denom;
        let distance = offset.cross(edge) / denom;
        if !(0.0..=1.0).contains(&along) || distance < inset || distance >= nearest {
            continue;
        }
        nearest = distance;
        hit = Some(Crossing {
            distance,
            face,
            normal: Vector::new(-edge.y, edge.x) * denom.signum(),
        });
    }
    hit
}

struct Ray {
    polygon: usize,
    rock: i64,
    entry: Vector,
    exit: Vector,
    face: usize,
}

fn trace(
    polygons: &[Polygon],
    dir: Vector,
    range: f64,
    rules: &Simulation,
    objects: &mut SmallVec<[i64; 4]>,
) -> Option<Ray> {
    let mut nearest = range;
    let mut hit = None;
    for (index, polygon) in polygons.iter().enumerate() {
        if polygon.intersects(dir, nearest, rules.search_light_inset)
            && let Some(entry) = cross(&polygon.points, Vector::ZERO, dir, rules.search_light_inset)
            && entry.distance < nearest
        {
            nearest = entry.distance;
            hit = Some((index, entry.normal));
        }
    }
    let (polygon, normal) = hit?;
    let hit = &polygons[polygon];
    let rock = match hit.surface {
        Surface::Asteroid(id) => id,
        Surface::LampShip => return None,
        Surface::Object(id) => {
            if !objects.contains(&id) {
                objects.push(id);
            }
            return None;
        }
    };
    let normal = normal.normalized();
    let facing = -dir.dot(normal);
    if facing < rules.minimum_asteroid_light_facing {
        return None;
    }
    let eta = 1.0 / rules.asteroid_refractive_index;
    let sideways = eta * eta * (1.0 - facing * facing).max(0.0);
    let into = dir * eta + normal * (eta * facing - (1.0 - sideways).sqrt());
    let entry = dir * nearest;
    let out = cross(&hit.points, entry, into, rules.search_light_inset)?;
    Some(Ray {
        polygon,
        rock,
        entry,
        exit: entry.add_scaled(into, out.distance),
        face: out.face,
    })
}

fn joins(points: &[Vector], mut a: usize, mut b: usize) -> bool {
    if a == b {
        return true;
    }
    let n = points.len();
    if (a + 1) % n != b {
        std::mem::swap(&mut a, &mut b);
    }
    if (a + 1) % n != b {
        return false;
    }
    let before = points[b] - points[a];
    let after = points[(b + 1) % n] - points[b];
    before.cross(after) >= -1e-8 * before.length() * after.length()
}

pub(super) struct Slice {
    pub rock: i64,
    bounds: Aabb,
    strips: [Vec<Vector>; 2],
}

impl Slice {
    fn new(rock: i64, run: &[Ray]) -> Self {
        let first = &run[0];
        let last = &run[run.len() - 1];
        let through = run
            .iter()
            .fold(Vector::ZERO, |sum, ray| sum + (ray.exit - ray.entry))
            .normalized();
        let side = Vector::new(-through.y, through.x);
        let mut span = last.exit - first.exit;
        let feed = (last.entry - first.entry).dot(side);
        let mut width = span.dot(side);
        if width * feed < 0.0 {
            span = -span;
            width = -width;
        }
        if width.abs() < feed.abs() {
            span = if width == 0.0 {
                side * feed
            } else {
                span * (feed / width)
            };
        }
        let middle = (last.exit + first.exit) * 0.5;
        let near = run.iter().map(|ray| ray.entry);
        let far = [middle + span * 0.5, middle - span * 0.5];
        let interior: Vec<_> = near
            .clone()
            .chain(run.iter().rev().map(|ray| ray.exit))
            .collect();
        Self {
            rock,
            bounds: bounds_of(&interior).combine(bounds_of(&far)),
            strips: [interior, near.chain(far).collect()],
        }
    }

    // When the center is dark, a sliver is visible if a strip edge runs
    // through the painted silhouette. Reject tangencies with zero area.
    pub fn overlaps<'a>(
        &self,
        point: Vector,
        radius: f64,
        outline: impl Fn() -> &'a [Vector],
    ) -> bool {
        let extent = Vector::new(radius, radius);
        if !self.bounds.overlaps(Aabb {
            lower_bound: point - extent,
            upper_bound: point + extent,
        }) {
            return false;
        }
        self.strips.iter().any(|strip| {
            let mut a = strip[strip.len() - 1];
            for &b in strip {
                let edge = b - a;
                let length = edge.length_squared();
                if length > 0.0 {
                    let t = ((point - a).dot(edge) / length).clamp(0.0, 1.0);
                    if a.add_scaled(edge, t).distance_squared(point) < radius * radius {
                        let points = outline();
                        if points.is_empty() || crosses_body(a, b, points) {
                            return true;
                        }
                    }
                }
                a = b;
            }
            false
        })
    }

    pub fn winding(&self, point: Vector) -> i32 {
        if !self.bounds.contains(Aabb {
            lower_bound: point,
            upper_bound: point,
        }) {
            return 0;
        }
        let mut winding = 0;
        for strip in &self.strips {
            let mut a = strip[strip.len() - 1];
            for &b in strip {
                if (a.y > point.y) != (b.y > point.y)
                    && point.x < a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y)
                {
                    winding += if b.y > a.y { 1 } else { -1 };
                }
                a = b;
            }
        }
        winding
    }
}

// Clip the strip edge to each inward half-plane of the convex ore model.
fn crosses_body(a: Vector, b: Vector, outline: &[Vector]) -> bool {
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    let mut p = outline[outline.len() - 1];
    for &q in outline {
        let side = q - p;
        let from = side.cross(a - p);
        let to = side.cross(b - p);
        if from <= 0.0 && to <= 0.0 {
            return false;
        }
        if from <= 0.0 {
            start = start.max(from / (from - to));
        }
        if to <= 0.0 {
            end = end.min(from / (from - to));
        }
        if start >= end {
            return false;
        }
        p = q;
    }
    true
}

pub(super) fn trace_beam(
    polygons: &[Polygon],
    reach: f64,
    spread: f64,
    rules: &Simulation,
) -> Hits {
    let mut result = Hits::default();
    if polygons
        .iter()
        .all(|p| matches!(p.surface, Surface::LampShip))
    {
        return result;
    }
    let edge = spread.atan2(reach);
    let range = reach.hypot(spread);
    let intervals = rules.search_light_intervals;
    let mut run: Vec<Ray> = Vec::new();
    let fan = (0..=intervals).map(|i| {
        let angle = edge * (2.0 * i as f64 / intervals as f64 - 1.0);
        trace(
            polygons,
            direction_of(angle),
            range,
            rules,
            &mut result.objects,
        )
    });
    for ray in fan.chain([None]) {
        if let Some(last) = run.last()
            && !ray.as_ref().is_some_and(|next| {
                last.polygon == next.polygon
                    && joins(&polygons[last.polygon].points, last.face, next.face)
            })
        {
            if run.len() > 1 {
                result.slices.push(Slice::new(last.rock, &run));
            }
            run.clear();
        }
        if let Some(ray) = ray {
            run.push(ray);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::{Catalog, ItemSilhouette, Point};

    #[derive(serde::Deserialize)]
    struct Item {
        shape: ItemSilhouette,
        cases: Vec<(Point, f64, bool)>,
    }

    #[derive(serde::Deserialize)]
    struct Sample {
        name: String,
        outline: Vec<Point>,
        blocker: Option<Vec<Point>>,
        front: Option<Vec<Point>>,
        #[serde(default)]
        items: Vec<Item>,
        rows: Vec<String>,
    }

    #[test]
    fn only_the_first_opaque_object_receives_the_direct_beam() {
        let catalog = Catalog::load().unwrap();
        let panel = |x, surface| {
            Polygon::new(
                surface,
                vec![
                    Vector::new(x, -20.0),
                    Vector::new(x + 5.0, -20.0),
                    Vector::new(x + 5.0, 20.0),
                    Vector::new(x, 20.0),
                ],
            )
        };
        let mut scene = vec![
            panel(80.0, Surface::Object(1)),
            panel(55.0, Surface::Object(2)),
        ];
        let trace = |scene: &[Polygon]| trace_beam(scene, 100.0, 20.0, &catalog.simulation);
        assert_eq!(trace(&scene).objects.as_slice(), &[2]);
        scene.push(panel(30.0, Surface::Asteroid(3)));
        let hits = trace(&scene);
        assert_eq!(hits.slices[0].rock, 3);
        assert!(hits.objects.is_empty());
    }

    #[test]
    fn interior_matches_client_prism() {
        let catalog = Catalog::load().unwrap();
        let samples: Vec<Sample> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/search-light.json"
        )))
        .unwrap();
        for sample in samples {
            let polygon = |points: Vec<Point>, surface| {
                Polygon::new(
                    surface,
                    points.into_iter().map(|[x, y]| Vector::new(x, y)).collect(),
                )
            };
            let mut polygons = vec![polygon(sample.outline, Surface::Asteroid(1))];
            if let Some(blocker) = sample.blocker {
                polygons.push(polygon(blocker, Surface::Object(3)));
            }
            let two_rocks = sample.front.is_some();
            if let Some(front) = sample.front {
                polygons.push(polygon(front, Surface::Asteroid(2)));
            }
            let interior = trace_beam(&polygons, 100.0, 20.0, &catalog.simulation).slices;
            for Item { shape, cases } in sample.items {
                for ([x, y], degrees, lit) in cases {
                    let point = Vector::new(x, y);
                    let outline =
                        super::super::transform(&shape.points, point, degrees.to_radians());
                    let overlaps = interior
                        .iter()
                        .any(|slice| slice.overlaps(point, shape.radius, || &outline));
                    assert_eq!(
                        overlaps, lit,
                        "{} at {x},{y} rotated {degrees}",
                        sample.name
                    );
                }
            }
            if two_rocks {
                assert!(
                    interior
                        .iter()
                        .any(|slice| slice.rock == 2 && slice.winding(Vector::new(30.0, 0.0)) != 0)
                );
                assert!(!interior.iter().any(|slice| slice.rock == 1));
            }
            for (i, row) in sample.rows.iter().enumerate() {
                let x = 55.0 + i as f64 * 10.0;
                let actual: String = (-10..=10)
                    .map(|y| {
                        let point = Vector::new(x, f64::from(y) * 2.0);
                        if interior
                            .iter()
                            .filter(|slice| slice.rock == 1)
                            .map(|slice| slice.winding(point))
                            .sum::<i32>()
                            != 0
                        {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect();
                assert_eq!(&actual, row, "{} at {x}", sample.name);
            }
        }
    }
}
