use std::sync::Arc;

use crate::npc::roles::miner;
use crate::npc::roles::miner::retreat::evade_mining_projectiles;
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::flight_context::flight_context;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::perception::ObstacleSnapshot;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::objects::projectile::Projectile;
use crate::objects::station::Station;
use crate::protocol::{Input, SimulationEvent};
use crate::simulation::asteroid::AsteroidProperties;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::polygon::ShapeOutline;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn miner_leaves_as_soon_as_a_catch_fills_the_hold_during_pirate_grace() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let ship_id = fixture.new_player(Vector::ZERO);
    let observer = fixture.ship(ship_id).craft.object.player_number.unwrap();
    for _ in 1..fixture.ship(ship_id).cargo_space {
        let id = fixture.running.world.ids.entity();
        let ore = Item::new(id, "gold", ObjectProperties::default(), &catalog).unwrap();
        fixture
            .ship_mut(ship_id)
            .craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(ore)));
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
    add_mined_gold(
        world,
        item_id,
        ObjectProperties {
            position: Vector::new(33.22942, -10.71886),
            velocity: Vector::new(-26.32697, -48.12243),
            rotation: 1.22964,
            spin: 0.01883,
            ..ObjectProperties::default()
        },
    );
    fixture.warm_up();

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    let demand_at = fixture.running.world.tick as f64 * step;
    controller.update(
        demand_at,
        &catalog,
        &mut WorldAccess::new(fixture.context(), &mut npcs.access),
    );
    assert_eq!(controller.state.target_id, Some(item_id));
    assert!(fixture.inputs[&observer].input.cargo_hatch);

    controller.receive_cargo_demand(1000, demand_at);
    controller.update(
        demand_at,
        &catalog,
        &mut WorldAccess::new(fixture.context(), &mut npcs.access),
    );
    assert_eq!(controller.state.activity, miner::Activity::Collecting);
    for _ in 0..(miner::DEMAND_PICKUP_GRACE / step).ceil() as u64 {
        let events = fixture.step();
        let now = fixture.running.world.tick as f64 * step;
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        controller.observe_mining_events(now, &access, &events);
        controller.update(now, &catalog, &mut access);
        if events.iter().any(|event| {
            matches!(event, SimulationEvent::ItemCollected { item_id: id, by, .. }
                if *id == item_id && *by == observer)
        }) {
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
        add_mined_gold(
            world,
            id,
            ObjectProperties {
                position,
                ..Default::default()
            },
        );
    }
    fixture.warm_up();

    let mut controller = miner::Controller::restore(ship_id, observer, miner::State::default());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let step = catalog.simulation.simulation_step;
    let demand_at = fixture.running.world.tick as f64 * step;
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    controller.update(demand_at, &catalog, &mut access);
    assert!(fixture.inputs[&observer].input.cargo_hatch);

    controller.receive_cargo_demand(1000, demand_at);
    controller.update(
        demand_at,
        &catalog,
        &mut WorldAccess::new(fixture.context(), &mut npcs.access),
    );
    let mut catches = Vec::new();
    for _ in 0..(miner::DEMAND_PICKUP_GRACE / step).ceil() as u64 {
        let events = fixture.step();
        let now = fixture.running.world.tick as f64 * step;
        catches.extend(events.iter().filter_map(|event| {
            matches!(event, SimulationEvent::ItemCollected { by, .. } if *by == observer)
                .then_some(now - demand_at)
        }));
        let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
        controller.observe_mining_events(now, &access, &events);
        controller.update(now, &catalog, &mut access);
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
        &mut WorldAccess::new(fixture.context(), &mut npcs.access),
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
        &mut WorldAccess::new(fixture.context(), &mut npcs.access),
    );

    assert_eq!(controller.state.activity, miner::Activity::Returning);
    assert!(!controller.state.cargo_demanded);
    let input = fixture.inputs[&observer].input;
    assert!(input.thrust > 0.0);
    assert!(!input.cargo_hatch && !input.horn_drill && !input.search_light);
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
    fixture.warm_up();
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
            fixture.step();
        }
    }
    assert_eq!(fixture.ship(ship_id).total_repair_cost(), 0.0);
}

#[test]
fn miner_turns_out_of_a_blocked_retreat_when_the_pirate_demands_cargo() {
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
        add_rock(
            world,
            Some(id),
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
        );
    }

    fixture.warm_up();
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
            &mut WorldAccess::new(fixture.context(), &mut npcs.access),
        );
        assert_eq!(controller.state.activity, miner::Activity::Returning);
        assert!(!fixture.inputs[&observer].input.search_light);
        fixture.step();
    }
    let ship = fixture.ship(ship_id);
    let advance = ship.craft.object.position.dot(homeward);
    assert!(advance > 400.0, "only advanced {advance:.2} m");
    assert_eq!(ship.total_repair_cost(), 0.0);
}
