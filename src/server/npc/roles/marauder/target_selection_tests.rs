use std::sync::Arc;

use super::State;
use crate::npc::sector::SectorNpcs;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::test_support::Fixture;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn marauder_keeps_the_initially_closest_ship_until_it_leaves_sight() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let other = fixture.new_player(Vector::new(500.0, 0.0));
    let target = fixture.new_player(Vector::ZERO);
    let observer = fixture.next_observer_id;
    let ship = fixture
        .running
        .world
        .spawn_player_ship(observer, &catalog.marauder_spec.ship, Default::default())
        .unwrap();
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut access = WorldAccess::new(fixture.context(), &mut npcs.access);
    npcs.marauders
        .restore(&mut access, ship, observer, State::default());

    let interval = catalog.npc_movement.decision_interval / catalog.simulation.simulation_step;
    for (distance, expected) in [(300.0, target), (800.0, target), (SIGHT_RANGE + 1.0, other)] {
        fixture.ship_mut(target).craft.object.position = Vector::new(0.0, distance);
        fixture.running.world.tick += interval.ceil() as u64;
        npcs.update(fixture.context());
        let access = WorldAccess::new(fixture.context(), &mut npcs.access);
        let (_, state) = npcs.marauders.states(&access).next().unwrap();
        assert_eq!(state.target_id, Some(expected));
    }
}
