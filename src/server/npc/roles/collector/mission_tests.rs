use std::sync::Arc;

use crate::npc::roles::collector::{PickupItem, StationDispatch};
use crate::npc::sector::SectorNpcs;
use crate::npc::test_support::*;
use crate::objects::item::Item;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::update_world::WorldStepOptions;
use crate::simulation::world::EntityKind;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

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
}
