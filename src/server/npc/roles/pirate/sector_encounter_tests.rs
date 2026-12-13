use std::sync::Arc;

use crate::npc::sector::SectorNpcs;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::simulation::game_object::ObjectProperties;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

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
    npcs.set_benchmark_miners(true);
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
