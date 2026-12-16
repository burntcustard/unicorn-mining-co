use std::sync::Arc;

use crate::npc::roles::collector::{PickupItem, StationDispatch};
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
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
