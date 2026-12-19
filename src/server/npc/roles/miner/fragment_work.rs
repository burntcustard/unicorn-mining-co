//! Work detached triangles into the route between ore seams.

use crate::npc::shared::approach_pickup::eligible;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::Movement;
use crate::protocol::Input;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::geometry::{direction_of, rotate_point};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::clearance;
use super::controller::{Activity, Controller, MinerEnvironment};
use super::drilling::OreApproach;
use super::ore_selection::{OreLoad, TargetAttempt, wanted};

#[derive(Default)]
pub(super) struct FragmentWork {
    target: Option<clearance::CutPlan>,
    approach: Option<OreApproach>,
    rejected: Option<clearance::CutPlan>,
    attempt: TargetAttempt,
    skipped: Vec<i64>,
    flank: Option<(Vector, f64)>,
    repositioned: bool,
}

impl FragmentWork {
    pub(super) fn approach(&self) -> Option<OreApproach> {
        self.approach
    }

    #[cfg(all(feature = "benchmark-fixtures", any(test, feature = "test-fixtures")))]
    pub(super) fn recorded(&self) -> serde_json::Value {
        serde_json::json!({
            "skipped": self.skipped,
            "flank": self.flank.map(|(point, _)| point),
        })
    }

    fn reset_target(&mut self) {
        self.target = None;
        self.approach = None;
        self.rejected = None;
        self.attempt = TargetAttempt::default();
    }
}

fn can_clear(
    rock: &Asteroid,
    source: i64,
    ore: &[Vector],
    ship: &ShipMotion,
    cut_range: Option<f64>,
) -> bool {
    let body = &rock.object;
    if rock.source_id != source || body.id == source || body.dead || body.decay != 0.0 {
        return false;
    }
    let reach = ship.model_radius * 6.0;
    if clearance::solid_split_triangle(rock) {
        return cut_range
            .is_none_or(|range| ship.position.distance_squared(body.position) < range * range)
            && ore.iter().any(|&point| {
                point.distance_squared(body.position) <= (reach + body.radius).powi(2)
            });
    }
    // A two-segment fragment can leave both halves in the hatch approach.
    // Break it up while the miner is already working beside the ore.
    rock.segments().is_some_and(|parts| parts.len() == 2)
        && ore
            .iter()
            .any(|&point| clearance::near_catch_terrain(point, reach * 0.26, rock))
}

impl Controller {
    pub(super) fn clear_batch_fragment(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        catalog: &Catalog,
        load: &OreLoad,
        next_seam: Option<Vector>,
    ) -> Option<Input> {
        let source = self
            .state
            .asteroid_source
            .filter(|&id| next_seam.is_some() || load.started(id))?;
        let mut cleanup = self.fragment_work.take().unwrap_or_default();
        let work: Vec<_> = environment
            .live_items()
            .filter(|item| {
                eligible(item)
                    && item
                        .resource
                        .is_some_and(|resource| wanted(resource, catalog))
                    && self
                        .survey
                        .released
                        .get(&item.id)
                        .and_then(|ore| ore.source)
                        == Some(source)
            })
            .map(|item| item.position)
            .chain(next_seam)
            .collect();
        // A split changes the target ID even when the horn is still cutting
        // the seam. Leave more distant empty triangles for the pickup pass.
        let cut_range = next_seam
            .filter(|_| self.state.activity == Activity::Mining && self.input.horn_drill)
            .and_then(|point| {
                let offset = point - ship.position;
                let range = offset.length();
                (range <= ship.model_radius * 2.5
                    && offset.dot(direction_of(ship.rotation)) > range * 0.75)
                    .then_some(range)
            });
        let mut fragments: Vec<_> = environment
            .asteroids()
            .filter(|rock| can_clear(rock, source, &work, &ship, cut_range))
            .filter(|rock| self.known_seams(rock, catalog).next().is_none())
            .collect();
        if fragments.is_empty() {
            return None;
        }
        let craft = environment.ship(self.ship_id)?;
        let active = cleanup
            .target
            .and_then(|plan| fragments.iter().find(|rock| plan.targets(rock.object.id)))
            .copied();
        if active.is_none() && cleanup.target.is_some() {
            // A fracture can open up the remaining faces.
            cleanup.reset_target();
            cleanup.skipped.clear();
            cleanup.repositioned = false;
        }
        if let Some(approach) = cleanup.approach.take()
            && let Some(rock) = active
        {
            let body = &rock.object;
            let remaining = approach.drill.remaining(now - approach.started_at);
            let face = body.position + rotate_point(approach.local_face, body.rotation);
            if remaining.horizon >= catalog.npc_movement.decision_interval
                && let Some(drill) = environment.verified_drill_approach(
                    self.ship_id,
                    ship,
                    body.id,
                    face,
                    None,
                    Some(remaining),
                )
            {
                cleanup.approach = Some(approach);
                let controls = drill.input();
                return Some(self.follow_batch_cut(cleanup, rock, face, controls));
            }
        }

        let area = Some((
            self.state.home.position,
            catalog.miner_spec.operating_radius,
        ));
        if let Some((position, until)) = cleanup.flank
            && now < until
            && ship.position.distance_squared(position) > ship.model_radius.powi(2)
        {
            return Some(self.fly_batch_flank(now, cleanup, ship, position, environment, area));
        }
        cleanup.flank = None;

        let priority = |rock: &Asteroid| {
            let body = &rock.object;
            let offset = body.position - ship.position;
            let angle = crate::npc::shared::steering::heading_error(
                offset.y.atan2(offset.x) - ship.rotation,
            );
            offset.length() - body.radius + angle.abs() * 22.0 + body.health * 0.38
        };
        fragments.sort_unstable_by(|a, b| {
            priority(a)
                .total_cmp(&priority(b))
                .then_with(|| a.object.id.cmp(&b.object.id))
        });
        // Keep working the current piece while its approach still makes
        // progress. Try a different face before moving on to another piece.
        for rock in active.into_iter().chain(
            fragments
                .iter()
                .copied()
                .filter(|&rock| active.is_none_or(|active| active.object.id != rock.object.id)),
        ) {
            let body = &rock.object;
            if cleanup.skipped.contains(&body.id) {
                continue;
            }
            let mut plan = cleanup.target.filter(|plan| plan.targets(body.id));
            if plan.is_none()
                && let Some(seam) = next_seam
                && (ship.position.distance_squared(body.position)
                    > (ship.model_radius * 3.6 + body.radius).powi(2)
                    || self.input.horn_drill
                        && (seam - ship.position).dot(body.position - ship.position) < 0.0)
            {
                // Defer distant fragments and detours away from the next cut.
                continue;
            }
            let mut rejected = cleanup.rejected.filter(|plan| plan.targets(body.id));
            let Some((mut movement, mut cut)) =
                clearance::stage_fragment_cut(ship, craft, rock, environment, plan, rejected)
            else {
                continue;
            };
            let stalled = cleanup
                .attempt
                .stalled_at(rock, ship.position, movement.position, now)
                || cleanup
                    .attempt
                    .stationary_cut(body.id, ship.position, ship.model_radius, now);
            if stalled {
                if rejected.is_some() {
                    cleanup.skipped.push(body.id);
                    continue;
                }
                rejected = plan.take().or(Some(cut));
                let Some(alternate) =
                    clearance::stage_fragment_cut(ship, craft, rock, environment, None, rejected)
                else {
                    cleanup.skipped.push(body.id);
                    continue;
                };
                (movement, cut) = alternate;
                cleanup.attempt = TargetAttempt::default();
            }
            let staged_face = cut.world_face(rock);
            // A split or a contact can leave the horn lined up with a
            // different face. Check that bite before moving to the old pose.
            let horn_face = if self.input.horn_drill || plan.is_some() {
                clearance::rock_near_horn(craft, ship.model_radius * 0.8, std::iter::once(rock))
                    .map(|(_, face)| face)
            } else {
                None
            };
            let checked = horn_face
                .into_iter()
                .chain(std::iter::once(staged_face))
                .find_map(|face| {
                    environment
                        .verified_drill_approach(self.ship_id, ship, body.id, face, None, None)
                        .map(|drill| (face, drill))
                });
            if let Some((face, drill)) = checked {
                cleanup.target = Some(cut);
                cleanup.rejected = rejected;
                cleanup.approach = Some(OreApproach {
                    rock: body.id,
                    local_face: rotate_point(face - body.position, -body.rotation),
                    started_at: now,
                    drill,
                });
                let controls = drill.input();
                return Some(self.follow_batch_cut(cleanup, rock, face, controls));
            }
            if next_seam.is_some()
                && plan.is_none()
                && (ship.position.distance_squared(movement.position)
                    > (ship.model_radius * 2.3).powi(2)
                    || !environment.clear_view(ship.position, movement.position, body.id))
            {
                continue;
            }
            cleanup.target = Some(cut);
            cleanup.rejected = rejected;
            let target = body.id;
            self.state.target_id = Some(target);
            self.fragment_work = Some(cleanup);
            #[cfg(feature = "benchmark-fixtures")]
            {
                self.pickup_plan = Some(if clearance::solid_split_triangle(rock) {
                    "Lining up a detached triangle"
                } else {
                    "Lining up a two-segment fragment"
                });
            }
            return Some(self.clear_obstruction(
                environment,
                ship,
                &Movement::default(),
                movement,
                area,
            ));
        }

        if next_seam.is_none()
            && !cleanup.repositioned
            && let Some(rock) = fragments.first()
            && let Some(position) = clearance::reachable_flank(
                ship,
                rock.object.position,
                None,
                ship.model_radius * 3.6,
                environment,
            )
        {
            cleanup.repositioned = true;
            cleanup.reset_target();
            cleanup.skipped.clear();
            cleanup.flank = Some((position, now + 4.0));
            return Some(self.fly_batch_flank(now, cleanup, ship, position, environment, area));
        }
        if next_seam.is_some() && !cleanup.skipped.is_empty() {
            self.fragment_work = Some(cleanup);
        }
        None
    }

    fn follow_batch_cut(
        &mut self,
        cleanup: FragmentWork,
        rock: &Asteroid,
        _face: Vector,
        controls: Input,
    ) -> Input {
        let target = rock.object.id;
        self.fragment_work = Some(cleanup);
        self.state.activity = Activity::Clearing;
        self.state.target_id = Some(target);
        self.clearing_rock = Some(target);
        #[cfg(feature = "benchmark-fixtures")]
        {
            self.decision = Some((_face, target));
            self.pickup_plan = Some(if clearance::solid_split_triangle(rock) {
                "Drilling a detached triangle"
            } else {
                "Splitting a two-segment fragment"
            });
        }
        Input {
            horn_drill: true,
            ..controls
        }
    }

    fn fly_batch_flank(
        &mut self,
        now: f64,
        cleanup: FragmentWork,
        ship: ShipMotion,
        position: Vector,
        environment: &mut impl MinerEnvironment,
        area: Option<(Vector, f64)>,
    ) -> Input {
        self.fragment_work = Some(cleanup);
        self.state.activity = Activity::Clearing;
        self.record_plan("Taking a different angle on the split triangles");
        self.steer_to(
            now,
            environment,
            ship,
            Movement {
                position,
                escape_terrain: true,
                avoid_deflecting_ore: true,
                approach_speed: Some(45.0),
                ..Default::default()
            },
            area,
        )
    }
}

impl Controller {
    pub(super) fn open_pocket_before_pickup(
        &mut self,
        now: f64,
        ship: ShipMotion,
        environment: &mut impl MinerEnvironment,
        catalog: &Catalog,
        finished_seams: bool,
        slots: usize,
    ) -> Option<Input> {
        let source = self.state.asteroid_source?;
        let reach = ship.model_radius;
        let mut ore: Vec<_> = environment
            .live_items()
            .filter(|item| {
                eligible(item)
                    && ship.position.distance_squared(item.position) < (reach * 4.2).powi(2)
                    && item
                        .resource
                        .is_some_and(|resource| wanted(resource, catalog))
                    && self
                        .survey
                        .released
                        .get(&item.id)
                        .and_then(|ore| ore.source)
                        == Some(source)
            })
            .collect();
        // Opening a wall before collection saves the most steering when
        // several pickups can use the opening.
        let minimum_items = if finished_seams { 5 } else { slots.max(5) };
        if ore.len() < minimum_items {
            return None;
        }
        let craft = environment.ship(self.ship_id)?;
        if clearance::collectable_ore(ship, craft, &ore, environment) >= ore.len().min(slots) {
            return None;
        }
        ore.sort_unstable_by(|left, right| {
            ship.position
                .distance_squared(left.position)
                .total_cmp(&ship.position.distance_squared(right.position))
                .then_with(|| left.id.cmp(&right.id))
        });
        let (pickup, cut) = ore.iter().take(4).find_map(|item| {
            let mut pickup = Movement::pickup(item.id, item.position, item.velocity);
            pickup.next_positions = ore
                .iter()
                .filter(|other| other.id != item.id)
                .map(|other| other.position)
                .collect();
            let cut = self.pickup_approach.cut_pickup_pocket(
                now,
                self.ship_id,
                ship,
                &pickup,
                environment,
                false,
            )?;
            Some((pickup, cut))
        })?;
        self.state.target_id = Some(pickup.ignore_id);
        let area = Some((
            self.state.home.position,
            catalog.miner_spec.operating_radius,
        ));
        let controls = self.clear_pickup_path(now, environment, ship, &pickup, cut, area);
        self.record_plan("Opening the shared wall before collecting");
        Some(controls)
    }
}
