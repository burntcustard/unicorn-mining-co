use std::sync::Arc;

use crate::npc::sector::SectorNpcs;
use crate::npc::shared::pilot::direction_of;
use crate::npc::shared::ship_status::as_station;
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::objects::ship::{Ship, ShipLoadout};
use crate::persistence::SectorState;
use crate::protocol::SimulationEvent;
use crate::simulation::asteroid::AsteroidProperties;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::{EntityKind, World};
use crate::specs::{Catalog, InitialModule};
use crate::utilities::vector::Vector;

fn dispatch_miner(fixture: &mut Fixture, home: Vector) -> SectorNpcs {
    fixture.regions.sync(&mut fixture.running.world, &[home]);
    let mut npcs = SectorNpcs::new(0, &fixture.running.world.catalog);
    npcs.set_benchmark_miners(true);
    npcs.dispatch(fixture.context());
    npcs
}

#[test]
fn miner_protests_once_per_pass_only_for_its_own_ore() {
    let mut fixture = Fixture::new(Arc::new(Catalog::load().unwrap()));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let player = fixture.new_player(home.position + Vector::new(700.0, 0.0));
    fixture
        .ship_mut(player)
        .craft
        .set_module_active("cargoHatch", true);
    let mut npcs = dispatch_miner(&mut fixture, home.position);
    let miner = npcs.miners[0].observer_id;
    let ship = npcs.miners[0].ship_id;
    let pilot = fixture.players[0].observer_id;
    for (tick, by, same_tick, complaints) in [
        (0, pilot, false, 0),
        (1, miner, false, 1),
        (2, miner, false, 0),
        (600, miner, true, 1),
    ] {
        let world = &mut fixture.running.world;
        world.tick = tick;
        let item_id = world.ids.entity();
        add_mined_gold(world, item_id, ObjectProperties::default());
        let mut events = vec![SimulationEvent::ItemMined {
            asteroid_id: 99,
            source_id: 99,
            item_id,
            by,
        }];
        if !same_tick {
            npcs.after_tick(fixture.context(), &events);
            events.clear();
        }
        fixture.running.collect(player, item_id, &mut events);
        npcs.after_tick(fixture.context(), &events);
        let messages: Vec<_> = npcs.drain_messages().collect();
        assert_eq!(messages.len(), complaints);
        for message in messages {
            assert_eq!(message.sender, fixture.ship(ship).craft.object.name);
            assert!(message.text.contains(&fixture.players[0].display_name));
        }
    }
}

#[test]
fn miner_protests_to_a_player_even_when_an_npc_collects_the_next_piece() {
    let mut fixture = Fixture::new(Arc::new(Catalog::load().unwrap()));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let player = fixture.new_player(home.position + Vector::new(700.0, 0.0));
    let mut npcs = dispatch_miner(&mut fixture, home.position);
    let miner = npcs.miners[0].observer_id;
    // NPCs have a player number in the simulation but no account on the roster.
    let npc = fixture
        .running
        .world
        .spawn_player_ship(fixture.next_observer_id, "mustang", Default::default())
        .unwrap();
    for ship in [player, npc] {
        fixture
            .ship_mut(ship)
            .craft
            .set_module_active("cargoHatch", true);
    }
    for (tick, connected, in_sector, complaints) in [
        (0, false, true, 0),
        (1, true, false, 0),
        (2, true, true, 1),
        (3, true, true, 0),
    ] {
        fixture.players[0].connected = connected;
        fixture.players[0].in_sector = in_sector;
        fixture.running.world.tick = tick;
        let mut events = Vec::new();
        for ship in [npc, player, npc] {
            let world = &mut fixture.running.world;
            let item_id = world.ids.entity();
            add_mined_gold(world, item_id, ObjectProperties::default());
            events.push(SimulationEvent::ItemMined {
                asteroid_id: 99,
                source_id: 99,
                item_id,
                by: miner,
            });
            fixture.running.collect(ship, item_id, &mut events);
        }
        npcs.after_tick(fixture.context(), &events);
        let messages: Vec<_> = npcs.drain_messages().collect();
        assert_eq!(messages.len(), complaints);
        for message in messages {
            assert!(message.text.contains(&fixture.players[0].display_name));
        }
    }
}

#[test]
fn miner_sells_once_and_relaunches_the_same_ship_with_its_own_credits() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let traffic = fixture.new_player(home.position);
    fixture.ship_mut(traffic).craft.docked_to = Some(home_id);
    let mut npcs = dispatch_miner(&mut fixture, home.position);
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
    #[cfg(feature = "benchmark-fixtures")]
    {
        let miner = &mut npcs.miners[0];
        miner.state.activity = super::controller::Activity::Returning;
        miner.pickup_plan = Some("Verified pass");
        miner.pilot.terrain_turn_action = Some("Turn blocked by rock");
    }
    npcs.update(fixture.context());
    #[cfg(feature = "benchmark-fixtures")]
    {
        let miner = &npcs.miners[0];
        assert_eq!(miner.pickup_plan, None);
        assert_eq!(miner.pilot.terrain_turn_action, None);
    }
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
    let lane = home.position.add_scaled(
        direction_of(station.craft.object.rotation + station.docking_bays[0]),
        station.launch_offset + 100.0,
    );
    assert!(
        station
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == item_id)
    );
    let delay =
        (catalog.miner_spec.check_interval / catalog.simulation.simulation_step).ceil() as u64;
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
    assert!(npcs.drain_messages().next().is_none());

    fixture.inputs.remove(&traffic_observer);
    fixture.ship_mut(traffic).craft.docked_to = None;
    fixture.ship_mut(traffic).craft.object.position = lane;
    for _ in 0..3 {
        fixture.running.world.tick += delay + 1;
        npcs.update(fixture.context());
        assert!(!fixture.inputs[&observer].input.launch);
    }
    let warnings: Vec<_> = npcs.drain_messages().collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].text.contains(&fixture.players[0].display_name));

    fixture.ship_mut(traffic).craft.object.position = home.position + Vector::new(700.0, 0.0);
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
    fixture.step();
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
fn miner_trades_in_an_unaffordable_ship_for_its_saved_starting_loadout() {
    let mut catalog = Catalog::load().unwrap();
    catalog
        .colors
        .insert("white".into(), catalog.colors["indigo"].clone());
    let accent = catalog.colors["purple"].clone();
    let definition = catalog.ship_specs.get_mut("mustang").unwrap();
    definition.hull_segments[0].shades = Some(accent.clone());
    definition.initial_loadout.push(InitialModule {
        mount: 2,
        module: "shieldGeneratorSm".into(),
        shades: Some(accent),
    });
    let catalog = Arc::new(catalog);
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let observer_position = home.position + Vector::new(700.0, 0.0);
    fixture.new_player(observer_position);
    let mut npcs = dispatch_miner(&mut fixture, home.position);
    let original_id = npcs.miners[0].ship_id;
    let loadout = |ship: &Ship| serde_json::to_value(ShipLoadout::capture(ship)).unwrap();
    let original_loadout = loadout(fixture.ship(original_id));
    let item_id = fixture.running.world.ids.entity();
    let mut ore = Item::new(item_id, "gold", ObjectProperties::default(), &catalog).unwrap();
    ore.object.mined = true;
    let value = ore.object.price;
    let ship = fixture.ship_mut(original_id);
    ship.fit(2, None);
    ship.craft.object.shades = None;
    ship.craft.hulls[0].plan.shades = None;
    for hull in &mut ship.craft.hulls {
        hull.health = 1.0;
    }
    ship.fuel = 1.0;
    assert!(ship.total_repair_cost() > value);
    ship.craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(ore)));
    ship.craft.launching = 0.0;
    ship.craft.docked_to = Some(home_id);
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();

    // The original fit and paint must survive even if the catalog defaults differ.
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(observer_position);
    restored
        .regions
        .sync(&mut restored.running.world, &[home.position]);
    restored.running.world.ids = fixture.running.world.ids;
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.set_benchmark_miners(true);
    npcs.restore(restored.context(), &saved).unwrap();
    let observer = npcs.miners[0].observer_id;
    npcs.update(restored.context());
    npcs.update(restored.context());

    assert_eq!(npcs.miners.len(), 1);
    let miner = &npcs.miners[0];
    let new_id = miner.ship_id;
    assert_ne!(new_id, original_id);
    assert!(restored.running.world.entity(original_id).is_none());
    assert_eq!(
        restored.running.world.player(observer).unwrap().ship_id,
        new_id
    );
    assert_eq!(miner.state.credits, 0.0);
    assert_eq!(miner.state.services, 1);
    assert_eq!(miner.state.repair_count, 0);
    assert_eq!(miner.state.repair_cost, 0.0);
    let ship = restored.ship(new_id);
    assert_eq!(loadout(ship), original_loadout);
    assert_eq!(ship.craft.object.name, "miner");
    assert_eq!(ship.craft.docked_to, Some(home_id));
    assert_eq!(ship.fuel, ship.fuel_capacity);
    assert_eq!(ship.total_repair_cost(), 0.0);
    assert!(ship.craft.cargo_contents.is_empty());
    let station = restored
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

    restored.running.world.tick =
        (catalog.miner_spec.check_interval / catalog.simulation.simulation_step).ceil() as u64;
    npcs.update(restored.context());
    assert!(restored.inputs[&observer].input.launch);
    restored.step();
    assert!(restored.ship(new_id).craft.launching > 0.0);
}

#[test]
fn miner_detours_for_loose_ore_before_a_batch_that_would_fill_the_hold() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    fixture.new_player(home.position + Vector::new(0.0, 850.0));
    let mut npcs = dispatch_miner(&mut fixture, home.position);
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
        add_rock(
            world,
            Some(id),
            AsteroidProperties {
                object: ObjectProperties {
                    position,
                    radius: Some(45.0),
                    shape_outline: Some(shape_outline(vec![
                        [-30.0, -30.0],
                        [30.0, -30.0],
                        [30.0, 30.0],
                        [-30.0, 30.0],
                    ])),
                    ..ObjectProperties::default()
                },
                contents: vec![ore.object.resource.unwrap(); pieces],
                ..AsteroidProperties::default()
            },
        );
        id
    };
    let source = add_deposit(world, prospect, capacity);
    let EntityKind::Asteroid(rock) = &world.entity(source).unwrap().model else {
        unreachable!();
    };
    npcs.miners[0].survey.record(rock, Vector::ZERO, true);

    let old_source = world.ids.entity();
    let released = [Vector::new(85.0, 65.0), Vector::new(145.0, 90.0)].map(|offset| {
        let item_id = world.ids.entity();
        add_mined_gold(
            world,
            item_id,
            ObjectProperties {
                position: start + offset,
                ..ObjectProperties::default()
            },
        );
        SimulationEvent::ItemMined {
            asteroid_id: old_source,
            source_id: old_source,
            item_id,
            by: observer,
        }
    });
    npcs.after_tick(fixture.context(), &released);
    let delay =
        (catalog.miner_spec.check_interval / catalog.simulation.simulation_step).ceil() as u64;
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
        let events = fixture.step();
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
