use crate::gameplay::game_collisions::{ColliderMaterial, Pose};
use crate::test_fixtures::load_example_catalog;
use crate::utilities::vector_math::RotValue;

use super::*;

struct Collider {
    part: ColliderPart,
    physical: bool,
    pickup: bool,
    outline: Vec<Point>,
}

struct Entity {
    object: GameObject,
    colliders: Vec<Collider>,
}

impl CollisionEntity for Entity {
    type Collider = ObjectCollider;

    fn object(&self) -> &GameObject {
        &self.object
    }

    fn object_mut(&mut self) -> &mut GameObject {
        &mut self.object
    }

    fn with_colliders(&self, visit: impl FnOnce(&[ColliderGeometry<'_, ObjectCollider>])) {
        if self.object.kind == "projectile" {
            visit(&[]);
            return;
        }
        if self.colliders.is_empty() {
            self.object.with_colliders(visit);
            return;
        }
        let colliders: SmallVec<[_; 8]> = self
            .colliders
            .iter()
            .map(|part| ColliderGeometry {
                pose: Pose {
                    position: self.object.position,
                    rotation: self.object.rotation,
                },
                radius: self.object.radius,
                collision_margin: None,
                outline: (!part.outline.is_empty()).then_some(part.outline.as_slice()),
                collides: part.physical,
                physical: part.physical,
                pickup_point: part.pickup,
                catches: false,
                user_data: ObjectCollider {
                    owner: self.object.id,
                    part: part.part,
                    dock_segment: false,
                    catches: false,
                    material: ColliderMaterial {
                        friction: 0.0,
                        bounciness: 0.0,
                        speed: 0.0,
                        gate_panel: None,
                    },
                },
            })
            .collect();
        visit(&colliders);
    }
}

struct World(Vec<Entity>);

impl WeaponWorld for World {
    type Entity = Entity;

    fn weapon_targets(&self) -> impl Iterator<Item = &Entity> {
        self.0.iter()
    }

    fn weapon_target(&self, id: i64) -> Option<&Entity> {
        self.0.iter().find(|entity| entity.object.id == id)
    }

    fn weapon_target_mut(&mut self, id: i64) -> Option<&mut Entity> {
        self.0.iter_mut().find(|entity| entity.object.id == id)
    }

    fn for_each_weapon_target_mut(&mut self, visit: impl FnMut(&mut Entity)) {
        self.0.iter_mut().for_each(visit);
    }

    fn fracture_asteroid(
        &mut self,
        entity: i64,
        _target: FractureTarget,
        by: i64,
        catalog: &Catalog,
        events: &mut Vec<SimulationEvent>,
    ) {
        let object = &mut self.weapon_target_mut(entity).unwrap().object;
        if object.kind == "asteroid" && object.health < 1.0 && !object.dead {
            object.dead = true;
            let position = object.position;
            events.push(SimulationEvent::AsteroidDestroyed {
                asteroid_id: entity,
                source_id: entity,
                debris: false,
                by,
                contents: vec![1],
            });
            self.0.push(body(200, position, 2.0, 1.0, catalog));
        }
    }
}

fn body(id: i64, position: Vector, radius: f64, mass: f64, catalog: &Catalog) -> Entity {
    Entity {
        object: GameObject::new(
            id,
            ObjectProperties {
                position,
                radius: Some(radius),
                mass: Some(mass),
                health: Some(100.0),
                ..Default::default()
            },
            &catalog.simulation,
        ),
        colliders: Vec::new(),
    }
}

#[test]
fn expiry_explodes_once_and_hit_keeps_direct_damage_out_of_splash() {
    let catalog = load_example_catalog().unwrap();
    for definition in ["plasmaAccelerator", "autogun"] {
        for hit in [false, true] {
            let mut world = World(vec![
                body(1, Vector::new(20.0, 0.0), 5.0, 3.0, &catalog),
                body(2, Vector::new(13.0, 10.0), 1.0, 1.0, &catalog),
                body(3, Vector::new(13.0, 10.0), 1.0, 1000.0, &catalog),
                body(4, Vector::new(13.0, 50.0), 1.0, 1.0, &catalog),
                body(5, Vector::new(13.0, -8.0), 1.0, 1.0, &catalog),
                body(6, Vector::new(13.0, 12.0), 1.0, 1.0, &catalog),
            ]);
            world.0[4].object.buried = true;
            world.0[5].object.kind = "projectile".into();
            let mut geometry = WeaponGeometry::default();
            let mut events = Vec::new();
            let mut projectile = Projectile::new(
                7,
                definition,
                ObjectProperties {
                    player_number: Some(50),
                    position: Vector::new(if hit { -80.0 } else { 13.0 }, 0.0),
                    velocity: if hit {
                        Vector::new(600.0, 0.0)
                    } else {
                        Vector::ZERO
                    },
                    ..Default::default()
                },
                &catalog,
            )
            .unwrap();
            assert_eq!(projectile.object.health, projectile.damage);
            let mut context = WeaponContext {
                world: &mut world,
                geometry: &mut geometry,
                catalog: &catalog,
                events: &mut events,
            };
            if hit {
                projectile.update(0.3);
                projectile.resolve_hits(0.3, &mut context);
                assert!(matches!(
                    events.first(),
                    Some(SimulationEvent::CollisionEvent {
                        a: 7,
                        b: 1,
                        by: 50,
                        ..
                    })
                ));
                assert_eq!(world.0[0].object.health, 100.0 - projectile.damage);
            } else {
                assert_eq!(
                    projectile.update(projectile.spec.lifetime - 0.001),
                    MovementOutcome::Moved
                );
                assert!(!projectile.object.dead);
                assert_eq!(projectile.update(0.002), MovementOutcome::Died);
                projectile.on_death(&mut context);
                let first = context.events.len();
                projectile.on_death(&mut context);
                assert_eq!(context.events.len(), first);
                assert_eq!(
                    projectile.death_event().is_none(),
                    projectile.spec.fade_out > 0.0
                );
            }

            assert!(projectile.object.dead);
            assert_eq!(projectile.update(0.1), MovementOutcome::Skipped);
            if let Some(explosion) = &projectile.spec.explosion {
                let (light, heavy) = (&world.0[1].object, &world.0[2].object);
                assert!(light.velocity.y > heavy.velocity.y && heavy.velocity.y > 0.0);
                assert!(light.velocity.length() <= explosion.max_speed);
                assert_eq!(light.health, 100.0 - explosion.damage);
                assert_eq!(heavy.health, light.health);
                assert!(world.0[5].object.velocity.y > 0.0);
                assert_eq!(world.0[5].object.health, 100.0);
            } else {
                assert_eq!(world.0[1].object.health, 100.0);
                assert_eq!(world.0[1].object.velocity, Vector::ZERO);
            }
            for index in [3, 4] {
                assert_eq!(world.0[index].object.health, 100.0);
                assert_eq!(world.0[index].object.velocity, Vector::ZERO);
            }
        }
    }
}

#[test]
fn example_projectile_push_stays_full_inside_half_the_blast_radius() {
    let catalog = load_example_catalog().unwrap();
    let mut projectile = Projectile::new(
        1,
        "plasmaAccelerator",
        ObjectProperties::default(),
        &catalog,
    )
    .unwrap();
    let explosion = projectile.spec.explosion.as_ref().unwrap();
    let full_speed = explosion.impulse.min(explosion.max_speed);
    let cases = [
        (0.25, 1.0),
        (0.5, 1.0),
        (0.625, 0.75),
        (0.75, 0.5),
        (1.0, 0.0),
        (1.25, 0.0),
    ];
    let mut world = World(
        cases
            .iter()
            .enumerate()
            .map(|(index, (distance, _))| {
                body(
                    index as i64 + 2,
                    Vector::new(2.0 + explosion.radius * distance, 0.0),
                    2.0,
                    1.0,
                    &catalog,
                )
            })
            .collect(),
    );

    assert_eq!(
        projectile.update(projectile.spec.lifetime + 0.001),
        MovementOutcome::Died
    );
    projectile.on_death(&mut WeaponContext {
        world: &mut world,
        geometry: &mut WeaponGeometry::default(),
        catalog: &catalog,
        events: &mut Vec::new(),
    });

    for ((distance, fraction), target) in cases.into_iter().zip(world.0) {
        let expected = Vector::new(full_speed * fraction, 0.0);
        assert!(
            target.object.velocity.distance(expected) < 1e-10,
            "blast push at {distance} radii from the target edge",
        );
    }
}

#[test]
fn explosion_deduplicates_parts_and_pushes_fragments_created_by_damage() {
    let catalog = Catalog::load().unwrap();
    let mut fitted = body(1, Vector::new(10.0, 0.0), 2.0, 1.0, &catalog);
    for model_part in 0..2 {
        fitted.colliders.push(Collider {
            part: ColliderPart::Module {
                mount: 0,
                model_part,
            },
            physical: true,
            pickup: false,
            outline: Vec::new(),
        });
    }
    let mut asteroid = body(2, Vector::new(0.0, 10.0), 2.0, 1.0, &catalog);
    asteroid.object.kind = "asteroid".into();
    asteroid.object.health = 5.0;

    let mut world = World(vec![fitted, asteroid]);
    let mut geometry = WeaponGeometry::default();
    let mut events = Vec::new();
    explode(
        ExplosionSource {
            id: 3,
            player_number: Some(5),
            position: Vector::ZERO,
            velocity: Vector::ZERO,
        },
        &specs::ProjectileExplosion {
            radius: 20.0,
            impulse: 8.0,
            max_speed: 0.0,
            damage: 10.0,
        },
        None,
        &mut WeaponContext {
            world: &mut world,
            geometry: &mut geometry,
            catalog: &catalog,
            events: &mut events,
        },
    );

    assert_eq!(world.0[0].object.health, 90.0);
    assert!(world.0[1].object.dead);
    assert_eq!(world.0[2].object.health, 100.0);
    assert!(world.0[2].object.velocity.y > 0.0);
    assert!(matches!(
        events.as_slice(),
        [
            SimulationEvent::CollisionEvent { b: 1, .. },
            SimulationEvent::CollisionEvent { b: 2, .. },
            SimulationEvent::AsteroidDestroyed {
                asteroid_id: 2,
                by: 5,
                ..
            },
        ]
    ));
}

#[test]
fn beams_damage_nearest_target_once_per_tick_at_rotated_poses() {
    let catalog = Catalog::load().unwrap();
    for angle in [0.0, std::f64::consts::FRAC_PI_2, std::f64::consts::PI] {
        let rotation = RotValue::new(angle);
        let position = |x| rotation.rotate(Vector::new(x, 8.0));
        let mut world = World(vec![
            body(2, position(250.0), 5.0, 1.0, &catalog),
            body(1, position(150.0), 5.0, 1.0, &catalog),
        ]);
        let mut folded = body(4, position(80.0), 50.0, 1.0, &catalog);
        folded.object.rotation = angle;
        folded.colliders.push(Collider {
            part: ColliderPart::Module {
                mount: 0,
                model_part: 0,
            },
            physical: true,
            pickup: false,
            outline: vec![[0.0, -2.0], [0.0, -2.0], [0.0, 2.0], [0.0, 2.0]],
        });
        folded.colliders.push(Collider {
            part: ColliderPart::Module {
                mount: 0,
                model_part: 1,
            },
            physical: true,
            pickup: false,
            outline: vec![[0.0, 40.0], [0.1, 40.0], [0.1, 45.0], [0.0, 45.0]],
        });
        world.0.push(folded);
        let mut geometry = WeaponGeometry::default();
        let mut events = Vec::new();
        let beam = LaserBeam {
            source: 3,
            player_number: 7,
            start: position(10.0),
            end: position(350.0),
            damage: 0.1,
        };
        for _ in 0..30 {
            resolve_laser(
                beam,
                1.0 / 30.0,
                &mut WeaponContext {
                    world: &mut world,
                    geometry: &mut geometry,
                    catalog: &catalog,
                    events: &mut events,
                },
            );
        }
        assert_eq!(world.0[0].object.health, 100.0);
        assert!((world.0[1].object.health - 97.0).abs() < 1e-10);
        assert_eq!(events.len(), 30);
        for event in events {
            let SimulationEvent::LaserDamage {
                target_id: 1,
                by: 7,
                position,
                ..
            } = event
            else {
                panic!("beam must damage its nearest physical target");
            };
            let local = RotValue::new(-angle).rotate(position);
            assert!((143.0..150.0).contains(&local.x));
            assert!((local.y - 8.0).abs() < 1e-9);
        }
    }
}

use crate::objects::modules::laser::{LaserBeam, resolve_laser};
