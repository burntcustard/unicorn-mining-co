use super::*;
use crate::simulation::update_world::WorldStepOptions;

#[test]
fn miner_keeps_hatches_closed_until_the_pickup_pass() {
    let ship = ShipMotion {
        radius: 28.0,
        model_radius: 32.0,
        maximum_speed: 255.0,
        ..Default::default()
    };
    let miner = Pilot::miner();
    let collector = Pilot::default();
    let mut pickup = Movement::pickup(2, Vector::new(185.0, 0.0), Vector::ZERO);
    assert!(!collection_hatch_open(&miner, ship, &pickup));
    assert!(collection_hatch_open(&collector, ship, &pickup));
    pickup.position.x = 90.0;
    assert!(collection_hatch_open(&miner, ship, &pickup));
    pickup.guard_collection_departure = true;
    assert!(!collection_hatch_open(&miner, ship, &pickup));
}

struct Fixture {
    running: RunningWorld,
    regions: StreamingRegions<Entity>,
    players: Vec<NpcPlayer>,
    next_observer_id: i64,
    inputs: HashMap<i64, InputFrame>,
}

impl Fixture {
    fn new(catalog: Arc<Catalog>) -> Self {
        let mut regions = StreamingRegions::new(402, &catalog, None);
        regions.id_offset = 1_i64 << 34;
        Self {
            running: RunningWorld::new(402.0, catalog),
            regions,
            players: Vec::new(),
            next_observer_id: 1,
            inputs: HashMap::new(),
        }
    }

    fn new_player(&mut self, position: Vector) -> i64 {
        let observer_id = self.next_observer_id;
        self.next_observer_id += 1;
        let ship_id = self
            .running
            .world
            .spawn_player_ship(
                observer_id,
                "mustang",
                ObjectProperties {
                    position,
                    ..ObjectProperties::default()
                },
            )
            .unwrap();
        self.players.push(NpcPlayer {
            account: "local-user".to_owned(),
            display_name: "Prospector".to_owned(),
            observer_id,
            ship_id,
            ship_dead: false,
            connected: true,
            encounter_after: 0,
            in_sector: true,
        });
        ship_id
    }

    fn context(&mut self) -> NpcWorld<'_> {
        NpcWorld {
            running: &mut self.running,
            regions: &mut self.regions,
            players: &mut self.players,
            next_observer_id: &mut self.next_observer_id,
            inputs: &mut self.inputs,
        }
    }

    fn ship(&self, id: i64) -> &Ship {
        self.running.world.entity(id).and_then(as_ship).unwrap()
    }

    fn ship_mut(&mut self, id: i64) -> &mut Ship {
        let EntityKind::Ship(ship) = &mut self.running.world.entity_mut(id).unwrap().model else {
            panic!("entity was not a ship")
        };
        ship
    }
}

#[test]
fn miner_finishes_an_imminent_catch_after_the_cargo_demand() {
    check_last_catch_after_cargo_demand(false);
}

#[test]
fn miner_leaves_as_soon_as_a_catch_fills_the_hold_during_pirate_grace() {
    check_last_catch_after_cargo_demand(true);
}

fn check_last_catch_after_cargo_demand(fill_hold: bool) {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    if fill_hold {
        for _ in 1..fixture.ship(ship_id).cargo_space {
            let id = fixture.running.world.ids.entity();
            let ore = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
            fixture
                .ship_mut(ship_id)
                .craft
                .cargo_contents
                .push(CargoObject::Item(Box::new(ore)));
        }
    }
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.velocity = Vector::new(-10.89845, -57.36907);
    ship.craft.object.rotation = -1.41542;
    ship.craft.object.spin = 0.01886;
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    // Relative position and drift just before the third demand in seed 25.
    let mut ore = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(33.22942, -10.71886),
            velocity: Vector::new(-26.32697, -48.12243),
            rotation: 1.22964,
            spin: 0.01883,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    ore.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(ore)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    let demand_at = fixture.running.world.tick as f64 * step;
    controller.update(
        demand_at,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_eq!(controller.state.target_id, Some(item_id));
    assert!(fixture.inputs[&observer].input.cargo_hatch);

    controller.receive_cargo_demand(1000, demand_at);
    controller.update(
        demand_at,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_eq!(controller.state.activity, miner::Activity::Collecting);
    for _ in 0..(miner::DEMAND_PICKUP_GRACE / step).ceil() as u64 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        let now = fixture.running.world.tick as f64 * step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
        if fill_hold
            && events.iter().any(|event| {
                matches!(event, SimulationEvent::ItemCollected { item_id: id, by, .. }
                    if *id == item_id && *by == observer)
            })
        {
            assert_eq!(controller.state.activity, miner::Activity::Returning);
            assert!(!fixture.inputs[&observer].input.horn_drill);
        }
        if controller.state.activity == miner::Activity::Returning {
            break;
        }
        assert_eq!(controller.state.target_id, Some(item_id));
    }
    assert_eq!(controller.state.activity, miner::Activity::Returning);
    assert!(!fixture.inputs[&observer].input.cargo_hatch);
    assert!(
        fixture
            .ship(ship_id)
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == item_id)
    );
}

#[test]
fn miner_collects_two_passes_within_one_cargo_demand_window() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.velocity = Vector::new(38.0, 0.0);
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    for position in [Vector::new(23.0, 24.0), Vector::new(45.0, -26.0)] {
        let id = world.ids.entity();
        let mut gold = Item::new(
            id,
            "gold",
            ObjectProperties {
                position,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        gold.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(gold)), false);
    }
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    let demand_at = fixture.running.world.tick as f64 * step;
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.update(demand_at, &catalog, &mut host);
    assert!(fixture.inputs[&observer].input.cargo_hatch);

    controller.receive_cargo_demand(1000, demand_at);
    controller.update(
        demand_at,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    let mut catches = Vec::new();
    for _ in 0..(miner::DEMAND_PICKUP_GRACE / step).ceil() as u64 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        let now = fixture.running.world.tick as f64 * step;
        catches.extend(events.iter().filter_map(|event| {
            matches!(event, SimulationEvent::ItemCollected { by, .. } if *by == observer)
                .then_some(now - demand_at)
        }));
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
        if controller.state.activity == miner::Activity::Returning {
            break;
        }
    }
    assert_eq!(controller.state.activity, miner::Activity::Returning);
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
    assert_eq!(catches.len(), 2, "catch times {catches:?}");
    assert!(
        catches[0] < 1.0 && (1.0..miner::DEMAND_PICKUP_GRACE).contains(&catches[1]),
        "catch times {catches:?}"
    );
}

#[test]
fn miner_returns_on_the_first_update_with_a_full_hold() {
    let catalog = Arc::new(Catalog::load().unwrap());
    assert!(catalog.npc_movement.decision_interval > catalog.simulation.simulation_step);
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let capacity = fixture.ship(ship_id).cargo_space;
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.home.position = Vector::new(1000.0, 0.0);
    let mut npcs = SectorNpcs::new(0, &catalog);
    controller.update(
        0.0,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_ne!(controller.state.activity, miner::Activity::Returning);
    for _ in 0..capacity {
        let id = fixture.running.world.ids.entity();
        let ore = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(ore)));
    }
    controller.update(
        catalog.simulation.simulation_step,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );

    assert_eq!(controller.state.activity, miner::Activity::Returning);
    assert!(!controller.state.cargo_demanded);
    let input = fixture.inputs[&observer].input;
    assert!(input.thrust > 0.0);
    assert!(!input.cargo_hatch && !input.horn_drill && !input.search_light);
}

#[test]
fn miner_can_hold_return_speed_outside_the_station_hull() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-3125.03, 5338.68);
    let ship_id = fixture.new_player(position);
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = 1.29156;
    ship.craft.object.velocity = Vector::new(58.17, 202.87);
    let world = &mut fixture.running.world;
    let station_id = world.ids.entity();
    let station = Station::new(
        station_id,
        "corral-5",
        ObjectProperties {
            position: Vector::new(-3382.0, 6243.0),
            radius: Some(400.0),
            rotation: -0.0718,
            spin: -0.0252,
            ..ObjectProperties::default()
        },
        Some(Vec::new()),
        &catalog,
        || unreachable!(),
    )
    .unwrap();
    world.add_entity(EntityKind::Station(Box::new(station)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(-2893.42, 6185.08),
        target_id: station_id,
        reserve_station_envelope: true,
        evade_fire: true,
        ..Movement::default()
    };
    let ordinary = (0.111, 0.0);
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, ship_id, &movement);
    assert!(
        miners::verified_station_approach(&fixture.running, ship_id, context, &movement, ordinary)
            .is_some_and(|(thrust, turn)| thrust >= 0.65 && turn == 0.0)
    );
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.position = Vector::new(-3382.0, 5543.0);
    ship.craft.object.rotation = std::f64::consts::FRAC_PI_2;
    ship.craft.object.velocity = Vector::new(0.0, 250.0);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let movement = Movement {
        position: Vector::new(-3382.0, 5751.0),
        ..movement
    };
    let closer = flight_context(&fixture.running, &mut snapshot, ship_id, &movement);
    assert!(
        miners::verified_station_approach(&fixture.running, ship_id, closer, &movement, ordinary)
            .is_none()
    );
}

#[test]
fn miner_recovers_a_turn_held_at_zero_by_hull_clearance() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(0.0, 90.0),
                radius: Some(76.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-50.0, -55.0], [50.0, -55.0], [50.0, 40.0], [-50.0, 40.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement::pickup(3, Vector::new(90.0, 0.0), Vector::ZERO);
    let mut pilot = Pilot::miner();
    pilot.nominal_controls = Some(super::super::flight::NominalControls {
        #[cfg(feature = "benchmark-fixtures")]
        thrust: 0.0,
        turn: 0.62,
    });
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    for elapsed in [0, 29, 30] {
        miners::recover_terrain_turn(
            &fixture.running,
            id,
            &mut pilot,
            FlightContext {
                tick: context.tick + elapsed,
                ..context
            },
            &movement,
            (0.0, 0.0),
        );
        assert_eq!(
            pilot.terrain_turn_recovering() || pilot.terrain_turn_needs_cut(),
            elapsed == 30
        );
    }
}

#[test]
fn miner_reverses_a_held_turn_on_a_detour_to_a_drill_stage() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let world = &mut fixture.running.world;
    let rock = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(0.0, 112.0),
                radius: Some(76.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-50.0, -55.0], [50.0, -55.0], [50.0, 40.0], [-50.0, 40.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(0.0, 220.0),
        target_id: i64::MAX,
        staged_cut: true,
        arrival_heading: Some(1.5),
        ..Movement::default()
    };
    let mut pilot = Pilot::miner();
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    pilot.steer(context, &movement);
    assert!(pilot.route_waypoint.is_some_and(|waypoint| {
        waypoint.position.distance(movement.position) > context.ship.model_radius
    }));
    pilot.nominal_controls = Some(super::super::flight::NominalControls {
        #[cfg(feature = "benchmark-fixtures")]
        thrust: 0.0,
        turn: -1.0,
    });
    for elapsed in [0, 29, 30] {
        let (_, turn) = miners::recover_terrain_turn(
            &fixture.running,
            id,
            &mut pilot,
            FlightContext {
                tick: context.tick + elapsed,
                ..context
            },
            &movement,
            (0.0, 0.0),
        );
        if elapsed < 30 {
            assert_eq!(turn, 0.0);
        } else {
            assert!(turn > 0.0);
        }
    }
}

#[test]
fn miner_recovers_when_clearance_holds_a_direct_drill_turn() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = 1.47;
    ship.craft.object.velocity = Vector::new(-2.03, 4.34);
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    // The miner was holding a blocked turn beside this remaining drill face.
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(113.42, 24.31),
                radius: Some(115.98),
                rotation: -0.497,
                spin: -0.0234,
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [-61.48, 50.25],
                        [-115.83, 5.84],
                        [-43.38, -29.05],
                        [26.69, -43.19],
                        [105.24, -43.19],
                        [78.66, 21.98],
                        [8.59, 36.12],
                    ],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(50.70, 41.10),
        ignore_id: rock_id,
        drilling: true,
        ..Movement::default()
    };
    let mut pilot = Pilot::miner();
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, ship_id, &movement);
    pilot.nominal_controls = Some(super::super::flight::NominalControls {
        #[cfg(feature = "benchmark-fixtures")]
        thrust: 0.0,
        turn: -0.81,
    });
    for elapsed in [0, 29, 30] {
        let (_, turn) = miners::recover_terrain_turn(
            &fixture.running,
            ship_id,
            &mut pilot,
            FlightContext {
                tick: context.tick + elapsed,
                ..context
            },
            &movement,
            (0.0, 0.0),
        );
        if elapsed < 30 {
            assert_eq!(turn, 0.0);
        } else {
            assert!(turn > 0.0);
        }
    }
}

#[test]
fn miner_can_edge_around_ore_when_a_full_turn_is_blocked() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.object.rotation = 2.55604;
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));

    let world = &mut fixture.running.world;
    let rock = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-19.73, 70.64),
                rotation: -2.48898,
                spin: -0.04379,
                radius: Some(43.62),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-10.81, -42.26], [36.90, 17.56], [-26.09, 24.70]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let item_id = world.ids.entity();
    for (item, position) in [
        (item_id, Vector::new(-40.59, 13.82)),
        (world.ids.entity(), Vector::new(-10.08, 42.77)),
    ] {
        let mut item = Item::new(
            item,
            "gold",
            ObjectProperties {
                position,
                ..ObjectProperties::default()
            },
            &catalog,
        )
        .unwrap();
        item.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(item)), false);
    }
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(-3.88, -33.37),
        ignore_id: item_id,
        arrival_heading: Some(-1.68),
        ..Movement::default()
    };
    let mut pilot = Pilot::miner();
    pilot.nominal_controls = Some(super::super::flight::NominalControls {
        #[cfg(feature = "benchmark-fixtures")]
        thrust: 0.0,
        turn: 1.0,
    });
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    for elapsed in [0, 29, 30] {
        let controls = miners::recover_terrain_turn(
            &fixture.running,
            id,
            &mut pilot,
            FlightContext {
                tick: context.tick + elapsed,
                ..context
            },
            &movement,
            (0.0, 0.0),
        );
        assert_eq!(
            controls,
            if elapsed == 30 {
                (0.0, -0.17)
            } else {
                (0.0, 0.0)
            }
        );
    }
}

#[test]
fn miner_recovers_a_staged_hatch_or_drill_turn_before_it_reaches_the_rock() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let object = &mut fixture.ship_mut(id).craft.object;
    object.rotation = 1.425008;
    object.velocity = Vector::new(-2.3056, 2.9938);
    let world = &mut fixture.running.world;
    // The Mustang coasted at fixed yaw between these two rock fragments
    // while the hatch approach continued to ask for a left turn.
    let fragments = [
        (
            Vector::new(-89.2745, -71.9315),
            2.09782,
            -0.008422,
            vec![
                [35.40375, 47.86596],
                [-47.10080, 8.13386],
                [11.69706, -55.99983],
            ],
        ),
        (
            Vector::new(102.05997, 47.4057),
            0.577453,
            0.005221,
            vec![
                [63.50960, -42.22670],
                [29.88666, 38.60335],
                [-55.79883, 50.76904],
                [-34.57316, -42.22670],
            ],
        ),
    ];
    for (position, rotation, spin, points) in fragments {
        let rock = Asteroid::new(
            world.ids.entity(),
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    rotation,
                    spin,
                    radius: Some(76.0),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    }
    let item_id = world.ids.entity();
    let mut item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(35.4015, 26.49484),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(6.1568, -24.3363),
        ignore_id: item_id,
        arrival_heading: Some(2.0),
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let closest = context
        .obstacles
        .iter()
        .filter(|obstacle| obstacle.asteroid)
        .map(|obstacle| obstacle.distance(context.ship.position))
        .fold(f64::INFINITY, f64::min);
    assert!(closest > context.ship.radius * 1.1 && closest < context.ship.model_radius * 2.25);
    let drill = Movement {
        staged_cut: true,
        protected_pickup: Some(item_id),
        ignore_id: 0,
        ..movement.clone()
    };
    for movement in [movement, drill] {
        let mut pilot = Pilot::miner();
        pilot.nominal_controls = Some(super::super::flight::NominalControls {
            #[cfg(feature = "benchmark-fixtures")]
            thrust: 0.0,
            turn: -1.0,
        });
        for elapsed in [0, 29, 30] {
            let input = miners::recover_terrain_turn(
                &fixture.running,
                id,
                &mut pilot,
                FlightContext {
                    tick: context.tick + elapsed,
                    ..context
                },
                &movement,
                (0.0, 0.0),
            );
            if elapsed < 30 {
                assert_eq!(input, (0.0, 0.0));
                assert!(!pilot.terrain_turn_recovering() && !pilot.terrain_turn_needs_cut());
            } else {
                assert!(
                    input.1 > 0.0 || input.0 > 0.0 && input.1 == 0.0,
                    "expected a checked right turn or straight breakout, got {input:?}"
                );
                assert!(pilot.terrain_turn_recovering());
            }
        }
    }
}

#[test]
fn miner_checks_powered_retreat_before_crossing_an_incoming_craft() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let object = &mut fixture.ship_mut(id).craft.object;
    object.rotation = 3.1712;
    object.velocity = Vector::new(27.9329, 71.8692);
    object.spin = 0.8167;

    // Relative poses from the seed 25 cargo demand at 7:12. The next powered
    // turns took the Mustang across the waiting pirate on its port side.
    let pirate_id = fixture
        .running
        .world
        .spawn_player_ship(
            2,
            "courser",
            ObjectProperties {
                position: Vector::new(-288.5742, 65.5899),
                rotation: 0.4408,
                ..ObjectProperties::default()
            },
        )
        .unwrap();
    let pirate = fixture.ship_mut(pirate_id);
    pirate.craft.object.velocity = Vector::new(107.4755, 65.2827);
    pirate.craft.object.spin = -0.0554;
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(-1477.3, 1632.7),
        evade_fire: true,
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let controls = (0.7, 0.1);
    let chosen = miners::avoid_retreat_traffic(&fixture.running, id, context, &movement, controls);
    let forecast = contact_forecast(&fixture.running, context.ship, id, pirate_id, false, &[])
        .expect("both craft are tracked");
    let project = |initial| {
        forecast
            .held_motion(
                HeldControls {
                    initial,
                    after: Some((context.rules.decision_interval * 3.0, (0.0, 0.0))),
                },
                1.65,
            )
            .expect("the course is forecast")
    };
    let margin = miners::traffic_clearance(context.ship, forecast.target());
    let ordinary = project(controls);
    let alternate = project(chosen);
    assert!(ordinary.closest_centers < margin);
    assert!(
        alternate.safe && alternate.closest_centers >= margin,
        "required {margin}, ordinary {:.2}, alternate {chosen:?} {:.2}",
        ordinary.closest_centers,
        alternate.closest_centers,
    );
}

#[test]
fn miner_can_test_evasion_as_soon_as_a_volley_appears() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-3093.87085, 4673.95857);
    let id = fixture.new_player(position);
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: position + Vector::new(400.0, 500.0),
                radius: Some(50.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-40.0, -30.0], [45.0, 0.0], [-40.0, 30.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    // First observed tick of the last pirate volley in the recorded shift.
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = position;
    ship.craft.object.rotation = 1.802_912;
    ship.craft.object.spin = -0.213_143;
    ship.craft.object.velocity = Vector::new(-73.82554, 244.07947);
    ship.craft.launching = 0.0;
    for position in [
        Vector::new(-2902.63393, 4039.62851),
        Vector::new(-2917.96989, 4035.06687),
    ] {
        let world = &mut fixture.running.world;
        let shot = Projectile::new(
            world.ids.entity(),
            "autogun",
            ObjectProperties {
                position,
                velocity: Vector::new(-341.62594, 1154.51005),
                player_number: Some(7),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        world.add_entity(EntityKind::Projectile(Box::new(shot)), false);
    }

    let movement = Movement {
        position: Vector::new(-3382.0, 6243.0),
        evade_fire: true,
        ..Default::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let controls = (1.0, -0.071_048);
    let mut pilot = Pilot::miner();
    let evasion = evade_mining_projectiles(
        &fixture.running,
        id,
        &mut pilot,
        context,
        &movement,
        controls,
    );
    assert_ne!(evasion, controls);
}

#[test]
fn miner_can_use_thrust_to_dodge_when_retreat_steering_was_coasting() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-3165.675, 4266.991);
    let id = fixture.new_player(position);
    let pirate = fixture
        .running
        .world
        .spawn_player_ship(
            7,
            "courser",
            ObjectProperties {
                position: Vector::new(-3018.984, 3679.112),
                rotation: 1.7681,
                ..ObjectProperties::default()
            },
        )
        .unwrap();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    // The second volley in the recorded return crossed the Mustang while
    // its ordinary flight plan was coasting with its bow turned aside.
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = position;
    ship.craft.object.rotation = -0.236_013;
    ship.craft.object.spin = -0.366_667;
    ship.craft.object.velocity = Vector::new(-12.8456, 197.5365);
    ship.craft.launching = 0.0;
    let ship = fixture.ship_mut(pirate);
    ship.craft.object.velocity = Vector::new(-54.7276, 196.522);
    ship.forward = 1.0;
    ship.turn = -0.0275;
    for position in [
        Vector::new(-3024.925, 3748.948),
        Vector::new(-3040.609, 3745.785),
    ] {
        let world = &mut fixture.running.world;
        let shot = Projectile::new(
            world.ids.entity(),
            "autogun",
            ObjectProperties {
                position,
                velocity: Vector::new(-253.1171, 1176.5907),
                player_number: Some(7),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        world.add_entity(EntityKind::Projectile(Box::new(shot)), false);
    }

    let movement = Movement {
        position: Vector::new(-3784.2189, 5959.6557),
        evade_fire: true,
        ..Default::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let evasion = evade_mining_projectiles(
        &fixture.running,
        id,
        &mut Pilot::miner(),
        context,
        &movement,
        (0.0, 0.05),
    );
    assert!(
        evasion.0 > 0.0,
        "expected a safe powered dodge, got {evasion:?}"
    );
}

#[test]
fn miner_keeps_a_checked_turn_until_the_volley_passes() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-3874.18268, 5499.10631);
    let ship_id = fixture.new_player(position);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let world = &mut fixture.running.world;
    let station_id = world.ids.entity();
    let home = Vector::new(-3382.0, 6243.0);
    let station = Station::new(
        station_id,
        "corral-5",
        ObjectProperties {
            position: home,
            radius: Some(400.0),
            rotation: -2.69543,
            spin: -0.02520,
            ..ObjectProperties::default()
        },
        Some(Vec::new()),
        &catalog,
        || unreachable!(),
    )
    .unwrap();
    world.add_entity(EntityKind::Station(Box::new(station)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.position = position;
    ship.craft.object.velocity = Vector::new(115.59539, 227.29431);
    ship.craft.object.rotation = 1.15625;
    ship.craft.object.spin = 0.88351;
    ship.forward = 1.0;
    ship.turn = 0.78251;
    for position in [
        Vector::new(-3794.48215, 4877.45357),
        Vector::new(-3810.45986, 4878.29789),
    ] {
        let world = &mut fixture.running.world;
        let shot = Projectile::new(
            world.ids.entity(),
            "autogun",
            ObjectProperties {
                position,
                velocity: Vector::new(25.87658, 1200.82633),
                player_number: Some(6),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        world.add_entity(EntityKind::Projectile(Box::new(shot)), false);
    }
    let movement = Movement {
        position: home,
        target_id: station_id,
        evade_fire: true,
        ..Default::default()
    };
    let mut pilot = Pilot::miner();
    let mut snapshot = ObstacleSnapshot::default();
    // The normal dock approach wanted a left turn before the shells had
    // passed. Replay those successive requests through the real simulation.
    for (index, turn) in [0.08251, -0.16238, -0.57218, -0.81413]
        .into_iter()
        .enumerate()
    {
        let context = flight_context(&fixture.running, &mut snapshot, ship_id, &movement);
        let (thrust, turn) = evade_mining_projectiles(
            &fixture.running,
            ship_id,
            &mut pilot,
            context,
            &movement,
            (1.0, turn),
        );
        if index == 0 {
            assert!(pilot.projectile_dodge.is_some() && turn > 0.0);
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust,
            turn,
            ..Input::default()
        };
        for _ in 0..6 {
            fixture.running.update(
                WorldStepOptions {
                    inputs: Some(&fixture.inputs),
                    ..WorldStepOptions::default()
                },
                &mut Vec::new(),
            );
        }
    }
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
}

#[test]
fn miner_holds_its_escape_course_between_pirate_volleys() {
    let replay = |hold_course| {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut fixture = Fixture::new(Arc::clone(&catalog));
        let position = Vector::new(-3392.19530, 4865.94700);
        let id = fixture.new_player(position);
        let observer = fixture.ship(id).craft.object.player_number.unwrap();
        let home = Vector::new(-3382.0, 6243.0);
        let world = &mut fixture.running.world;
        let station_id = world.ids.entity();
        let station = Station::new(
            station_id,
            "corral-5",
            ObjectProperties {
                position: home,
                radius: Some(400.0),
                rotation: -1.67210,
                spin: -0.02520,
                ..Default::default()
            },
            Some(Vec::new()),
            &catalog,
            || unreachable!(),
        )
        .unwrap();
        world.add_entity(EntityKind::Station(Box::new(station)), false);
        let attacker_position = Vector::new(-3469.27825, 4203.16757);
        let attacker = world
            .spawn_player_ship(
                4,
                "courser",
                ObjectProperties {
                    position: attacker_position,
                    rotation: 1.439,
                    ..Default::default()
                },
            )
            .unwrap();
        fixture
            .running
            .update(WorldStepOptions::default(), &mut Vec::new());
        fixture.running.world.tick = 16954;
        let ship = fixture.ship_mut(id);
        ship.craft.object.position = position;
        ship.craft.object.rotation = 0.81710792;
        ship.craft.object.velocity = Vector::new(86.79528, 239.77402);
        ship.forward = 1.0;
        let pirate = fixture.ship_mut(attacker);
        pirate.npc_state = "Fighting";
        pirate.craft.object.position = attacker_position;
        pirate.craft.object.velocity = Vector::new(20.7, 202.96);
        pirate.forward = 1.0;
        let movement = Movement {
            position: home,
            target_id: station_id,
            hostile_pursuer: Some(attacker),
            evade_fire: true,
            ..Default::default()
        };
        let mut pilot = Pilot::miner();
        if hold_course {
            pilot.projectile_dodge = Some(ProjectileDodge {
                controls: HeldControls {
                    initial: (1.0, -0.36),
                    after: Some((0.6, (1.0, 0.0))),
                },
                starts_at: 16931,
                expires_at: 16953,
            });
        }
        let mut snapshot = ObstacleSnapshot::default();
        // Replay the second volley at its recorded spawn tick, just after
        // ordinary flight would have turned back toward the station.
        for (index, turn) in [0.71169, 0.58829, 0.37932, 0.20692, 0.07917]
            .into_iter()
            .enumerate()
        {
            if index == 1 {
                let world = &mut fixture.running.world;
                for position in [
                    Vector::new(-3451.33023, 4271.28497),
                    Vector::new(-3467.07821, 4274.11359),
                ] {
                    let projectile = Projectile::new(
                        world.ids.entity(),
                        "autogun",
                        ObjectProperties {
                            position,
                            velocity: Vector::new(199.87164, 1186.93868),
                            player_number: Some(4),
                            ..Default::default()
                        },
                        &catalog,
                    )
                    .unwrap();
                    world.add_entity(EntityKind::Projectile(Box::new(projectile)), false);
                }
            }
            let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
            let (thrust, turn) = evade_mining_projectiles(
                &fixture.running,
                id,
                &mut pilot,
                context,
                &movement,
                (1.0, turn),
            );
            if index == 0 && hold_course {
                assert_eq!(turn, 0.0);
            }
            fixture.inputs.entry(observer).or_default().input = Input {
                thrust,
                turn,
                ..Default::default()
            };
            for _ in 0..6 {
                fixture.running.update(
                    WorldStepOptions {
                        inputs: Some(&fixture.inputs),
                        ..Default::default()
                    },
                    &mut Vec::new(),
                );
            }
        }
        fixture.ship(id).total_repair_cost()
    };
    assert!(replay(false) > 0.0);
    assert_eq!(replay(true), 0.0);
}

#[test]
fn miner_carries_its_course_through_a_bend_on_the_way_to_ore() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(id).craft.object.player_number.unwrap();
    let world = &mut fixture.running.world;
    // These two rotating outlines form the bend in the fifth sortie's
    // approach to a surveyed face on seed 25, just before the ship overshot.
    for (position, rotation, spin, radius, points) in [
        (
            Vector::new(28.90123, -264.41525),
            -2.443665,
            -0.033758,
            147.2,
            vec![
                [114.31648, -61.20366],
                [144.57897, -3.00118],
                [86.62717, 116.63045],
                [-39.34271, 130.92087],
                [-133.19234, 56.91463],
                [-135.80702, -64.17616],
                [-88.10060, -102.85311],
                [-24.58503, -72.26563],
                [-40.39419, -141.53007],
                [84.05399, -119.40615],
            ],
        ),
        (
            Vector::new(454.19206, -240.58957),
            -1.788366,
            0.029131,
            160.1,
            vec![
                [116.63622, -116.63562],
                [149.54095, -57.22857],
                [69.26068, -57.22857],
                [21.88515, 2.17847],
                [114.80294, 118.69370],
                [-13.65026, 157.86925],
                [-100.59185, 61.16028],
                [-109.23488, -60.96561],
                [-10.99896, -141.89620],
                [52.81863, -129.26591],
            ],
        ),
    ] {
        let rock = Asteroid::new(
            world.ids.entity(),
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    rotation,
                    spin,
                    radius: Some(radius),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    }
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = Vector::ZERO;
    ship.craft.object.velocity = Vector::new(10.78899, -49.64209);
    ship.craft.object.rotation = -1.891359;
    ship.craft.object.spin = 2.1;
    let movement = Movement {
        position: Vector::new(112.23488, -485.76714),
        drilling: true,
        ..Default::default()
    };
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut pilot = Pilot::miner();
    let mut widest: f64 = 0.0;
    let mut arrival = None;
    for decision in 0..70 {
        let input = CollectorEnvironment::steer(
            &mut Host::new(fixture.context(), &mut npcs.host),
            id,
            &mut pilot,
            movement.clone(),
            None,
        );
        fixture.inputs.entry(observer).or_default().input = input;
        for _ in 0..6 {
            fixture.running.update(
                WorldStepOptions {
                    inputs: Some(&fixture.inputs),
                    ..Default::default()
                },
                &mut Vec::new(),
            );
        }
        let position = fixture.ship(id).craft.object.position;
        widest = widest.max(position.x);
        if position.distance_squared(movement.position) < 120.0_f64.powi(2) {
            arrival = Some(decision);
            break;
        }
    }
    assert!(arrival.is_some_and(|decision| decision < 57), "{arrival:?}");
    assert!(widest < 330.0, "overshot the narrow leg to x={widest}");
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn miner_leaves_room_for_the_turn_at_a_pickup_detour() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(id).craft.object.player_number.unwrap();
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    // Reconstruct the spur that sent the ship wide during a pickup on seed 25.
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(68.61209, 78.72985),
                rotation: -2.45139,
                radius: Some(67.4),
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [-1.81856, 47.07513],
                        [-65.33413, 16.48764],
                        [-17.62772, -22.18932],
                        [30.07870, -60.86628],
                        [45.88785, 8.39817],
                    ],
                    edges: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let destination = Vector::new(191.37026, 42.24640);
    let item_id = world.ids.entity();
    let ore = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: destination,
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(ore)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = Vector::ZERO;
    ship.craft.object.velocity = Vector::new(6.40884, 8.74622);
    ship.craft.object.rotation = -0.68189;
    ship.craft.object.spin = -1.27928;
    let movement = Movement::pickup(item_id, destination, Vector::ZERO);
    let mut pilot = Pilot::miner();
    let mut snapshot = ObstacleSnapshot::default();
    let mut highest_speed: f64 = 0.0;
    for index in 0..8 {
        let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
        let (thrust, turn) = pilot.steer(context, &movement);
        if index == 0 {
            let bend = pilot.route_waypoint.expect("rock requires a detour");
            assert!(bend.position != destination && bend.position.y < 0.0);
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust,
            turn,
            ..Default::default()
        };
        for _ in 0..6 {
            fixture.running.update(
                WorldStepOptions {
                    inputs: Some(&fixture.inputs),
                    ..Default::default()
                },
                &mut Vec::new(),
            );
            highest_speed = highest_speed.max(fixture.ship(id).craft.object.velocity.length());
        }
    }
    assert!(
        highest_speed < 98.0,
        "pickup bend reached {highest_speed} m/s"
    );
    assert!(fixture.ship(id).craft.object.position.x > 40.0);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_keeps_hatch_approaches_for_the_reachable_ore_in_a_batch() {
    check_reachable_hatch_approaches(8);
    check_reachable_hatch_approaches(4);
    check_reachable_hatch_approaches(2);
}

#[cfg(feature = "benchmark-fixtures")]
fn check_reachable_hatch_approaches(count: usize) {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    for offset in [-59.0, 59.0] {
        let rock_id = world.ids.entity();
        let mut rock = Asteroid::new(
            rock_id,
            AsteroidProperties {
                object: ObjectProperties {
                    position: Vector::new(195.0, offset),
                    radius: Some(100.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-88.0, -45.0], [88.0, -45.0], [88.0, 45.0], [-88.0, 45.0]],
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    }
    let ore = [
        (-60.0, -31.0),
        (195.0, 0.0),
        (-95.0, 40.0),
        (-120.0, -81.0),
        (-96.0, 110.0),
        (55.0, 130.0),
        (-15.0, -130.0),
        (68.0, -128.0),
    ]
    .into_iter()
    .take(count)
    .map(|(x, y)| {
        let item_id = world.ids.entity();
        let mut gold = Item::new(
            item_id,
            "gold",
            ObjectProperties {
                position: Vector::new(x, y),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        gold.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(gold)), false);
        item_id
    })
    .collect::<Vec<_>>();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.observe_mining_events(
        0.0,
        &host,
        &ore.iter()
            .map(|&item_id| SimulationEvent::ItemMined {
                asteroid_id: source,
                source_id: source,
                item_id,
                by: observer,
            })
            .collect::<Vec<_>>(),
    );
    controller.update(0.0, &catalog, &mut host);
    let plan = controller.recorded_work_plan();
    assert_eq!(plan["pickupOrderUsesHatches"], true, "{plan}");
    let order = plan["pickupOrder"].as_array().unwrap();
    assert_eq!(order.len(), count - 1, "{plan}");
    assert!(!order.iter().any(|item| item.as_i64() == Some(ore[1])));
    assert!(controller.released_ore().any(|(item, _, _)| item == ore[1]));
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_cuts_a_split_fragment_blocking_transit_to_loose_ore() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let source = world.ids.entity();
    let points = [
        [8.15750, -61.73750],
        [37.75208, 2.51859],
        [2.13198, 59.21891],
        [-43.08502, 2.51859],
    ];
    let segments = [[0, 1, 3], [1, 2, 3]].map(|indices| AsteroidSegment {
        contents: Vec::new(),
        health: 31.13705,
        max_health: 31.13705,
        mass: 1050.0,
        outline: ShapeOutline {
            points: indices.map(|index| points[index]).to_vec(),
            edges: None,
        },
    });
    let mut rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-74.91928, -107.62460),
                rotation: -0.87206,
                spin: -0.00061,
                radius: Some(62.27410),
                health: Some(62.27410),
                shape_outline: Some(ShapeOutline {
                    points: points.to_vec(),
                    edges: None,
                }),
                ..Default::default()
            },
            segments: Some(segments.to_vec()),
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    rock.source_id = source;
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let item_id = world.ids.entity();
    let position = Vector::new(-176.82093, -126.93409);
    let mut gold = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position,
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    gold.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(gold)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let craft = &mut fixture.ship_mut(id).craft;
    craft.object.velocity = Vector::new(-7.81968, -1.21219);
    craft.object.rotation = -3.01736;
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut saved = miner::State::default();
    saved.released.insert(
        item_id,
        serde_json::from_value(serde_json::json!({
            "x": position.x,
            "y": position.y,
            "last_seen": position,
        }))
        .unwrap(),
    );
    let mut controller = miner::Controller::restore(id, observer, saved);
    let step = catalog.simulation.simulation_step;
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.update(step, &catalog, &mut host);
    assert_eq!(controller.state.target_id, Some(item_id));
    assert_eq!(
        controller.pickup_plan,
        Some("Cutting a split fragment on the way to loose ore")
    );
    assert!(!fixture.inputs[&observer].input.cargo_hatch);
    assert!(!fixture.inputs[&observer].input.search_light);
    let mut first_cut = None;
    for tick in 0..150 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *target_id == rock_id && *by == id)
        }) {
            first_cut.get_or_insert(tick);
        }
        if fixture.running.world.entity(rock_id).is_none() {
            assert!(first_cut.is_some_and(|tick| tick < 60));
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
    }
    panic!("the split fragment remained in the approach after cutting at {first_cut:?}");
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_keeps_flying_toward_distant_loose_ore_in_open_space() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let mut gold = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(-72.4919, 235.3024),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    gold.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(gold)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    // Resume the two observed poses before and after drifting away from
    // this pickup on the fourth seed 25 sortie. Neither pose is near rock.
    for (seconds, position, rotation, velocity, spin) in [
        (
            0.04,
            Vector::ZERO,
            -1.17421,
            Vector::new(50.45934, -79.46129),
            0.0,
        ),
        (
            5.44,
            Vector::new(107.3924, -204.5594),
            -1.83181,
            Vector::new(8.21589, -37.72667),
            -1.65333,
        ),
    ] {
        let object = &mut fixture.ship_mut(id).craft.object;
        object.position = position;
        object.rotation = rotation;
        object.velocity = velocity;
        object.spin = spin;
        controller.update(
            seconds,
            &catalog,
            &mut Host::new(fixture.context(), &mut npcs.host),
        );
        assert_eq!(controller.state.target_id, Some(item_id));
        assert_eq!(controller.state.activity, miner::Activity::Collecting);
        assert!(!fixture.inputs[&observer].input.horn_drill);
    }
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_intercepts_loose_ore_while_already_flying_past() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let [distant, inbound] = [Vector::new(265.0, 0.0), Vector::new(50.0, 22.0)].map(|position| {
        let item_id = world.ids.entity();
        let mut gold = Item::new(
            item_id,
            "gold",
            ObjectProperties {
                position,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        gold.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(gold)), false);
        item_id
    });
    let source = world.ids.entity();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    fixture.ship_mut(id).craft.object.velocity = Vector::new(54.0, 0.0);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.observe_mining_events(
        0.0,
        &host,
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id: distant,
            by: observer,
        }],
    );
    controller.update(0.0, &catalog, &mut host);
    assert_eq!(controller.state.target_id, Some(inbound));
    assert!(fixture.inputs[&observer].input.cargo_hatch);
    for _ in 0..45 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| matches!(event, SimulationEvent::ItemCollected { item_id, .. } if *item_id == inbound)) {
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
    }
    panic!("the stock hatch missed the ore in the checked pass");
}

#[test]
fn miner_finishes_a_checked_alternative_pickup_as_it_accelerates() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    // The near piece was headed into the hatch on the fourth seed 25
    // sortie when the old target order sent the ship back to the far piece.
    let [distant, inbound] = [
        Vector::new(-143.48188, 347.09458),
        Vector::new(66.24616, -90.05455),
    ]
    .map(|position| {
        let item_id = world.ids.entity();
        let mut gold = Item::new(
            item_id,
            "gold",
            ObjectProperties {
                position,
                rotation: 1.80984,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        gold.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(gold)), false);
        item_id
    });
    let source = world.ids.entity();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let object = &mut fixture.ship_mut(id).craft.object;
    object.velocity = Vector::new(10.51884, -16.56463);
    object.rotation = 1.00857;
    object.spin = 0.81667;
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    let step = catalog.simulation.simulation_step;
    controller.observe_mining_events(
        step,
        &host,
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id: distant,
            by: observer,
        }],
    );
    controller.update(step, &catalog, &mut host);
    assert_eq!(controller.state.target_id, Some(inbound));
    assert!(fixture.inputs[&observer].input.cargo_hatch);
    for _ in 0..90 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, .. } if *item_id == inbound)
        }) {
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
    }
    panic!("the miner canceled the checked pass before the ore entered the hatch");
}

#[test]
fn a_cut_approach_can_advance_before_the_horn_can_reach() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(150.0, 0.0),
                radius: Some(45.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-40.0, -30.0], [45.0, 0.0], [-40.0, 30.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(110.0, 0.0),
        ignore_id: rock_id,
        drilling: true,
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let controls =
        verify_stalled_miner_move(&fixture.running, id, context, &movement, None, (0.0, 0.0));
    assert!(controls.0 > 0.0);
    let path = contact_forecast(&fixture.running, context.ship, id, rock_id, false, &[])
        .unwrap()
        .coast_motion(controls, 1.35)
        .unwrap();
    assert!(path.safe && path.ship.position.distance(movement.position) < 100.0);

    let stage = Movement {
        position: context.ship.position,
        target_id: rock_id,
        staged_cut: true,
        arrival_heading: Some(0.8),
        ..Movement::default()
    };
    let (thrust, turn) =
        miners::steady_stage(&fixture.running, id, context, &stage, (0.0, 0.0), None).unwrap();
    assert_eq!(thrust, 0.0);
    assert!(turn > 0.14);
}

#[test]
fn miner_keeps_the_checked_feed_after_the_initial_drill_thrust() {
    use crate::npc::miner::{DrillApproach, MAX_CUT_APPROACH_SPEED, MinerEnvironment};
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let face = Vector::new(96.0, 0.0);
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: face + Vector::new(41.0, 0.0),
                radius: Some(55.0),
                health: Some(65.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-41.0, -32.0], [48.0, 0.0], [-41.0, 32.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let ship = fixture.ship_mut(id);
    ship.craft.object.velocity = Vector::new(30.0, 0.0);
    let motion = |craft: &Ship| ShipMotion::from_ship(craft, &catalog, 40.0);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let start = {
        let ship = motion(fixture.ship(id));
        let host = Host::new(fixture.context(), &mut npcs.host);
        host.verified_drill_approach(id, ship, rock_id, face, None, None)
            .expect("safe powered approach")
    };
    assert!(start.controls.initial.0 >= 0.32 && start.controls.after.is_some());
    let mut holds_feed = false;
    let mut cut = false;
    for index in 0..10 {
        let seconds = f64::from(index) * catalog.npc_movement.decision_interval;
        let mut plan = start.controls.remaining(seconds);
        if index > 0 {
            let ship = motion(fixture.ship(id));
            let host = Host::new(fixture.context(), &mut npcs.host);
            if ship.velocity.length() > MAX_CUT_APPROACH_SPEED {
                assert!(host.verified_cut(id, ship, rock_id, face, None).is_none());
                let continued = host
                    .verified_drill_approach(
                        id,
                        ship,
                        rock_id,
                        face,
                        None,
                        Some(DrillApproach {
                            controls: plan,
                            horizon: start.horizon - seconds,
                            ..start
                        }),
                    )
                    .expect("the remaining approach still reaches the face");
                holds_feed = true;
                plan = continued.controls;
            }
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust: plan.initial.0,
            turn: plan.initial.1,
            horn_drill: true,
            ..Default::default()
        };
        for _ in 0..6 {
            let mut events = Vec::new();
            fixture.running.update(
                WorldStepOptions {
                    inputs: Some(&fixture.inputs),
                    ..Default::default()
                },
                &mut events,
            );
            cut |= events.iter().any(|event| {
                matches!(event,
                SimulationEvent::DrillDamage { target_id, by, .. }
                    if *target_id == rock_id && *by == observer)
            });
        }
        if cut {
            break;
        }
    }
    assert!(holds_feed && cut);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
#[cfg(feature = "benchmark-fixtures")]
fn miner_keeps_a_checked_cut_when_another_seam_comes_into_view() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(230.0, 0.0),
                radius: Some(147.0),
                health: Some(65.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-143.0, -32.0], [120.0, 0.0], [-143.0, 32.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            contents: vec![2],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    fixture.ship_mut(id).craft.object.velocity = Vector::new(30.0, 0.0);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(
        id,
        observer,
        miner::State {
            asteroid_source: Some(rock_id),
            ..Default::default()
        },
    );
    let step = catalog.simulation.simulation_step;
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.update(step, &catalog, &mut host);
    let started = controller.recorded_work_plan()["drillApproach"].clone();
    assert_eq!(
        started["rock"], rock_id,
        "{started}, {:?}",
        controller.pickup_plan
    );

    // This nearby exposed seam becomes an option while the bow is already
    // on the checked cutting path. It leaves that path physically open.
    let world = &mut fixture.running.world;
    let other_id = world.ids.entity();
    let mut adjacent = Asteroid::new(
        other_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(45.0, 76.0),
                radius: Some(24.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-12.0, -10.0], [16.0, -10.0], [0.0, 21.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            contents: vec![3; 3],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    adjacent.source_id = rock_id;
    adjacent.source_offset = Vector::new(-185.0, 76.0);
    world.add_entity(EntityKind::Asteroid(Box::new(adjacent)), false);
    for _ in 0..60 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *target_id == rock_id && *by == observer)
        }) {
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
        assert_eq!(controller.recorded_work_plan()["drillApproach"], started);
    }
    panic!("the held approach missed its original segment");
}

#[test]
fn miner_changes_course_after_an_armed_pursuer_announces_an_attack() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-2490.26809, 3925.81245);
    let id = fixture.new_player(position);
    let pirate_position = Vector::new(-2273.29732, 3519.29409);
    let pirate = fixture
        .running
        .world
        .spawn_player_ship(
            7,
            "courser",
            ObjectProperties {
                position: pirate_position,
                rotation: 2.128271,
                ..ObjectProperties::default()
            },
        )
        .unwrap();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    // Both stock ships are at their recorded positions when the pirate
    // called out its attack. Nothing has been fired yet.
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = position;
    ship.craft.object.rotation = 2.160677;
    ship.craft.object.velocity = Vector::new(-129.43409, 219.70848);
    ship.craft.object.spin = 0.097841;
    ship.craft.launching = 0.0;
    let ammo = Item::new(
        fixture.running.world.ids.entity(),
        "autogunAmmo",
        ObjectProperties::default(),
        &catalog,
    )
    .unwrap();
    let pursuer = fixture.ship_mut(pirate);
    pursuer.craft.object.position = pirate_position;
    pursuer.craft.object.velocity = Vector::new(-110.21570, 171.66392);
    pursuer.craft.object.spin = -0.208059;
    pursuer
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(ammo)));
    pursuer.forward = 1.0;
    pursuer.turn = -0.112028;

    let movement = Movement {
        position: Vector::new(-3560.70787, 5784.60334),
        evade_fire: true,
        ..Movement::default()
    };
    let ordinary = (1.0, 0.032614);
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
    let mut pilot = Pilot::miner();
    assert_eq!(
        miners::avoid_pursuer_line(
            &fixture.running,
            id,
            &mut pilot,
            context,
            &movement,
            ordinary
        ),
        ordinary
    );
    let warned = Movement {
        hostile_pursuer: Some(pirate),
        ..movement
    };
    let escape =
        miners::avoid_pursuer_line(&fixture.running, id, &mut pilot, context, &warned, ordinary);
    assert_eq!(escape.0, 1.0);
    assert!((escape.1 - ordinary.1).abs() > 0.2);
    let next = FlightContext {
        tick: context.tick + 6,
        ..context
    };
    assert_eq!(
        miners::avoid_pursuer_line(
            &fixture.running,
            id,
            &mut pilot,
            next,
            &warned,
            (1.0, -0.07),
        ),
        escape
    );
}

#[test]
fn miner_banks_when_a_warned_pirate_is_turning_to_aim() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let miner = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let pirate_position = Vector::new(125.55495, -194.90091);
    let world = &mut fixture.running.world;
    let pirate = world
        .spawn_player_ship(
            5,
            "courser",
            ObjectProperties {
                position: pirate_position,
                ..Default::default()
            },
        )
        .unwrap();
    let triangle = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(89.48683, 32.33669),
                rotation: -2.39998,
                spin: -0.03266,
                radius: Some(55.31451),
                mass: Some(659.57193),
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [3.05618, -44.82962],
                        [47.51329, 22.41481],
                        [-50.56947, 22.41481],
                    ],
                    edges: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(triangle)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let ship = fixture.ship_mut(miner);
    ship.craft.object.position = Vector::ZERO;
    ship.craft.object.rotation = 1.79885;
    ship.craft.object.velocity = Vector::new(-13.00815, 47.73322);
    ship.craft.object.mass = 4175.0;
    let ammo = Item::new(
        fixture.running.world.ids.entity(),
        "autogunAmmo",
        ObjectProperties::default(),
        &catalog,
    )
    .unwrap();
    let attacker = fixture.ship_mut(pirate);
    attacker.npc_state = "Waiting";
    attacker.craft.object.position = pirate_position;
    attacker.craft.object.rotation = 1.01702;
    attacker.craft.object.spin = 1.85721;
    attacker.craft.object.velocity = Vector::new(17.03801, 38.76852);
    attacker.turn = 1.0;
    attacker
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(ammo)));
    let movement = Movement {
        position: Vector::new(-661.33484, 3284.13565),
        hostile_pursuer: Some(pirate),
        evade_fire: true,
        ..Default::default()
    };
    let mut pilot = Pilot::miner();
    let mut obstacles = ObstacleSnapshot::default();
    let mut controls = (0.0, 0.0);
    // These shots landed less than a quarter of a second after they appeared.
    // Replay the preceding turn as well as the volley that the miner saw.
    for tick in 0..32 {
        if tick == 20 {
            let world = &mut fixture.running.world;
            for position in [
                Vector::new(104.31385, -87.91953),
                Vector::new(91.03220, -96.84129),
            ] {
                let shot = Projectile::new(
                    world.ids.entity(),
                    "autogun",
                    ObjectProperties {
                        position,
                        velocity: Vector::new(-556.38197, 930.83832),
                        health: Some(2.9),
                        player_number: Some(5),
                        ..Default::default()
                    },
                    &catalog,
                )
                .unwrap();
                world.add_entity(EntityKind::Projectile(Box::new(shot)), false);
            }
        }
        if tick % 6 == 0 {
            let ordinary = if tick < 12 {
                (0.07618, 0.0)
            } else {
                (1.0, 0.0)
            };
            let context = flight_context(&fixture.running, &mut obstacles, miner, &movement);
            controls = miners::avoid_pursuer_line(
                &fixture.running,
                miner,
                &mut pilot,
                context,
                &movement,
                ordinary,
            );
            if tick == 0 {
                assert!(controls.0 >= 0.65 && controls.1.abs() >= 0.25);
            }
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust: controls.0,
            turn: controls.1,
            ..Default::default()
        };
        fixture.inputs.entry(5).or_default().input.turn = 1.0;
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut Vec::new(),
        );
    }
    assert_eq!(fixture.ship(miner).total_repair_cost(), 0.0);
}

#[test]
fn miner_continues_its_bank_through_a_second_volley() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(-4433.32578, 4823.19951);
    let id = fixture.new_player(position);
    let observer = fixture.ship(id).craft.object.player_number.unwrap();
    let pirate_position = Vector::new(-4538.19064, 4322.71913);
    let pirate = fixture
        .running
        .world
        .spawn_player_ship(
            5,
            "courser",
            ObjectProperties {
                position: pirate_position,
                rotation: 1.30006,
                ..Default::default()
            },
        )
        .unwrap();
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    // End of the initial bank on the third trip. The first shots have
    // passed, and continuing straight exposes the ship to the next pair.
    let bank = (1.0, -0.531145);
    let ship = fixture.ship_mut(id);
    ship.craft.object.position = position;
    ship.craft.object.rotation = 0.2142267;
    ship.craft.object.spin = -1.593435;
    ship.craft.object.velocity = Vector::new(140.31136, 212.92657);
    ship.craft.object.mass = 4175.0;
    ship.forward = bank.0;
    ship.turn = bank.1;
    let pursuer = fixture.ship_mut(pirate);
    pursuer.npc_state = "Fighting";
    pursuer.craft.object.position = pirate_position;
    pursuer.craft.object.rotation = 1.30006;
    pursuer.craft.object.velocity = Vector::new(15.00743, 203.44723);
    pursuer.forward = 1.0;
    pursuer.turn = -0.21759;
    let ammo = Item::new(
        fixture.running.world.ids.entity(),
        "autogunAmmo",
        ObjectProperties::default(),
        &catalog,
    )
    .unwrap();
    fixture
        .ship_mut(pirate)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(ammo)));
    let movement = Movement {
        position: Vector::new(-3874.56998, 6042.00543),
        hostile_pursuer: Some(pirate),
        evade_fire: true,
        ..Default::default()
    };
    let mut pilot = Pilot::miner();
    let mut snapshot = ObstacleSnapshot::default();
    pilot.pursuer_dodge = Some((pirate, bank, fixture.running.world.tick));
    for tick in 0..27 {
        if tick == 11 {
            let world = &mut fixture.running.world;
            for position in [
                Vector::new(-4505.87160, 4426.40387),
                Vector::new(-4520.38821, 4433.13201),
            ] {
                let projectile = Projectile::new(
                    world.ids.entity(),
                    "autogun",
                    ObjectProperties {
                        position,
                        velocity: Vector::new(458.67888, 1107.68566),
                        player_number: Some(5),
                        ..Default::default()
                    },
                    &catalog,
                )
                .unwrap();
                world.add_entity(EntityKind::Projectile(Box::new(projectile)), false);
            }
        }
        let context = flight_context(&fixture.running, &mut snapshot, id, &movement);
        let ordinary = match tick {
            0..7 => (1.0, -0.18),
            7..13 => (0.0, 0.17),
            13..18 => (0.0, 0.52),
            _ => (1.0, 0.24),
        };
        let controls = miners::avoid_pursuer_line(
            &fixture.running,
            id,
            &mut pilot,
            context,
            &movement,
            ordinary,
        );
        if tick == 0 {
            assert_eq!(controls, (1.0, bank.1 * 0.4));
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust: controls.0,
            turn: controls.1,
            ..Default::default()
        };
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut Vec::new(),
        );
    }
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn miner_can_turn_out_of_a_pocket_when_neither_cut_reaches() {
    use crate::npc::miner::MinerEnvironment;
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let craft = fixture.ship_mut(ship_id);
    craft.craft.object.rotation = -2.64515;
    craft.craft.object.spin = 0.00079;
    craft.craft.object.velocity = Vector::new(-0.03369, 0.03732);
    craft.craft.set_module_active("hornDrill", true);
    craft.craft.update_modules(1.0, 1.0, Some(0));
    // Reconstruct the concave pocket from 15:59 on seed 25. Keep its
    // component triangles so the collision world leaves the opening intact.
    let world = &mut fixture.running.world;
    let wall_id = world.ids.entity();
    let outline = [
        [-85.31, 57.02],
        [-148.83, 26.43],
        [-150.14, -34.11],
        [-102.43, -72.79],
        [-54.72, -111.47],
        [7.50, -100.41],
        [69.72, -89.34],
        [130.25, 27.06],
        [101.27, 86.88],
        [72.30, 146.69],
        [9.31, 153.84],
        [24.59, 86.88],
        [53.57, 27.06],
        [23.31, -31.14],
        [-38.92, -42.20],
        [-86.62, -3.53],
        [-23.11, 27.06],
    ];
    let segments = [
        [16, 0, 1],
        [1, 2, 3],
        [1, 3, 4],
        [1, 4, 5],
        [5, 6, 7],
        [5, 7, 8],
        [8, 9, 10],
        [8, 10, 11],
        [8, 11, 12],
        [5, 8, 12],
        [5, 12, 13],
        [5, 13, 14],
        [1, 5, 14],
        [1, 14, 15],
        [1, 15, 16],
    ]
    .map(|vertices| AsteroidSegment {
        contents: Vec::new(),
        health: 11.0,
        max_health: 11.0,
        mass: 680.0,
        outline: ShapeOutline {
            points: vertices.map(|index| outline[index]).to_vec(),
            edges: None,
        },
    });
    let wall = Asteroid::new(
        wall_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-32.74228, -7.10757),
                rotation: -1.16202,
                spin: 0.00179,
                radius: Some(163.54),
                health: Some(163.54),
                shape_outline: Some(ShapeOutline {
                    points: outline.to_vec(),
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            segments: Some(segments.to_vec()),
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(wall)), false);
    let ore_ids = [Vector::new(-12.26, 43.22), Vector::new(-59.46, -23.38)].map(|position| {
        let id = world.ids.entity();
        let mut item = Item::new(
            id,
            "gold",
            ObjectProperties {
                position,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        item.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(item)), false);
        id
    });
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut snapshot = ObstacleSnapshot::default();
    let motion = flight_context(
        &fixture.running,
        &mut snapshot,
        ship_id,
        &Movement::default(),
    )
    .ship;
    assert!(
        motion.position.length() < 2.0,
        "pose drift {:?}",
        motion.position
    );
    let horizon = crate::npc::miner::POCKET_ESCAPE_SECONDS;
    let ore = ore_ids.map(|id| {
        let coast = contact_forecast(&fixture.running, motion, ship_id, id, false, &[]).unwrap();
        let path = coast.coast_motion((0.0, 0.0), horizon).unwrap();
        (id, path.target.position)
    });
    let mut npcs = SectorNpcs::new(0, &catalog);
    let host = Host::new(fixture.context(), &mut npcs.host);
    let planned = host.verified_cut(
        ship_id,
        motion,
        wall_id,
        Vector::new(-60.53655, -35.29743),
        None,
    );
    let alternate = host.verified_cut(
        ship_id,
        motion,
        wall_id,
        Vector::new(-41.84140, -41.59707),
        None,
    );
    assert!(planned.is_none());
    assert!(alternate.is_none());
    let (controls, destination) = host
        .verified_pocket_escape(ship_id, motion, wall_id, None, None)
        .unwrap();
    assert!(controls.initial.1 > 0.0);
    assert!(destination.distance(motion.position) > 36.0);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let step = catalog.simulation.simulation_step;
    let decisions = (catalog.npc_movement.decision_interval / step).round() as u64;
    for tick in 0..(horizon / step).round() as u64 {
        let elapsed = tick as f64 * step;
        let plan = controls.remaining(elapsed);
        if tick.is_multiple_of(decisions) {
            let current = flight_context(
                &fixture.running,
                &mut snapshot,
                ship_id,
                &Movement::default(),
            )
            .ship;
            let host = Host::new(fixture.context(), &mut npcs.host);
            assert!(
                host.verified_pocket_escape(
                    ship_id,
                    current,
                    wall_id,
                    None,
                    Some((plan, horizon - elapsed))
                )
                .is_some()
            );
        }
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust: plan.initial.0,
            turn: plan.initial.1,
            ..Input::default()
        };
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut Vec::new(),
        );
    }
    let craft = fixture.ship(ship_id);
    assert_eq!(craft.total_repair_cost(), 0.0);
    assert!(craft.craft.object.position.distance(motion.position) > 36.0);
    assert!(craft.craft.object.position.distance(destination) < 6.0);
    for (id, position) in ore {
        let item = fixture.running.world.entity(id).unwrap().model.object();
        let displacement = item.position.distance(position);
        assert!(displacement < 8.0, "ore {id} moved {displacement:.2} m");
    }
}

#[test]
fn miner_turns_out_of_a_blocked_retreat_when_the_pirate_demands_cargo() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = -1.30284;
    ship.craft.object.spin = 0.61078;
    ship.craft.object.velocity = Vector::new(-4.56732, -4.00179);
    ship.craft.object.mass = 4175.0;
    ship.turn = 0.8;
    ship.fuel = 117.865;
    let world = &mut fixture.running.world;
    let pirate = world
        .spawn_player_ship(
            5,
            "courser",
            ObjectProperties {
                position: Vector::new(35.57711, 295.03740),
                velocity: Vector::new(31.83074, -76.45799),
                rotation: -2.77013,
                spin: -1.52704,
                ..Default::default()
            },
        )
        .unwrap();

    // Three walls from the observed exit. A direct route to the bay is blocked.
    let rocks = [
        (
            Vector::new(-68.95560, 135.49764),
            Vector::new(0.00000, 0.00000),
            0.91477,
            -0.02335,
            140.61439,
            vec![
                [-89.38228, 71.53981],
                [-136.30709, 34.53669],
                [-74.09886, 4.57879],
                [-11.11392, -2.56642],
                [17.86198, -62.38224],
                [64.27691, -120.58472],
                [94.53940, -62.38224],
                [65.56350, -2.56642],
                [36.58760, 57.24939],
                [-26.39734, 64.39460],
            ],
        ),
        (
            Vector::new(-62.57775, -34.05506),
            Vector::new(0.00000, 0.00000),
            1.12294,
            -0.01966,
            99.67506,
            vec![
                [16.78572, 98.22374],
                [-30.13909, 61.22062],
                [-31.44643, 0.67523],
                [-32.75377, -59.87016],
                [14.95264, -98.54712],
                [30.76180, -29.28268],
                [32.06914, 31.26271],
            ],
        ),
        (
            Vector::new(69.54641, -7.47120),
            Vector::new(1.17285, -0.26221),
            1.37408,
            0.03499,
            57.68480,
            vec![
                [-55.89466, 7.42432],
                [-8.18824, -31.25264],
                [54.03585, -20.19068],
                [7.62092, 38.01181],
            ],
        ),
    ];
    for (position, velocity, rotation, spin, radius, points) in rocks {
        let id = world.ids.entity();
        let rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    velocity,
                    rotation,
                    spin,
                    radius: Some(radius),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    }

    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.home.position = Vector::new(-1234.4132, 3705.6936);
    let homeward = controller.state.home.position.normalized();
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    controller.receive_cargo_demand(pirate, step);
    for _ in 0..240 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut Host::new(fixture.context(), &mut npcs.host),
        );
        assert_eq!(controller.state.activity, miner::Activity::Returning);
        assert!(!fixture.inputs[&observer].input.search_light);
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut Vec::new(),
        );
    }
    let ship = fixture.ship(ship_id);
    let advance = ship.craft.object.position.dot(homeward);
    assert!(advance > 400.0, "only advanced {advance:.2} m");
    assert_eq!(ship.total_repair_cost(), 0.0);
}

#[test]
fn an_escape_checks_drift_into_rock_beyond_the_starting_pocket() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship = fixture.new_player(Vector::ZERO);
    let add_wall = |fixture: &mut Fixture, position, half_height: f64| {
        let world = &mut fixture.running.world;
        let id = world.ids.entity();
        let asteroid = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(30.0_f64.hypot(half_height)),
                    shape_outline: Some(ShapeOutline {
                        points: vec![
                            [-30.0, -half_height],
                            [30.0, -half_height],
                            [30.0, half_height],
                            [-30.0, half_height],
                        ],
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
        id
    };
    let pocket = add_wall(&mut fixture, Vector::new(-100.0, -90.0), 30.0);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut obstacles = ObstacleSnapshot::default();
    let motion = flight_context(&fixture.running, &mut obstacles, ship, &Movement::default()).ship;
    let controls = HeldControls {
        initial: (0.45, 0.0),
        after: None,
    };
    let hold = miner::POCKET_ESCAPE_SECONDS;
    let end = contact_forecast(&fixture.running, motion, ship, pocket, false, &[])
        .unwrap()
        .held_motion(controls, hold)
        .unwrap();
    let far_wall = add_wall(
        &mut fixture,
        end.ship.position + Vector::new(motion.model_radius + 60.0, 0.0),
        120.0,
    );
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let forecast = contact_forecast(&fixture.running, motion, ship, pocket, false, &[]).unwrap();
    assert!(!forecast.source_ids().any(|id| id == far_wall));
    let wide = contact_forecast_with_terrain_reach(
        &fixture.running,
        motion,
        ship,
        pocket,
        false,
        &[],
        end.ship.position.distance(motion.position) + motion.model_radius * 3.0,
    )
    .unwrap();
    assert!(wide.source_ids().any(|id| id == far_wall));
    assert!(wide.held_motion(controls, hold).unwrap().safe);
    let full = wide.held_motion_then_coast(controls, hold, 0.6).unwrap();
    assert!(!full.safe);
    assert!(full.collision_damage > 0.0);
    assert!(full.ship.position.distance(end.ship.position) < 1.0);
}

#[test]
fn miner_reaches_the_cutting_line_before_holding_its_heading() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let hull = &mut fixture.ship_mut(id).craft.object;
    hull.rotation = -1.28607;
    hull.velocity = Vector::new(-1.69383, -11.20155);
    hull.spin = -0.03310;

    // At this recorded pose the Mustang faced the drilling angle from the
    // wrong side of the line. Staying aligned moved the staging point away.
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let outline = vec![
        [-119.54, 120.12],
        [-180.72, 76.98],
        [-100.92, 38.55],
        [-95.82, -35.85],
        [-115.47, -121.95],
        [-60.43, -172.09],
        [13.27, -153.75],
        [86.97, -135.41],
        [123.37, -67.65],
        [159.77, 0.12],
        [120.83, 64.72],
        [81.90, 129.31],
        [11.77, 146.28],
        [-58.36, 163.26],
    ];
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(186.51, -135.59),
                rotation: -0.93358,
                spin: -0.03282,
                radius: Some(196.44),
                shape_outline: Some(ShapeOutline {
                    points: outline,
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let stage = Movement {
        position: Vector::new(84.68, 27.18),
        velocity: Vector::new(5.34, 3.34),
        target_id: rock_id,
        staged_cut: true,
        approach_speed: Some(45.0),
        arrival_heading: Some(-1.265),
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &stage);
    let (thrust, turn) =
        miners::steady_stage(&fixture.running, id, context, &stage, (0.0, 1.0), None).unwrap();
    assert_eq!(thrust, 0.0);
    assert!(
        turn > 0.7,
        "expected a turn toward the staging point: {turn}"
    );
    let (thrust, turn) =
        miners::steady_stage(&fixture.running, id, context, &stage, (0.0, 0.0), None).unwrap();
    assert_eq!(thrust, 0.0);
    assert!(
        turn > 0.7,
        "expected a turn out of the stalled stage: {turn}"
    );
}

#[test]
fn miner_turns_back_toward_the_hatch_lane_when_it_is_drifting_away() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.object.rotation = 2.68033;
    ship.craft.object.velocity = Vector::new(-17.766, -25.786);
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    // Relative poses from the fifth trip at 15:03, after the rock was cut.
    let rock = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-24.375, 154.409),
                rotation: 2.20712,
                radius: Some(43.62),
                shape_outline: Some(ShapeOutline {
                    points: vec![[26.09, -24.70], [10.81, 42.26], [-36.90, -17.56]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let item_id = world.ids.entity();
    let drift = Vector::new(-2.484, -3.552);
    let item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(0.926, 107.171),
            velocity: drift,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let stage = Movement {
        position: Vector::new(35.375, 61.534),
        velocity: drift,
        ignore_id: item_id,
        approach_speed: Some(42.0),
        arrival_heading: Some(2.75),
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &stage);
    let centers = collection_centers(&fixture.running, id);
    let mut forecast =
        contact_forecast(&fixture.running, context.ship, id, item_id, false, &centers).unwrap();
    forecast.predict_hatch_opening(fixture.ship(id));
    let (thrust, turn) = miners::steady_stage(
        &fixture.running,
        id,
        context,
        &stage,
        (0.0, -1.0),
        Some(&forecast),
    )
    .unwrap();
    assert_eq!(thrust, 0.0);
    assert!(
        turn < -0.7,
        "expected a turn back toward the approach: {turn}"
    );
}

#[test]
fn miner_feeds_into_a_clear_hatch_lane_when_avoidance_holds_it_stationary() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.object.rotation = 2.51512;
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    // Relative poses from the fifth trip once the ship stopped outside a concave fragment.
    let rock = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-153.371, 110.999),
                rotation: 0.12522,
                radius: Some(173.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [163.717, 35.032],
                        [128.097, 91.732],
                        [1.826, 135.344],
                        [-97.186, 43.271],
                        [-90.265, -83.275],
                        [3.305, -172.201],
                        [71.726, -161.191],
                        [20.484, -96.935],
                        [-26.301, -52.472],
                        [-29.761, 10.801],
                        [19.744, 56.838],
                        [82.880, 35.032],
                    ],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let item_id = world.ids.entity();
    let item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(-151.356, 83.561),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let stage = Movement {
        position: Vector::new(-94.285, 65.764),
        ignore_id: item_id,
        approach_speed: Some(42.0),
        arrival_heading: Some(2.51512),
        ..Movement::default()
    };
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &stage);
    let centers = collection_centers(&fixture.running, id);
    let mut forecast =
        contact_forecast(&fixture.running, context.ship, id, item_id, false, &centers).unwrap();
    forecast.predict_hatch_opening(fixture.ship(id));
    let (thrust, turn) = miners::steady_stage(
        &fixture.running,
        id,
        context,
        &stage,
        (0.0, 0.0),
        Some(&forecast),
    )
    .unwrap();
    assert!(thrust > 0.0 && thrust <= 0.4);
    assert!(turn.abs() < 0.1);
}

#[test]
fn miner_advances_along_a_stalled_detour_to_the_hatch_stage() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.object.rotation = -2.786645174;
    ship.craft.object.velocity = Vector::new(-3.2451152, -1.8362662);
    ship.craft.object.mass = 4175.0;
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));

    let add_rock = |fixture: &mut Fixture, position, radius, rotation, points| {
        let world = &mut fixture.running.world;
        let id = world.ids.entity();
        let rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(radius),
                    rotation,
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    };

    // The last piece of gold was inside this concave wall. The Mustang
    // could turn into the gap after moving to the next route waypoint.
    add_rock(
        &mut fixture,
        Vector::new(-198.75581, -40.21626),
        185.61925,
        0.137654,
        vec![
            [152.743, 51.914],
            [117.123, 108.614],
            [53.988, 130.420],
            [-9.148, 152.226],
            [-58.654, 106.189],
            [-108.159, 60.153],
            [-104.699, -3.120],
            [-101.238, -66.393],
            [-54.454, -110.856],
            [-7.669, -155.319],
            [60.753, -144.309],
            [129.174, -133.299],
            [77.932, -69.043],
            [9.510, -80.053],
            [-37.275, -35.590],
            [-40.735, 27.683],
            [8.771, 73.720],
            [71.906, 51.914],
        ],
    );
    add_rock(
        &mut fixture,
        Vector::new(70.03136, -108.46944),
        71.69695,
        -2.969942,
        vec![
            [11.853, 51.933],
            [-70.651, 12.201],
            [-11.853, -51.933],
            [70.651, -12.201],
        ],
    );

    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(-210.62672, -52.87823),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let movement = Movement {
        position: Vector::new(-151.99114, -53.84033),
        ignore_id: item_id,
        arrival_heading: Some(2.74889357),
        approach_speed: Some(42.0),
        ..Movement::default()
    };
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut pilot = Pilot::miner();
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    let (context, controls) = host.advance(id, &mut pilot, &movement, None);
    let motion = context.ship;
    assert!(
        pilot.nominal_controls.unwrap().thrust < 0.045,
        "the avoidance pilot must initially withhold thrust"
    );
    assert!(
        controls.0 > 0.1,
        "the hull has room to reach the next waypoint"
    );
    let centers = collection_centers(&fixture.running, id);
    let mut forecast =
        contact_forecast(&fixture.running, motion, id, item_id, false, &centers).unwrap();
    forecast.predict_hatch_opening(fixture.ship(id));
    let path = forecast.coast_motion(controls, 1.35).unwrap();
    assert!(path.safe && path.pickup_impact <= 8.0);
    assert!(
        path.ship.position.distance(movement.position) + 5.0
            < motion.position.distance(movement.position)
    );
}

#[test]
fn miner_alters_a_fast_approach_before_the_horn_can_knock_ore_away() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let ship = fixture.ship_mut(id);
    ship.craft.set_module_active("cargoHatch", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let hull = &mut ship.craft.object;
    // At 4:34 the ordinary pickup forecast anticipated a horn strike.
    hull.rotation = -0.81267;
    hull.velocity = Vector::new(21.236, -98.439);
    hull.spin = 0.79;
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let position = Vector::new(71.642, -140.544);
    let item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position,
            rotation: -0.38542,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let target = Movement::pickup(item_id, position, Vector::ZERO);
    let mut snapshot = ObstacleSnapshot::default();
    let context = flight_context(&fixture.running, &mut snapshot, id, &target);
    let centers = collection_centers(&fixture.running, id);
    let mut forecast =
        contact_forecast(&fixture.running, context.ship, id, item_id, false, &centers).unwrap();
    forecast.predict_hatch_opening(fixture.ship(id));
    forecast.pickup_center = centers.iter().copied().max_by(|a, b| a.y.total_cmp(&b.y));
    let ordinary = (0.35777, 0.26333);
    let missed = forecast.predict(ordinary.0, ordinary.1, 2.0, 0.0).unwrap();
    assert!(!missed.arrived && missed.pickup_impact >= 24.0);
    let input = forecast.guard_inbound_pickup(ordinary).unwrap();
    let plan = HeldControls {
        initial: input,
        after: Some((0.4, (0.0, 0.0))),
    };
    let projected = forecast.held_motion(plan, 2.0).unwrap();
    assert!(projected.safe && (projected.arrived || projected.pickup_impact <= 8.0));
}

#[test]
fn miner_checks_the_turn_past_loose_ore_while_the_hatches_are_closed() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let hull = &mut fixture.ship_mut(id).craft.object;
    // At 0:44 on seed 25 a continued turn swept the wing into loose gold.
    hull.rotation = -1.19495;
    hull.velocity = Vector::new(5.91572, -6.32035);
    hull.spin = -1.35;
    let world = &mut fixture.running.world;
    let ore = world.ids.entity();
    let mut item = Item::new(
        ore,
        "gold",
        ObjectProperties {
            position: Vector::new(36.69476, -22.22084),
            velocity: Vector::new(3.85540, 1.40936),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    let rock = world.ids.entity();
    let asteroid = Asteroid::new(
        rock,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-145.0, -85.0),
                radius: Some(42.0),
                ..ObjectProperties::default()
            },
            point_count: 6,
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
    fixture.inputs.entry(observer).or_default().input.turn = -0.45;
    fixture.running.update(
        WorldStepOptions {
            inputs: Some(&fixture.inputs),
            ..WorldStepOptions::default()
        },
        &mut Vec::new(),
    );

    let mut snapshot = ObstacleSnapshot::default();
    let ship = flight_context(&fixture.running, &mut snapshot, id, &Movement::default()).ship;
    let mut forecast = contact_forecast(&fixture.running, ship, id, ore, false, &[]).unwrap();
    forecast.predict_hatch_closing(fixture.ship(id));
    forecast.protect_loose_ore(None, false);
    let ordinary = (0.0, -0.45);
    let horizon = 0.9;
    let duration = catalog.npc_movement.decision_interval * 3.0;
    let project = |input| {
        forecast
            .held_motion(
                HeldControls {
                    initial: input,
                    after: Some((duration, (0.0, 0.0))),
                },
                horizon,
            )
            .unwrap()
    };
    assert!(forecast.coast_motion(ordinary, horizon).unwrap().safe);
    let lost = project(ordinary);
    assert!(!lost.safe && lost.pickup_impact >= 30.0);
    let guarded = forecast.guard_clearance_controls(ordinary);
    assert!(
        ordinary.1 < guarded.1 && guarded.1 < 0.0,
        "ordinary {ordinary:?}, guarded {guarded:?}, spin {}, maximum turn {}",
        ship.spin,
        ship.maximum_turn_rate
    );
    let safe = project(guarded);
    assert!(safe.safe && safe.pickup_impact == 0.0);
    let aiming = Movement {
        position: Vector::new(-47.0, -38.0),
        target_id: rock,
        waiting: true,
        ..Movement::default()
    };
    let context = flight_context(&fixture.running, &mut snapshot, id, &aiming);
    let raw = Pilot::miner().steer(context, &aiming);
    let expected = forecast.guard_clearance_controls(raw);
    assert!(
        raw.1 + 0.05 < expected.1,
        "raw {raw:?}, guarded {expected:?}"
    );
    assert!(project(expected).safe);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut pilot = Pilot::miner();
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    let (_, controls) = host.advance(id, &mut pilot, &aiming, None);
    assert_eq!(controls, expected);
    let timestep = catalog.simulation.simulation_step;
    for step in 0..(horizon / timestep).round() as u32 {
        let (thrust, turn) = if f64::from(step) * timestep + 1e-9 < duration {
            guarded
        } else {
            (0.0, 0.0)
        };
        fixture.inputs.entry(observer).or_default().input = Input {
            thrust,
            turn,
            ..Input::default()
        };
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut Vec::new(),
        );
    }
    let item = fixture.running.world.entity(ore).unwrap().model.object();
    assert!(safe.target.position.distance(item.position) < 1.0);
    assert!(!fixture.ship(id).craft.module_active("cargoHatch"));
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn miner_avoids_throwing_loose_ore_while_turning() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let ship = fixture.ship_mut(id);
    ship.craft.object.mass = 4175.0;
    ship.craft.set_module_active("hornDrill", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    let ore = world.ids.entity();
    let mut item = Item::new(
        ore,
        "gold",
        ObjectProperties {
            position: Vector::new(120.0, -40.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let ship = fixture.ship_mut(id);
    ship.craft.object.velocity = Vector::new(-3.3, -0.7);
    ship.craft.object.spin = -0.5;
    let motion = ShipMotion::from_ship(
        ship,
        &catalog,
        physical_bounds(ship, false, catalog.simulation.linear_slop).0,
    );
    let item = fixture
        .running
        .world
        .entity_mut(ore)
        .unwrap()
        .model
        .object_mut();
    // Relative to the stock horn just before a turn in seed 25.
    item.position = Vector::new(38.7, -6.9);
    item.velocity = Vector::new(-0.85, -2.4);

    let mut forecast = contact_forecast(&fixture.running, motion, id, ore, false, &[]).unwrap();
    forecast.predict_hatch_closing(fixture.ship(id));
    forecast.protect_loose_ore(None, true);
    let ordinary = (0.0, -0.22);
    let horizon = 0.9;
    let direct = forecast.coast_motion(ordinary, horizon).unwrap();
    assert!(direct.safe && direct.pickup_impact > 30.0);
    let guarded = guard_mining_pickup(&fixture.running, id, motion, None, true, ordinary);
    let path = forecast.coast_motion(guarded, horizon).unwrap();
    assert!(guarded.1 < 0.0 && path.safe && path.pickup_impact < 12.0);

    let step = catalog.simulation.simulation_step;
    let mut events = Vec::new();
    for tick in 0..(horizon / step).round() as u32 {
        let turning = f64::from(tick) * step + 1e-9 < catalog.npc_movement.decision_interval;
        fixture.inputs.entry(observer).or_default().input = Input {
            horn_drill: true,
            turn: if turning { guarded.1 } else { 0.0 },
            ..Default::default()
        };
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
    }
    assert!(!events.iter().any(|event| matches!(event,
        SimulationEvent::CollisionEvent { a, b, impact, .. }
        if (*a == id && *b == ore || *b == id && *a == ore) && *impact >= 24.0
    )));
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[test]
fn pickup_forecast_removes_expiring_debris_and_keeps_ore_bearing_rock() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let project = |contents| {
        let mut fixture = Fixture::new(Arc::clone(&catalog));
        let id = fixture.new_player(Vector::ZERO);
        let observer = fixture.players[0].observer_id;
        fixture.ship_mut(id).craft.object.velocity = Vector::new(90.0, 0.0);
        let world = &mut fixture.running.world;
        let rock_id = world.ids.entity();
        let rock = Asteroid::new(
            rock_id,
            AsteroidProperties {
                object: ObjectProperties {
                    position: Vector::new(92.0, 0.0),
                    radius: Some(21.3),
                    mass: Some(600.0),
                    health: Some(1.1),
                    decay: Some(6.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]],
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                contents,
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        let target = world.ids.entity();
        let item = Item::new(
            target,
            "gold",
            ObjectProperties {
                position: Vector::new(270.0, 80.0),
                ..ObjectProperties::default()
            },
            &catalog,
        )
        .unwrap();
        world.add_entity(EntityKind::Item(Box::new(item)), false);
        fixture
            .running
            .update(WorldStepOptions::default(), &mut Vec::new());

        let mut snapshot = ObstacleSnapshot::default();
        let ship = flight_context(&fixture.running, &mut snapshot, id, &Movement::default()).ship;
        let forecast = contact_forecast(&fixture.running, ship, id, target, false, &[]).unwrap();
        assert!(forecast.source_ids().any(|id| id == rock_id));
        let horizon = 1.2;
        let expected = forecast
            .held_motion(
                HeldControls {
                    initial: (0.35, 0.0),
                    after: None,
                },
                horizon,
            )
            .unwrap();
        fixture.inputs.entry(observer).or_default().input.thrust = 0.35;
        let timestep = catalog.simulation.simulation_step;
        for _ in 0..(horizon / timestep).round() as u32 {
            fixture.running.update(
                WorldStepOptions {
                    inputs: Some(&fixture.inputs),
                    ..WorldStepOptions::default()
                },
                &mut Vec::new(),
            );
        }
        let actual = fixture.ship(id);
        (
            expected,
            actual.craft.object.position,
            actual.total_repair_cost(),
        )
    };
    let (expiring, actual_position, repair_cost) = project(Vec::new());
    assert!(expiring.safe);
    assert!(expiring.ship.position.distance(actual_position) < 2.0);
    assert_eq!(repair_cost, 0.0);
    let (solid, _, _) = project(vec![2]);
    assert!(!solid.safe || solid.ship.position.x < expiring.ship.position.x - 15.0);
}

#[test]
fn returning_miner_cuts_a_reachable_wall_when_its_route_holds() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer_id = fixture.players[0].observer_id;
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = 1.8454;
    ship.craft.object.velocity = Vector::new(-0.9311, 2.5645);
    ship.craft.object.spin = -0.7297;

    // The stock Mustang was held in this pocket during the seed 25 return.
    let world = &mut fixture.running.world;
    let rock_id = world.ids.entity();
    let points = vec![
        [-110.58, -21.77],
        [-185.27, -57.75],
        [-130.23, -107.88],
        [-75.18, -158.01],
        [-1.49, -139.68],
        [72.21, -121.34],
        [108.61, -53.57],
        [145.01, 14.20],
        [106.08, 78.79],
        [67.14, 143.38],
        [-2.98, 160.36],
        [-73.11, 177.33],
        [-134.29, 134.19],
        [-54.49, 95.76],
        [15.63, 78.79],
        [54.57, 14.20],
        [18.17, -53.57],
        [-55.53, -71.91],
    ];
    let pieces = [
        [17, 0, 1],
        [17, 1, 2],
        [17, 2, 3],
        [17, 3, 4],
        [17, 4, 5],
        [17, 5, 6],
        [6, 7, 8],
        [6, 8, 9],
        [6, 9, 10],
        [10, 11, 12],
        [10, 12, 13],
        [10, 13, 14],
        [6, 10, 14],
        [6, 14, 15],
        [6, 15, 16],
        [6, 16, 17],
    ];
    let segments = pieces
        .into_iter()
        .map(|triangle| AsteroidSegment {
            contents: Vec::new(),
            health: 16.0,
            mass: 500.0,
            max_health: 16.0,
            outline: ShapeOutline {
                points: triangle.map(|index| points[index]).to_vec(),
                edges: None,
            },
        })
        .collect();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-4.28, -9.04),
                rotation: 1.4411,
                radius: Some(196.0),
                shape_outline: Some(ShapeOutline {
                    points,
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            segments: Some(segments),
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let chip_id = world.ids.entity();
    let chip = Asteroid::new(
        chip_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(4.0, -91.0),
                radius: Some(36.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-32.0, -25.0], [33.0, -20.0], [2.0, 30.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(chip)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.miners.push(miner::Controller::restore(
        ship_id,
        observer_id,
        miner::State {
            cargo_demanded: true,
            home: StationDescription {
                position: Vector::new(242.19, 3417.25),
                ..StationDescription::default()
            },
            home_id: 999,
            ..miner::State::default()
        },
    ));
    npcs.update(fixture.context());

    assert_eq!(npcs.miners[0].state.activity, miner::Activity::Returning);
    assert!(fixture.inputs[&observer_id].input.horn_drill);
    assert!(!fixture.inputs[&observer_id].input.search_light);
}

#[test]
fn pirates_launch_from_generated_stations_and_demand_cargo_privately() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let position = home.position + Vector::new(1000.0, 0.0);
    let victim = fixture.new_player(position);
    let id = fixture.running.world.ids.entity();
    let mut cargo = Item::new(id, "diamond", ObjectProperties::default(), &catalog).unwrap();
    cargo.object.mined = true;
    cargo.object.price = catalog.pirate_spec.cargo_value_threshold + 1.0;
    fixture
        .ship_mut(victim)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(cargo)));

    let mut npcs = SectorNpcs::new(fixture.running.world.tick, &catalog);
    npcs.dispatch(fixture.context());
    let pirate = npcs.pirates.ship_ids().next().unwrap();
    assert!(npcs.miners.is_empty(), "the home launch bay has a pirate");
    let observer = fixture.ship(pirate).craft.object.player_number.unwrap();
    assert_eq!(
        fixture
            .running
            .world
            .player(observer)
            .unwrap()
            .observer_range,
        SIGHT_RANGE
    );
    assert_eq!(fixture.ship(pirate).craft.object.position, home.position);
    assert_eq!(
        fixture.ship(pirate).craft.launching,
        catalog.simulation.flight.launch_duration
    );
    assert!(fixture.ship(pirate).craft.object.hostile);
    assert!(
        matches!(fixture.ship(pirate).craft.cargo_contents.as_slice(), [CargoObject::Item(ammo)] if ammo.rounds.is_some())
    );

    let craft = &mut fixture.ship_mut(pirate).craft;
    craft.object.position = position + Vector::new(100.0, 0.0);
    craft.launching = 0.0;
    npcs.update(fixture.context());
    assert_eq!(fixture.ship(pirate).npc_state, "Waiting");
    assert!(fixture.inputs.contains_key(&observer));
    let messages = npcs.drain_messages().collect::<Vec<_>>();
    assert!(
        messages
            .iter()
            .any(|message| message.recipient.is_none() && message.role == "hostile")
    );
    assert!(
        messages
            .iter()
            .any(|message| message.recipient.as_deref() == Some("local-user")
                && message.cargo_demand == Some(pirate))
    );
    fixture.ship_mut(pirate).craft.object.dead = true;
    fixture.running.world.destroy_entity(pirate);
    for ship in fixture.running.world.take_destroyed_ships() {
        npcs.remember_destroyed_ship(&ship);
    }
    npcs.update(fixture.context());
    assert!(fixture.running.world.player(observer).is_none());
    assert!(!fixture.inputs.contains_key(&observer));
    let messages = npcs.drain_messages().collect::<Vec<_>>();
    assert!(
        messages
            .iter()
            .any(|message| catalog.pirate_dialog.destroyed.contains(&message.text))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.recipient.as_deref() == Some("local-user")
                && message.cargo_demand == Some(0))
    );
    assert!(fixture.players[0].encounter_after > fixture.running.world.tick);
    fixture.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(fixture.context());
    assert_eq!(npcs.miners.len(), 1);
}

#[test]
fn collectors_consume_normal_held_launch_controls() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let target_position = home.position + Vector::new(700.0, 0.0);
    let id = fixture.running.world.ids.entity();
    let item = Item::new(
        id,
        "gold",
        ObjectProperties {
            position: target_position,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    let trip = vec![PickupItem::from(&item.object)];
    fixture
        .running
        .world
        .add_entity(EntityKind::Item(Box::new(item)), false);

    let mut npcs = SectorNpcs::new(fixture.running.world.tick, &catalog);
    npcs.collector_dispatch.restore(vec![StationDispatch {
        home: home.clone(),
        home_id,
        check_at: u64::MAX,
        queue: [trip].into(),
        ..StationDispatch::default()
    }]);
    npcs.dispatch(fixture.context());
    npcs.update(fixture.context());
    let collector = &npcs.collectors[0];
    let ship = collector.ship_id;
    let observer = collector.observer_id;
    let inputs = &fixture.inputs;
    assert_eq!(inputs[&observer].input.thrust, 1.0);
    assert!(inputs[&observer].input.cargo_hatch);
    assert_eq!(fixture.ship(ship).npc_state, "Collecting");
    assert!(
        npcs.drain_messages()
            .any(|message| message.role == "friendly")
    );
    fixture.running.update(
        WorldStepOptions {
            inputs: Some(inputs),
            ..WorldStepOptions::default()
        },
        &mut Vec::new(),
    );
    assert!(fixture.ship(ship).craft.module_active("cargoHatch"));
    assert_ne!(fixture.ship(ship).craft.object.position, home.position);
}

#[test]
fn station_miner_restores_its_home_trip_and_stock_loadout() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let player = fixture.new_player(home.position);
    fixture.ship_mut(player).craft.docked_to = Some(home_id);
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    fixture.players[0].in_sector = false;
    npcs.dispatch(fixture.context());
    assert!(npcs.miners.is_empty());
    fixture.players[0].in_sector = true;
    fixture.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(fixture.context());
    let miner = &npcs.miners[0];
    let id = miner.ship_id;
    assert_eq!(miner.state.home_id, home_id);
    let ship = fixture.ship(id);
    assert_eq!(ship.craft.object.name, "miner");
    assert!(!ship.craft.object.hostile);
    assert!(ship.craft.cargo_contents.is_empty());
    assert_eq!(ship.craft.object.position, home.position);
    assert!(ship.craft.launching > 0.0);
    let loadout = |ship: &Ship| {
        intact_modules(ship)
            .map(|module| module.definition_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(loadout(ship), loadout(fixture.ship(player)));

    let drill_mount = ship
        .craft
        .mounts
        .iter()
        .position(|mount| {
            mount
                .module
                .as_ref()
                .is_some_and(|module| module.spec.behavior == "hornDrill")
        })
        .unwrap();
    fixture.ship_mut(id).fit(drill_mount, None);
    npcs.update(fixture.context());
    assert_eq!(fixture.ship(id).npc_state, "Returning");
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(home.position);
    restored
        .regions
        .sync(&mut restored.running.world, &[home.position]);
    restored.next_observer_id = 120;
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.restore(restored.context(), &saved).unwrap();
    restored.running.world.tick = saved.miner_dispatch_at;
    npcs.dispatch(restored.context());
    assert_eq!(npcs.miners.len(), 1);
    assert_eq!(npcs.miners[0].state.home_id, home_id);
    let ship = restored.ship(id);
    assert_eq!(ship.craft.object.player_number, Some(120));
    assert!(!ship.craft.object.hostile);
    assert_eq!(ship.npc_state, "Returning");

    let ship = restored.ship_mut(id);
    ship.craft.launching = 0.0;
    ship.fuel = 0.0;
    npcs.update(restored.context());
    assert_eq!(restored.ship(id).npc_state, "Stranded");
    restored.players[0].connected = false;
    restored.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(restored.context());
    assert!(npcs.miners.is_empty());
    assert!(restored.running.world.player(120).is_none());
    assert!(restored.running.world.entity(id).is_none());
    assert!(!restored.inputs.contains_key(&120));
}

#[test]
fn miner_sells_once_and_relaunches_the_same_ship_with_its_own_credits() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let traffic = fixture.new_player(home.position);
    fixture.ship_mut(traffic).craft.docked_to = Some(home_id);
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.dispatch(fixture.context());
    let ship_id = npcs.miners[0].ship_id;
    let observer = npcs.miners[0].observer_id;
    let item_id = fixture.running.world.ids.entity();
    let mut ore = Item::new(item_id, "diamond", ObjectProperties::default(), &catalog).unwrap();
    ore.object.mined = true;
    let value = ore.object.price;
    let ship = fixture.ship_mut(ship_id);
    let fuel = ship.fuel_capacity * 0.75;
    ship.fuel = fuel;
    let first_refuel = ship.refuel_cost();
    ship.craft.hulls[0].health -= 3.0;
    ship.craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(ore)));
    ship.craft.launching = 0.0;
    ship.craft.docked_to = Some(home_id);
    npcs.update(fixture.context());
    npcs.update(fixture.context());
    assert_eq!(npcs.miners[0].state.credits, value - 3.0 - first_refuel);
    assert_eq!(npcs.miners[0].state.services, 1);
    assert_eq!(npcs.miners[0].state.repair_cost, 3.0);
    assert_eq!(npcs.miners[0].state.repair_count, 1);
    assert_eq!(fixture.ship(ship_id).npc_state, "Docked");
    assert!(fixture.ship(ship_id).craft.cargo_contents.is_empty());
    let station = fixture
        .running
        .world
        .entity(home_id)
        .and_then(as_station)
        .unwrap();
    assert!(
        station
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == item_id)
    );
    let delay =
        (catalog.miner_spec.launch_interval / catalog.simulation.simulation_step).ceil() as u64;
    fixture.running.world.tick += delay - 1;
    npcs.update(fixture.context());
    assert!(!fixture.inputs[&observer].input.launch);
    let traffic_observer = fixture.ship(traffic).craft.object.player_number.unwrap();
    fixture
        .inputs
        .entry(traffic_observer)
        .or_default()
        .input
        .launch = true;
    fixture.running.world.tick += 1;
    npcs.dispatch(fixture.context());
    npcs.update(fixture.context());
    assert!(!fixture.inputs[&observer].input.launch);

    fixture.inputs.remove(&traffic_observer);
    fixture.ship_mut(traffic).craft.docked_to = None;
    fixture.running.world.tick += delay + 1;
    npcs.update(fixture.context());
    assert!(!fixture.inputs[&observer].input.launch);

    fixture.ship_mut(traffic).craft.object.position += Vector::new(700.0, 0.0);
    fixture.running.world.tick += delay + 1;
    npcs.update(fixture.context());
    assert_eq!(npcs.miners.len(), 1);
    assert_eq!(npcs.miners[0].state.credits, value - 3.0 - first_refuel);
    assert_eq!(
        fixture.ship(ship_id).fuel,
        fixture.ship(ship_id).fuel_capacity
    );
    assert_eq!(fixture.ship(ship_id).repair_cost(None), 0.0);
    assert!(fixture.inputs[&observer].input.launch);
    fixture.running.update(
        WorldStepOptions {
            inputs: Some(&fixture.inputs),
            ..WorldStepOptions::default()
        },
        &mut Vec::new(),
    );
    assert!(fixture.ship(ship_id).craft.docked_to.is_none());
    assert!(fixture.ship(ship_id).craft.launching > 0.0);
    assert_eq!(
        fixture.running.world.player(observer).unwrap().ship_id,
        ship_id
    );

    let ship = fixture.ship_mut(ship_id);
    ship.craft.docked_to = Some(home_id);
    ship.craft.launching = 0.0;
    ship.fuel = 1.0;
    let refuel_cost = ship.refuel_cost();
    npcs.update(fixture.context());
    fixture.running.world.tick += delay + 1;
    npcs.update(fixture.context());
    assert!(fixture.inputs[&observer].input.launch);
    assert_eq!(
        fixture.ship(ship_id).fuel,
        fixture.ship(ship_id).fuel_capacity
    );
    assert_eq!(
        npcs.miners[0].state.credits,
        value - 3.0 - first_refuel - refuel_cost
    );
    assert_eq!(npcs.miners[0].state.repair_count, 1);
}

#[test]
fn a_serviced_miner_retries_its_departure_when_the_pirate_leaves() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let ship_id = fixture.new_player(home.position);
    fixture.ship_mut(ship_id).craft.docked_to = Some(home_id);
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let victim = fixture.new_player(home.position + Vector::new(1_350.0, 0.0));
    let diamond_price = catalog.item_specs["diamond"].price.unwrap();
    let pieces = (catalog.pirate_spec.cargo_value_threshold / diamond_price).floor() as usize + 1;
    for _ in 0..pieces {
        let id = fixture.running.world.ids.entity();
        let mut diamond = Item::new(id, "diamond", ObjectProperties::default(), &catalog).unwrap();
        diamond.object.mined = true;
        fixture
            .ship_mut(victim)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(diamond)));
    }
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let mut controller = miner::Controller::restore(
        ship_id,
        observer,
        miner::State {
            home,
            home_id,
            activity: miner::Activity::Docked,
            launch_after: 5.0,
            ..miner::State::default()
        },
    );
    let mut npcs = SectorNpcs::new(0, &catalog);
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    npcs.pirates
        .dispatch(&catalog, &mut Host::new(fixture.context(), &mut npcs.host));
    let pirate = npcs
        .pirates
        .ship_ids()
        .next()
        .expect("a real pirate was dispatched");
    let craft = &mut fixture.ship_mut(pirate).craft;
    craft.object.position = controller.state.home.position + Vector::new(0.0, 350.0);
    craft.launching = 0.0;
    for seconds in [4.8, 5.0, 5.4] {
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        host.pirates = Some(&npcs.pirates);
        controller.update(seconds, &catalog, &mut host);
        assert!(!fixture.inputs[&observer].input.launch);
    }
    fixture.running.world.remove_entity(pirate);
    for seconds in [5.5, 5.6, 5.7, 5.8] {
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        host.pirates = Some(&npcs.pirates);
        controller.update(seconds, &catalog, &mut host);
        if fixture.inputs[&observer].input.launch {
            assert_eq!(controller.state.services, 0);
            return;
        }
    }
    panic!("the cleared bay did not retry the serviced miner's launch");
}

#[test]
fn miner_detours_for_loose_ore_before_a_batch_that_would_fill_the_hold() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    fixture.new_player(home.position + Vector::new(0.0, 850.0));
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.dispatch(fixture.context());
    let miner = &npcs.miners[0];
    let ship_id = miner.ship_id;
    let observer = miner.observer_id;
    let capacity = fixture.ship(ship_id).cargo_space;
    let ship = fixture.ship_mut(ship_id);
    ship.craft.launching = 0.0;
    ship.craft.docked_to = Some(home_id);
    npcs.update(fixture.context());

    let start = home.position + Vector::new(4200.0, 0.0);
    let prospect = start + Vector::new(850.0, 0.0);
    let world = &mut fixture.running.world;
    let ore = Item::new(0, "gold", ObjectProperties::default(), &catalog).unwrap();
    let add_deposit = |world: &mut World, position, pieces| {
        let id = world.ids.entity();
        let rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(45.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0]],
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                contents: vec![ore.object.resource.unwrap(); pieces],
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    };
    let source = add_deposit(world, prospect, capacity);
    npcs.miners[0].state.seen.insert(source, vec![Vector::ZERO]);

    let old_source = world.ids.entity();
    let released = [Vector::new(85.0, 65.0), Vector::new(145.0, 90.0)].map(|offset| {
        let item_id = world.ids.entity();
        let mut item = Item::new(
            item_id,
            "gold",
            ObjectProperties {
                position: start + offset,
                ..ObjectProperties::default()
            },
            &catalog,
        )
        .unwrap();
        item.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(item)), false);
        SimulationEvent::ItemMined {
            asteroid_id: old_source,
            source_id: old_source,
            item_id,
            by: observer,
        }
    });
    npcs.after_tick(fixture.context(), &released);
    let delay =
        (catalog.miner_spec.launch_interval / catalog.simulation.simulation_step).ceil() as u64;
    fixture.running.world.tick += delay;
    npcs.update(fixture.context());
    assert!(fixture.inputs[&observer].input.launch);
    assert_eq!(npcs.miners[0].state.asteroid_source, Some(source));
    assert_eq!(npcs.miners[0].state.prospect, Some(prospect));

    // Start outside the station lane, with both pieces off the direct route.
    let ship = fixture.ship_mut(ship_id);
    ship.craft.docked_to = None;
    ship.craft.launching = 0.0;
    ship.craft.object.position = start;
    ship.craft.object.rotation = 0.0;
    ship.craft.object.velocity = Vector::new(50.0, 0.0);
    let step = |npcs: &mut SectorNpcs, fixture: &mut Fixture| {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        npcs.after_tick(fixture.context(), &events);
    };
    for _ in 0..delay * 3 {
        npcs.update(fixture.context());
        let input = fixture.inputs[&observer].input;
        assert!(
            !input.horn_drill,
            "miner started drilling before the outbound detour ended at {:?}, with target {:?}",
            fixture.ship(ship_id).craft.object.position - start,
            npcs.miners[0].state.target_id,
        );
        assert!(!input.search_light);
        step(&mut npcs, &mut fixture);
        if fixture.ship(ship_id).craft.cargo_contents.len() == released.len() {
            break;
        }
    }
    assert_eq!(
        fixture.ship(ship_id).craft.cargo_contents.len(),
        released.len()
    );
    assert_eq!(npcs.miners[0].state.prospect, Some(prospect));

    for _ in 0..delay * 2 {
        npcs.update(fixture.context());
        if npcs.miners[0].state.target_id == Some(source) {
            break;
        }
        step(&mut npcs, &mut fixture);
    }
    assert_eq!(npcs.miners[0].state.target_id, Some(source));
}

#[test]
fn miner_remembers_where_drifting_ore_was_last_visible() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(id).craft.object.player_number.unwrap();
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let source = world.ids.entity();
    let mut ore = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(150.0, 40.0),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    ore.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(ore)), false);
    let barrier = Asteroid::new(
        world.ids.entity(),
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(293.0, 40.0),
                radius: Some(80.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-9.0, -60.0], [9.0, -60.0], [9.0, 60.0], [-9.0, 60.0]],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(barrier)), false);

    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    controller.observe_mining_events(
        0.0,
        &Host::new(fixture.context(), &mut npcs.host),
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id,
            by: observer,
        }],
    );
    let move_ore = |fixture: &mut Fixture, x| {
        let entity = fixture.running.world.entity_mut(item_id).unwrap();
        let EntityKind::Item(item) = &mut entity.model else {
            panic!("entity was not an item");
        };
        item.object.position.x = x;
    };
    move_ore(&mut fixture, 260.0);
    controller.update(
        1.0,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    let last_seen = |controller: &miner::Controller| {
        serde_json::to_value(&controller.state.released[&item_id]).unwrap()["last_seen"]["x"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(last_seen(&controller), 260.0);

    move_ore(&mut fixture, 315.0);
    controller.state.target_id = None;
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    assert!(!miner::MinerEnvironment::clear_view(
        &host,
        Vector::ZERO,
        Vector::new(315.0, 40.0),
        item_id,
    ));
    controller.update(1.5, &catalog, &mut host);
    assert_eq!(last_seen(&controller), 260.0);
    assert_eq!(controller.state.target_id, Some(item_id));

    move_ore(&mut fixture, 460.0);
    controller.update(
        2.0,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_eq!(last_seen(&controller), 260.0);
}

#[test]
fn miner_moves_to_reacquire_loose_ore_hidden_by_a_fragment() {
    check_miner_reacquires_ore(1.0, 4.0, 1);
}

#[test]
fn miner_revisits_nearby_loose_ore_with_space_for_more() {
    check_miner_reacquires_ore(1.0, 4.0, 2);
}

#[test]
fn miner_flies_to_distant_ore_before_opening_its_hatches() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    // The fifth trip stalled in open space at this heading and range.
    fixture.ship_mut(ship_id).craft.object.rotation = -1.82272;
    for _ in 0..6 {
        let id = fixture.running.world.ids.entity();
        let mut gold = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        gold.object.mined = true;
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(gold)));
    }
    let id = fixture.running.world.ids.entity();
    let mut ore = Item::new(
        id,
        "gold",
        ObjectProperties {
            position: Vector::new(-110.76410, -353.42676),
            rotation: -1.06098,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    ore.object.mined = true;
    fixture
        .running
        .world
        .add_entity(EntityKind::Item(Box::new(ore)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.home.position = Vector::new(1887.0, 3636.0);
    controller.state.activity = miner::Activity::Collecting;
    controller.state.target_id = Some(id);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    for _ in 0..300 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut Host::new(fixture.context(), &mut npcs.host),
        );
        if now < 0.5 {
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
        }
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, by, .. }
                if *item_id == id && *by == observer)
        }) {
            assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("miner did not catch the distant ore");
}

#[test]
fn miner_mines_only_a_holdful_and_remembers_the_rest() {
    check_miner_leaves_ore_for_another_trip(2, 1, false);
}

#[test]
fn miner_can_work_an_indivisible_seam_with_one_slot_left() {
    check_miner_leaves_ore_for_another_trip(1, 2, false);
}

#[test]
fn miner_keeps_cutting_when_loose_ore_has_drifted_from_the_asteroid() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    for _ in 1..fixture.ship(ship).cargo_space {
        let id = fixture.running.world.ids.entity();
        let cargo = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(cargo)));
    }
    let world = &mut fixture.running.world;
    let rock = world.ids.entity();
    let seam = Asteroid::new(
        rock,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(105.0, 0.0),
                radius: Some(23.0),
                health: Some(15.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-18.0, -15.0], [18.0, -15.0], [18.0, 15.0], [-18.0, 15.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            contents: vec![2],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(seam)), false);
    let gold = world.ids.entity();
    let mut item = Item::new(
        gold,
        "gold",
        ObjectProperties {
            position: Vector::new(0.0, 340.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(
        ship,
        observer,
        miner::State {
            asteroid_source: Some(rock),
            ..Default::default()
        },
    );
    controller.observe_mining_events(
        0.0,
        &Host::new(fixture.context(), &mut npcs.host),
        &[SimulationEvent::ItemMined {
            asteroid_id: rock,
            source_id: rock,
            item_id: gold,
            by: observer,
        }],
    );
    let step = catalog.simulation.simulation_step;
    let mut events = Vec::new();
    for _ in 0..300 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut Host::new(fixture.context(), &mut npcs.host),
        );
        assert!(!fixture.inputs[&observer].input.cargo_hatch);
        assert_eq!(controller.state.asteroid_source, Some(rock));
        events.clear();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemMined { asteroid_id, by, .. }
                if *by == observer && *asteroid_id == rock)
        }) {
            assert!(controller.state.released.contains_key(&gold));
            assert_eq!(fixture.ship(ship).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("the miner did not release the local ore");
}

#[test]
fn miner_clears_detached_triangles_while_mining_its_batch() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let mut triangle = |position, decay, source_id| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    decay: Some(decay),
                    radius: Some(38.0),
                    health: Some(15.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-30.0, -22.0], [36.0, 0.0], [-10.0, 28.0]],
                        edges: None,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source_id;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    };
    let first = triangle(Vector::new(115.0, 0.0), 0.0, source);
    let second = triangle(Vector::new(128.0, 118.0), 0.0, source);
    let dust = triangle(Vector::new(-95.0, 62.0), 60.0, source);
    let foreign = triangle(Vector::new(-110.0, 180.0), 0.0, source - 1);
    let remaining_seam = world.ids.entity();
    let seam_position = Vector::new(235.0, -140.0);
    let mut seam = Asteroid::new(
        remaining_seam,
        AsteroidProperties {
            object: ObjectProperties {
                position: seam_position,
                radius: Some(23.0),
                health: Some(15.0),
                shape_outline: Some(ShapeOutline {
                    points: vec![[-18.0, -15.0], [18.0, -15.0], [18.0, 15.0], [-18.0, 15.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            contents: vec![2],
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    seam.source_id = source;
    seam.source_offset = seam_position;
    world.add_entity(EntityKind::Asteroid(Box::new(seam)), false);
    let gold = world.ids.entity();
    let mut item = Item::new(
        gold,
        "gold",
        ObjectProperties {
            position: Vector::new(24.0, 105.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(
        ship,
        observer,
        miner::State {
            asteroid_source: Some(source),
            ..Default::default()
        },
    );
    controller.observe_mining_events(
        0.0,
        &Host::new(fixture.context(), &mut npcs.host),
        &[SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id: gold,
            by: observer,
        }],
    );
    let step = catalog.simulation.simulation_step;
    let mut events = Vec::new();
    let mut mined_remaining_seam = false;
    for _ in 0..1_350 {
        let now = fixture.running.world.tick as f64 * step;
        controller.update(
            now,
            &catalog,
            &mut Host::new(fixture.context(), &mut npcs.host),
        );
        if fixture.inputs[&observer].input.cargo_hatch {
            for fragment in [first, second] {
                assert!(fixture.running.world.entity(fragment).is_none());
            }
        }
        assert!(!fixture.inputs[&observer].input.search_light);
        events.clear();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        controller.observe_mining_events(
            now + step,
            &Host::new(fixture.context(), &mut npcs.host),
            &events,
        );
        assert!(!events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *by == observer && [dust, foreign].contains(target_id))
        }));
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemMined { asteroid_id, by, .. }
                if *by == observer && *asteroid_id == remaining_seam)
        }) {
            assert!(fixture.running.world.entity(first).is_none());
            mined_remaining_seam = true;
        }
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id, by, .. }
                if *item_id == gold && *by == observer)
        }) {
            assert!(mined_remaining_seam);
            assert_eq!(fixture.ship(ship).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("the miner did not collect the gold after clearing the split triangles");
}

#[test]
fn miner_remembers_unmined_ore_when_a_pirate_interrupts_a_cut() {
    check_miner_leaves_ore_for_another_trip(2, 1, true);
}

fn check_miner_leaves_ore_for_another_trip(slots: usize, first_seam_size: usize, interrupt: bool) {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let capacity = fixture.ship(ship_id).cargo_space;
    for _ in 0..capacity - slots {
        let id = fixture.running.world.ids.entity();
        let gold = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(gold)));
    }
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let rocks = [
        (Vector::new(105.0, 0.0), first_seam_size),
        (Vector::new(115.0, 130.0), 1),
        (Vector::new(235.0, 65.0), 1),
    ]
    .map(|(position, pieces)| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(23.0),
                    health: Some(15.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-18.0, -15.0], [18.0, -15.0], [18.0, 15.0], [-18.0, 15.0]],
                        edges: None,
                    }),
                    ..Default::default()
                },
                contents: vec![2; pieces],
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source;
        rock.source_offset = position;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    });
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut released = 0;
    let step = catalog.simulation.simulation_step;
    for _ in 0..1_350 {
        let now = fixture.running.world.tick as f64 * step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.update(now, &catalog, &mut host);
        if released < slots {
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
        }
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        released += events.iter().filter(|event| {
            matches!(event, SimulationEvent::ItemMined { by, source_id, .. } if *by == observer && *source_id == source)
        }).count();
        let now = fixture.running.world.tick as f64 * step;
        controller.observe_mining_events(
            now,
            &Host::new(fixture.context(), &mut npcs.host),
            &events,
        );
        if interrupt && released == 1 {
            controller.receive_cargo_demand(-1, now);
            controller.update(
                now,
                &catalog,
                &mut Host::new(fixture.context(), &mut npcs.host),
            );
            assert_eq!(controller.state.activity, miner::Activity::Returning);
            let survey =
                serde_json::to_value(controller.state.surveyed_asteroids[&source]).unwrap();
            assert_eq!(survey["pieces"], 2);
            assert!(!fixture.inputs[&observer].input.horn_drill);
            return;
        }
        if fixture.ship(ship_id).craft.cargo_contents.len() == capacity {
            assert_eq!(released, slots.max(first_seam_size));
            let uncut = rocks.len() - 1 - slots.saturating_sub(first_seam_size);
            assert_eq!(
                rocks
                    .iter()
                    .filter(|&&id| fixture.running.world.entity(id).is_some())
                    .count(),
                uncut
            );
            let survey =
                serde_json::to_value(controller.state.surveyed_asteroids[&source]).unwrap();
            assert_eq!(survey["pieces"], uncut);
            assert_eq!(controller.state.released.len(), released - slots);
            assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
            return;
        }
    }
    panic!("the miner released {released} pieces without filling the remaining {slots} slots");
}

#[test]
#[cfg(feature = "benchmark-fixtures")]
fn miner_looks_for_hidden_ore_along_the_rotated_rock_face() {
    use crate::npc::miner::MinerEnvironment;
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let mut ore = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(119.0, 16.0),
            ..Default::default()
        },
        &catalog,
    )
    .unwrap();
    ore.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(ore)), false);
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(200.0, 0.0),
                radius: Some(95.0),
                spin: 0.04,
                shape_outline: Some(ShapeOutline {
                    points: vec![[-50.0, -80.0], [50.0, -80.0], [50.0, 80.0], [-50.0, 80.0]],
                    edges: None,
                }),
                ..Default::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);

    let mut controller = miner::Controller::restore(ship, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    controller.observe_mining_events(
        0.0,
        &Host::new(fixture.context(), &mut npcs.host),
        &[SimulationEvent::ItemMined {
            asteroid_id: rock_id,
            source_id: rock_id,
            item_id,
            by: observer,
        }],
    );
    let place_ore = |fixture: &mut Fixture, position| {
        fixture
            .running
            .world
            .entity_mut(item_id)
            .unwrap()
            .model
            .object_mut()
            .position = position;
    };
    place_ore(&mut fixture, Vector::new(143.0, 16.0));
    controller.update(
        1.0,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_eq!(controller.state.target_id, Some(item_id));

    let hidden = Vector::new(257.0, -16.0);
    place_ore(&mut fixture, hidden);
    fixture
        .running
        .world
        .entity_mut(rock_id)
        .unwrap()
        .model
        .object_mut()
        .rotation = std::f64::consts::PI;
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    assert!(!host.clear_view(Vector::ZERO, hidden, item_id));
    controller.state.target_id = None;
    controller.update(80.0, &catalog, &mut host);
    let work = controller.recorded_work_plan();
    let point: Vector = serde_json::from_value(work["oreViewpoint"].clone()).unwrap();
    assert!(point.distance(hidden) < 95.0, "viewpoint was {point:?}");
    let known = serde_json::to_value(&controller.state.released[&item_id]).unwrap();
    assert_eq!(known["last_seen"]["x"], 143.0);
}

#[test]
fn miner_revisits_released_ore_beyond_the_local_search() {
    check_miner_reacquires_ore(5.2, 16.0, 1);
}

fn check_miner_reacquires_ore(distance_scale: f64, time_to_reacquire: f64, free_slots: usize) {
    use crate::objects::craft::CargoObject;
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let slots = fixture.ship(ship_id).cargo_space;
    for _ in free_slots..slots {
        let id = fixture.running.world.ids.entity();
        let item = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(item)));
    }
    fixture.ship_mut(ship_id).craft.object.rotation = 2.3;
    let world = &mut fixture.running.world;
    let item_id = world.ids.entity();
    let item_position = Vector::new(-159.0, 128.0) * distance_scale;
    let mut item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: item_position,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    // This is the intervening fragment from the first stationary frame in
    // the third trip. The drifted item is out of sight from the ship.
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: if distance_scale > 1.0 {
                    item_position * 0.63
                } else {
                    Vector::new(-98.0, 59.0)
                },
                rotation: -2.355,
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [21.2, -88.6],
                        [51.5, -30.4],
                        [22.5, 29.4],
                        [-6.5, 89.3],
                        [-54.2, 29.4],
                        [-25.2, -30.4],
                    ],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let competing_ore = (free_slots > 1).then(|| {
        let id = world.ids.entity();
        let rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position: Vector::new(125.0, -45.0),
                    radius: Some(23.0),
                    health: Some(15.0),
                    shape_outline: Some(ShapeOutline {
                        points: vec![[-18.0, -13.0], [18.0, 0.0], [-18.0, 13.0]],
                        edges: None,
                    }),
                    ..Default::default()
                },
                contents: vec![catalog.item_specs["gold"].resource],
                ..Default::default()
            },
            &catalog,
            &mut world.outlines,
        );
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    });
    let mut saved = miner::State::default();
    saved.released.insert(
        item_id,
        serde_json::from_value(serde_json::json!({
            "x": item_position.x - 112.0,
            "y": item_position.y,
            "last_seen": item_position,
            "source": rock_id,
        }))
        .unwrap(),
    );
    let mut controller = miner::Controller::restore(ship_id, observer, saved);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    assert!(!miner::MinerEnvironment::clear_view(
        &host,
        Vector::ZERO,
        item_position,
        item_id,
    ));
    controller.update(0.0, &catalog, &mut host);
    assert!(!fixture.inputs[&observer].input.cargo_hatch);
    if competing_ore.is_some() {
        assert_eq!(controller.state.activity, miner::Activity::Collecting);
    }

    let mut reacquired = None;
    for _ in 0..600 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
        assert!(!fixture.inputs[&observer].input.search_light);
        if controller.state.target_id == Some(item_id) {
            reacquired.get_or_insert(now);
        }
        if fixture.ship(ship_id).craft.cargo_contents.len() > slots - free_slots {
            break;
        }
    }
    assert!(reacquired.is_some_and(|seconds| seconds < time_to_reacquire));
    assert!(
        fixture
            .ship(ship_id)
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == item_id)
    );
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
    if let Some(id) = competing_ore {
        assert!(fixture.running.world.entity(id).is_some());
    }
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_opens_a_shared_pickup_pocket_before_retrying_the_hatch() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let craft = fixture.ship_mut(id);
    // Two pieces from the same cut stayed in the pocket at 4:19 on seed 25.
    craft.craft.object.rotation = -2.17817;
    craft.craft.object.spin = -0.31381;
    craft.craft.object.velocity = Vector::new(6.18032, -6.99113);
    craft.craft.set_module_active("cargoHatch", true);
    craft.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    let wall = world.ids.entity();
    let outline = [
        [-70.68340069, -60.24463013],
        [-67.22287470, -123.51777326],
        [-3.25911992, -92.71445243],
        [-6.71964591, -29.44130930],
        [42.78613232, 16.59495753],
        [105.92163590, -5.21080572],
        [88.00313336, 73.29528342],
        [24.86762977, 95.10104666],
        [-24.63814845, 49.06477984],
        [-74.14392668, 3.02851301],
    ];
    let segments = [
        [9, 0, 1],
        [9, 1, 2],
        [9, 2, 3],
        [9, 3, 4],
        [4, 5, 6],
        [9, 4, 6],
        [9, 6, 7],
        [7, 8, 9],
    ]
    .map(|indices| AsteroidSegment {
        contents: Vec::new(),
        health: 18.0,
        max_health: 18.0,
        mass: 680.0,
        outline: ShapeOutline {
            points: indices.map(|index| outline[index]).to_vec(),
            edges: None,
        },
    });
    let rock = Asteroid::new(
        wall,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-110.95628, 4.18627),
                rotation: 1.15623,
                radius: Some(141.0),
                health: Some(144.0),
                shape_outline: Some(ShapeOutline {
                    points: outline.to_vec(),
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            segments: Some(segments.to_vec()),
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let items = [
        Vector::new(-63.67247, -6.72755),
        Vector::new(-59.91810, 12.10145),
    ]
    .map(|position| {
        let id = world.ids.entity();
        let mut item = Item::new(
            id,
            "gold",
            ObjectProperties {
                position,
                ..ObjectProperties::default()
            },
            &catalog,
        )
        .unwrap();
        item.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(item)), false);
        id
    });
    fixture
        .inputs
        .entry(observer)
        .or_default()
        .input
        .cargo_hatch = true;
    fixture.running.update(
        WorldStepOptions {
            inputs: Some(&fixture.inputs),
            ..WorldStepOptions::default()
        },
        &mut Vec::new(),
    );
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut pilot = miner::Controller::restore(id, observer, miner::State::default());
    pilot.state.activity = miner::Activity::Collecting;
    pilot.state.target_id = Some(items[0]);
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    pilot.observe_mining_events(
        0.0,
        &host,
        &items.map(|item_id| SimulationEvent::ItemMined {
            asteroid_id: wall,
            source_id: wall,
            item_id,
            by: observer,
        }),
    );
    pilot.update(0.0, &catalog, &mut host);
    assert_eq!(
        pilot.pickup_plan,
        Some("Opening the pocket shared by loose ore")
    );
    assert!(
        !fixture.inputs[&observer].input.cargo_hatch
            && !fixture.inputs[&observer].input.search_light
    );
    let mut cut = false;
    for _ in 0..120 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
                if *target_id == wall && *by == observer)
        }) {
            cut = true;
            assert!(!fixture.inputs[&observer].input.cargo_hatch);
            break;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        pilot.observe_mining_events(now, &host, &events);
        pilot.update(now, &catalog, &mut host);
    }
    assert!(cut);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_uses_the_near_face_to_clear_a_shared_pickup_wall() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let world = &mut fixture.running.world;
    let wall = world.ids.entity();
    // Two released pieces beside the uncut wall at 15:02 on seed 25.
    let outline = [
        [-31.89631, 51.14143],
        [-79.59783, -8.67438],
        [-16.61289, -15.81960],
        [12.36301, -75.63541],
        [60.06453, -15.81960],
        [31.08863, 43.99622],
    ];
    let segments = [[0, 1, 2], [2, 3, 4], [2, 4, 5], [2, 5, 0]].map(|indices| AsteroidSegment {
        contents: Vec::new(),
        health: 20.0,
        max_health: 20.0,
        mass: 550.0,
        outline: ShapeOutline {
            points: indices.map(|index| outline[index]).to_vec(),
            edges: None,
        },
    });
    let rock = Asteroid::new(
        wall,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(82.53555, -11.96153),
                rotation: -1.14585,
                radius: Some(81.0),
                health: Some(80.0),
                shape_outline: Some(ShapeOutline {
                    points: outline.to_vec(),
                    edges: None,
                }),
                ..Default::default()
            },
            segments: Some(segments.to_vec()),
            ..Default::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let items = [
        (
            Vector::new(15.78736, -40.05538),
            Vector::new(-3.45276, -2.29148),
        ),
        (
            Vector::new(21.05934, -45.77843),
            Vector::new(-3.60237, -3.82757),
        ),
    ]
    .map(|(position, velocity)| {
        let item_id = world.ids.entity();
        let mut ore = Item::new(
            item_id,
            "gold",
            ObjectProperties {
                position,
                velocity,
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        ore.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(ore)), false);
        item_id
    });
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let craft = fixture.ship_mut(id);
    craft.craft.object.rotation = -0.97583;
    craft.craft.object.velocity = Vector::new(-3.47459, -1.84661);
    craft.craft.set_module_active("cargoHatch", true);
    craft.craft.update_modules(1.0, 1.0, Some(0));
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    controller.state.activity = miner::Activity::Collecting;
    controller.state.target_id = Some(items[0]);
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.observe_mining_events(
        0.0,
        &host,
        &items.map(|item_id| SimulationEvent::ItemMined {
            asteroid_id: wall,
            source_id: wall,
            item_id,
            by: observer,
        }),
    );
    controller.update(0.0, &catalog, &mut host);
    let input = fixture.inputs[&observer].input;
    assert!(
        input.horn_drill && !input.cargo_hatch && !input.search_light,
        "{:?}",
        controller.pickup_plan
    );
    assert!(input.turn.abs() < 0.08, "the horn already faces the wall");
    for _ in 0..80 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..Default::default()
            },
            &mut events,
        );
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, .. }
            if *target_id == wall && *by == observer)
        }) {
            assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
            return;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
    }
    panic!("the horn did not cut the concave wall from the checked pose");
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_clears_the_solid_triangle_the_horn_already_reaches() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let id = fixture.new_player(Vector::ZERO);
    let observer = fixture.players[0].observer_id;
    let ship = fixture.ship_mut(id);
    // The stock ship at 9:17.63 in the seed 25 screenshot sequence.
    ship.craft.object.rotation = 1.64426;
    ship.craft.object.spin = -0.34162;
    ship.craft.object.velocity = Vector::new(-13.12689, -2.98578);

    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let mut add_rock = |position, rotation, radius, health, points| {
        let rock = world.ids.entity();
        let mut asteroid = Asteroid::new(
            rock,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    rotation,
                    radius: Some(radius),
                    health: Some(health),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        asteroid.source_id = source;
        world.add_entity(EntityKind::Asteroid(Box::new(asteroid)), false);
        rock
    };
    let triangle = add_rock(
        Vector::new(-33.40486, 66.41471),
        1.89017,
        60.0,
        56.70725,
        vec![
            [-14.41138109, -57.94193139],
            [50.04843369, 22.88811971],
            [-35.63705259, 35.05381169],
        ],
    );
    let item_positions = [
        Vector::new(82.18448, 3.91018),
        Vector::new(25.47313, -102.45375),
    ];
    let ore = item_positions.map(|position| {
        let item = world.ids.entity();
        let mut gold = Item::new(
            item,
            "gold",
            ObjectProperties {
                position,
                ..ObjectProperties::default()
            },
            &catalog,
        )
        .unwrap();
        gold.object.mined = true;
        world.add_entity(EntityKind::Item(Box::new(gold)), false);
        item
    });
    let caught = Item::new(
        world.ids.entity(),
        "gold",
        ObjectProperties::default(),
        &catalog,
    )
    .unwrap();
    // A catch near the rock normally schedules a coast. This cut has
    // already checked the stock hull at the current pose.
    fixture
        .ship_mut(id)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(caught)));
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(id, observer, miner::State::default());
    controller.state.activity = miner::Activity::Collecting;
    controller.state.target_id = Some(ore[0]);
    let mut host = Host::new(fixture.context(), &mut npcs.host);
    controller.observe_mining_events(
        0.0,
        &host,
        &ore.map(|item_id| SimulationEvent::ItemMined {
            asteroid_id: source,
            source_id: source,
            item_id,
            by: observer,
        }),
    );
    controller.update(0.0, &catalog, &mut host);
    assert_eq!(
        controller.pickup_plan,
        Some("Clearing an intact triangle beside the horn")
    );
    assert_eq!(controller.decision.map(|(_, rock)| rock), Some(triangle));
    let input = fixture.inputs[&observer].input;
    assert!(input.horn_drill && !input.cargo_hatch && !input.search_light);
    assert!(input.thrust > 0.0 || input.turn != 0.0);
    let mut damage = 0.0;
    let mut broken = false;
    let mut continued_cut = false;
    for _ in 0..120 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        for event in &events {
            if let SimulationEvent::DrillDamage {
                target_id,
                damage: hit,
                ..
            } = *event
                && target_id == triangle
            {
                damage += hit;
            }
            broken |= matches!(event,
                SimulationEvent::AsteroidSplit { asteroid_id, by, .. }
                | SimulationEvent::AsteroidDestroyed { asteroid_id, by, .. }
                    if *asteroid_id == triangle && *by == observer
            );
        }
        if broken {
            break;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
        continued_cut |=
            controller.pickup_plan == Some("Finishing the cut through an intact split triangle");
    }
    assert!(broken, "drill damage on the triangle was {damage}");
    assert!(continued_cut);
    assert_eq!(fixture.ship(id).total_repair_cost(), 0.0);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_prefers_a_checked_cut_through_an_intact_split_triangle() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = -0.554;
    ship.craft.set_module_active("hornDrill", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let add_triangle = |world: &mut World, position, rotation, points| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    rotation,
                    radius: Some(44.0),
                    health: Some(44.0),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    };
    // Both triangles came from the same split. They have more health than
    // the old quick cut limit of 42 and do not decay by themselves.
    let first = add_triangle(
        world,
        Vector::new(51.8, -46.5),
        2.083,
        vec![[-10.2, 42.49], [-26.01, -26.78], [36.21, -15.71]],
    );
    let second = add_triangle(
        world,
        Vector::new(57.11, -85.49),
        2.095,
        vec![[-37.07, 2.70], [10.63, -35.98], [26.44, 33.28]],
    );
    let item_id = world.ids.entity();
    let mut item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(110.69, -51.07),
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());

    let mut npcs = SectorNpcs::new(0, &catalog);
    let plan = |fixture: &mut Fixture, npcs: &mut SectorNpcs, seen_split| {
        let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
        controller.state.activity = miner::Activity::Clearing;
        controller.state.target_id = Some(item_id);
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        if seen_split {
            controller.observe_mining_events(
                0.0,
                &host,
                &[
                    SimulationEvent::AsteroidSplit {
                        asteroid_id: source,
                        by: observer,
                        child_ids: vec![first, second],
                    },
                    SimulationEvent::ItemMined {
                        asteroid_id: source,
                        source_id: source,
                        item_id,
                        by: observer,
                    },
                ],
            );
        }
        controller.update(0.0, &catalog, &mut host);
        controller.pickup_plan
    };
    let clearing = Some("Clearing an intact triangle from the hatch lane");
    assert_eq!(plan(&mut fixture, &mut npcs, false), clearing);
    assert_eq!(
        plan(&mut fixture, &mut npcs, true),
        Some("Clearing a triangle from the same split")
    );
    let input = fixture.inputs[&observer].input;
    assert!(input.horn_drill && !input.cargo_hatch && !input.search_light);

    for id in [first, second] {
        let entity = fixture.running.world.entity_mut(id).unwrap();
        let EntityKind::Asteroid(rock) = &mut entity.model else {
            panic!("split piece was not an asteroid");
        };
        rock.object.decay = 2.0;
    }
    assert_ne!(plan(&mut fixture, &mut npcs, true), clearing);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_checks_the_other_intact_triangle_after_breaking_the_first() {
    check_intact_triangle_followup(false);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_remembers_intact_triangles_from_a_rock_the_horn_actually_split() {
    check_intact_triangle_followup(true);
}

#[cfg(feature = "benchmark-fixtures")]
#[test]
fn miner_finishes_a_split_beside_the_horn_before_entering_hatch_range() {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = -0.13701;
    ship.craft.object.spin = 0.05081;
    ship.craft.object.velocity = Vector::new(29.79804, -1.34529);
    ship.forward = 0.04497;
    ship.turn = 0.01694;
    let world = &mut fixture.running.world;
    let source = world.ids.entity();
    let mut add_triangle = |position, rotation, health, points| {
        let id = world.ids.entity();
        let mut rock = Asteroid::new(
            id,
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    rotation,
                    radius: Some(49.47),
                    health: Some(health),
                    shape_outline: Some(ShapeOutline {
                        points,
                        edges: None,
                    }),
                    ..ObjectProperties::default()
                },
                ..AsteroidProperties::default()
            },
            &catalog,
            &mut world.outlines,
        );
        rock.source_id = source;
        world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
        id
    };
    // At 4:36 on seed 25 the horn was already beside the surviving
    // triangle. Another split fragment still stood between it and the gold.
    let survivor = add_triangle(
        Vector::new(101.60532, -23.42185),
        0.38952,
        47.46219,
        vec![[40.68, 17.01], [-29.39, 31.15], [-11.29, -48.16]],
    );
    add_triangle(
        Vector::new(129.43314, -82.99979),
        0.15528,
        16.46219,
        vec![[29.39, -31.15], [11.29, 48.16], [-40.68, -17.01]],
    );
    let removed = add_triangle(
        Vector::new(0.0, 500.0),
        0.0,
        40.0,
        vec![[40.68, 17.01], [-29.39, 31.15], [-11.29, -48.16]],
    );
    let item_id = world.ids.entity();
    let item_position = Vector::new(155.66613, -124.26992);
    let mut item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: item_position,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.observe_mining_events(
        0.0,
        &Host::new(fixture.context(), &mut npcs.host),
        &[
            SimulationEvent::AsteroidSplit {
                asteroid_id: source,
                by: observer,
                child_ids: vec![removed, survivor],
            },
            SimulationEvent::ItemMined {
                asteroid_id: source,
                source_id: source,
                item_id,
                by: observer,
            },
        ],
    );
    fixture
        .running
        .world
        .entity_mut(removed)
        .unwrap()
        .model
        .object_mut()
        .dead = true;
    controller.state.activity = miner::Activity::Clearing;
    controller.state.target_id = Some(item_id);
    fixture
        .running
        .update(WorldStepOptions::default(), &mut Vec::new());
    controller.update(
        0.0,
        &catalog,
        &mut Host::new(fixture.context(), &mut npcs.host),
    );
    assert_eq!(
        controller.pickup_plan,
        Some("Clearing the second triangle from the same split")
    );
    let input = fixture.inputs[&observer].input;
    assert!(input.horn_drill && !input.cargo_hatch && !input.search_light);
    let mut bit_into_survivor = false;
    for _ in 0..30 {
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        bit_into_survivor |= events.iter().any(|event| {
            matches!(event, SimulationEvent::DrillDamage { target_id, by, damage, .. }
                if *target_id == survivor && *by == observer && *damage > 0.0)
        });
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        controller.observe_mining_events(now, &host, &events);
        controller.update(now, &catalog, &mut host);
    }
    assert!(bit_into_survivor);
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
}

#[cfg(feature = "benchmark-fixtures")]
fn check_intact_triangle_followup(split_before_collection: bool) {
    use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
    use crate::simulation::asteroid_geometry::AsteroidSegment;
    use crate::simulation::polygon::ShapeOutline;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    let ship = fixture.ship_mut(ship_id);
    ship.craft.object.rotation = -0.21645;
    ship.craft.object.spin = 0.02444;
    ship.craft.object.velocity = Vector::new(14.37516, 3.36936);
    ship.forward = 0.055;
    ship.craft.set_module_active("hornDrill", true);
    ship.craft.update_modules(1.0, 1.0, Some(0));

    // The quarry and gold positions from 12:14 on trip four. This wall
    // splits into two full-size triangles, then each can shed small debris.
    let world = &mut fixture.running.world;
    let back_wall_id = world.ids.entity();
    let back_wall = Asteroid::new(
        back_wall_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(-95.73013, 24.35014),
                rotation: -1.29057,
                radius: Some(149.22223),
                shape_outline: Some(ShapeOutline {
                    points: vec![
                        [38.96069107, -112.771217],
                        [107.38222081, -101.7611561],
                        [56.13969888, -37.505066],
                        [9.35495191, 6.95776418],
                        [5.89442592, 70.23090731],
                        [-12.02407662, 148.73699645],
                        [-61.52985485, 102.70072962],
                        [-58.06932886, 39.42758648],
                        [-54.60880287, -23.84555665],
                        [-7.8240559, -68.30838682],
                    ],
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(back_wall)), false);
    let wall_id = world.ids.entity();
    let corners = [
        [-7.94979316, 37.53908673],
        [-57.45557138, -8.49718009],
        [9.96870939, -40.9670024],
        [55.18571043, 15.73332349],
    ];
    let segment = |indices: [usize; 3], health| AsteroidSegment {
        contents: Vec::new(),
        health,
        mass: 680.0,
        max_health: health,
        outline: ShapeOutline {
            points: indices.map(|index| corners[index]).to_vec(),
            edges: None,
        },
    };
    let wall = Asteroid::new(
        wall_id,
        AsteroidProperties {
            object: ObjectProperties {
                position: Vector::new(82.5561, 12.6385),
                rotation: -1.16115,
                spin: 0.0112,
                radius: Some(58.0805),
                health: Some(58.0805),
                shape_outline: Some(ShapeOutline {
                    points: corners.to_vec(),
                    edges: None,
                }),
                ..ObjectProperties::default()
            },
            segments: Some(vec![segment([0, 1, 2], 40.0), segment([0, 2, 3], 20.0)]),
            ..AsteroidProperties::default()
        },
        &catalog,
        &mut world.outlines,
    );
    world.add_entity(EntityKind::Asteroid(Box::new(wall)), false);
    let item_id = world.ids.entity();
    let mut item = Item::new(
        item_id,
        "gold",
        ObjectProperties {
            position: Vector::new(45.8018, 20.35796),
            velocity: Vector::new(36.22219, 2.86045),
            rotation: 1.77542,
            spin: -0.99414,
            ..ObjectProperties::default()
        },
        &catalog,
    )
    .unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);

    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    controller.state.activity = miner::Activity::Clearing;
    controller.state.target_id = Some(item_id);
    let mut triangles = None;
    let mut follow_up = None;
    let mut drilled_second = false;
    for _ in 0..150 {
        let mut wall_split = false;
        let mut events = Vec::new();
        fixture.running.update(
            WorldStepOptions {
                inputs: Some(&fixture.inputs),
                ..WorldStepOptions::default()
            },
            &mut events,
        );
        for event in &events {
            match event {
                SimulationEvent::AsteroidSplit {
                    asteroid_id,
                    by,
                    child_ids,
                } if *asteroid_id == wall_id => {
                    assert_eq!(*by, observer);
                    triangles = <[i64; 2]>::try_from(child_ids.as_slice()).ok();
                    wall_split = true;
                }
                SimulationEvent::DrillDamage { target_id, by, .. }
                    if Some(*target_id) == follow_up && *by == observer =>
                {
                    drilled_second = true;
                }
                _ => {}
            }
        }
        if drilled_second {
            break;
        }
        let now = fixture.running.world.tick as f64 * catalog.simulation.simulation_step;
        let mut host = Host::new(fixture.context(), &mut npcs.host);
        if wall_split && split_before_collection {
            controller = miner::Controller::restore(ship_id, observer, miner::State::default());
            controller.state.activity = miner::Activity::Mining;
            controller.state.target_id = Some(back_wall_id);
        }
        controller.observe_mining_events(now, &host, &events);
        if wall_split && split_before_collection {
            let plan = controller.recorded_work_plan();
            assert_eq!(
                plan["triangleSplits"],
                serde_json::json!([triangles.unwrap()])
            );
            assert!(plan["pickupSplit"].is_null());
            controller.state.activity = miner::Activity::Clearing;
            controller.state.target_id = Some(item_id);
        }
        controller.update(now, &catalog, &mut host);
        if controller.pickup_plan == Some("Clearing the second triangle from the same split") {
            follow_up = triangles.unwrap().into_iter().find(|id| {
                fixture
                    .running
                    .world
                    .entity(*id)
                    .is_some_and(|entity| !entity.model.object().dead)
            });
            let input = fixture.inputs[&observer].input;
            assert!(input.horn_drill && !input.cargo_hatch && !input.search_light);
        }
    }
    assert!(drilled_second);
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
}

#[test]
fn marauders_restore_their_ships_and_take_unique_observer_ids() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(1.2 * catalog.marauder_spec.minimum_distance, 0.0);
    fixture.new_player(position);
    let mut npcs = SectorNpcs::new(0, &catalog);
    let interval =
        (catalog.marauder_spec.check_interval / catalog.simulation.simulation_step) as u64;
    fixture.running.world.tick = interval;
    npcs.dispatch(fixture.context());
    assert_eq!(npcs.marauders.ship_ids().count(), 0);
    fixture.running.world.tick = 2 * interval;
    npcs.dispatch(fixture.context());
    npcs.update(fixture.context());
    let id = npcs.marauders.ship_ids().next().unwrap();
    let ship = fixture.ship(id);
    let old_observer = ship.craft.object.player_number.unwrap();
    assert!(ship.craft.object.hostile);
    assert!(ship.craft.suppress_drops);
    assert_eq!(ship.craft.cargo_contents.len(), 2);
    assert!(fixture.inputs[&old_observer].input.flight_mode);

    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    assert_eq!(saved.npcs.len(), 1);
    let encoded = serde_json::to_vec(&saved).unwrap();
    let saved = serde_json::from_slice(&encoded).unwrap();

    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(position);
    restored.next_observer_id = 120;
    restored.running.world.tick = fixture.running.world.tick;
    let mut npcs = SectorNpcs::new(restored.running.world.tick, &catalog);
    npcs.restore(restored.context(), &saved).unwrap();
    assert_eq!(npcs.marauders.ship_ids().next(), Some(id));
    assert_eq!(restored.next_observer_id, 121);
    let restored_ship = restored.ship(id);
    assert_eq!(restored_ship.craft.object.player_number, Some(120));
    assert_eq!(restored_ship.npc_state, "Pursuing");
    assert_eq!(
        restored_ship.craft.object.position,
        fixture.ship(id).craft.object.position
    );
    assert!(restored_ship.craft.suppress_drops);
    assert!(restored.running.world.ids.next_entity > id);
    npcs.update(restored.context());
    assert!(restored.inputs[&120].input.flight_mode);
}

#[test]
fn pirates_pursue_a_loaded_miner_and_restore_the_encounter_by_ship_id() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    fixture.new_player(home.position + Vector::new(700.0, 0.0));
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.dispatch(fixture.context());
    let miner = npcs.miners[0].ship_id;
    let mining_position = home.position + Vector::new(750.0, 0.0);
    let craft = &mut fixture.ship_mut(miner).craft;
    craft.launching = 0.0;
    craft.object.position = mining_position;

    let load_diamond = |fixture: &mut Fixture| {
        let id = fixture.running.world.ids.entity();
        let mut item = Item::new(id, "diamond", ObjectProperties::default(), &catalog).unwrap();
        item.object.mined = true;
        fixture
            .ship_mut(miner)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(item)));
    };
    load_diamond(&mut fixture);
    load_diamond(&mut fixture);
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    npcs.dispatch(fixture.context());
    assert_eq!(npcs.pirates.ship_ids().count(), 0);
    load_diamond(&mut fixture);
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    npcs.dispatch(fixture.context());
    let pirate = npcs.pirates.ship_ids().next().unwrap();
    npcs.update(fixture.context());
    assert_ne!(fixture.ship(miner).npc_state, "Returning");
    assert!(!npcs.miners[0].state.cargo_demanded);
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    let pursuit: pirate::SavedPirate = serde_json::from_value(
        saved
            .npcs
            .iter()
            .find(|npc| npc.id == pirate)
            .unwrap()
            .state
            .clone(),
    )
    .unwrap();
    assert_eq!(pursuit.victim, PilotId::Miner(miner));
    assert_eq!(pursuit.state.victim_ship_id, miner);
    assert_eq!(pursuit.state.destination, mining_position);

    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(home.position);
    restored
        .regions
        .sync(&mut restored.running.world, &[home.position]);
    restored.next_observer_id = 120;
    restored.running.world.tick = fixture.running.world.tick;
    let mut npcs = SectorNpcs::new(restored.running.world.tick, &catalog);
    npcs.restore(restored.context(), &saved).unwrap();
    assert_eq!(npcs.pirates.ship_ids().next(), Some(pirate));
    let craft = &mut restored.ship_mut(pirate).craft;
    craft.object.position = mining_position + Vector::new(100.0, 0.0);
    craft.launching = 0.0;
    restored.running.world.tick += 10;
    npcs.update(restored.context());
    assert_eq!(restored.ship(pirate).npc_state, "Waiting");
    assert!(npcs.miners[0].state.cargo_demanded);
    assert_eq!(restored.ship(miner).npc_state, "Returning");
    let messages: Vec<_> = npcs.drain_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| catalog.pirate_dialog.cargo_demand.contains(&message.text))
    );
    assert!(
        messages
            .iter()
            .all(|message| message.cargo_demand.is_none())
    );
    restored.ship_mut(pirate).craft.object.dead = true;
    npcs.update(restored.context());
    assert!(npcs.miners[0].state.encounter_after > restored.running.world.tick);
    assert_eq!(restored.players[0].encounter_after, 0);
    restored.running.world.tick = npcs.pirates.dispatch_at;
    npcs.dispatch(restored.context());
    assert_eq!(npcs.pirates.ship_ids().count(), 0);
    npcs.capture(restored.context(), &mut saved).unwrap();
    let miner: miner::State = serde_json::from_value(
        saved
            .npcs
            .iter()
            .find(|npc| npc.id == miner)
            .unwrap()
            .state
            .clone(),
    )
    .unwrap();
    assert!(miner.encounter_after > restored.running.world.tick);
}
