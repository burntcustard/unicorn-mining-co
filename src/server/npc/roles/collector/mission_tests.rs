use std::sync::Arc;

use crate::npc::roles::collector::{Controller, PickupItem, State, StationDispatch};
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::update_world::WorldStepOptions;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn salvaged_diamond_is_reported_only_when_sold() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let dock = fixture.regions.id_offset + i64::from(home.id);
    fixture
        .regions
        .sync(&mut fixture.running.world, &[home.position]);
    let ship = fixture.new_player(home.position);
    let id = fixture.running.world.ids.entity();
    let mut item = Item::new(id, "diamond", ObjectProperties::default(), &catalog).unwrap();
    item.dispatch_owner = Some("courier".into());
    let craft = &mut fixture.ship_mut(ship).craft;
    craft.docked_to = Some(dock);
    craft.cargo_contents.push(CargoObject::Item(Box::new(item)));
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut credits = 0.0;
    WorldAccess::new(fixture.context(), &mut npcs.access).sell_cargo(ship, &mut credits, Some(id));
    assert!(npcs.take_sold_dispatches().is_empty());
    WorldAccess::new(fixture.context(), &mut npcs.access).sell_cargo(ship, &mut credits, None);
    assert_eq!(npcs.take_sold_dispatches(), [(id, "courier".into())]);
    assert_eq!(credits, catalog.item_specs["diamond"].price.unwrap());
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
    assert!(!inputs[&observer].input.cargo_hatch);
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
    assert!(!fixture.ship(ship).craft.module_active("cargoHatch"));
    assert_ne!(fixture.ship(ship).craft.object.position, home.position);

    let step = catalog.simulation.simulation_step;
    let remaining = fixture.ship(ship).craft.launching;
    for _ in 0..((remaining + 0.5) / step).round() as u64 {
        npcs.update(fixture.context());
        let input = fixture.inputs[&observer].input;
        assert_eq!(input.turn, 0.0);
        if fixture.ship(ship).craft.launching > 0.0 {
            assert_eq!(input.thrust, 1.0);
        } else {
            assert_eq!(input.thrust, 0.0);
        }
        fixture.step();
    }
    npcs.update(fixture.context());
    let input = fixture.inputs[&observer].input;
    assert!(input.thrust > 0.0 || input.turn != 0.0);
}

#[test]
fn collectors_prefer_a_quick_pass_and_check_missing_items_at_their_last_position() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let mut npcs = SectorNpcs::new(0, &catalog);
    let world = &mut fixture.running.world;
    let item = |id, x| PickupItem {
        id,
        position: Vector::new(x, 0.0),
        name: "gold".into(),
        taken: false,
    };
    let behind = item(world.ids.entity(), -150.0);
    let ahead = item(world.ids.entity(), 1500.0);
    let position = Vector::new(220.0, 0.0);
    add_mined_gold(
        world,
        ahead.id,
        ObjectProperties {
            position,
            ..ObjectProperties::default()
        },
    );
    let mut collector = Controller::restore(
        1,
        1,
        State {
            items: vec![behind, ahead],
            ..State::default()
        },
    );
    let access = WorldAccess::new(fixture.context(), &mut npcs.access);
    let ship = ShipMotion {
        velocity: Vector::new(65.0, 0.0),
        maximum_speed: 200.0,
        maximum_turn_rate: 2.0,
        drag: 0.5,
        ..ShipMotion::default()
    };
    assert_eq!(
        collector.pickup_target(1.0, ship, &access),
        (1, Some(Vector::ZERO))
    );
    assert_eq!(collector.state.items[1].position, position);

    let returning = ShipMotion {
        velocity: -ship.velocity,
        rotation: std::f64::consts::PI,
        ..ship
    };
    assert_eq!(collector.pickup_target(2.0, returning, &access).0, 1);
    assert_eq!(collector.state.attempt_started_at, 1.0);
    collector.state.target_id = None;
    assert_eq!(collector.pickup_target(3.0, returning, &access), (0, None));
    assert_eq!(collector.state.items[0].position, Vector::new(-150.0, 0.0));
}
