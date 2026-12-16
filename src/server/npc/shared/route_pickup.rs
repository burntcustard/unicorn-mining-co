//! Order item visits and estimate time through a pickup route.

use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::steering::heading_error;
use crate::simulation::game_object::GameObject;
use crate::utilities::vector::Vector;

pub fn pickup_departure(ship: ShipMotion, position: Vector) -> f64 {
    let offset = position - ship.position;
    let maximum = ship.maximum_speed.max(1.0);
    let mut duration = offset.length() / maximum;
    duration += 2.0 * (ship.velocity.length() - ship.velocity.dot(offset.normalized()))
        / (ship.drag.max(0.001) * maximum);
    if ship.maximum_turn_rate > 0.0 {
        duration +=
            heading_error(offset.y.atan2(offset.x) - ship.rotation).abs() / ship.maximum_turn_rate;
    }
    duration
}

pub(in crate::npc) fn pickup_departure_time(
    ship: ShipMotion,
    predicted: &GameObject,
    destinations: &[Vector],
) -> f64 {
    let future = ShipMotion {
        position: predicted.position,
        velocity: predicted.velocity,
        rotation: predicted.rotation,
        ..ship
    };
    destinations
        .iter()
        .map(|&position| pickup_departure(future, position))
        .reduce(f64::min)
        .unwrap_or(0.0)
}

pub(in crate::npc) struct PickupRoute {
    pub items: Vec<usize>,
    pub entry: Vec<f64>,
    pub travel_times: Vec<Vec<f64>>,
    pub exit: Vec<f64>,
}

impl PickupRoute {
    pub(in crate::npc) fn order(&self, prices: Option<&[f64]>, value_weight: f64) -> Vec<usize> {
        shortest_pickup_order(
            &self.items,
            &self.entry,
            &self.travel_times,
            &self.exit,
            prices,
            value_weight,
        )
    }
}

fn shortest_pickup_order(
    items: &[usize],
    entry: &[f64],
    travel_times: &[Vec<f64>],
    end: &[f64],
    prices: Option<&[f64]>,
    value_weight: f64,
) -> Vec<usize> {
    let poses = entry.len();
    let full = items.iter().fold(0_usize, |mask, &item| mask | (1 << item));
    let mut weights = vec![1.0; full + 1];
    // Every item left outside can drift away or be lost to an interrupted
    // collection pass. Compare earlier catches even when they all sell for
    // the same price, while still counting the time to finish the route.
    let total = prices.map_or(f64::from(full.count_ones()), |prices| {
        prices
            .iter()
            .enumerate()
            .filter(|(item, _)| full & (1 << item) != 0)
            .map(|(_, price)| price)
            .sum()
    });
    weights[0] += value_weight;
    for visited in 1..=full {
        let index = visited.trailing_zeros() as usize;
        let value = prices.map_or(1.0, |prices| prices[index]);
        weights[visited] = weights[visited ^ (1 << index)] - value_weight * value / total.max(1.0);
    }
    let mut times = vec![f64::INFINITY; (full + 1) * poses];
    let mut from = vec![None; times.len()];
    for (index, &time) in entry.iter().enumerate() {
        times[(1 << items[index]) * poses + index] = time * weights[0];
    }
    let mut remaining = Vec::with_capacity(poses);
    for (visited, &weight) in weights.iter().enumerate().take(full).skip(1) {
        // Every arrival at this set has the same unvisited destinations.
        remaining.clear();
        for (next, &item) in items.iter().enumerate() {
            let bit = 1 << item;
            if visited & bit == 0 {
                remaining.push((next, (visited | bit) * poses + next));
            }
        }
        for last in 0..poses {
            let time = times[visited * poses + last];
            if !time.is_finite() {
                continue;
            }
            for &(next, joint) in &remaining {
                let travel_time = travel_times[last][next];
                let arrival = time + travel_time * weight;
                if arrival < times[joint] {
                    times[joint] = arrival;
                    from[joint] = Some(last);
                }
            }
        }
    }
    let last = (0..poses)
        .min_by(|&a, &b| {
            (times[full * poses + a] + end[a]).total_cmp(&(times[full * poses + b] + end[b]))
        })
        .filter(|&last| times[full * poses + last].is_finite() && end[last].is_finite());
    let mut order = Vec::with_capacity(full.count_ones() as usize);
    let mut visited = full;
    let mut last = last;
    while let Some(index) = last {
        order.push(items[index]);
        last = from[visited * poses + index];
        visited ^= 1 << items[index];
    }
    order.reverse();
    order
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn a_long_pickup_order_brings_the_more_valuable_piece_in_first() {
        let travel_times = vec![vec![0.0, 3.0], vec![3.0, 0.0]];
        assert_eq!(
            shortest_pickup_order(
                &[0, 1],
                &[1.0, 1.0],
                &travel_times,
                &[0.0; 2],
                Some(&[30.0, 80.0]),
                0.35
            ),
            vec![1, 0],
        );
    }

    #[test]
    fn a_quick_first_catch_can_outweigh_a_slightly_longer_route() {
        let travel_times = vec![vec![0.0, 3.2], vec![1.0, 0.0]];
        for (weight, expected) in [(0.0, [1, 0]), (0.35, [0, 1])] {
            assert_eq!(
                shortest_pickup_order(&[0, 1], &[1.0, 3.0], &travel_times, &[0.0; 2], None, weight),
                expected
            );
        }
    }

    #[test]
    fn a_different_hatch_pose_can_make_the_rest_of_the_pickup_route_shorter() {
        let travel_times = vec![
            vec![0.0, 0.0, 10.0, 1.0],
            vec![0.0, 0.0, 1.0, 6.0],
            vec![8.0, 8.0, 0.0, 1.0],
            vec![8.0, 9.0, 8.0, 0.0],
        ];
        assert_eq!(
            shortest_pickup_order(
                &[0, 0, 1, 2],
                &[0.2, 0.9, 4.0, 5.0],
                &travel_times,
                &[0.0; 4],
                None,
                0.35
            ),
            vec![0, 1, 2]
        );
    }
}
