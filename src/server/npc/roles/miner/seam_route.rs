//! Find exposed entrances to a known ore seam through connected segments.

use std::collections::HashMap;

use crate::simulation::asteroid_geometry::{AsteroidSegment, center_of};
use crate::specs::Point;
use crate::utilities::vector::Vector;

type Edge = ([u64; 2], [u64; 2]);

fn edge_key(a: Point, b: Point) -> Edge {
    let key = |point: Point| point.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
    let (a, b) = (key(a), key(b));
    (a.min(b), a.max(b))
}

fn segment_edges(segment: &AsteroidSegment) -> impl Iterator<Item = (Point, Point)> {
    let points = &segment.outline.points;
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

pub(super) fn ore_entrances(
    segments: &[AsteroidSegment],
    ore: Vector,
    damage_rate: f64,
) -> Option<Vec<(Vector, Vector, f64)>> {
    let goal = segments
        .iter()
        .position(|part| center_of(&part.outline).distance_squared(ore) < 1e-8)?;
    let mut edge_owners: HashMap<Edge, Vec<usize>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        for (a, b) in segment_edges(segment) {
            edge_owners.entry(edge_key(a, b)).or_default().push(index);
        }
    }
    let work = |index: usize| 68.0 + 50.0 * segments[index].health.max(0.0) / damage_rate.max(1.0);
    let mut cost = vec![f64::INFINITY; segments.len()];
    let mut visited = vec![false; segments.len()];
    cost[goal] = work(goal);
    // Working backward from the known segment gives the cost of a cut at
    // every outside edge, even when the easiest route bends inside the rock.
    while let Some((index, distance)) = cost
        .iter()
        .copied()
        .enumerate()
        .filter(|&(index, distance)| !visited[index] && distance.is_finite())
        .min_by(|a, b| a.1.total_cmp(&b.1))
    {
        visited[index] = true;
        for (a, b) in segment_edges(&segments[index]) {
            for &neighbor in &edge_owners[&edge_key(a, b)] {
                cost[neighbor] = cost[neighbor].min(distance + work(neighbor));
            }
        }
    }
    Some(
        segments
            .iter()
            .enumerate()
            .flat_map(|(index, segment)| {
                let distance = cost[index];
                let owners = &edge_owners;
                segment_edges(segment).filter_map(move |(a, b)| {
                    (distance.is_finite() && owners[&edge_key(a, b)].len() == 1).then_some((
                        Vector::new(a[0], a[1]),
                        Vector::new(b[0], b[1]),
                        distance,
                    ))
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::polygon::ShapeOutline;

    #[test]
    fn an_entrance_must_share_a_chain_of_edges_with_the_ore() {
        let square = |x, y, health| AsteroidSegment {
            contents: Vec::new(),
            health,
            max_health: health,
            mass: 1.0,
            outline: ShapeOutline {
                points: vec![[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]],
                edges: None,
            },
        };
        let parts = [
            square(0.0, 0.0, 10.0),
            square(1.0, 0.0, 1.0),
            square(0.0, 1.0, 50.0),
            square(2.0, 1.0, 1.0),
        ];
        let entrances = ore_entrances(&parts, Vector::new(0.5, 0.5), 10.0).unwrap();
        assert_eq!(entrances.len(), 8);
        let cost_at = |point| {
            entrances
                .iter()
                .find(|&&(a, b, _)| (a + b) * 0.5 == point)
                .unwrap()
                .2
        };
        assert!(cost_at(Vector::new(2.0, 0.5)) < cost_at(Vector::new(0.5, 2.0)));
        assert!(cost_at(Vector::new(0.0, 0.5)) < cost_at(Vector::new(2.0, 0.5)));
    }
}
