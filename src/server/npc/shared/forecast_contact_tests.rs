use smallvec::SmallVec;

use crate::gameplay::collision_world::{CollisionEntity, GameCollisions, ObjectCollider};
use crate::gameplay::game_collisions::ColliderGeometry;
use crate::npc::shared::forecast_contact::{
    ContactForecast, ForecastKind, ForecastOptions, ForecastSource, PickupForecastLimit,
};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{FlightContext, Pilot};
use crate::objects::item::Item;
use crate::objects::ship::Ship;
use crate::simulation::game_object::{GameObject, ObjectProperties};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

enum ForecastEntity<'a> {
    Ship(&'a mut Ship),
    Item(&'a mut Item),
    Rock(&'a mut GameObject),
}

impl CollisionEntity for ForecastEntity<'_> {
    type Collider = ObjectCollider;

    fn object(&self) -> &GameObject {
        match self {
            Self::Ship(ship) => ship.object(),
            Self::Item(item) => item.object(),
            Self::Rock(rock) => rock,
        }
    }

    fn object_mut(&mut self) -> &mut GameObject {
        match self {
            Self::Ship(ship) => ship.object_mut(),
            Self::Item(item) => item.object_mut(),
            Self::Rock(rock) => rock,
        }
    }

    fn with_colliders(&self, use_colliders: impl FnOnce(&[ColliderGeometry<'_, Self::Collider>])) {
        match self {
            Self::Ship(ship) => ship.with_colliders(use_colliders),
            Self::Item(item) => item.with_colliders(use_colliders),
            Self::Rock(rock) => rock.with_colliders(use_colliders),
        }
    }
}

fn prepare_contacts(
    catalog: &Catalog,
    entities: &mut [ForecastEntity<'_>],
) -> GameCollisions<ObjectCollider> {
    let mut collisions = GameCollisions::new(catalog, true);
    collisions.capture_poses(&mut *entities);
    collisions.step(entities, 0.0, catalog, &mut Vec::new());
    collisions
}

fn forecast_source<'a>(
    collisions: &'a GameCollisions<ObjectCollider>,
    object: &'a GameObject,
    kind: ForecastKind,
) -> ForecastSource<'a> {
    ForecastSource {
        object,
        kind,
        prepared: collisions.prepared_body(object.id),
    }
}

#[test]
fn stock_pickup_forecast_distinguishes_a_catching_bounce_from_a_deflection() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let trial = |position, speed, exit_rock: Option<Vector>, neighbor: Option<(Vector, bool)>| {
        let mut next_id = 0;
        let mut ship = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                player_number: Some(1),
                velocity: Vector::new(speed, 0.0),
                ..Default::default()
            },
            &catalog,
            || {
                next_id -= 1;
                next_id
            },
        )
        .unwrap();
        ship.craft.set_module_active("cargoHatch", true);
        ship.craft.update_modules(1.0, 1.0, Some(0));
        let mut item = Item::new(
            2,
            "gold",
            ObjectProperties {
                position,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        let mut rock = exit_rock.map(|position| {
            crate::simulation::game_object::GameObject::new(
                3,
                ObjectProperties {
                    position,
                    radius: Some(30.0),
                    mass: Some(4000.0),
                    ..Default::default()
                },
                rules,
            )
        });
        let mut neighbor = neighbor.map(|(position, mined)| {
            let mut ore = Item::new(
                4,
                "gold",
                ObjectProperties {
                    position,
                    ..Default::default()
                },
                &catalog,
            )
            .unwrap();
            ore.object.mined = mined;
            ore
        });
        let mut entities = vec![
            ForecastEntity::Ship(&mut ship),
            ForecastEntity::Item(&mut item),
        ];
        entities.extend(rock.iter_mut().map(ForecastEntity::Rock));
        entities.extend(neighbor.iter_mut().map(ForecastEntity::Item));
        let collisions = prepare_contacts(&catalog, &mut entities);
        let source = |object, kind| forecast_source(&collisions, object, kind);
        let mut centers = Vec::new();
        ship.craft.with_hitboxes(|hitboxes| {
            centers.extend(
                hitboxes
                    .iter()
                    .filter(|c| c.catches)
                    .map(|c| c.pose.position),
            );
        });
        let motion = ShipMotion::from_ship(&ship, &catalog, ship.craft.object.radius);
        let mut forecast = ContactForecast::new(
            ForecastOptions {
                catalog: &catalog,
                ship_motion: motion,
                tick: 0,
                docking: false,
                can_dock: false,
                can_collect: true,
                centers: SmallVec::from_slice(&centers),
            },
            source(&ship.craft.object, ForecastKind::Ship),
            source(&item.object, ForecastKind::GameObject),
            rock.iter().map(|body| source(body, ForecastKind::Asteroid)),
        );
        forecast.predict_hatch_opening(&ship);
        forecast.add_pickup_neighbors(
            neighbor
                .iter()
                .map(|item| source(&item.object, ForecastKind::GameObject)),
        );
        let controls = crate::npc::shared::forecast_contact::HeldControls {
            initial: (0.12, 0.0),
            after: Some((rules.simulation_step * 12.0, (0.0, 0.0))),
        };
        let path = forecast.held_motion(controls, 1.6).unwrap();
        let reliable = forecast.reliable_held_pickup(&path, controls, 1.6);
        if let Some(item) = &neighbor
            && path.additional_catches.contains(&item.object.id)
        {
            let destinations = [item.object.position];
            assert_eq!(forecast.maximum_pickup_savings(&destinations), 1.5);
            assert_eq!(forecast.maximum_pickup_savings(&[]), 0.0);
            let competitive = |deadline, best| {
                forecast.held_competitive_pickup(
                    controls,
                    1.6,
                    PickupForecastLimit {
                        latest_catch: deadline,
                        can_improve: &|_, seconds, _| seconds < best,
                    },
                )
            };
            let on_time = competitive(path.seconds, f64::INFINITY).unwrap();
            assert_eq!(on_time.ship.position, path.ship.position);
            assert_eq!(on_time.additional_catches, path.additional_catches);
            assert!(
                competitive(path.seconds - 2.0 * rules.simulation_step, f64::INFINITY).is_none()
            );
            assert!(competitive(path.seconds, path.seconds).is_none());
            assert!(forecast.has_close_pickup_followup(&destinations));
            assert_eq!(
                forecast.additional_pickup_savings(&path, &destinations),
                1.5
            );
            assert_eq!(forecast.additional_pickup_savings(&path, &[]), 0.0);
        }
        let next = neighbor.as_ref().map(|item| item.object.position);
        let verified = Pilot::miner().verified_pickup(
            FlightContext {
                ship: motion,
                rules: catalog.npc_movement,
                tick: 0,
                simulation_step: rules.simulation_step,
                launching: false,
                obstacles: &[],
                target: None,
            },
            &mut forecast,
            next.as_slice(),
        );
        (path, reliable, verified)
    };
    let (guided, reliable, _) = trial(Vector::new(56.0, 25.0), 36.0, None, None);
    assert!(guided.safe && guided.pickup_impact > 10.0 && guided.arrived && reliable);

    let (deflected, reliable, _) = trial(Vector::new(56.0, 9.0), 36.0, None, None);
    assert!(deflected.safe && deflected.pickup_impact > 10.0 && !deflected.arrived && !reliable);

    let (fragile, reliable, _) = trial(Vector::new(56.0, 27.0), 36.0, None, None);
    assert!(fragile.safe && fragile.pickup_impact > 10.0 && fragile.arrived && !reliable);

    for side in [-25.0, 25.0] {
        let (_, _, verified) = trial(Vector::new(83.0, side), 62.0, None, None);
        assert!(verified.is_some(), "no verified moving catch at {side}");
    }

    // The rock is beyond the immediate pickup neighborhood and inside the exit path.
    let (trapped, reliable, _) = trial(
        Vector::new(75.0, 25.0),
        235.0,
        Some(Vector::new(205.0, 0.0)),
        None,
    );
    assert!(trapped.arrived && !trapped.safe && !reliable && trapped.collision_damage > 0.0);

    let (clear, _, _) = trial(Vector::new(75.0, 25.0), 110.0, None, None);
    let (scattered, _, _) = trial(
        Vector::new(75.0, 25.0),
        110.0,
        None,
        Some((Vector::new(68.0, 0.0), true)),
    );
    assert!(clear.safe && !scattered.safe && scattered.collision_damage == 0.0);

    // Either hatch can collect a neighbor before the primary target.
    for side in [-25.0, 25.0] {
        let (paired, _, verified) = trial(
            Vector::new(56.0, side),
            36.0,
            None,
            Some((Vector::new(51.0, -side), true)),
        );
        assert!(paired.safe && paired.arrived && paired.additional_catches.contains(&4));
        let (thrust, turn) = verified.unwrap().controls;
        assert!(thrust > 0.0 && turn == 0.0, "{side}: {thrust} {turn}");
    }

    for mined in [true, false] {
        let (paired, _, _) = trial(
            Vector::new(83.0, 25.0),
            62.0,
            None,
            Some((Vector::new(83.0, -25.0), mined)),
        );
        assert!(paired.safe && paired.arrived && paired.additional_catches.contains(&4));
    }
}

fn mustang(catalog: &Catalog) -> Ship {
    Ship::new_player(
        1,
        "mustang",
        ObjectProperties {
            player_number: Some(1),
            ..Default::default()
        },
        catalog,
        || -1,
    )
    .unwrap()
}

fn flight_options<'a>(catalog: &'a Catalog, ship: &Ship) -> ForecastOptions<'a> {
    ForecastOptions {
        catalog,
        ship_motion: ShipMotion::from_ship(ship, catalog, ship.craft.object.radius),
        tick: 0,
        docking: false,
        can_dock: false,
        can_collect: false,
        centers: SmallVec::new(),
    }
}

#[test]
fn station_motion_reaches_later_forecast_bodies_in_order() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let mut ship = mustang(&catalog);
    ship.craft.object.position = Vector::new(-99.5, 0.0);
    let mut station = GameObject::new(
        2,
        ObjectProperties {
            velocity: Vector::new(60.0, 0.0),
            spin: 1.0,
            radius: Some(2.0),
            drag: Some(0.0),
            ..Default::default()
        },
        rules,
    );
    let mut ore = Item::new(
        3,
        "gold",
        ObjectProperties {
            position: Vector::new(100.5, 0.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    ore.object.mined = true;
    let mut entities = [
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Rock(&mut station),
        ForecastEntity::Item(&mut ore),
    ];
    let collisions = prepare_contacts(&catalog, &mut entities);
    let mut forecast = ContactForecast::new(
        flight_options(&catalog, &ship),
        forecast_source(&collisions, &ship.craft.object, ForecastKind::Ship),
        forecast_source(
            &collisions,
            &station,
            ForecastKind::Station {
                local_movement_radius: 100.0,
            },
        ),
        std::iter::empty(),
    );
    forecast.track_ore_near_cut(
        forecast_source(&collisions, &ore.object, ForecastKind::GameObject),
        Some(ore.object.id),
    );
    forecast.record_loose_ore_positions();

    let path = forecast
        .coast_motion((0.0, 0.0), rules.simulation_step)
        .unwrap();
    assert!(path.target.position.x > 1.5);
    assert!(path.ship.position.y < 0.0);
    let [ore_position] = path.ore_positions.as_slice() else {
        panic!("expected one tracked ore position");
    };
    assert!(ore_position.y > 0.0);
}

#[test]
fn the_retreat_forecast_accounts_for_asteroid_cover_from_a_live_shot() {
    let catalog = Catalog::load().unwrap();
    let rules = &catalog.simulation;
    let mut ship = mustang(&catalog);
    let rock = |id, position| {
        GameObject::new(
            id,
            ObjectProperties {
                position,
                radius: Some(24.0),
                mass: Some(4000.0),
                ..Default::default()
            },
            rules,
        )
    };
    let mut distant = rock(2, Vector::new(125.0, 180.0));
    let mut cover = rock(3, Vector::new(84.0, 0.0));
    let shot = crate::objects::projectile::Projectile::new(
        4,
        "autogun",
        ObjectProperties {
            position: Vector::new(200.0, 0.0),
            velocity: Vector::new(-1000.0, 0.0),
            player_number: Some(2),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    let mut entities = [
        ForecastEntity::Ship(&mut ship),
        ForecastEntity::Rock(&mut distant),
        ForecastEntity::Rock(&mut cover),
    ];
    let collisions = prepare_contacts(&catalog, &mut entities);
    let source = |object, kind| forecast_source(&collisions, object, kind);
    for screened in [false, true] {
        let mut forecast = ContactForecast::new(
            flight_options(&catalog, &ship),
            source(&ship.craft.object, ForecastKind::Ship),
            source(&distant, ForecastKind::Asteroid),
            screened.then(|| source(&cover, ForecastKind::Asteroid)),
        );
        forecast.avoid_projectiles(std::iter::once(&shot));
        let path = forecast.coast_motion((0.0, 0.0), 0.45).unwrap();
        assert_eq!(path.safe, screened);
    }
}

#[test]
fn drill_forecast_models_stock_horn_warm_up_and_cooldown() {
    let catalog = Catalog::load().unwrap();
    let dt = catalog.simulation.simulation_step;
    for warm in [false, true] {
        let mut ship = mustang(&catalog);
        if warm {
            ship.craft.set_module_active("hornDrill", true);
            ship.craft.update_modules(0.5, 1.0, None);
        }
        let mut nose = None;
        ship.with_colliders(|colliders| {
            nose = colliders
                .iter()
                .find(|collider| {
                    matches!(
                        collider.user_data.part,
                        crate::gameplay::collision_world::ColliderPart::DrillTip { .. }
                    )
                })
                .map(|collider| collider.pose.position);
        });
        let mut rock = GameObject::new(
            2,
            ObjectProperties {
                position: nose.unwrap() + Vector::new(10.4, 0.0),
                radius: Some(8.0),
                mass: Some(4000.0),
                ..Default::default()
            },
            &catalog.simulation,
        );
        let mut entities = [
            ForecastEntity::Ship(&mut ship),
            ForecastEntity::Rock(&mut rock),
        ];
        let collisions = prepare_contacts(&catalog, &mut entities);
        let source = |object, kind| forecast_source(&collisions, object, kind);
        let mut forecast = ContactForecast::new(
            flight_options(&catalog, &ship),
            source(&ship.craft.object, ForecastKind::Ship),
            source(&rock, ForecastKind::Asteroid),
            [],
        );
        forecast.prepare_drill(&ship);
        let controls = crate::npc::shared::forecast_contact::HeldControls {
            initial: (0.0, 0.0),
            after: None,
        };
        let contact = forecast
            .drill_approach(controls, 0.4, |hit| hit.segment.is_none())
            .unwrap();
        let first = contact.first;
        assert!((contact.damage_per_tick - 1.0).abs() < 1e-9);
        assert!(if warm { first <= dt } else { first >= 0.25 });
        let coasting = forecast.coast_motion((0.0, 0.0), 0.13).unwrap().ship;
        assert_eq!(coasting.velocity.x > 2.0, warm, "{:?}", coasting.velocity);
        assert_eq!(ship.craft.module_active("hornDrill"), warm);
    }
}
