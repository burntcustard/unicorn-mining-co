//! Fly directly toward the destination and route around nearby obstructions.

use crate::npc::shared::perception::{Obstacle, clear_segment};
use crate::specs::NpcMovement;
use crate::utilities::vector::Vector;

const SECTION_LENGTH: f64 = 1800.0;

#[derive(Clone, Copy)]
pub struct RouteOptions {
    pub position: Vector,
    pub target: Vector,
    pub ship_radius: f64,
    pub minimum_speed_squared: f64,
    pub simulation_step: f64,
    pub tick: u64,
    pub rules: NpcMovement,
    pub traveling: bool,
}

/// Track progress toward the end of a section, even if local waypoints keep
/// changing as a ship circles the same rocks.
struct RouteProgress {
    destination: Vector,
    distance: f64,
    since: u64,
    position: Vector,
    moved_at: u64,
    last_tick: u64,
    blocked: Option<Vector>,
}

#[derive(Default)]
pub struct RoutePlan {
    points: Vec<Vector>,
    obstacles: Vec<Obstacle>,
    target: Vector,
    tick: u64,
    partial: bool,
    progress: Option<RouteProgress>,
}

impl RoutePlan {
    pub(in crate::npc) fn traveling(&self) -> bool {
        self.progress.is_some()
    }

    pub(super) fn pause(&mut self) {
        // A pause ends a temporary bypass. An ordinary detour can still
        // guide the final approach while the next section remains clear.
        if self.progress.take().is_some_and(|p| p.blocked.is_some()) {
            self.points.clear();
        }
    }

    fn bypass(&mut self, options: RouteOptions, radius: f64) -> Option<Obstacle> {
        let RouteOptions {
            position,
            target,
            tick,
            simulation_step,
            rules,
            ..
        } = options;
        if !options.traveling {
            self.pause();
            return None;
        }
        let distance = position.distance(target);
        let elapsed = |then| tick.wrapping_sub(then) as f64 * simulation_step;
        if self
            .progress
            .as_ref()
            .is_some_and(|progress| elapsed(progress.last_tick) > rules.decision_interval * 2.0)
        {
            self.pause();
        }
        let progress = self.progress.get_or_insert(RouteProgress {
            destination: target,
            distance,
            since: tick,
            position,
            moved_at: tick,
            last_tick: tick,
            blocked: None,
        });
        progress.last_tick = tick;
        // A pinned ship needs a new route sooner than one taking a wide turn.
        if position.distance_squared(progress.position) > 2.0_f64.powi(2) {
            progress.position = position;
            progress.moved_at = tick;
        }
        // A moving destination changes the remaining distance even while
        // the ship is pinned. Only the ship can reset the movement timer.
        if progress.destination.distance_squared(target) > rules.replan_distance.powi(2)
            || distance < progress.distance - radius * 0.5
        {
            progress.destination = target;
            progress.distance = distance;
            progress.since = tick;
        }
        if elapsed(progress.moved_at) >= 3.0
            || distance > radius * 4.0 && elapsed(progress.since) >= rules.prediction_time * 5.0
        {
            // Keep the failed approach out of the next search. Starting just
            // inside this circle lets the ship turn back and leave it, but
            // prevents a shortcut through the same gap on the return trip.
            let course = (target - position).normalized();
            progress.blocked = Some(position.add_scaled(course, radius * 1.2));
            progress.position = position;
            progress.moved_at = tick;
            progress.since = tick;
            self.points.clear();
        }
        if let Some(blocked) = progress.blocked {
            let obstacle = Obstacle::circle(blocked, radius * 1.3);
            let remaining = blocked.distance(target) - radius * 3.0;
            // A short section can end inside the blocked area. In that case
            // retry the destination as soon as the ship has backed clear.
            let bypass = if remaining > 0.0 {
                distance > remaining
            } else {
                position.distance_squared(blocked) < (obstacle.radius + radius).powi(2)
            };
            if bypass {
                return Some(obstacle);
            }
            progress.blocked = None;
        }
        None
    }

    /// Return the direction to the farthest visible point beyond the bend.
    pub(in crate::npc) fn onward_direction(&self, waypoint: Vector, radius: f64) -> Option<Vector> {
        if self.points.first().copied() != Some(waypoint) {
            return None;
        }
        self.points[1..]
            .iter()
            .rev()
            .find(|&&point| clear_segment(waypoint, point, radius, &self.obstacles, false))
            .map(|&point| (point - waypoint).normalized())
    }

    /// Return the destination or the next usable waypoint and whether a detour is active.
    pub fn waypoint(&mut self, options: RouteOptions, obstacles: &[Obstacle]) -> (Vector, bool) {
        let RouteOptions {
            position,
            target,
            ship_radius,
            minimum_speed_squared,
            simulation_step,
            tick,
            rules,
            ..
        } = options;
        let radius = ship_radius + rules.clearance_distance;
        let bypass = self.bypass(options, radius);
        self.obstacles.clear();
        let route_obstacles = obstacles
            .iter()
            .filter(|obstacle| {
                obstacle.polygon.is_some()
                    || obstacle.velocity.length_squared() < minimum_speed_squared
            })
            .chain(bypass.iter());
        // Check the whole approach in the last two sections. Farther out,
        // steer toward the destination until a nearby obstacle needs a turn.
        let offset = target - position;
        let distance = offset.length();
        let end = if self.points.is_empty() && distance > SECTION_LENGTH * 2.0 {
            position.add_scaled(offset, 1400.0 / distance)
        } else {
            target
        };
        if clear_segment(position, end, radius, route_obstacles.clone(), true) {
            self.points.clear();
            self.partial = false;
            return (target, false);
        }
        self.obstacles.extend(route_obstacles.cloned());
        let obstacles = &self.obstacles;
        let stale = tick.wrapping_sub(self.tick) as f64 * simulation_step > 4.0;
        let arrived = self.partial
            && self
                .points
                .last()
                .is_some_and(|&point| position.distance(point) < 25.0);
        if self.points.is_empty()
            || stale
            || arrived
            || self.target.distance(target) > rules.replan_distance
            || !clear_segment(position, self.points[0], radius, obstacles, true)
        {
            self.points = plan_route(position, target, radius, obstacles);
            if self.points.is_empty() && bypass.is_some() {
                // A cul-de-sac may contain no point closer to the destination.
                // Plan the retreat as its own section so the search can go backwards.
                let retreat = position.add_scaled((position - target).normalized(), radius * 4.0);
                self.points = plan_route(position, retreat, ship_radius, obstacles);
            }
            self.target = target;
            self.tick = tick;
            self.partial = distance > SECTION_LENGTH;
        }
        if self.points.is_empty() {
            return (position, true);
        }
        let next = self
            .points
            .iter()
            .rposition(|&point| clear_segment(position, point, radius, obstacles, true))
            .unwrap_or(0);
        self.points.drain(..next);
        let waypoint = self.points[0];
        let offset = waypoint - position;
        let distance = offset.length();
        let waypoint = if distance > rules.route_lookahead {
            position.add_scaled(offset, rules.route_lookahead / distance)
        } else {
            waypoint
        };
        (waypoint, true)
    }
}

pub fn plan_route(
    from: Vector,
    mut target: Vector,
    radius: f64,
    obstacles: &[Obstacle],
) -> Vec<Vector> {
    let offset = target - from;
    if offset.length() > SECTION_LENGTH {
        target = from.add_scaled(offset.normalized(), SECTION_LENGTH);
    }
    let cell = radius.clamp(24.0, 48.0);
    let mut path = Vec::new();
    let mut length = f64::INFINITY;
    let mut remaining = f64::INFINITY;
    let precise = obstacles.iter().any(|object| object.polygon.is_some());
    for attempt in 0..3 {
        if attempt == 2 && !precise
            || !path.is_empty()
                && length <= from.distance(target) * 1.4
                && (remaining <= cell * 2.0
                    || !clear_segment(target, target, radius, obstacles, false))
        {
            break;
        }
        let spacing = if attempt == 0 { cell } else { cell * 0.5 };
        let candidate = grid_route(from, target, radius, spacing, obstacles, attempt == 2);
        if candidate.is_empty() {
            continue;
        }
        let mut distance = 0.0;
        let mut previous = from;
        for &point in &candidate {
            distance += previous.distance(point);
            previous = point;
        }
        let gap = previous.distance(target);
        if gap < remaining - 1.0 || (gap - remaining).abs() <= 1.0 && distance < length {
            path = candidate;
            length = distance;
            remaining = gap;
        }
    }
    path
}

fn grid_route(
    from: Vector,
    target: Vector,
    radius: f64,
    cell: f64,
    obstacles: &[Obstacle],
    outline: bool,
) -> Vec<Vector> {
    let offset = target - from;
    let margin = 900.0;
    let left = ((0.0_f64.min(offset.x) - margin) / cell).floor() as isize;
    let top = ((0.0_f64.min(offset.y) - margin) / cell).floor() as isize;
    let right = ((0.0_f64.max(offset.x) + margin) / cell).ceil() as isize;
    let bottom = ((0.0_f64.max(offset.y) + margin) / cell).ceil() as isize;
    let (width, height) = (right - left + 1, bottom - top + 1);
    let count = (width * height) as usize;
    let point = |index: usize| {
        from + Vector::new(
            (index as isize % width + left) as f64 * cell,
            (index as isize / width + top) as f64 * cell,
        )
    };
    let box_min = from + Vector::new(left as f64 * cell, top as f64 * cell);
    let box_max = from + Vector::new(right as f64 * cell, bottom as f64 * cell);
    let nearby: Vec<_> = obstacles
        .iter()
        .filter(|object| {
            let reach = object.radius + radius;
            object.position.x + reach >= box_min.x
                && object.position.x - reach <= box_max.x
                && object.position.y + reach >= box_min.y
                && object.position.y - reach <= box_max.y
        })
        .collect();
    let mut cost = vec![f64::INFINITY; count];
    let mut parent = vec![usize::MAX; count];
    let mut passable = vec![0_i8; count];
    let mut closed = vec![false; count];
    let mut free = |index: usize| {
        if passable[index] == 0 {
            let position = point(index);
            let blocked = nearby.iter().any(|object| {
                let reach = object.radius + radius;
                position.distance_squared(object.position) < reach * reach
                    && (!outline || object.distance(position) < radius)
            });
            passable[index] = if blocked { -1 } else { 1 };
        }
        passable[index] == 1
    };
    let can_finish = |position, distance, escape| {
        distance < cell * 2.0
            && clear_segment(position, target, radius, nearby.iter().copied(), escape)
    };
    let start = (-left - top * width) as usize;
    cost[start] = 0.0;
    let mut closest = from.distance(target);
    let mut closest_possible = None;
    let mut visited = 0;
    let mut best = start;
    let mut finished = false;
    let mut queue = RouteQueue(vec![RouteNode {
        index: start,
        score: closest,
    }]);
    while let Some(RouteNode { index: current, .. }) = queue.pop() {
        if closed[current] {
            continue;
        }
        closed[current] = true;
        visited += 1;
        let position = point(current);
        let distance = position.distance(target);
        if distance < closest {
            best = current;
            closest = distance;
        }
        if can_finish(position, distance, current == start) {
            best = current;
            finished = true;
            break;
        }
        // A destination inside the clearance margin can make A* exhaust the
        // entire grid. Once the region that could improve our fallback is
        // small compared with the search so far, check it just once.
        if closest_possible.is_none() {
            let span = (closest / cell).ceil().max(2.0) as isize;
            if (span * 2 + 1).pow(2) <= visited {
                let cx = (offset.x / cell).round() as isize - left;
                let cy = (offset.y / cell).round() as isize - top;
                let mut nearest = closest;
                'rows: for y in (cy - span).max(0)..=(cy + span).min(height - 1) {
                    for x in (cx - span).max(0)..=(cx + span).min(width - 1) {
                        let index = (y * width + x) as usize;
                        if closed[index] {
                            continue;
                        }
                        let candidate = point(index);
                        let gap = candidate.distance(target);
                        if gap >= nearest.max(cell * 2.0) || !free(index) {
                            continue;
                        }
                        // A longer detour can still finish via a cell farther
                        // away than our closest point. Let A* find it.
                        if can_finish(candidate, gap, false) {
                            nearest = 0.0;
                            break 'rows;
                        }
                        nearest = nearest.min(gap);
                    }
                }
                closest_possible = Some(nearest);
            }
        }
        if closest_possible.is_some_and(|gap| closest <= gap) {
            break;
        }
        let reach = if current == start { 4 } else { 1 };
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (x, y) = (current as isize % width + dx, current as isize / width + dy);
                if !(0..width).contains(&x) || !(0..height).contains(&y) {
                    continue;
                }
                let next = (y * width + x) as usize;
                if closed[next] || !free(next) {
                    continue;
                }
                let to = point(next);
                let candidate = cost[current] + position.distance(to);
                if candidate >= cost[next]
                    || !clear_segment(
                        position,
                        to,
                        radius,
                        nearby.iter().copied(),
                        current == start,
                    )
                {
                    continue;
                }
                cost[next] = candidate;
                parent[next] = current;
                queue.push(RouteNode {
                    index: next,
                    score: candidate + to.distance(target),
                });
            }
        }
    }
    if best == start {
        return Vec::new();
    }
    let mut reverse = Vec::new();
    if finished {
        reverse.push(target);
    }
    let mut current = best;
    while current != start && current != usize::MAX {
        reverse.push(point(current));
        current = parent[current];
    }
    reverse.reverse();
    reverse
}

#[derive(Clone, Copy)]
struct RouteNode {
    index: usize,
    score: f64,
}

struct RouteQueue(Vec<RouteNode>);

impl RouteQueue {
    fn push(&mut self, value: RouteNode) {
        let mut child = self.0.len();
        self.0.push(value);
        while child > 0 {
            let parent = (child - 1) / 2;
            if self.0[child].score.partial_cmp(&self.0[parent].score)
                != Some(std::cmp::Ordering::Less)
            {
                break;
            }
            self.0.swap(child, parent);
            child = parent;
        }
    }

    fn pop(&mut self) -> Option<RouteNode> {
        if self.0.is_empty() {
            return None;
        }
        let value = self.0.swap_remove(0);
        let mut parent = 0;
        let last = self.0.len();
        while 2 * parent + 1 < last {
            let mut child = 2 * parent + 1;
            if child + 1 < last && self.0[child + 1].score < self.0[child].score {
                child += 1;
            }
            if self.0[child].score.partial_cmp(&self.0[parent].score)
                != Some(std::cmp::Ordering::Less)
            {
                break;
            }
            self.0.swap(parent, child);
            parent = child;
        }
        Some(value)
    }
}
