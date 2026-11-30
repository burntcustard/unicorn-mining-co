//! Track light coverage and exposed ore across asteroid splits.

use std::collections::HashMap;

use crate::npc::roles::miner::ore_selection::{ore_value, wanted};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::Movement;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::asteroid_geometry::center_of;
use crate::simulation::geometry::rotate_point;
use crate::specs::{Catalog, Point};
use crate::utilities::vector::Vector;

use super::controller::{Activity, SEARCH_LIGHT_IDLE_GRACE};
use super::{Controller, MinerEnvironment};

/// Observations belong to a live miner and carry over when that miner changes ships.
#[derive(Default)]
pub(super) struct SurveyMemory {
    pub(super) sources: HashMap<i64, SourceSurvey>,
    pub(super) released: HashMap<i64, ReleasedOre>,
}

#[derive(Default)]
pub(super) struct SourceSurvey {
    points: Vec<Observation>,
    pub(super) batch: Option<SurveyedAsteroid>,
}

struct Observation {
    point: Vector,
    contains_ore: bool,
}

impl SourceSurvey {
    pub(super) fn has_ore(&self) -> bool {
        self.points
            .iter()
            .any(|observation| observation.contains_ore)
    }
}

impl SurveyMemory {
    pub(super) fn record(&mut self, rock: &Asteroid, local: Vector, contains_ore: bool) {
        // Children retain their parent's axes even as their centers move.
        let point = rock.source_offset + local;
        let survey = self.sources.entry(rock.source_id).or_default();
        if let Some(observation) = survey
            .points
            .iter_mut()
            .find(|observation| observation.point.distance_squared(point) < 1e-8)
        {
            observation.contains_ore |= contains_ore;
        } else {
            survey.points.push(Observation {
                point,
                contains_ore,
            });
        }
    }

    pub(super) fn batch(&self, source: i64) -> Option<&SurveyedAsteroid> {
        self.sources.get(&source)?.batch.as_ref()
    }

    pub(super) fn take_batch(&mut self, source: i64) -> Option<SurveyedAsteroid> {
        self.sources.get_mut(&source)?.batch.take()
    }
}

pub(super) struct ReleasedOre {
    pub(super) release_position: Vector,
    pub(super) last_seen: Option<Vector>,
    pub(super) last_rock: Option<(i64, Vector)>,
    // Source-local coordinates survive the recentering of a split fragment.
    pub(super) source_anchor: Option<Vector>,
    pub(super) source: Option<i64>,
}

impl ReleasedOre {
    pub(super) fn last_seen_position(&self) -> Vector {
        self.last_seen.unwrap_or(self.release_position)
    }

    pub(super) fn search_position(&self, environment: &impl MinerEnvironment) -> Vector {
        self.last_rock
            .and_then(|(id, local)| {
                let rock = environment.asteroid(id)?;
                let body = &rock.object;
                (!body.dead).then(|| body.position + rotate_point(local, body.rotation))
            })
            .or_else(|| {
                // A surviving face can still carry the ore we saw on the parent.
                // Use the estimate to regain sight before attempting a catch.
                let source = self.source?;
                let anchor = self.source_anchor?;
                let last = self.last_seen_position();
                environment
                    .asteroids()
                    .filter(|rock| {
                        !rock.decaying() && !rock.object.dead && rock.source_id == source
                    })
                    .filter_map(|rock| {
                        let local = anchor - rock.source_offset;
                        let gap = super::clearance::seam_depth(rock, local);
                        let body = &rock.object;
                        let point = body.position + rotate_point(local, body.rotation);
                        let travel = last.distance(point);
                        (gap <= 14.0 && travel <= 180.0).then_some((
                            gap + travel * 0.015,
                            body.id,
                            point,
                        ))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
                    .map(|(_, _, point)| point)
            })
            .unwrap_or_else(|| self.last_seen_position())
    }
}

#[derive(Clone, Copy)]
pub(super) struct SurveyedAsteroid {
    pub(super) position: Vector,
    pub(super) pieces: usize,
    pub(super) value: f64,
    pub(super) excavation: f64,
}

pub(super) struct SearchBeam {
    pub(super) offset: Vector,
    reach: f64,
    spread: f64,
    corner: f64,
    active: bool,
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
pub(super) fn light_enters_rock(
    origin: Vector,
    seam: Vector,
    outline: &[Point],
    minimum_facing: f64,
) -> bool {
    let offset = seam - origin;
    let direction = offset.normalized();
    first_light_crossing(origin, direction, outline).is_some_and(|(distance, normal)| {
        distance <= offset.length() && -direction.dot(normal) >= minimum_facing
    })
}

impl SearchBeam {
    pub fn heading_for(&self, offset: Vector) -> Option<f64> {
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

pub(super) fn search_beams(ship: &Ship) -> impl Iterator<Item = SearchBeam> + '_ {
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

#[derive(Default)]
pub(super) struct ScanApproach {
    id: i64,
    distance: f64,
    facing: f64,
    remaining: usize,
    progress_at: f64,
    sweep_side: Option<usize>,
    viewpoint: Option<(Vector, f64)>,
}

impl ScanApproach {
    pub(super) fn target(&self) -> Option<i64> {
        (self.id != 0).then_some(self.id)
    }

    pub(super) fn set_viewpoint(&mut self, point: Vector, until: f64) {
        self.viewpoint = Some((point, until));
    }

    pub(super) fn viewpoint(&mut self, id: i64, ship: ShipMotion, now: f64) -> Option<Vector> {
        let (point, until) = self.viewpoint.take()?;
        if self.id != id
            || now >= until
            || ship.position.distance_squared(point) <= (ship.model_radius * 0.8).powi(2)
        {
            return None;
        }
        self.viewpoint = Some((point, until));
        Some(point)
    }

    pub(super) fn sweep(
        &mut self,
        id: i64,
        limits: [Option<(Vector, f64)>; 2],
    ) -> Option<(Vector, f64)> {
        if self.id != id {
            self.sweep_side = None;
        }
        let side = self.sweep_side.filter(|&side| limits[side].is_some());
        let side = side.or_else(|| {
            limits
                .into_iter()
                .enumerate()
                .filter_map(|(side, end)| end.map(|(_, angle)| (side, angle)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(side, _)| side)
        })?;
        self.sweep_side = Some(side);
        limits[side]
    }

    pub(super) fn stalled(
        &mut self,
        id: i64,
        distance: f64,
        sweep: Option<(f64, usize)>,
        now: f64,
    ) -> bool {
        // Once within sweep range, lining up the beam is useful progress even
        // if the ship has stopped closing on the asteroid.
        if self.id != id {
            *self = Self {
                id,
                distance,
                facing: f64::INFINITY,
                remaining: usize::MAX,
                progress_at: now,
                sweep_side: self.sweep_side,
                viewpoint: None,
            };
        }
        if sweep.is_none() && distance + 15.0 < self.distance {
            self.distance = distance;
            self.progress_at = now;
        }
        if let Some((angle, remaining)) = sweep
            && (remaining < self.remaining || angle + 0.1 < self.facing)
        {
            self.facing = angle;
            self.remaining = remaining;
            self.progress_at = now;
        }
        now - self.progress_at > 8.0
    }
}

impl Controller {
    pub(super) fn observe_exposed_ore(
        &mut self,
        ship: &Ship,
        environment: &impl MinerEnvironment,
        catalog: &Catalog,
    ) {
        let object = &ship.craft.object;
        for rock in environment.asteroids().filter(|rock| {
            !rock.object.dead
                && rock.exposed_contents()
                && object.position.distance_squared(rock.object.position) <= SIGHT_RANGE.powi(2)
                && rock
                    .contents
                    .iter()
                    .any(|&resource| wanted(resource, catalog))
        }) {
            let local = center_of(rock.outline());
            let world = rock.object.position + rotate_point(local, rock.object.rotation);
            if environment.clear_view(object.position, world, rock.object.id) {
                self.survey.record(rock, local, true);
            }
        }
    }

    pub(super) fn observe_illuminated_ore(
        &mut self,
        ship: &Ship,
        environment: &impl MinerEnvironment,
        catalog: &Catalog,
    ) {
        let object = &ship.craft.object;
        for light in search_beams(ship).filter(|light| light.active) {
            let origin = object.position + rotate_point(light.offset, object.rotation);
            for rock in environment.asteroids().filter(|r| {
                !r.object.dead
                    && !r.exposed_contents()
                    && origin.distance_squared(r.object.position)
                        <= (light.reach + r.object.radius).powi(2)
            }) {
                let Some(parts) = rock.segments() else {
                    continue;
                };
                let local_origin =
                    rotate_point(origin - rock.object.position, -rock.object.rotation);
                let heading = object.rotation - rock.object.rotation;
                for part in parts {
                    let local = center_of(&part.outline);
                    let beam = rotate_point(local - local_origin, -heading);
                    if inside_beam(beam, light.reach, light.spread, light.corner)
                        && light_enters_rock(
                            local_origin,
                            local,
                            &rock.outline().points,
                            catalog.simulation.minimum_asteroid_light_facing,
                        )
                        && environment.clear_view(
                            origin,
                            rock.object.position + rotate_point(local, rock.object.rotation),
                            rock.object.id,
                        )
                    {
                        self.survey.record(
                            rock,
                            local,
                            part.contents.iter().any(|&r| wanted(r, catalog)),
                        );
                    }
                }
                self.remember_surveyed_asteroid(rock, ship.cargo_space, catalog);
            }
        }
    }

    pub(super) fn remember_surveyed_asteroid(
        &mut self,
        rock: &Asteroid,
        capacity: usize,
        catalog: &Catalog,
    ) {
        let object = &rock.object;
        let Some(observations) = self.survey.sources.get(&rock.source_id) else {
            return;
        };
        if object.id != rock.source_id
            || observations.batch.is_some()
            || !observations.has_ore()
            || object.velocity.length_squared() > 16.0_f64.powi(2)
            || !self.already_surveyed(rock)
        {
            return;
        }
        let mut survey = SurveyedAsteroid {
            position: object.position,
            pieces: 0,
            value: 0.0,
            excavation: 0.0,
        };
        for (point, contents) in self.known_seams(rock, catalog) {
            survey.pieces += contents.iter().filter(|&&ore| wanted(ore, catalog)).count();
            survey.value += ore_value(contents, catalog);
            survey.excavation += super::clearance::seam_depth(rock, point);
        }
        if survey.pieces >= capacity.div_ceil(2)
            || survey.value > catalog.pirate_spec.cargo_value_threshold
        {
            self.survey.sources.get_mut(&object.id).unwrap().batch = Some(survey);
        }
    }

    pub(super) fn remember_remaining_ore(
        &mut self,
        environment: &impl MinerEnvironment,
        source: i64,
        catalog: &Catalog,
    ) {
        let previous = self.survey.take_batch(source);
        let mut remaining = SurveyedAsteroid {
            position: previous.map_or(Vector::ZERO, |survey| survey.position),
            pieces: 0,
            value: 0.0,
            excavation: 0.0,
        };
        for rock in environment
            .asteroids()
            .filter(|rock| rock.source_id == source && !rock.object.dead)
        {
            for (point, contents) in self.known_seams(rock, catalog) {
                if remaining.pieces == 0 && previous.is_none() {
                    remaining.position = rock.object.position;
                }
                remaining.pieces += contents.iter().filter(|&&ore| wanted(ore, catalog)).count();
                remaining.value += ore_value(contents, catalog);
                remaining.excavation += super::clearance::seam_depth(rock, point);
            }
        }
        if remaining.pieces > 0 {
            self.survey.sources.get_mut(&source).unwrap().batch = Some(remaining);
        }
    }

    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub(crate) fn survey_progress(&self, rock: &Asteroid) -> Option<[usize; 2]> {
        let parts = rock.cached_segments()?;
        let surveyed = parts
            .iter()
            .filter(|part| self.has_surveyed(rock, center_of(&part.outline)))
            .count();
        Some([surveyed, parts.len()])
    }

    pub(super) fn already_surveyed(&self, rock: &Asteroid) -> bool {
        !rock.exposed_contents() && self.unsurveyed(rock).next().is_none()
    }

    pub(super) fn has_surveyed(&self, rock: &Asteroid, local: Vector) -> bool {
        let point = rock.source_offset + local;
        self.survey
            .sources
            .get(&rock.source_id)
            .is_some_and(|survey| {
                survey
                    .points
                    .iter()
                    .any(|observation| observation.point.distance_squared(point) < 1e-8)
            })
    }

    pub(super) fn known_seams<'a>(
        &'a self,
        rock: &'a Asteroid,
        catalog: &'a Catalog,
    ) -> impl Iterator<Item = (Vector, &'a [i32])> + 'a {
        self.survey
            .sources
            .get(&rock.source_id)
            .into_iter()
            .flat_map(|survey| &survey.points)
            .filter(|observation| observation.contains_ore)
            .filter_map(move |observation| {
                let local = observation.point - rock.source_offset;
                // Follow a previously illuminated seam through a split. A
                // released seam no longer belongs to any surviving segment.
                let matches = |center: Vector, contents: &[i32]| {
                    center.distance_squared(local) < 1e-8
                        && contents.iter().any(|&resource| wanted(resource, catalog))
                };
                let contents = if let Some(parts) = rock.segments() {
                    &parts
                        .iter()
                        .find(|part| matches(center_of(&part.outline), &part.contents))?
                        .contents
                } else if matches(center_of(rock.outline()), &rock.contents) {
                    &rock.contents
                } else {
                    return None;
                };
                Some((local, contents.as_slice()))
            })
    }

    #[cfg(any(test, all(feature = "benchmark-fixtures", feature = "test-fixtures")))]
    pub(crate) fn source_has_ore<'a>(
        &self,
        source: i64,
        catalog: &Catalog,
        mut rocks: impl Iterator<Item = &'a Asteroid>,
    ) -> bool {
        rocks.any(|rock| {
            rock.source_id == source
                && !rock.object.dead
                && self.known_seams(rock, catalog).next().is_some()
        })
    }

    pub(super) fn unsurveyed<'a>(
        &'a self,
        rock: &'a Asteroid,
    ) -> impl Iterator<Item = Vector> + 'a {
        rock.segments()
            .into_iter()
            .flatten()
            .map(|part| center_of(&part.outline))
            .filter(|&local| !self.has_surveyed(rock, local))
    }
}
pub(super) fn inside_beam(point: Vector, reach: f64, spread: f64, corner: f64) -> bool {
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

impl Controller {
    pub(super) fn search_light_for(&mut self, now: f64, requested: bool) -> bool {
        self.search_light_requested =
            requested && matches!(self.state.activity, Activity::Mining | Activity::Scanning);
        match self.state.activity {
            Activity::Returning | Activity::Docked | Activity::Stranded => {
                self.search_light_unused_since = None;
                false
            }
            Activity::Clearing => {
                // Keep the lamp in its current state while opening space.
                self.search_light_unused_since = None;
                self.input.search_light
            }
            _ if self.search_light_requested => {
                self.search_light_unused_since = None;
                true
            }
            _ if self.input.search_light => {
                // A brief pause to turn, clear the horn, or move to the
                // next bit of work is not a reason to blink the lamp.
                let since = self.search_light_unused_since.get_or_insert(now);
                now - *since < SEARCH_LIGHT_IDLE_GRACE
            }
            _ => false,
        }
    }

    pub(super) fn fly_scan_viewpoint(
        &mut self,
        environment: &mut impl MinerEnvironment,
        target_id: i64,
        position: Vector,
        area: Option<(Vector, f64)>,
    ) -> Input {
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.pickup_plan = Some("Moving out of the pocket to scan");
        }
        self.fly_to(
            environment,
            Movement {
                position,
                target_id,
                escape_terrain: true,
                approach_speed: Some(52.0),
                ..Default::default()
            },
            area,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_search_light_reveals_ore_on_entry_and_leaves_grazing_faces_dark() {
        let catalog = Catalog::load().unwrap();
        let light = SearchBeam {
            offset: Vector::ZERO,
            reach: 200.0,
            spread: 45.0,
            corner: 10.0,
            active: true,
        };
        let front = [[100.0, -50.0], [180.0, -50.0], [180.0, 50.0], [100.0, 50.0]];
        let tangent = [[-200.0, 20.0], [400.0, 20.0], [400.0, 30.0], [-200.0, 30.0]];
        let center = Vector::new(145.0, 25.0);
        assert!(inside_beam(center, light.reach, light.spread, light.corner));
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
