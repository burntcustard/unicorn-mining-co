//! Detached pickup, drilling, docking, and retreat forecasts using the rigid-body solver.

use std::sync::Arc;

use smallvec::SmallVec;

use crate::gameplay::collision_world::{ColliderPart, ObjectCollider, PreparedCollisionBody};
use crate::gameplay::game_collisions::{
    ColliderGeometry, CollisionGeometry, GameplayCollider, GeometryPose, Pose,
    apply_contact_material, impact_damage,
};
use crate::npc::shared::docking::{DockingForecast, DockingStation, docking_position};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::direction_of;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::steering::{heading_error, turn_command};
use crate::objects::craft::{ModulePart, apply_drill_grip};
use crate::objects::projectile::Projectile;
use crate::objects::ship::Ship;
use crate::physics::motion_sweep::Sweep;
use crate::physics::{
    BodyId, ContactContext, ContactListener, Fixture, FixtureOptions, PhysicsRules, World,
};
use crate::simulation::game_object::{GameObject, MotionContext};
use crate::simulation::geometry::move_point;
use crate::simulation::local_movement::MovementParent;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::world::{Entity, EntityKind};
use crate::specs::{Catalog, Module, Point};
use crate::utilities::approach;
use crate::utilities::vector::Vector;
use crate::utilities::vector_math::RotValue;

/// Keep the pickup arc continuous while aligning one side hatch with the item.
pub(in crate::npc) fn pickup_turn(ship: ShipMotion, turn: f64) -> f64 {
    let rate = ship.maximum_turn_rate;
    if rate <= 0.0 {
        return 0.0;
    }
    let spin = (turn * rate).clamp(-1.35, 1.35);
    spin.clamp(ship.spin - 0.28, ship.spin + 0.28) / rate
}

pub const COLLECTION_TURN_GAIN: f64 = 3.5;
pub(in crate::npc) const MAX_PROJECTILE_FORECASTS: usize = 6;
const MAX_CLEARANCE_ORE_IMPACT: f64 = 24.0;

pub(in crate::npc) fn sustained_clearance_turn(ship: ShipMotion, controls: (f64, f64)) -> bool {
    controls.0 <= 0.08
        && controls.1.abs() >= 0.32
        && ship.spin.abs() >= ship.maximum_turn_rate * 0.25
        && controls.1 * ship.spin > 0.0
        && ship.velocity.length_squared() < 22.0_f64.powi(2)
}

#[derive(Clone, Copy, Debug)]
pub enum ForecastKind {
    Ship,
    PoweredShip {
        motion: ShipMotion,
        controls: (f64, f64),
    },
    Station {
        local_movement_radius: f64,
    },
    Asteroid,
    DecayingAsteroid,
    GameObject,
}

impl ForecastKind {
    fn is_asteroid(self) -> bool {
        matches!(self, Self::Asteroid | Self::DecayingAsteroid)
    }
}

pub struct ForecastSource<'a> {
    pub object: &'a GameObject,
    pub kind: ForecastKind,
    pub prepared: Option<PreparedCollisionBody<'a, ObjectCollider>>,
}

struct ForecastNeighbor<'a, T> {
    object: &'a GameObject,
    kind: ForecastKind,
    source: T,
}

pub struct ForecastOptions<'a> {
    pub catalog: &'a Catalog,
    pub ship_motion: ShipMotion,
    pub tick: u64,
    pub docking: bool,
    pub can_dock: bool,
    pub can_collect: bool,
    pub centers: SmallVec<[Vector; 4]>,
}

struct ForecastBody {
    object: GameObject,
    id: BodyId,
    velocity: Vector,
    spin: f64,
}

#[derive(Clone, Copy)]
#[cfg_attr(feature = "benchmark-fixtures", derive(serde::Serialize))]
pub struct HeldControls {
    pub initial: (f64, f64),
    pub after: Option<(f64, (f64, f64))>,
}

impl HeldControls {
    pub(super) fn constant(initial: (f64, f64)) -> Self {
        Self {
            initial,
            after: None,
        }
    }

    pub(super) fn coast_after(initial: (f64, f64), seconds: f64) -> Self {
        Self {
            initial,
            after: Some((seconds, (0.0, 0.0))),
        }
    }

    pub(in crate::npc) fn phase_tick(self, started_at: u64, step: f64) -> Option<u64> {
        let (seconds, _) = self.after?;
        Some(started_at + ((seconds - 1e-9) / step).ceil() as u64)
    }

    pub(in crate::npc) fn remaining(self, elapsed: f64) -> Self {
        let Some((seconds, command)) = self.after else {
            return self;
        };
        if elapsed + 1e-9 >= seconds {
            return Self::constant(command);
        }
        Self {
            initial: self.initial,
            after: Some((seconds - elapsed, command)),
        }
    }
}

#[derive(Clone, Copy)]
enum ForecastCourse<'a> {
    Follow { bay: f64 },
    Coast,
    Drill(Option<DrillContinuation<'a>>),
    Hold { coast_after: f64 },
}

#[derive(Clone, Copy)]
pub(in crate::npc) struct PickupForecastLimit<'a> {
    pub latest_catch: f64,
    pub can_improve: &'a dyn Fn(&GameObject, f64, f64) -> bool,
}

pub struct ContactPrediction {
    pub safe: bool,
    pub collision_damage: f64,
    pub projectile_hit: bool,
    pub arrived: bool,
    pub(in crate::npc) initial_input_failure_time: Option<f64>,
    pub seconds: f64,
    pub distance: f64,
    pub closest_distance: f64,
    pub(in crate::npc) closest_centers: f64,
    pub pickup_impact: f64,
    loose_ore_impact: f64,
    pub(in crate::npc) ore_positions: SmallVec<[Vector; 4]>,
    pub(in crate::npc) additional_catches: SmallVec<[i64; 4]>,
    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    pub catch_mount: Option<usize>,
    drills: SmallVec<[DrillContact; 4]>,
    pub ship: GameObject,
    pub target: GameObject,
}

#[derive(Clone, Copy)]
pub(in crate::npc) struct DrillContact {
    pub first: f64,
    pub last: f64,
    pub ticks: u32,
    pub local_point: Vector,
    pub segment: Option<usize>,
    pub damage_per_tick: f64,
}

pub(in crate::npc) struct DrillProgress<'a> {
    pub contacts: &'a [DrillContact],
    pub next_contact: f64,
    pub remaining_contacts: u64,
    pub contacts_per_tick: usize,
    pub last_tick: f64,
}

type DrillContinuation<'a> = &'a dyn Fn(DrillProgress<'_>) -> bool;

#[derive(Clone, Copy)]
struct DrillOverlap {
    depth: f64,
    target: ObjectCollider,
    local_point: Vector,
}

#[derive(Clone)]
struct ProjectedDrill {
    mount: usize,
    model_part: usize,
    state: ModulePart,
    spec: Arc<Module>,
    activated_health: Option<f64>,
    power: f64,
    target_activation: f64,
    contact: Option<DrillOverlap>,
}

#[derive(Clone, Copy)]
struct OreDeflection {
    item: i64,
    position: Vector,
    velocity: Vector,
    tick: u64,
}

pub struct ContactForecast<'a> {
    sources: Vec<ForecastSource<'a>>,
    options: ForecastOptions<'a>,
    pub rocks: bool,
    pub(in crate::npc) precise_pickup: bool,
    pub(in crate::npc) pickup_center: Option<Vector>,
    pub(in crate::npc) pickup_offset: f64,
    pub(in crate::npc) shared_search: bool,
    hatch_radii: SmallVec<[(Vector, f64); 4]>,
    hatch_frames: Vec<Vec<ProjectedCollider>>,
    protected_pickup: Option<i64>,
    protect_ore: bool,
    allow_ore_adjustment: bool,
    record_ore_positions: bool,
    cargo_slots: usize,
    incoming: [Option<&'a Projectile>; MAX_PROJECTILE_FORECASTS],
    drills: SmallVec<[ProjectedDrill; 1]>,
}

struct ProjectedCollider {
    geometry: ColliderGeometry<'static, ObjectCollider>,
    outline: Option<Vec<Point>>,
}

impl ProjectedCollider {
    fn from_geometry(geometry: &ColliderGeometry<'_, ObjectCollider>) -> Self {
        Self {
            geometry: ColliderGeometry {
                outline: None,
                ..*geometry
            },
            outline: geometry.outline.map(<[Point]>::to_vec),
        }
    }

    fn geometry(&self) -> ColliderGeometry<'_, ObjectCollider> {
        ColliderGeometry {
            outline: self.outline.as_deref(),
            ..self.geometry
        }
    }
}

impl<'a> ContactForecast<'a> {
    #[cfg(test)]
    pub fn new(
        options: ForecastOptions<'a>,
        ship: ForecastSource<'a>,
        target: ForecastSource<'a>,
        nearby: impl IntoIterator<Item = ForecastSource<'a>>,
    ) -> Self {
        Self::with_terrain_reach(
            options,
            ship,
            target,
            nearby.into_iter().map(|source| ForecastNeighbor {
                object: source.object,
                kind: source.kind,
                source,
            }),
            0.0,
            |source, _| source,
        )
    }

    fn with_terrain_reach<T>(
        options: ForecastOptions<'a>,
        ship: ForecastSource<'a>,
        target: ForecastSource<'a>,
        nearby: impl IntoIterator<Item = ForecastNeighbor<'a, T>>,
        terrain_reach: f64,
        prepare: impl Fn(T, ForecastKind) -> ForecastSource<'a>,
    ) -> Self {
        let mut sources = vec![ship, target];
        let pickup = sources[1].object.item && !options.centers.is_empty();
        let mut rocks = false;
        for ForecastNeighbor {
            object,
            kind,
            source,
        } in nearby
        {
            if object.dead || object.id == sources[1].object.id || object.id == sources[0].object.id
            {
                continue;
            }
            let padding = match kind {
                ForecastKind::Station { .. } => options.ship_motion.maximum_speed * 6.0,
                ForecastKind::Ship | ForecastKind::PoweredShip { .. } => {
                    let velocity = object.velocity - sources[0].object.velocity;
                    60.0 + velocity.length().min(650.0) * 1.5
                }
                ForecastKind::Asteroid | ForecastKind::DecayingAsteroid => {
                    let reach = if pickup || options.docking {
                        60.0 + options.ship_motion.maximum_speed * 1.2
                    } else {
                        60.0
                    };
                    reach.max(terrain_reach)
                }
                _ => continue,
            };
            let reach = object.radius + options.ship_motion.radius + padding;
            let distance = sources[0]
                .object
                .position
                .distance_squared(object.position)
                .min(sources[1].object.position.distance_squared(object.position));
            if distance < reach * reach {
                let source = prepare(source, kind);
                if kind.is_asteroid()
                    && source
                        .prepared
                        .as_ref()
                        .is_none_or(|body| body.fixtures().next().is_none())
                {
                    continue;
                }
                rocks |= kind.is_asteroid()
                    && distance < (object.radius + options.ship_motion.radius + 60.0).powi(2);
                sources.push(source);
            }
        }
        // Hold one hatch throughout each candidate trajectory. Re-selecting a
        // mirror-image hatch mid-pass predicts a needless steering reversal.
        let own = sources[0].object;
        let item = sources[1].object;
        let pickup_center = options.centers.iter().copied().min_by(|&a, &b| {
            let error =
                |center| heading_error(Self::hatch_bearing(own, item, center) - own.rotation).abs();
            error(a).total_cmp(&error(b))
        });
        Self {
            sources,
            pickup_center,
            pickup_offset: 0.0,
            shared_search: false,
            hatch_radii: SmallVec::new(),
            options,
            rocks,
            precise_pickup: false,
            hatch_frames: Vec::new(),
            protected_pickup: None,
            protect_ore: false,
            allow_ore_adjustment: false,
            record_ore_positions: false,
            cargo_slots: usize::MAX,
            incoming: [None; MAX_PROJECTILE_FORECASTS],
            drills: SmallVec::new(),
        }
    }

    pub(in crate::npc) fn track_ore_near_cut(
        &mut self,
        item: ForecastSource<'a>,
        pickup: Option<i64>,
    ) {
        self.protect_loose_ore(pickup, pickup.is_none());
        self.sources.push(item);
    }

    pub(in crate::npc) fn protect_loose_ore(
        &mut self,
        pickup: Option<i64>,
        allow_adjustment: bool,
    ) {
        self.protect_ore = true;
        self.protected_pickup = pickup;
        self.allow_ore_adjustment = allow_adjustment;
    }

    pub(in crate::npc) fn record_loose_ore_positions(&mut self) {
        self.record_ore_positions = true;
    }

    pub(in crate::npc) fn prepare_drill(&mut self, ship: &Ship) {
        self.drills.clear();
        for (mount, installation) in ship.craft.mounts.iter().enumerate() {
            let Some(module) = installation.module.as_ref().filter(|module| {
                module.spec.behavior == "hornDrill"
                    && installation.health >= 1.0
                    && ship.craft.hulls[installation.hull].present
            }) else {
                continue;
            };
            for (model_part, state) in module.parts.iter().copied().enumerate() {
                self.drills.push(ProjectedDrill {
                    mount,
                    model_part,
                    state,
                    spec: Arc::clone(&module.spec),
                    activated_health: installation.health_activated,
                    power: ship.systems_power,
                    target_activation: 0.0,
                    contact: None,
                });
            }
        }
    }

    pub(in crate::npc) fn single_drill_damage_per_tick(&self) -> Option<f64> {
        let [drill] = self.drills.as_slice() else {
            return None;
        };
        let dt = self.options.catalog.simulation.simulation_step;
        Some(drill.spec.damage * drill.spec.damage_steps_per_second * dt)
    }

    pub(in crate::npc) fn avoid_projectiles(
        &mut self,
        shots: impl IntoIterator<Item = &'a Projectile>,
    ) {
        let mut shots = shots.into_iter();
        self.incoming = std::array::from_fn(|_| shots.next());
    }

    pub(in crate::npc) fn add_pickup_neighbors(
        &mut self,
        nearby: impl Iterator<Item = ForecastSource<'a>>,
    ) {
        let ship = self.sources[0].object;
        let target = self.target();
        let mut items: Vec<_> = nearby
            .filter(|source| {
                let item = source.object;
                item.item
                    && !item.dead
                    && !self
                        .sources
                        .iter()
                        .any(|tracked| tracked.object.id == item.id)
                    && source
                        .prepared
                        .as_ref()
                        .is_some_and(|body| body.fixtures().next().is_some())
            })
            .filter_map(|source| {
                let item = source.object;
                let gap_to_course = |object: &GameObject| {
                    let offset = object.position - item.position;
                    let motion = (object.velocity - item.velocity) * 2.8;
                    crate::npc::shared::perception::closest_point_on_segment(
                        Vector::ZERO,
                        offset,
                        offset + motion,
                    )
                    .length()
                };
                let gap = gap_to_course(ship).min(gap_to_course(target));
                (gap < ship.radius + item.radius + 35.0).then_some((gap, source))
            })
            .collect();
        items.sort_unstable_by(|(a, source_a), (b, source_b)| {
            a.total_cmp(b)
                .then_with(|| source_a.object.id.cmp(&source_b.object.id))
        });
        let limit = if self.precise_pickup { 7 } else { 4 };
        self.sources
            .extend(items.into_iter().take(limit).map(|(_, item)| item));
    }

    pub(in crate::npc) fn predict_hatch_opening(&mut self, ship: &Ship) {
        let target = self.target();
        if !target.item
            || ship.craft.object.player_number.is_none()
            || target.message.is_none() && ship.craft.cargo_contents.len() >= ship.cargo_space
        {
            return;
        }
        self.precise_pickup = true;
        self.cargo_slots = ship
            .cargo_space
            .saturating_sub(ship.craft.cargo_contents.len());
        let own = &ship.craft.object;
        let inverse = RotValue::new(-own.rotation);
        ship.craft.with_hitboxes(|hitboxes| {
            self.hatch_radii
                .extend(
                    hitboxes
                        .iter()
                        .filter(|hitbox| hitbox.catches)
                        .map(|hitbox| {
                            (
                                inverse.rotate(hitbox.pose.position - own.position),
                                hitbox.radius,
                            )
                        }),
                );
        });
        let power = ship.systems_power.clamp(0.0, 1.0);
        self.project_hatches(ship, power, true);
    }

    pub(in crate::npc) fn predict_hatch_closing(&mut self, ship: &Ship) {
        self.options.can_collect = false;
        self.project_hatches(ship, 0.0, false);
    }

    fn project_hatches(&mut self, ship: &Ship, power: f64, open: bool) {
        let mut changed = false;
        let mut seconds: f64 = 0.0;
        for mount in &ship.craft.mounts {
            let Some(module) = mount.module.as_ref().filter(|module| {
                module.spec.behavior == "cargoHatch"
                    && mount.health >= 1.0
                    && ship.craft.hulls[mount.hull].present
            }) else {
                continue;
            };
            for mut part in module.parts.iter().copied() {
                changed |= part.set_active(&module.spec, mount.health_activated, f64::from(open));
                let target = part.active * power;
                let rate = part.activation_rate(target, &module.spec);
                if rate > 0.0 {
                    seconds = seconds.max((target - part.activation_progress).abs() / rate);
                }
            }
        }
        if !changed && seconds <= f64::EPSILON {
            return;
        }
        let dt = self.options.catalog.simulation.simulation_step;
        let ticks = ((seconds.min(4.0) / dt).ceil() as u32).max(1);
        for tick in 1..=ticks {
            ship.craft
                .with_projected_hatches(f64::from(tick) * dt, power, open, |hitboxes| {
                    self.options.can_collect |= open
                        && hitboxes
                            .iter()
                            .any(|hitbox| hitbox.catches && hitbox.collides);
                    self.hatch_frames.push(
                        hitboxes
                            .iter()
                            .map(ProjectedCollider::from_geometry)
                            .collect(),
                    );
                });
        }
    }

    pub fn target(&self) -> &GameObject {
        self.sources[1].object
    }

    pub fn pickup_controls(&self) -> (f64, f64) {
        self.controls_for(self.sources[0].object, self.target(), 0.0)
    }

    pub fn centers(&self) -> &[Vector] {
        &self.options.centers
    }

    pub(in crate::npc) fn pickup_thrust_limit(&self) -> f64 {
        if self.precise_pickup {
            if self.rocks { 0.50 } else { 0.72 }
        } else {
            1.0
        }
    }

    pub(in crate::npc) fn additional_pickup_savings(
        &self,
        path: &ContactPrediction,
        next: &[Vector],
    ) -> f64 {
        path.additional_catches
            .iter()
            .filter(|&&id| {
                self.sources.iter().any(|source| {
                    let item = source.object;
                    item.id == id
                        && next
                            .iter()
                            .any(|&point| point.distance_squared(item.position) < 1.0)
                })
            })
            .count()
            .min(2) as f64
            * 1.5
    }

    pub(in crate::npc) fn maximum_pickup_savings(&self, next: &[Vector]) -> f64 {
        self.sources[2..]
            .iter()
            .filter(|source| {
                source.object.item
                    && next
                        .iter()
                        .any(|&point| point.distance_squared(source.object.position) < 1.0)
            })
            .take(2)
            .count() as f64
            * 1.5
    }

    pub(in crate::npc) fn has_close_pickup_followup(&self, next: &[Vector]) -> bool {
        if !self.precise_pickup || self.cargo_slots < 2 {
            return false;
        }
        let ship = self.options.ship_motion;
        let target = self.target();
        self.sources.iter().any(|source| {
            let item = source.object;
            item.id != target.id
                && item.item
                && item.position.distance_squared(target.position)
                    < (ship.model_radius * 2.1).powi(2)
                && item.position.distance_squared(ship.position) < (ship.model_radius * 3.0).powi(2)
                && next
                    .iter()
                    .any(|&point| point.distance_squared(item.position) < 1.0)
        })
    }

    pub(in crate::npc) fn outboard_offset(&self, center: Vector, fraction: f64) -> f64 {
        self.hatch_radii
            .iter()
            .find(|(mouth, _)| mouth.distance_squared(center) < 0.01)
            .map_or(0.0, |(_, radius)| fraction * radius * center.y.signum())
    }

    pub fn source_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.sources.iter().map(|source| source.object.id)
    }

    pub fn predict(
        &self,
        thrust: f64,
        turn: f64,
        horizon: f64,
        bay: f64,
    ) -> Option<ContactPrediction> {
        self.predict_motion(
            HeldControls::constant((thrust, turn)),
            horizon,
            ForecastCourse::Follow { bay },
            None,
        )
    }

    pub(super) fn predict_competitive_pickup(
        &self,
        controls: (f64, f64),
        horizon: f64,
        limit: PickupForecastLimit<'_>,
    ) -> Option<ContactPrediction> {
        self.predict_motion(
            HeldControls::constant(controls),
            horizon,
            ForecastCourse::Follow { bay: 0.0 },
            Some(limit),
        )
    }

    pub(super) fn held_competitive_pickup(
        &self,
        controls: HeldControls,
        horizon: f64,
        limit: PickupForecastLimit<'_>,
    ) -> Option<ContactPrediction> {
        self.predict_motion(
            controls,
            horizon,
            ForecastCourse::Hold {
                coast_after: horizon,
            },
            Some(limit),
        )
    }

    pub(in crate::npc) fn held_motion(
        &self,
        controls: HeldControls,
        horizon: f64,
    ) -> Option<ContactPrediction> {
        self.held_motion_then_coast(controls, horizon, 0.0)
    }

    pub(in crate::npc) fn held_motion_then_coast(
        &self,
        controls: HeldControls,
        hold: f64,
        coast: f64,
    ) -> Option<ContactPrediction> {
        self.predict_motion(
            controls,
            hold + coast,
            ForecastCourse::Hold { coast_after: hold },
            None,
        )
    }

    pub(in crate::npc) fn reliable_pickup(
        &self,
        prediction: &ContactPrediction,
        controls: (f64, f64),
        horizon: f64,
    ) -> bool {
        self.reliable_capture(
            prediction,
            HeldControls::constant(controls),
            horizon,
            ForecastCourse::Follow { bay: 0.0 },
        )
    }

    pub(in crate::npc) fn reliable_held_pickup(
        &self,
        prediction: &ContactPrediction,
        controls: HeldControls,
        horizon: f64,
    ) -> bool {
        self.reliable_capture(
            prediction,
            controls,
            horizon,
            ForecastCourse::Hold {
                coast_after: horizon,
            },
        )
    }

    fn reliable_capture(
        &self,
        prediction: &ContactPrediction,
        controls: HeldControls,
        horizon: f64,
        course: ForecastCourse<'_>,
    ) -> bool {
        if !prediction.safe || !prediction.arrived {
            return false;
        }
        if prediction.pickup_impact <= 10.0 {
            return true;
        }
        // A door or hull can guide ore into the sensor. Check that small
        // changes to the first input still catch it on the same course.
        let (thrust, turn) = controls.initial;
        let latest = prediction.seconds + 0.75;
        let limit = PickupForecastLimit {
            latest_catch: latest,
            can_improve: &|_, seconds, _| seconds <= latest,
        };
        [(0.03, -0.055), (-0.03, 0.055)]
            .into_iter()
            .all(|(change_thrust, change_turn)| {
                let initial = (
                    (thrust + change_thrust).clamp(0.0, 1.0),
                    (turn + change_turn).clamp(-1.0, 1.0),
                );
                self.predict_motion(
                    HeldControls {
                        initial,
                        ..controls
                    },
                    horizon,
                    course,
                    Some(limit),
                )
                .is_some_and(|path| path.safe && path.arrived && path.seconds <= latest)
            })
    }

    pub(in crate::npc) fn avoids_bad_pickup_contact(
        &self,
        controls: (f64, f64),
        horizon: f64,
    ) -> bool {
        self.coast_motion(controls, horizon).is_some_and(|path| {
            path.safe
                && (path.pickup_impact <= 8.0
                    || self.reliable_capture(
                        &path,
                        HeldControls::constant(controls),
                        horizon,
                        ForecastCourse::Coast,
                    ))
        })
    }

    pub(in crate::npc) fn guard_pickup_controls(
        &self,
        controls: (f64, f64),
        following: bool,
    ) -> (f64, f64) {
        if !self.precise_pickup || self.avoids_bad_pickup_contact(controls, 0.9) {
            return controls;
        }
        if following
            && self
                .predict(controls.0, controls.1, 2.8, 0.0)
                .is_some_and(|path| self.reliable_pickup(&path, controls, 2.8))
        {
            return controls;
        }
        self.gentler_pickup_controls(controls, |input| self.avoids_bad_pickup_contact(input, 0.9))
            .unwrap_or((0.0, 0.0))
    }

    pub(in crate::npc) fn guard_inbound_pickup(&self, controls: (f64, f64)) -> Option<(f64, f64)> {
        let ship = self.sources[0].object;
        let item = self.target();
        let offset = item.position - ship.position;
        let speed = (ship.velocity - item.velocity).dot(offset.normalized());
        if speed < 68.0 {
            return None;
        }
        let horizon = 2.0;
        let ordinary = self.predict(controls.0, controls.1, horizon, 0.0)?;
        if ordinary.pickup_impact < 24.0 || self.reliable_pickup(&ordinary, controls, horizon) {
            return None;
        }
        // A coast check can pass while the bow is still a second or more
        // away from the item. Check turns to either side before the hull
        // reaches it, including their actual effect on both cargo hatches.
        [-0.64, -0.41, -0.22, 0.0, 0.22, 0.41, 0.64]
            .into_iter()
            .flat_map(|turn| [(0.0, turn), (0.20, turn)])
            .filter_map(|input| {
                let plan = HeldControls::coast_after(input, 0.4);
                let path = self.held_motion(plan, horizon)?;
                let caught = self.reliable_held_pickup(&path, plan, horizon);
                if !path.safe || !caught && path.pickup_impact > 8.0 {
                    return None;
                }
                let cost = if caught {
                    path.seconds
                } else {
                    path.distance + path.closest_distance * 0.4
                } + (input.1 - controls.1).abs() * 2.0;
                Some((caught, cost, input))
            })
            .min_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.total_cmp(&b.1)))
            .map(|(_, _, input)| input)
    }

    pub(in crate::npc) fn guard_clearance_controls(&self, controls: (f64, f64)) -> (f64, f64) {
        let repeated_turn = self.protected_pickup.is_none()
            && sustained_clearance_turn(self.options.ship_motion, controls);
        // A slow turn can still sweep the horn quickly across nearby ore.
        // Use a gentler turn when the forecast predicts a hard knock.
        let slow_clearance = self.allow_ore_adjustment && controls.0 <= 0.08;
        let clears_ore = |path: ContactPrediction| {
            path.safe && (!slow_clearance || path.loose_ore_impact <= MAX_CLEARANCE_ORE_IMPACT)
        };
        let turn_duration = self.options.catalog.npc_movement.decision_interval * 3.0;
        let safe = |input| {
            if !self.coast_motion(input, 0.9).is_some_and(clears_ore) {
                return false;
            }
            // The next steering decisions can keep turning toward the
            // same face. A coast after one decision can miss that sweep.
            !repeated_turn
                || input == (0.0, 0.0)
                || self
                    .held_motion(HeldControls::coast_after(input, turn_duration), 0.9)
                    .is_some_and(clears_ore)
        };
        if safe(controls) {
            return controls;
        }
        self.gentler_pickup_controls(controls, safe)
            .or_else(|| {
                // Coasting can leave a wing sweeping into the loose ore.
                // Try both sides before accepting the existing momentum.
                [-0.7, 0.7]
                    .into_iter()
                    .flat_map(|turn| [(0.0, turn), (0.28, turn)])
                    .find(|&input| safe(input))
            })
            .unwrap_or((0.0, 0.0))
    }

    fn gentler_pickup_controls(
        &self,
        controls: (f64, f64),
        safe: impl Fn((f64, f64)) -> bool,
    ) -> Option<(f64, f64)> {
        let mut previous = controls;
        [
            (controls.0 * 0.25, controls.1),
            (0.0, controls.1),
            (0.0, controls.1 * 0.4),
            (0.0, 0.0),
        ]
        .into_iter()
        .find(|&input| input != std::mem::replace(&mut previous, input) && safe(input))
    }

    pub(in crate::npc) fn coast_motion(
        &self,
        controls: (f64, f64),
        horizon: f64,
    ) -> Option<ContactPrediction> {
        self.predict_motion(
            HeldControls::constant(controls),
            horizon,
            ForecastCourse::Coast,
            None,
        )
    }

    pub(in crate::npc) fn drill_contact_ticks(
        &self,
        controls: (f64, f64),
        horizon: f64,
    ) -> Option<u32> {
        self.drill_approach(HeldControls::constant(controls), horizon, |_| true)
            .map(|contact| contact.ticks)
    }

    pub(in crate::npc) fn drill_approach(
        &self,
        controls: HeldControls,
        horizon: f64,
        accepts: impl Fn(DrillContact) -> bool,
    ) -> Option<DrillContact> {
        self.drill_approach_while(controls, horizon, accepts, None)
    }

    pub(in crate::npc) fn drill_approach_while(
        &self,
        controls: HeldControls,
        horizon: f64,
        accepts: impl Fn(DrillContact) -> bool,
        worthwhile: Option<DrillContinuation<'_>>,
    ) -> Option<DrillContact> {
        self.predict_motion(controls, horizon, ForecastCourse::Drill(worthwhile), None)
            .filter(|prediction| prediction.safe)
            .and_then(|prediction| {
                prediction
                    .drills
                    .into_iter()
                    .filter(|&contact| accepts(contact))
                    .max_by(|a, b| {
                        a.ticks
                            .cmp(&b.ticks)
                            .then_with(|| b.first.total_cmp(&a.first))
                    })
            })
    }

    fn predict_motion(
        &self,
        controls: HeldControls,
        horizon: f64,
        course: ForecastCourse<'_>,
        pickup_limit: Option<PickupForecastLimit<'_>>,
    ) -> Option<ContactPrediction> {
        let (mut thrust, mut turn) = controls.initial;
        let rules = &self.options.catalog.simulation;
        let motion = self.options.ship_motion;
        let (activate_drill, worthwhile) = match course {
            ForecastCourse::Drill(worthwhile) => (true, worthwhile),
            _ => (false, None),
        };
        let mut world = World::new(rules);
        let mut bodies = Vec::with_capacity(self.sources.len());
        let mut hatch_geometry = None;
        for (index, source) in self.sources.iter().enumerate() {
            let prepared = source.prepared.as_ref()?;
            let mut object = source.object.clone();
            object.speed_limit = match source.kind {
                _ if index == 0 => motion.maximum_speed,
                ForecastKind::PoweredShip { motion, .. } => motion.maximum_speed,
                _ => source.object.max_speed(),
            };
            let id = world.create_body();
            world.set_transform(id, object.position, object.rotation);
            world.set_inverse_mass(
                id,
                prepared.body.inverse_mass(),
                prepared.body.inverse_inertia(),
            );
            if index == 0 && !self.hatch_frames.is_empty() {
                hatch_geometry = Some(CollisionGeometry::new(id));
            } else {
                for fixture in prepared.fixtures() {
                    world.create_fixture(
                        id,
                        fixture.shape.clone(),
                        FixtureOptions {
                            user_data: fixture.user_data,
                            physical: fixture.physical,
                        },
                    )?;
                }
            }
            world.set_proxy_radius(id, prepared.radius);
            if matches!(source.kind, ForecastKind::DecayingAsteroid) && object.dead {
                world.destroy_body(id);
            }
            bodies.push(ForecastBody {
                object,
                id,
                velocity: Vector::ZERO,
                spin: 0.0,
            });
        }
        let mut drills = SmallVec::new();
        for drill in &self.drills {
            // During a pickup a cooling tip can still make contact, but a
            // tip below its activation threshold cannot become ready.
            if !activate_drill && !drill.state.drill_ready(&drill.spec) {
                continue;
            }
            let mut drill = drill.clone();
            drill.state.set_active(
                &drill.spec,
                drill.activated_health,
                f64::from(activate_drill),
            );
            drill.target_activation = drill.state.active * drill.power;
            drills.push(drill);
        }
        let mut listener = ForecastContacts {
            options: &self.options,
            sources: &self.sources,
            rules: rules.into(),
            frame_tick: self.options.tick,
            safe: true,
            collision_damage: 0.0,
            arrived: false,
            target_dead: false,
            pickup_impact: 0.0,
            loose_ore_impact: 0.0,
            #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
            catch_mount: None,
            protected_pickup: self.protected_pickup,
            protect_ore: self.protect_ore,
            allow_ore_adjustment: self.allow_ore_adjustment,
            protect_neighboring_ore: self.precise_pickup,
            ore_deflections: SmallVec::new(),
            cargo_slots: self.cargo_slots,
            collected: SmallVec::new(),
            collecting: SmallVec::new(),
            drills,
        };
        let mut closest_squared = f64::INFINITY;
        let mut closest_centers = self.sources[0]
            .object
            .position
            .distance_squared(self.sources[1].object.position);
        let mut drill_contacts = SmallVec::<[DrillContact; 4]>::new();
        let mut spent = [false; MAX_PROJECTILE_FORECASTS];
        let mut additional_catches = SmallVec::new();
        let dt = rules.simulation_step;
        let substeps = rules.update_tiers["visible"].substeps;
        let drift_substeps = rules.update_tiers["drift"].substeps;
        let visible_step = dt / f64::from(substeps);
        let drift_step = dt / f64::from(drift_substeps);
        let interval =
            1.max((self.options.catalog.npc_movement.decision_interval / dt).round() as u64);
        let stations: SmallVec<[(usize, f64); 2]> = self
            .sources
            .iter()
            .enumerate()
            .filter_map(|(index, source)| match source.kind {
                ForecastKind::Station {
                    local_movement_radius,
                } => Some((index, local_movement_radius)),
                _ => None,
            })
            .collect();
        let mut parents = SmallVec::<[MovementParent; 2]>::new();
        let mut seconds = 0.0;
        let mut initial_input_failure_time = None;
        let mut projectile_hit = false;
        let mut hatch_colliders = Vec::new();
        let check_pickup_exit = self.precise_pickup && self.sources.len() > 2;
        let exit_time = if check_pickup_exit { 1.2 } else { 0.0 };
        let mut catch = None;
        let mut coast_start = None;
        let mut coast_start_ore = None;
        let ore_positions = |bodies: &[ForecastBody]| {
            if self.record_ore_positions {
                bodies
                    .iter()
                    .filter(|body| body.object.item && body.object.mined)
                    .map(|body| body.object.position)
                    .collect()
            } else {
                SmallVec::new()
            }
        };
        let object = self.sources[0].object;
        let hatch_pose = GeometryPose {
            pose: Pose {
                position: object.position,
                rotation: object.rotation,
            },
            mass: object.mass,
            force_mass: object.force_mass(),
            angular_inertia_scale: object.angular_inertia_scale,
            source: None,
        };
        let ticks = ((horizon + exit_time) / dt).ceil() as u64;
        for tick in 0..ticks {
            if let Some(frame) = self.hatch_frames.get(tick as usize)
                && let Some(hatch_geometry) = &mut hatch_geometry
            {
                hatch_colliders.clear();
                hatch_colliders.extend(frame.iter().map(ProjectedCollider::geometry));
                hatch_geometry.synchronize(&mut world, hatch_pose, &hatch_colliders);
            }
            match course {
                _ if catch.is_some() => (thrust, turn) = (0.0, 0.0),
                ForecastCourse::Follow { bay } if tick > 0 && tick % interval == 0 => {
                    (thrust, turn) = self.controls_for(&bodies[0].object, &bodies[1].object, bay);
                }
                ForecastCourse::Coast if tick >= interval => (thrust, turn) = (0.0, 0.0),
                ForecastCourse::Hold { coast_after } if tick as f64 * dt + 1e-9 >= coast_after => {
                    (thrust, turn) = (0.0, 0.0);
                }
                ForecastCourse::Hold { .. } | ForecastCourse::Drill(_) => {
                    (thrust, turn) = controls.remaining(tick as f64 * dt).initial;
                }
                _ => {}
            }
            parents.clear();
            parents.extend(stations.iter().map(|&(index, radius)| {
                let object = &bodies[index].object;
                let mut parent =
                    MovementParent::radial(object.id, object.position, object.spin, radius);
                parent.dead = object.dead;
                parent
            }));
            let mut next_parent = 0;
            for index in 0..bodies.len() {
                let future = &mut bodies[index];
                let object = &mut future.object;
                let kind = self.sources[index].kind;
                if matches!(kind, ForecastKind::DecayingAsteroid) && object.dead {
                    continue;
                }
                let start = Pose {
                    position: object.position,
                    rotation: object.rotation,
                };
                let craft = matches!(
                    kind,
                    ForecastKind::Ship
                        | ForecastKind::PoweredShip { .. }
                        | ForecastKind::Station { .. }
                );
                let decaying = match kind {
                    ForecastKind::Asteroid => Some(false),
                    ForecastKind::DecayingAsteroid => Some(true),
                    _ => None,
                };
                let flight = if index == 0 {
                    Some((motion, (thrust, turn)))
                } else if let ForecastKind::PoweredShip { motion, controls } = kind
                    && tick as f64 * dt < 0.8
                {
                    // Nearby craft can continue accelerating or rotating
                    // before the next steering observation.
                    Some((motion, controls))
                } else {
                    None
                };
                let (steps, step) = if !craft && object.velocity == Vector::ZERO {
                    (drift_substeps, drift_step)
                } else {
                    (substeps, visible_step)
                };
                for _ in 0..steps {
                    if let Some((motion, (thrust, turn))) = flight {
                        let turn_acceleration = motion.angular_acceleration * step;
                        object.spin += (turn * motion.maximum_turn_rate - object.spin)
                            .clamp(-turn_acceleration, turn_acceleration);
                        if thrust != 0.0 {
                            object.velocity = move_point(
                                object.velocity,
                                object.rotation + object.spin * step,
                                motion.acceleration * thrust * step,
                            );
                        }
                    }
                    object.update(
                        step,
                        MotionContext {
                            parents: &parents,
                            decaying,
                            ..MotionContext::default()
                        },
                    );
                }
                if matches!(kind, ForecastKind::Station { .. }) {
                    // Later bodies observe the station after its motion update.
                    let parent = &mut parents[next_parent];
                    parent.position = object.position;
                    parent.spin = object.spin;
                    parent.dead = object.dead;
                    next_parent += 1;
                }
                if matches!(kind, ForecastKind::DecayingAsteroid) && object.dead {
                    // The live world removes expired debris before solving
                    // contacts. Do not leave its last pose in a future lane.
                    world.destroy_body(future.id);
                    continue;
                }
                future.velocity = (object.position - start.position) * (1.0 / dt);
                future.spin = (object.rotation - start.rotation) / dt;
                world.set_transform(future.id, start.position, start.rotation);
                let body = world.body_mut(future.id).expect("forecast body is live");
                body.linear_velocity = future.velocity;
                body.angular_velocity = future.spin;
            }
            listener.frame_tick = self.options.tick + tick;
            listener.target_dead = bodies[1].object.dead;
            for drill in &mut listener.drills {
                drill.contact = None;
                if drill.state.activation_progress == drill.target_activation {
                    continue;
                }
                let rate = drill
                    .state
                    .activation_rate(drill.target_activation, &drill.spec);
                for _ in 0..substeps {
                    drill.state.activation_progress = approach(
                        drill.state.activation_progress,
                        drill.target_activation,
                        rate * visible_step,
                    );
                }
            }
            let arrived = listener.arrived;
            world.step_with(
                dt,
                rules.physics.velocity_iterations,
                rules.physics.position_iterations,
                &mut listener,
            );
            let elapsed = (tick + 1) as f64 * dt;
            // Either hatch can collect first. In open space the pilot can
            // retarget immediately, so only credit items caught by arrival.
            if !listener.collecting.is_empty() {
                let count_catches = self.precise_pickup
                    && (!arrived
                        || self.rocks
                            && catch
                                .as_ref()
                                .is_some_and(|(at, _, _)| elapsed <= at + 0.45));
                for item in listener.collecting.drain(..) {
                    if count_catches && item != self.target().id {
                        additional_catches.push(item);
                    }
                    listener.collected.push(item);
                }
            }
            for (future, source) in bodies.iter_mut().zip(&self.sources) {
                if matches!(source.kind, ForecastKind::DecayingAsteroid) && future.object.dead {
                    continue;
                }
                let body = world.body(future.id).expect("forecast body is live");
                future.object.position = body.position();
                future.object.rotation = body.angle();
                future.object.velocity += body.linear_velocity - future.velocity;
                future.object.spin += body.angular_velocity - future.spin;
            }
            seconds = elapsed;
            if listener.ore_deflections.iter().any(|impact| {
                if listener.collected.contains(&impact.item) {
                    return false;
                }
                let elapsed = (listener.frame_tick - impact.tick) as f64 * dt;
                let ends_at = catch.as_ref().map_or(horizon, |(at, _, _)| at + exit_time);
                if listener.protect_neighboring_ore
                    && elapsed < 0.27
                    && (seconds + 1e-9 < ends_at || listener.arrived && catch.is_none())
                {
                    // The same contact can guide adjacent ore into the other mouth.
                    return false;
                }
                let body = bodies
                    .iter()
                    .find(|body| body.object.id == impact.item)
                    .expect("deflected ore is a tracked body");
                let item = &body.object;
                let drag = if item.drag.is_nan() {
                    rules.motion.default_drag
                } else {
                    item.drag
                };
                let coast = if drag == 0.0 {
                    elapsed
                } else {
                    -(-drag * elapsed).exp_m1() / drag
                };
                let unperturbed_position = impact.position.add_scaled(impact.velocity, coast);
                let unperturbed_velocity = impact.velocity * (-drag * elapsed).exp();
                let distance = item.position.distance(unperturbed_position);
                let continuing_drift = (item.velocity - unperturbed_velocity).length() * 0.8;
                distance + continuing_drift > motion.model_radius * 1.05
            }) {
                listener.safe = false;
            }
            let (ship, others) = bodies.split_first_mut()?;
            for drill in &listener.drills {
                if let Some(contact) = drill.contact
                    && let Some((body, _)) =
                        others
                            .iter()
                            .zip(&self.sources[1..])
                            .find(|(body, source)| {
                                body.object.id == contact.target.owner && source.kind.is_asteroid()
                            })
                {
                    apply_drill_grip(&mut ship.object, &body.object, &drill.spec, dt);
                    if contact.target.owner == self.target().id {
                        let segment = match contact.target.part {
                            ColliderPart::AsteroidSegment(index) => Some(index),
                            _ => None,
                        };
                        if let Some(record) =
                            drill_contacts.iter_mut().find(|hit| hit.segment == segment)
                        {
                            record.ticks += 1;
                            record.last = seconds;
                        } else {
                            drill_contacts.push(DrillContact {
                                first: seconds,
                                last: seconds,
                                ticks: 1,
                                local_point: contact.local_point,
                                segment,
                                damage_per_tick: drill.spec.damage
                                    * drill.spec.damage_steps_per_second
                                    * dt,
                            });
                        }
                    }
                }
            }
            if let Some(worthwhile) = worthwhile
                && tick + 1 < ticks
                && listener.safe
                && !worthwhile(DrillProgress {
                    contacts: &drill_contacts,
                    next_contact: (tick + 2) as f64 * dt,
                    remaining_contacts: (ticks - tick - 1)
                        .saturating_mul(listener.drills.len() as u64),
                    contacts_per_tick: listener.drills.len(),
                    last_tick: ticks as f64 * dt,
                })
            {
                return None;
            }
            for future in &mut bodies {
                future.object.round_motion();
            }
            closest_centers = closest_centers.min(
                bodies[0]
                    .object
                    .position
                    .distance_squared(bodies[1].object.position),
            );
            if self.incoming[0].is_some()
                && self.trajectory_takes_fire(&bodies, &mut spent, tick as f64 * dt, dt)
            {
                projectile_hit = true;
                listener.safe = false;
            }
            if catch.is_none() && !self.options.centers.is_empty() {
                closest_squared = closest_squared
                    .min(self.hatch_distance_squared(&bodies[0].object, &bodies[1].object));
            }
            if check_pickup_exit && listener.arrived && catch.is_none() {
                if listener.safe
                    && let Some(limit) = pickup_limit
                    && !(limit.can_improve)(&bodies[0].object, seconds, listener.pickup_impact)
                {
                    return None;
                }
                catch = Some((seconds, bodies[0].object.clone(), bodies[1].object.clone()));
            }
            if coast_start.is_none()
                && matches!(course, ForecastCourse::Hold { coast_after }
                    if coast_after < horizon && seconds + 1e-9 >= coast_after)
            {
                coast_start = Some((seconds, bodies[0].object.clone(), bodies[1].object.clone()));
                coast_start_ore = Some(ore_positions(&bodies));
            }
            if listener.safe
                && !listener.arrived
                && let Some(limit) = pickup_limit
                && seconds >= limit.latest_catch
            {
                return None;
            }
            if !listener.safe {
                let control_time = tick as f64 * dt + 1e-9;
                initial_input_failure_time = match course {
                    ForecastCourse::Follow { .. } => tick < interval,
                    ForecastCourse::Hold { coast_after } => {
                        control_time < coast_after
                            && controls.after.is_none_or(|(delay, _)| control_time < delay)
                    }
                    _ => false,
                }
                .then_some(control_time);
                break;
            }
            if listener.arrived && !check_pickup_exit
                || catch
                    .as_ref()
                    .is_some_and(|(at, _, _)| seconds >= at + exit_time)
                || catch.is_none() && seconds + 1e-9 >= horizon
            {
                break;
            }
        }
        let ore_positions = coast_start_ore.unwrap_or_else(|| ore_positions(&bodies));
        let mut objects = bodies.into_iter().map(|body| body.object);
        let (seconds, ship, target) = catch.or(coast_start).unwrap_or_else(|| {
            (
                seconds,
                objects.next().expect("forecast created the ship"),
                objects.next().expect("forecast created the target"),
            )
        });
        let distance = self.hatch_distance_squared(&ship, &target).sqrt();
        Some(ContactPrediction {
            safe: listener.safe,
            collision_damage: listener.collision_damage,
            projectile_hit,
            arrived: listener.arrived,
            initial_input_failure_time,
            seconds,
            distance,
            closest_distance: closest_squared.sqrt().min(distance),
            closest_centers: closest_centers.sqrt(),
            pickup_impact: listener.pickup_impact,
            loose_ore_impact: listener.loose_ore_impact,
            ore_positions,
            additional_catches,
            #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
            catch_mount: listener.catch_mount,
            drills: drill_contacts,
            ship,
            target,
        })
    }

    fn trajectory_takes_fire(
        &self,
        bodies: &[ForecastBody],
        spent: &mut [bool],
        time: f64,
        dt: f64,
    ) -> bool {
        let slop = self.options.catalog.simulation.linear_slop;
        for (&shot, spent) in self.incoming.iter().zip(spent) {
            if *spent {
                continue;
            }
            let Some(shot) = shot else {
                break;
            };
            let Some(mut trace) = shot.forecast_sweep(time, dt) else {
                *spent = true;
                continue;
            };
            let mut first = None;
            let mut limit = 1.0;
            for (index, (body, source)) in bodies.iter().zip(&self.sources).enumerate() {
                let object = &body.object;
                if object.dead
                    || shot.object.player_number.is_some()
                        && shot.object.player_number == object.player_number
                {
                    continue;
                }
                let Some(prepared) = source.prepared.as_ref() else {
                    continue;
                };
                let reach = prepared.radius + shot.object.radius + object.velocity.length() * dt;
                let closest = crate::npc::shared::perception::closest_point_on_segment(
                    object.position,
                    trace.c0,
                    trace.c,
                );
                if closest.distance_squared(object.position) > reach.powi(2) {
                    continue;
                }
                let mut sweep = Sweep::default();
                sweep.c = object.position;
                sweep.c0 = object.position.add_scaled(object.velocity, -dt);
                sweep.a = object.rotation;
                sweep.a0 = object.rotation - object.spin * dt;
                for fixture in prepared.fixtures().filter(|fixture| fixture.physical) {
                    if let Some(fraction) = shot.forecast_contact(
                        fixture.shape.base(),
                        &mut trace,
                        &mut sweep,
                        limit,
                        slop,
                    ) && (first.is_none() || fraction < limit)
                    {
                        first = Some(index);
                        limit = fraction;
                    }
                }
            }
            if first == Some(0) {
                return true;
            }
            *spent = first.is_some();
        }
        false
    }

    fn hatch_distance_squared(&self, ship: &GameObject, target: &GameObject) -> f64 {
        let (sin, cos) = (-ship.rotation).sin_cos();
        let local = RotValue { sin, cos }.rotate(target.position - ship.position);
        self.options
            .centers
            .iter()
            .map(|&center| local.distance_squared(center))
            .fold(f64::INFINITY, f64::min)
    }

    /// Approach on a line through a pickup throat. Aiming the nose at a
    /// nearby item can push it away between two side-mounted hatches.
    fn hatch_bearing(ship: &GameObject, target: &GameObject, center: Vector) -> f64 {
        let offset = target.position - ship.position;
        let distance = offset.length().max(1.0);
        let side = if distance < center.length() {
            center.y.atan2(center.x)
        } else {
            (center.y / distance).clamp(-1.0, 1.0).asin()
        };
        offset.y.atan2(offset.x) - side
    }

    fn controls_for(&self, ship: &GameObject, target: &GameObject, bay: f64) -> (f64, f64) {
        let motion = self.options.ship_motion;
        let careful = self.precise_pickup;
        let docking = self.options.docking;
        let station = DockingStation {
            id: target.id,
            position: target.position,
            velocity: target.velocity,
            rotation: target.rotation,
            spin: target.spin,
            radius: target.radius,
            bays: &[],
        };
        let position = if docking {
            let ship_motion = ShipMotion {
                position: ship.position,
                velocity: ship.velocity,
                model_radius: ship.radius,
                ..motion
            };
            let parent_rate =
                (ship.local_movement.parent == Some(target.id)).then_some(ship.local_movement.rate);
            docking_position(ship_motion, station, bay, parent_rate)
        } else {
            target.position
        };
        let direction = (position - ship.position).normalized();
        let drift = ship.velocity - target.velocity;
        let lateral = drift - direction * drift.dot(direction);
        let mut course = direction * motion.maximum_speed.max(80.0) - lateral * 1.2;
        let mut gain = COLLECTION_TURN_GAIN;
        let mut thrust = 1.0;
        if (self.rocks || careful) && !docking {
            gain = 1.8;
            let distance = ship.position.distance(target.position);
            let clearance = (distance - ship.radius).max(0.0);
            let pickup_speed = 8.0 + clearance * ship.drag * 0.8;
            let approach_speed = 40.0 + distance * ship.drag * 0.8;
            let blend = (clearance / (ship.radius.max(1.0) * 3.0)).min(1.0);
            let speed = motion
                .maximum_speed
                .min(pickup_speed + (approach_speed - pickup_speed) * blend);
            course = target.velocity + (direction * speed.max(80.0) - lateral * 1.2);
            let desired = target.velocity + direction * speed;
            let response = self.options.catalog.npc_movement.response_time;
            let acceleration = desired * ship.drag + (desired - ship.velocity) * (1.0 / response);
            thrust = if motion.acceleration > 0.0 {
                (acceleration.dot(direction_of(ship.rotation)) / motion.acceleration)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        if docking {
            course += target.velocity;
            gain = 1.8;
        }
        let mut angle = heading_error(course.y.atan2(course.x) - ship.rotation);
        if !docking && let Some(center) = self.pickup_center {
            let offset = target.position - ship.position;
            let aim = center + Vector::new(0.0, self.pickup_offset);
            let bias = Self::hatch_bearing(ship, target, aim) - offset.y.atan2(offset.x);
            angle = heading_error(angle + bias);
        }
        if docking && angle.abs() >= 1.65 {
            thrust = 0.0;
        }
        let turn = turn_command(angle, motion.maximum_turn_rate, gain);
        let turn = if (self.rocks || careful) && !docking {
            pickup_turn(
                ShipMotion {
                    spin: ship.spin,
                    ..motion
                },
                turn,
            )
        } else {
            turn
        };
        (
            if careful {
                thrust.min(self.pickup_thrust_limit())
            } else {
                thrust
            },
            turn,
        )
    }
}

impl DockingForecast for ContactForecast<'_> {
    fn controls(&mut self, bay: f64) -> (f64, f64) {
        self.controls_for(self.sources[0].object, self.target(), bay)
    }

    fn reaches_bay(&mut self, bay: f64, thrust: f64, turn: f64, horizon: f64) -> bool {
        self.predict(thrust, turn, horizon, bay)
            .is_some_and(|prediction| prediction.safe && prediction.arrived)
    }
}

struct ForecastContacts<'a> {
    options: &'a ForecastOptions<'a>,
    sources: &'a [ForecastSource<'a>],
    rules: PhysicsRules,
    frame_tick: u64,
    safe: bool,
    collision_damage: f64,
    arrived: bool,
    target_dead: bool,
    pickup_impact: f64,
    loose_ore_impact: f64,
    #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
    catch_mount: Option<usize>,
    protected_pickup: Option<i64>,
    protect_ore: bool,
    allow_ore_adjustment: bool,
    protect_neighboring_ore: bool,
    ore_deflections: SmallVec<[OreDeflection; 4]>,
    cargo_slots: usize,
    collected: SmallVec<[i64; 4]>,
    collecting: SmallVec<[i64; 4]>,
    drills: SmallVec<[ProjectedDrill; 1]>,
}

impl ContactListener<ObjectCollider> for ForecastContacts<'_> {
    fn can_contact(&mut self, a: &Fixture<ObjectCollider>, b: &Fixture<ObjectCollider>) -> bool {
        !self.collected.contains(&a.user_data.owner)
            && !self.collected.contains(&b.user_data.owner)
            && a.user_data.can_contact(b.user_data)
            && b.user_data.can_contact(a.user_data)
    }

    fn pre_solve(&mut self, mut context: ContactContext<'_, ObjectCollider>) {
        let (a, b) = (context.fixture_a.user_data, context.fixture_b.user_data);
        if self.collected.contains(&a.owner) || self.collected.contains(&b.owner) {
            context.contact.enabled = false;
            return;
        }
        let ship = self.sources[0].object;
        let target = self.sources[1].object;
        let docking = self.options.docking;
        let ship_and_target = a.owner == ship.id && b.owner == target.id
            || a.owner == target.id && b.owner == ship.id;
        if docking
            && self.options.can_dock
            && ship_and_target
            && (a.owner == target.id && a.dock_segment || b.owner == target.id && b.dock_segment)
        {
            self.arrived = true;
        }
        if !docking && (a.owner == ship.id || b.owner == ship.id) && a.cargo_contact_allowed(b) {
            let other = if a.owner == ship.id { b.owner } else { a.owner };
            if !self.options.can_collect || self.collecting.contains(&other) {
                return;
            }
            let Some(item) = self
                .sources
                .iter()
                .map(|source| source.object)
                .find(|object| object.id == other && object.item)
            else {
                return;
            };
            let dropped = item.dropped_by.is_some()
                && item.dropped_by == ship.player_number
                && self.frame_tick < item.pickup_after;
            if !dropped
                && !item.dead
                && (other != target.id || !self.target_dead)
                && (item.message.is_some() || self.cargo_slots > 0)
            {
                if item.message.is_none() {
                    self.cargo_slots -= 1;
                }
                self.collecting.push(other);
                #[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
                if other == target.id && !self.arrived {
                    let own = if a.owner == ship.id { a } else { b };
                    if let ColliderPart::Module { mount, .. } = own.part {
                        self.catch_mount = Some(mount);
                    }
                }
                self.arrived |= other == target.id;
            }
            return;
        }
        let (own, other, rock_body) = if a.owner == ship.id {
            (a, b, context.body_b)
        } else {
            (b, a, context.body_a)
        };
        let drill = if own.owner == ship.id
            && let ColliderPart::DrillTip { mount, model_part } = own.part
        {
            self.drills.iter_mut().find(|drill| {
                drill.mount == mount
                    && drill.model_part == model_part
                    && drill.state.drill_ready(&drill.spec)
            })
        } else {
            None
        };
        if drill.is_none() && !context.contact.physical {
            return;
        }
        let manifold = context.world_manifold();
        if manifold.point_count == 0 {
            return;
        }
        if let Some(drill) = drill {
            let depth = manifold.separations[..manifold.point_count]
                .iter()
                .map(|separation| -*separation)
                .fold(0.0_f64, f64::max);
            if drill.contact.is_none_or(|best| depth > best.depth) {
                let local = RotValue::new(-rock_body.angle())
                    .rotate(manifold.points[0] - rock_body.position());
                drill.contact = Some(DrillOverlap {
                    depth,
                    target: other,
                    local_point: local,
                });
            }
        }
        if !context.contact.physical {
            return;
        }
        let a_source = self
            .sources
            .iter()
            .find(|source| source.object.id == a.owner)
            .expect("forecast collider belongs to a source");
        let b_source = self
            .sources
            .iter()
            .find(|source| source.object.id == b.owner)
            .expect("forecast collider belongs to a source");
        if matches!(a_source.kind, ForecastKind::Station { .. })
            && b.owner == ship.id
            && !a.dock_segment
            || matches!(b_source.kind, ForecastKind::Station { .. })
                && a.owner == ship.id
                && !b.dock_segment
        {
            self.safe = false;
        }
        let materials = [a, b].map(|collider| {
            let mut material = collider.material;
            if collider.owner == ship.id
                && let ColliderPart::Module { mount, model_part } = collider.part
                && let Some(drill) = self
                    .drills
                    .iter()
                    .find(|drill| drill.mount == mount && drill.model_part == model_part)
            {
                material.bounciness = drill.state.drill_bounciness(&drill.spec);
            }
            material
        });
        let impact = apply_contact_material(
            &mut context,
            materials,
            materials[0].speed + materials[1].speed,
            manifold.points[0],
            manifold.normal,
            self.rules.contact_speed_threshold,
        );
        if impact > 8.0 && (a.owner == ship.id || b.owner == ship.id) {
            let (other, body) = if a.owner == ship.id {
                (b_source.object, context.body_b)
            } else {
                (a_source.object, context.body_a)
            };
            if other.item && other.mined {
                self.loose_ore_impact = self.loose_ore_impact.max(impact);
            }
            if self.protected_pickup == Some(other.id)
                || self.protect_ore && other.item && other.mined && !self.allow_ore_adjustment
            {
                self.safe = false;
            } else if (self.allow_ore_adjustment
                || self.protect_neighboring_ore && other.id != target.id)
                && other.item
                && other.mined
                && !self
                    .ore_deflections
                    .iter()
                    .any(|impact| impact.item == other.id)
            {
                self.ore_deflections.push(OreDeflection {
                    item: other.id,
                    position: body.position(),
                    velocity: body.linear_velocity,
                    tick: self.frame_tick,
                });
            }
        }
        if impact > 8.0
            && self.ore_deflections.iter().any(|deflection| {
                deflection.item == a.owner && b_source.kind.is_asteroid()
                    || deflection.item == b.owner && a_source.kind.is_asteroid()
            })
        {
            self.safe = false;
        }
        // The world applies solid contacts for the rest of this step even
        // after the hatch sensor has found the pickup.
        if !docking && target.item && ship_and_target {
            self.pickup_impact = self.pickup_impact.max(impact);
        }
        if a.owner == ship.id || b.owner == ship.id {
            let damage = impact_damage(
                impact,
                a_source.object.force_mass(),
                b_source.object.force_mass(),
                self.rules.physics,
            );
            self.collision_damage = self.collision_damage.max(damage);
            self.safe &= damage == 0.0;
        }
    }
}
pub(in crate::npc) fn contact_forecast<'a>(
    running: &'a RunningWorld,
    motion: ShipMotion,
    ship: i64,
    target: i64,
    docking: bool,
    centers: &[Vector],
) -> Option<ContactForecast<'a>> {
    contact_forecast_with_terrain_reach(running, motion, ship, target, docking, centers, 0.0)
}

pub(in crate::npc) fn contact_forecast_with_terrain_reach<'a>(
    running: &'a RunningWorld,
    motion: ShipMotion,
    ship: i64,
    target: i64,
    docking: bool,
    centers: &[Vector],
    terrain_reach: f64,
) -> Option<ContactForecast<'a>> {
    let world = &running.world;
    let ship_entity = world.entity(ship)?;
    let ship_model = as_ship(ship_entity)?;
    let target_entity = world.entity(target)?;
    let object = target_entity.model.object();
    let kind = |entity: &Entity| match &entity.model {
        EntityKind::Ship(_) => ForecastKind::Ship,
        EntityKind::Station(station) => ForecastKind::Station {
            local_movement_radius: station.local_movement_radius,
        },
        EntityKind::Asteroid(rock) if rock.decaying() => ForecastKind::DecayingAsteroid,
        EntityKind::Asteroid(_) => ForecastKind::Asteroid,
        _ => ForecastKind::GameObject,
    };
    let source = |entity: &'a Entity, kind| {
        let object = entity.model.object();
        let kind = match &entity.model {
            EntityKind::Ship(other)
                if object.id != ship
                    && other.craft.docked_to.is_none()
                    && other.craft.transit_time == 0.0 =>
            {
                ForecastKind::PoweredShip {
                    motion: ShipMotion::from_ship(other, &world.catalog, object.radius),
                    controls: (other.forward, other.turn),
                }
            }
            _ => kind,
        };
        ForecastSource {
            object,
            kind,
            prepared: running.prepared_collision_body(object.id),
        }
    };
    let mut forecast = ContactForecast::with_terrain_reach(
        ForecastOptions {
            catalog: &world.catalog,
            ship_motion: motion,
            tick: world.tick,
            docking,
            can_dock: ship_model.craft.cockpit.is_some() && ship_model.craft.launching == 0.0,
            can_collect: object.item
                && ship_model.craft.object.player_number.is_some()
                && ship_model.craft.module_active("cargoHatch")
                && (object.message.is_some()
                    || ship_model.craft.cargo_contents.len() < ship_model.cargo_space),
            centers: SmallVec::from_slice(centers),
        },
        source(ship_entity, kind(ship_entity)),
        source(target_entity, kind(target_entity)),
        world
            .entities()
            .filter(|entity| match &entity.model {
                EntityKind::Station(_) | EntityKind::Asteroid(_) => true,
                EntityKind::Ship(craft) => craft.craft.docked_to.is_none(),
                _ => false,
            })
            .map(|entity| ForecastNeighbor {
                object: entity.model.object(),
                kind: kind(entity),
                source: entity,
            }),
        terrain_reach,
        source,
    );
    forecast.prepare_drill(ship_model);
    Some(forecast)
}

pub(in crate::npc) fn project_pickup<'a>(
    running: &'a RunningWorld,
    id: i64,
    forecast: &mut ContactForecast<'a>,
) {
    if let Some(ship) = running.world.entity(id).and_then(as_ship) {
        forecast.predict_hatch_opening(ship);
        add_pickup_neighbors(running, forecast);
    }
}

pub(in crate::npc) fn add_pickup_neighbors<'a>(
    running: &'a RunningWorld,
    forecast: &mut ContactForecast<'a>,
) {
    forecast.add_pickup_neighbors(running.world.entities().filter_map(|entity| {
        let EntityKind::Item(item) = &entity.model else {
            return None;
        };
        let object = &item.object;
        Some(ForecastSource {
            object,
            kind: ForecastKind::GameObject,
            prepared: running.prepared_collision_body(object.id),
        })
    }));
}
