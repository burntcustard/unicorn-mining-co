//! Track light coverage and exposed ore across asteroid splits.

use std::collections::HashMap;

use crate::npc::roles::miner::ore_selection::{ore_value, wanted};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::pilot::Movement;
use crate::objects::modules::search_light::search_beams;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::asteroid_geometry::center_of;
use crate::simulation::geometry::rotate_point;
use crate::specs::Catalog;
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
    pub(super) last_seen: Vector,
    pub(super) source: Option<i64>,
}

impl ReleasedOre {
    pub(super) fn near_last_sighting(&self, position: Vector, radius: f64) -> bool {
        self.last_seen.distance_squared(position) < (radius * 2.0).powi(2)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SurveyedAsteroid {
    pub(super) position: Vector,
    pub(super) pieces: usize,
    pub(super) value: f64,
    pub(super) excavation: f64,
}

impl SurveyedAsteroid {
    pub(super) fn add_seam(
        &mut self,
        rock: &Asteroid,
        point: Vector,
        contents: &[i32],
        catalog: &Catalog,
    ) {
        self.pieces += contents.iter().filter(|&&ore| wanted(ore, catalog)).count();
        self.value += ore_value(contents, catalog);
        self.excavation += super::clearance::seam_depth(rock, point);
    }

    pub(super) fn worth_trip(&self, slots: usize, catalog: &Catalog) -> bool {
        self.pieces >= slots.div_ceil(2) || self.value > catalog.pirate_spec.cargo_value_threshold
    }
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
    pub(super) fn has_aimed_at(&self, id: i64) -> bool {
        self.target() == Some(id) && self.remaining != usize::MAX
    }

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
        for light in search_beams(ship).filter(|light| light.active) {
            let beam = environment.trace_light(ship, &light);
            for rock in beam
                .rock_ids()
                .filter_map(|id| environment.asteroid(id))
                .filter(|rock| !rock.exposed_contents())
            {
                if !self.already_surveyed(rock) {
                    for (local, part) in beam.illuminated(rock, catalog) {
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
            ..Default::default()
        };
        for (point, contents) in self.known_seams(rock, catalog) {
            survey.add_seam(rock, point, contents, catalog);
        }
        if survey.worth_trip(capacity, catalog) {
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
            ..Default::default()
        };
        for rock in environment
            .asteroids()
            .filter(|rock| rock.source_id == source && !rock.object.dead)
        {
            for (point, contents) in self.known_seams(rock, catalog) {
                if remaining.pieces == 0 && previous.is_none() {
                    remaining.position = rock.object.position;
                }
                remaining.add_seam(rock, point, contents, catalog);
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
                        .find(|part| {
                            !part.contents.is_empty()
                                && matches(center_of(&part.outline), &part.contents)
                        })?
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
        self.record_plan("Moving out of the pocket to scan");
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
