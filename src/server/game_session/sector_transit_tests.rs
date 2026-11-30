use std::sync::Arc;

use crate::simulation::game_object::ObjectProperties;
use crate::simulation::running_world::RunningWorld;

use super::*;

fn player(ship_id: i64) -> PortalPlayer<'static> {
    PortalPlayer {
        player_number: 1,
        ship_id,
        travelled_tick: None,
        display_name: "Custard",
        hidden_position: None,
    }
}

fn world(
    catalog: &Arc<Catalog>,
    gate_id: i64,
    destination_sector: &str,
    wormhole: bool,
) -> RunningWorld {
    let mut world = RunningWorld::new(25.0, Arc::clone(catalog));
    let mut gate = Portal::new(
        PortalOptions {
            id: gate_id,
            position: Vector::new(1234.0, -5678.0),
            destination_sector: destination_sector.into(),
            destination_name: "Destination".into(),
            wormhole,
        },
        catalog,
    );
    gate.connection_id = "link".into();
    world
        .world
        .add_entity(EntityKind::Portal(Box::new(gate)), false);
    world
}

fn spawn(world: &mut World, player_position: Vector) -> i64 {
    world
        .spawn_player_ship(
            1,
            "courser",
            ObjectProperties {
                position: player_position,
                ..ObjectProperties::default()
            },
        )
        .unwrap()
}

#[test]
fn gate_access_respects_the_hold_and_expires_pending_requests() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut source = world(&catalog, 5, "other", false);
    let mut destination = world(&catalog, 9, "start", false);
    let center = portal(&source.world, 5).unwrap().object.position;
    let ship_id = spawn(&mut source.world, center + Vector::new(0.0, 5000.0));
    assert!(!eligible_gate_access(&source.world, ship_id, 5));
    ship_mut(&mut source.world, ship_id)
        .unwrap()
        .craft
        .object
        .position = center + Vector::new(0.0, 500.0);
    assert!(eligible_gate_access(&source.world, ship_id, 5));

    let mut access = GateAccess::default();
    access.request(5);
    let delay = catalog.jump_gate_spec.access_response_delay / 1000.0;
    let (pending, endpoint) =
        advance_gate_access(&mut source.world, &mut access, ship_id, true, delay);
    assert!(pending.pending && !pending.granted && endpoint.is_none());
    let (granted, endpoint) =
        advance_gate_access(&mut source.world, &mut access, ship_id, true, delay);
    assert!(!granted.pending && granted.granted);
    assert_eq!(
        connect_portals(
            &mut source.world,
            &endpoint.unwrap(),
            &mut destination.world
        ),
        Some(9)
    );
    assert_eq!(portal(&source.world, 5).unwrap().opening_target, 0.0);

    let mut traffic = PortalTraffic::default();
    let mut effects = PortalEffects::default();
    let players = [player(ship_id)];
    traffic.update_gates(
        &mut source.world,
        players,
        catalog.jump_gate_spec.state_hold_duration / 1000.0,
        &mut effects,
    );
    assert_eq!(portal(&source.world, 5).unwrap().opening_target, 1.0);
    traffic.update_gates(
        &mut source.world,
        players,
        catalog.jump_gate_spec.opening_duration / 1000.0,
        &mut effects,
    );
    assert_eq!(portal(&source.world, 5).unwrap().opening, 1.0);
    assert_eq!(portal(&destination.world, 9).unwrap().opening, 0.0);

    let gate = portal_mut(&mut destination.world, 9).unwrap();
    gate.close_after = 0.0;
    gate.request_opening(1.0);
    assert_eq!(gate.opening_target, 0.0);
    traffic.update_gates(
        &mut destination.world,
        [],
        (catalog.jump_gate_spec.state_hold_duration + 1000.0) / 1000.0,
        &mut effects,
    );
    let gate = portal(&destination.world, 9).unwrap();
    assert_eq!(gate.opening_target, 0.0);
    assert_eq!(gate.opening, 0.0);
}
