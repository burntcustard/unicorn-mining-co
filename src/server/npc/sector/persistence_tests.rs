use std::sync::Arc;

use crate::npc::roles::collector::StationDispatch;
use crate::npc::roles::miner;
use crate::npc::roles::pirate::{self, PilotId};
use crate::npc::sector::SectorNpcs;
use crate::npc::shared::ship_status::{as_station, intact_modules};
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::objects::ship::Ship;
use crate::persistence::SectorState;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn queued_collector_waits_across_reload_without_relaunching_a_disconnected_player() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let first = fixture.new_player(home.position);
    let second = fixture.new_player(home.position);
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    for id in [first, second] {
        fixture.ship_mut(id).craft.docked_to = Some(home_id);
        fixture.running.world.request_launch(id);
    }
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.collector_dispatch.restore(vec![StationDispatch {
        home: home.clone(),
        home_id,
        check_at: u64::MAX,
        queue: [Vec::new()].into(),
        ..Default::default()
    }]);
    npcs.dispatch(fixture.context());
    npcs.update(fixture.context());
    let collector = npcs.collectors[0].ship_id;
    assert!(fixture.running.world.launch_queued(collector));
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(home.position);
    let player = restored.new_player(home.position);
    assert_eq!(player, second);
    restored.ship_mut(player).craft.docked_to = Some(home_id);
    restored
        .regions
        .sync(&mut restored.running.world, &[home.position]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.restore(restored.context(), &saved).unwrap();
    let rules = &catalog.simulation;
    let due = (rules.flight.station_launch_interval / rules.simulation_step).ceil() as u64;
    restored.running.world.tick = due - 1;
    npcs.update(restored.context());
    restored.step();
    assert!(restored.ship(collector).craft.docked());
    assert!(!restored.running.world.launch_queued(player));
    npcs.update(restored.context());
    restored.step();
    assert!(restored.ship(collector).craft.launching > 0.0);
    assert!(restored.ship(player).craft.docked());
}

#[test]
fn marauders_leave_wreckage_and_cargo_before_and_after_reload() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let position = Vector::new(catalog.marauder_spec.minimum_distance + 1000.0, 0.0);
    fixture.new_player(position);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.set_benchmark_miners(false);
    // Marauders dispatch after two consecutive checks in deep space.
    for _ in 0..2 {
        fixture.running.world.tick = npcs.marauders.dispatch.check_at;
        npcs.dispatch(fixture.context());
    }
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    let id = saved
        .npcs
        .iter()
        .find(|npc| npc.kind == "marauder")
        .unwrap()
        .id;
    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.new_player(position);
    restored.running.world.ids = fixture.running.world.ids;
    SectorNpcs::new(0, &catalog)
        .restore(restored.context(), &saved)
        .unwrap();

    for scene in [&mut fixture, &mut restored] {
        let craft = &mut scene.ship_mut(id).craft;
        let cargo: Vec<_> = craft.cargo_contents.iter().map(CargoObject::id).collect();
        assert!(!cargo.is_empty());
        let hulls = craft.hulls.len();
        craft.hulls[craft.cockpit.unwrap()].health = 0.0;
        scene.step();
        let world = &scene.running.world;
        assert!(world.entity(id).is_none());
        let wreckage = world.entities().filter(
            |entity| matches!(&entity.model, EntityKind::Craft(craft) if craft.is_wreckage()),
        );
        assert!(wreckage.count() >= hulls);
        for item in cargo {
            assert!(matches!(
                &world.entity(item).unwrap().model,
                EntityKind::Item(_)
            ));
        }
    }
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
    assert!(npcs.miner_launches.is_empty());
    fixture.players[0].in_sector = true;
    fixture.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(fixture.context());
    assert!(npcs.miners.is_empty());
    let rules = &catalog.miner_spec;
    let step = catalog.simulation.simulation_step;
    let first = npcs.miner_launches[&home_id];
    let delay = (first - fixture.running.world.tick) as f64 * step;
    assert!(
        delay > 0.0
            && delay <= (rules.launch_interval_min + rules.launch_interval_max) / 2.0 + step
    );
    fixture.running.world.tick = first.max(npcs.miner_dispatch_at);
    npcs.dispatch(fixture.context());
    let next = npcs.miner_launches[&home_id];
    let interval = (next - fixture.running.world.tick) as f64 * step;
    assert!((rules.launch_interval_min..=rules.launch_interval_max + step).contains(&interval));
    let id = npcs.miners[0].ship_id;
    assert_eq!(npcs.miners[0].state.home_id, home_id);
    let ship = fixture.ship(id);
    let name = ship.craft.object.name.clone();
    assert!(catalog.miner_spec.names.contains(&name));
    assert!(!ship.craft.object.hostile);
    assert!(ship.craft.cargo_contents.is_empty());
    let offset = catalog.station_specs[&home.definition_id].launch_offset;
    assert!((ship.craft.object.position.distance(home.position) - offset).abs() < 1e-9);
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
    assert_eq!(npcs.miner_launches[&home_id], next);
    restored.running.world.tick = saved.miner_dispatch_at;
    npcs.dispatch(restored.context());
    assert_eq!(npcs.miners.len(), 1);
    assert_eq!(npcs.miners[0].state.home_id, home_id);
    let ship = restored.ship(id);
    assert_eq!(ship.craft.object.player_number, Some(120));
    assert_eq!(ship.craft.object.name, name);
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
fn a_station_recalls_and_retires_its_empty_miner_when_the_last_player_leaves() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    let edge = home.position + Vector::new(catalog.miner_spec.operating_radius, 0.0);
    let player = fixture.new_player(edge);
    fixture.regions.sync(&mut fixture.running.world, &[edge]);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.miner_launches.insert(home_id, 0);
    npcs.dispatch(fixture.context());
    let id = npcs.miners[0].ship_id;
    let observer = npcs.miners[0].observer_id;
    fixture.ship_mut(id).craft.launching = 0.0;
    fixture.ship_mut(player).craft.object.position.x += 1.0;
    fixture.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(fixture.context());
    npcs.update(fixture.context());
    assert_eq!(fixture.ship(id).npc_state, "Returning");
    fixture.ship_mut(id).craft.docked_to = Some(home_id);
    npcs.update(fixture.context());
    assert!(npcs.miners.is_empty());
    assert!(fixture.running.world.entity(id).is_none());
    assert!(fixture.running.world.player(observer).is_none());
    assert!(!fixture.inputs.contains_key(&observer));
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
    let home_id = fixture.regions.id_offset + i64::from(home.id);
    npcs.miner_launches.insert(home_id, 0);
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
    // Check both loads before the miner's departure slot expires.
    npcs.pirates.dispatch_at = 0;
    npcs.dispatch(fixture.context());
    assert_eq!(npcs.pirates.ship_ids().count(), 0);
    load_diamond(&mut fixture);
    npcs.pirates.dispatch_at = 0;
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
    // Collector benchmarks suppress new departures but keep existing trips.
    npcs.set_benchmark_miners(false);
    npcs.restore(restored.context(), &saved).unwrap();
    assert_eq!(npcs.pirates.ship_ids().next(), Some(pirate));
    // The miner used the first slot. Let its pursuer leave the station
    // before placing it within hailing range of the miner.
    assert!(restored.running.world.launch_queued(pirate));
    let rules = &catalog.simulation;
    restored.running.world.tick =
        (rules.flight.station_launch_interval / rules.simulation_step).ceil() as u64;
    restored.step();
    assert!(restored.ship(pirate).craft.launching > 0.0);
    let craft = &mut restored.ship_mut(pirate).craft;
    craft.object.position = mining_position + Vector::new(100.0, 0.0);
    craft.launching = 0.0;
    restored.running.world.tick += 10;
    npcs.update(restored.context());
    assert_eq!(restored.ship(pirate).npc_state, "Waiting");
    assert!(npcs.miners[0].state.cargo_demanded);
    assert_eq!(restored.ship(miner).npc_state, "Returning");
    let messages: Vec<_> = npcs.drain_messages().collect();
    assert!(messages.iter().any(|message| {
        catalog.pirate_dialog.cargo_demand.iter().any(|line| {
            message.text == line.replace("{player}", &restored.ship(miner).craft.object.name)
        })
    }));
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
    let state: miner::State = serde_json::from_value(
        saved
            .npcs
            .iter()
            .find(|npc| npc.id == miner)
            .unwrap()
            .state
            .clone(),
    )
    .unwrap();
    assert!(state.encounter_after > restored.running.world.tick);

    let ore = restored.ship(miner).craft.cargo_contents[0].id();
    restored.ship_mut(miner).craft.docked_to = Some(home_id);
    npcs.update(restored.context());
    assert!(restored.running.world.entity(miner).is_none());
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
            .any(|item| item.id() == ore)
    );
}
