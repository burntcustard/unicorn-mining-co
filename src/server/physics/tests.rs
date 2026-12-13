use std::f64::consts::PI;

use serde::Deserialize;

use crate::collision::{ManifoldType, PolygonShape, Shape};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

use super::arena::Key;
use super::{Body, BodyId, ContactContext, ContactListener, FixtureId, FixtureOptions, World};

#[derive(Clone, Copy, Debug, Deserialize)]
struct RecordedBody {
    position: Vector,
    rotation: f64,
    velocity: Vector,
    spin: f64,
}

impl From<&Body> for RecordedBody {
    fn from(body: &Body) -> Self {
        Self {
            position: body.position(),
            rotation: body.angle(),
            velocity: body.linear_velocity,
            spin: body.angular_velocity,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RecordedContact {
    a: usize,
    b: usize,
    #[serde(rename = "type")]
    kind: String,
    count: usize,
    normal: Vector,
    points: [Vector; 2],
    separations: [f64; 2],
}

#[derive(Deserialize)]
struct RecordedPose {
    bodies: Vec<RecordedBody>,
    contacts: Vec<[usize; 2]>,
    events: Vec<RecordedContact>,
}

#[derive(Deserialize)]
struct RecordedScenario {
    count: usize,
    poses: Vec<RecordedPose>,
}

#[derive(Default)]
struct RecordEvents(Vec<RecordedContact>);

impl ContactListener<usize> for RecordEvents {
    fn pre_solve(&mut self, context: ContactContext<'_, usize>) {
        let a = context.fixture_a.user_data;
        context.contact.friction = 0.2;
        context.contact.restitution = 0.15;
        context.contact.surface_speed = if a == 2 { 0.3 } else { 0.0 };
        let manifold = context.world_manifold();
        let kind = match context.contact.manifold.kind {
            ManifoldType::Circles => "circles",
            ManifoldType::FaceA => "faceA",
            ManifoldType::FaceB => "faceB",
            ManifoldType::None => "",
        };
        self.0.push(RecordedContact {
            a,
            b: context.fixture_b.user_data,
            kind: kind.into(),
            count: manifold.point_count,
            normal: manifold.normal,
            points: manifold.points,
            separations: manifold.separations,
        });
    }
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 2e-8
}

fn close_vector(actual: Vector, expected: Vector) -> bool {
    close(actual.x, expected.x) && close(actual.y, expected.y)
}

#[test]
fn physics_world_replays_typescript_poses_and_contact_order() {
    let scenarios: Vec<RecordedScenario> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/physics-world.json"
    )))
    .unwrap();
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    for scenario in scenarios {
        let count = scenario.count;
        let mut world = World::<usize>::new(rules);
        let mut bodies = Vec::with_capacity(count);
        let mut fixtures = Vec::with_capacity(count);
        let mut destroyed = None;
        let make_shape = |index| {
            if index % 3 == 0 {
                Shape::circle(Vector::new(1.0, -1.0), 8.0)
            } else {
                Shape::polygon(
                    &[
                        Vector::new(-8.0, -6.0),
                        Vector::new(8.0, -6.0),
                        Vector::new(8.0, 6.0),
                        Vector::new(-8.0, 6.0),
                    ],
                    None,
                    rules.linear_slop,
                )
            }
        };
        for index in 0..count {
            let id = world.create_body();
            world.set_mass(id, (10 + index) as f64, (300 + index * 30) as f64);
            bodies.push(id);
        }
        for (index, &id) in bodies.iter().enumerate() {
            fixtures.push(
                world
                    .create_fixture(
                        id,
                        make_shape(index),
                        FixtureOptions {
                            user_data: index + 1,
                            physical: index % 7 != 6,
                        },
                    )
                    .unwrap(),
            );
        }
        let mut events = RecordEvents::default();
        for (tick, expected) in scenario.poses.into_iter().enumerate() {
            if tick % 40 == 0 {
                for (index, &id) in bodies.iter().enumerate() {
                    if world.body(id).is_none() {
                        continue;
                    }
                    let angle = index as f64 / count as f64 * PI * 2.0;
                    let radius = if tick % 80 == 0 { 12.0 } else { 60.0 };
                    world.set_transform(
                        id,
                        Vector::new(angle.cos() * radius, angle.sin() * radius),
                        angle * 0.1,
                    );
                    let body = world.body_mut(id).unwrap();
                    body.linear_velocity = Vector::new(-angle.cos() * 180.0, -angle.sin() * 180.0);
                    body.angular_velocity = if index % 2 == 0 { -0.3 } else { 0.2 };
                }
            }
            if tick == 75 {
                assert!(world.destroy_fixture(fixtures[2]));
                fixtures[2] = world
                    .create_fixture(
                        bodies[2],
                        make_shape(2),
                        FixtureOptions {
                            user_data: 103,
                            physical: true,
                        },
                    )
                    .unwrap();
            }
            if tick == 200 {
                let id = bodies[count - 1];
                destroyed = world.body(id).map(RecordedBody::from);
                assert!(world.destroy_body(id));
            }
            events.0.clear();
            world.step_with(rules.simulation_step, 8, 3, &mut events);
            let contacts: Vec<_> = world
                .contacts()
                .map(|contact| {
                    [
                        world.fixture(contact.fixture_a).unwrap().user_data,
                        world.fixture(contact.fixture_b).unwrap().user_data,
                    ]
                })
                .collect();
            assert_eq!(
                contacts, expected.contacts,
                "{count} bodies, tick {tick} contacts"
            );
            assert_eq!(
                events.0.len(),
                expected.events.len(),
                "{count} bodies, tick {tick} event count"
            );
            for (index, (actual, expected)) in events.0.iter().zip(expected.events).enumerate() {
                let label = || {
                    format!(
                        "{count} bodies, tick {tick}, event {index}: {actual:?} expected {expected:?}"
                    )
                };
                assert_eq!(
                    (actual.a, actual.b, &actual.kind, actual.count),
                    (expected.a, expected.b, &expected.kind, expected.count),
                    "{}",
                    label()
                );
                assert!(close_vector(actual.normal, expected.normal), "{}", label());
                for point in 0..2 {
                    assert!(
                        close_vector(actual.points[point], expected.points[point])
                            && close(actual.separations[point], expected.separations[point]),
                        "{}",
                        label()
                    );
                }
            }
            for (index, (&id, expected)) in bodies.iter().zip(expected.bodies).enumerate() {
                let actual = world
                    .body(id)
                    .map(RecordedBody::from)
                    .or(destroyed)
                    .unwrap();
                assert!(
                    close_vector(actual.position, expected.position)
                        && close(actual.rotation, expected.rotation)
                        && close_vector(actual.velocity, expected.velocity)
                        && close(actual.spin, expected.spin),
                    "{count} bodies, tick {tick}, body {index}: {actual:?} expected {expected:?}"
                );
            }
        }
    }
}

fn add_circle(world: &mut World<()>, body: BodyId) -> FixtureId {
    let circle = Shape::circle(Vector::ZERO, 1.0);
    world
        .create_fixture(body, circle, Default::default())
        .unwrap()
}

#[test]
fn body_pair_keeps_first_contact_orientation_until_last_fixture_is_removed() {
    let mut world = World::new(&Catalog::load().unwrap().simulation);
    let [a, b, c] = std::array::from_fn(|_| world.create_body());
    let [a_box, b_box] = [a, b].map(|body| {
        let shape = Shape::Polygon(PolygonShape::as_box(1.0, 1.0, 0.0));
        world
            .create_fixture(body, shape, Default::default())
            .unwrap()
    });
    let [a_ball, b_ball, c_ball] = [a, b, c].map(|body| add_circle(&mut world, body));

    // Polygon first means the two contacts between A and B have opposite orientations.
    world.create_contact(a_ball, b_box, &mut ());
    let pair = world.bodies[&a].pairs[0];
    world.create_contact(a_box, c_ball, &mut ());
    let other = world.bodies[&c].pairs[0];
    world.create_contact(b_ball, a_box, &mut ());
    let newest = world.contacts().next().unwrap();
    assert_eq!((newest.body_a, newest.body_b, newest.pair), (a, b, pair));
    assert_eq!(world.bodies[&a].pairs, [other, pair]);
    assert_eq!((world.pairs[&pair].a, world.pairs[&pair].b), (b, a));

    world.destroy_fixture(b_ball);
    assert_eq!(world.bodies[&a].pairs, [pair, other]);
    assert_eq!(world.pairs[&pair].contacts.len(), 1);
    world.destroy_fixture(b_box);
    assert_eq!(world.bodies[&a].pairs, [other]);
    assert!(world.bodies[&b].pairs.is_empty());

    let replacement = add_circle(&mut world, b);
    world.create_contact(replacement, a_box, &mut ());
    let new_pair = world.bodies[&b].pairs[0];
    assert_eq!(new_pair.slot(), pair.slot());
    assert!(world.pairs.get(&pair).is_none());
    assert_eq!((world.pairs[&new_pair].a, world.pairs[&new_pair].b), (a, b));
}

#[test]
fn equal_toi_impacts_follow_contact_creation_order_after_slot_reuse() {
    struct Impacts(Vec<(BodyId, u64)>);
    impl ContactListener<()> for Impacts {
        fn pre_solve(&mut self, context: ContactContext<'_, ()>) {
            let contact = context.contact;
            if 0.0 < contact.toi
                && contact.toi < 1.0
                && !self.0.iter().any(|&(id, _)| id == contact.body_a)
            {
                self.0.push((contact.body_a, contact.toi.to_bits()));
            }
        }
    }

    let mut world = World::new(&Catalog::load().unwrap().simulation);
    let [first, middle, last] = [0.0, 64.0, 128.0].map(|y| {
        let moving = world.create_body();
        let blocker = world.create_body();
        world.set_transform(moving, Vector::new(0.0, y), 0.0);
        world.set_transform(blocker, Vector::new(4.0, y), 0.0);
        world.set_inverse_mass(moving, 1.0, 0.0);
        world.body_mut(moving).unwrap().linear_velocity = Vector::new(6.0, 0.0);
        let ball = add_circle(&mut world, moving);
        let wall = add_circle(&mut world, blocker);
        world.create_contact(ball, wall, &mut ());
        moving
    });

    // Reuse the middle slot so neither ascending nor descending slot order works.
    let old = world.bodies[&middle].contacts[0];
    let contact = &world.contacts[&old];
    let (ball, wall, blocker) = (contact.fixture_a, contact.fixture_b, contact.body_b);
    world.destroy_fixture(wall);
    let replacement = add_circle(&mut world, blocker);
    world.create_contact(ball, replacement, &mut ());
    assert_eq!(replacement.slot(), wall.slot());
    assert_eq!(world.bodies[&middle].contacts[0].slot(), old.slot());

    let mut impacts = Impacts(Vec::new());
    world.step_with(1.0, 8, 3, &mut impacts);
    let time = impacts.0[0].1;
    assert_eq!(impacts.0, [(middle, time), (last, time), (first, time)]);
}

#[test]
fn nearest_collision_neighbors_count_bodies_and_reconsider_exclusions() {
    let catalog = Catalog::load().unwrap();
    let mut world = World::<()>::new(&catalog.simulation);
    world.limit_collision_neighbors = true;
    let options = FixtureOptions {
        user_data: (),
        physical: false,
    };
    let center = world.create_body();
    let center_fixture = world
        .create_fixture(center, Shape::circle(Vector::ZERO, 20.0), options)
        .unwrap();
    let neighbors: [_; 9] = std::array::from_fn(|index| {
        let body = world.create_body();
        world.set_transform(body, Vector::new((index + 1) as f64, 0.0), 0.0);
        if index < 8 {
            for radius in [0.5, 0.6] {
                world.create_fixture(body, Shape::circle(Vector::ZERO, radius), options);
            }
        }
        body
    });
    world.step(0.0, 8, 3);
    assert!(world.body(center).unwrap().neighborhood.is_none());
    world.create_fixture(neighbors[8], Shape::circle(Vector::ZERO, 0.5), options);
    world.step(0.0, 8, 3);
    assert!(!world.body(center).unwrap().allows_collision(neighbors[8]));

    // New contacts reach TOI before discrete filtering. The previous ranking
    // still applies when the limit has just been turned off.
    world.limit_collision_neighbors = false;
    let [excluded, allowed] = [neighbors[8], neighbors[0]].map(|neighbor| {
        let fixture = world
            .create_fixture(neighbor, Shape::circle(Vector::ZERO, 0.7), options)
            .unwrap();
        world.create_contact(center_fixture, fixture, &mut ());
        *world.bodies[&neighbor].contacts.last().unwrap()
    });
    assert!(world.contacts[&excluded].enabled);
    world.start_toi_candidates();
    assert!(!world.contacts[&excluded].enabled && !world.toi_pending.contains(&excluded));
    assert!(world.contacts[&allowed].enabled && world.toi_pending.contains(&allowed));
    world.step(0.0, 8, 3);
    assert!(!world.contacts[&excluded].enabled);

    world.limit_collision_neighbors = true;
    world.set_transform(neighbors[0], Vector::new(100.0, 0.0), 0.0);
    world.step(0.0, 8, 3);
    assert!(world.body(center).unwrap().allows_collision(neighbors[8]));
    assert!(world.contacts[&excluded].enabled);
}
