use super::convoys::convoy_plan;
use super::*;
use crate::game_session::sector_transit::portal_mut;
use crate::npc::sector::convoy::Order;

fn launch(session: &mut AuthoritativeSession, kind: &str) -> (Mission, i64) {
    let job = accept(session, kind);
    let pilot = ship(session);
    pilot.craft.docked_to = None;
    pilot.craft.object.position = job.origin_position + Vector::new(500.0, 0.0);
    session.tick(1);
    let sector = &session.sectors[account(session).sector];
    let id = sector.npcs.convoys().next().unwrap().ship_id;
    let world = &sector.running.world;
    let transport = world.entity(id).and_then(ship_ref).unwrap();
    let plan = convoy_plan(&job);
    assert_eq!(transport.craft.object.name, plan.pilot);
    assert_eq!(transport.craft.launching > 0.0, !plan.ambush);
    assert_eq!(
        account(session).missions.tracked_transport(world),
        Some((id, transport.craft.object.position))
    );
    (job, id)
}

#[test]
fn transport_follows_a_pilot_who_jumps_first_only_from_the_gate_approach() {
    for (offset, open) in [(-20.0, false), (-20.0, true), (100.0, true)] {
        let mut session = fixture();
        list_tier(&mut session, Difficulty::Hard, 0);
        let (job, id) = launch(&mut session, "escort");
        let plan = convoy_plan(&job);
        let source = account(&session).sector;
        let destination = session.sectors.index_of(&job.destination).unwrap();
        let world = &mut session.sectors[source].running.world;
        let center = plan.route[0].position;
        let gate = world
            .portal_ids()
            .filter_map(|id| portal(world, id))
            .find(|gate| gate.object.position == center)
            .unwrap();
        let limit = gate.gate.as_ref().unwrap().approach_radius;
        assert!(limit - 20.0 > plan.radius);
        let gate_id = gate.object.id;
        let (sin, cos) = gate.object.rotation.sin_cos();
        if open {
            let gate = portal_mut(world, gate_id).unwrap();
            gate.request_exit_opening();
            gate.advance(12.0);
        }
        let transport = world.entity_mut(id).and_then(ship_mut).unwrap();
        transport.craft.docked_to = None;
        transport.craft.launching = 0.0;
        transport.craft.object.position = center.add_scaled(Vector::new(-sin, cos), limit + offset);
        transport.craft.object.velocity = Vector::ZERO;
        session.sectors[source].npcs.convoy_mut(id).unwrap().order = Order::Wait;
        let pilot = ship(&mut session);
        pilot.craft.object.position = center;
        pilot.craft.transit_gate = Some(gate_id);
        pilot.craft.transit_time = -0.01;
        session.tick(1);
        assert_eq!(account(&session).sector, destination);

        // Leave the exit and stay well outside the ring in the next sector.
        let pilot = ship(&mut session);
        let exit = pilot.craft.object.position;
        let exit_id = pilot.craft.transit_gate.unwrap();
        pilot.craft.transit_time = 0.0;
        pilot.craft.object.position += Vector::new(2000.0, 0.0);
        session.tick(1);
        let group = session.sectors[source].npcs.convoy(id).unwrap();
        let guide = active_row(&session);
        assert!(guide.targets.is_empty());
        assert_eq!(guide.escort_radius, 0.0);
        if offset > 0.0 {
            assert!(matches!(group.order, Order::Wait));
            assert_eq!(guide.sector, session.sectors[source].sector.name);
            assert_eq!(guide.jumps, 1);
            assert_eq!(guide.waypoint, Some(exit));
            assert!(guide.progress.contains(&guide.sector));
            continue;
        }
        assert_eq!(guide.sector, session.sectors[destination].sector.name);
        assert_eq!(guide.jumps, 0);
        assert_eq!(guide.waypoint, None, "don't point back at the exit");
        assert!(guide.progress.starts_with("Wait for "));
        assert!(matches!(group.order, Order::Gate(position) if position == center));
        for _ in 0..1500 {
            let world = &session.sectors[source].running.world;
            if open && world.entity(id).is_some() {
                assert_eq!(portal(world, gate_id).unwrap().opening_target, 1.0);
            }
            session.tick(1);
            if session.sectors[destination]
                .npcs
                .convoy(id)
                .is_some_and(|group| group.position.distance(exit) > 570.0)
            {
                break;
            }
        }
        assert!(session.sectors[source].npcs.convoy(id).is_none());
        let group = session.sectors[destination].npcs.convoy(id).unwrap();
        assert!(matches!(group.order, Order::Wait));
        assert!(group.position.distance(exit) > 570.0);
        let guide = active_row(&session);
        assert_eq!(guide.targets, [id]);
        assert_eq!(guide.escort_radius, plan.radius);
        assert_eq!(guide.waypoint, job.waypoint);
        assert_eq!(guide.jumps, 0);
        assert!(guide.progress.contains(&plan.route[1].name));

        // A second sweep through the exit cannot advance past the final stop.
        let world = &mut session.sectors[destination].running.world;
        let transport = world.entity_mut(id).and_then(ship_mut).unwrap();
        transport.craft.object.position = exit;
        transport.craft.transit_gate = Some(exit_id);
        transport.craft.transit_time = -0.01;
        session.tick(1);
        session.tick(1);
        assert!(session.sectors[destination].npcs.convoy(id).is_some());
        assert_eq!(convoy_plan(&log(&session).active[0]).state.next, 1);
    }
}

#[test]
fn waiting_transport_keeps_the_gate_open_and_clears_it_before_waiting_again() {
    let mut session = fixture();
    list_tier(&mut session, Difficulty::Hard, 0);
    let (job, id) = launch(&mut session, "escort");
    let source = account(&session).sector;
    let destination = session.sectors.index_of(&job.destination).unwrap();
    let center = convoy_plan(&job).route[0].position;
    let sector = &mut session.sectors[source];
    let world = &mut sector.running.world;
    let gate_id = world
        .portal_ids()
        .find(|&id| portal(world, id).unwrap().object.position == center)
        .unwrap();
    let gate = portal_mut(world, gate_id).unwrap();
    gate.request_exit_opening();
    gate.advance(12.0);
    let (sin, cos) = gate.object.rotation.sin_cos();
    let craft = &mut world.entity_mut(id).and_then(ship_mut).unwrap().craft;
    craft.docked_to = None;
    craft.launching = 0.0;
    craft.object.position = center.add_scaled(Vector::new(-sin, cos), 300.0);
    craft.object.velocity = Vector::ZERO;
    // As on a reload, the order has not been reissued and the pilot is absent.
    sector.npcs.convoy_mut(id).unwrap().order = Order::Wait;
    session.tick(1);
    let sector = &session.sectors[source];
    assert_eq!(
        portal(&sector.running.world, gate_id)
            .unwrap()
            .opening_target,
        1.0
    );
    assert!(matches!(
        sector.npcs.convoy(id).unwrap().order,
        Order::Gate(_)
    ));

    for _ in 0..900 {
        session.tick(1);
        let state = &convoy_plan(&log(&session).active[0]).state;
        if state.next == 1 {
            let group = session.sectors[destination].npcs.convoy(id).unwrap();
            if group.position.distance(state.section_start) > 570.0 && group.order == Order::Wait {
                assert_eq!(account(&session).sector, source);
                return;
            }
        }
    }
    panic!("the transport did not clear the exit");
}

#[test]
fn starter_ambush_guard_stays_with_the_transport_through_the_belt() {
    // Check the belt both with a pilot waiting along the route and
    // with the convoy outside the pilot’s visible area.
    for near in [true, false] {
        let mut session = fixture();
        let (job, id) = launch(&mut session, "ambush");
        let plan = convoy_plan(&job);
        let index = account(&session).sector;
        let sector = &session.sectors[index];
        let group = sector.npcs.convoy(id).unwrap();
        let guard = group.wing_ids().next().unwrap();
        let step = session.catalog.simulation.simulation_step;
        let start = group.position;
        let destination = plan.route[1].position;
        let ambush = Vector::new(-9850.0, 9550.0);
        let mut closest = (f64::INFINITY, 0.0);
        let mut max_distance = 0.0_f64;
        if near {
            ship(&mut session).craft.object.position = ambush;
        }
        for _ in 0..(120.0 / step) as u64 {
            session.tick(1);
            let sector = &session.sectors[index];
            let world = &sector.running.world;
            let ship = world.entity(id).and_then(ship_ref).unwrap();
            let wing = world.entity(guard).and_then(ship_ref).unwrap();
            let position = ship.craft.object.position;
            let gap = position.distance(wing.craft.object.position);
            max_distance = max_distance.max(gap);
            let distance = position.distance(ambush);
            if distance < closest.0 {
                closest = (distance, gap);
            }
        }
        assert!(
            closest.1 < 350.0,
            "Guard {:.0} m away at the ambush point",
            closest.1
        );
        assert!(max_distance < 400.0, "Maximum gap {max_distance:.0} m");
        let group = session.sectors[index].npcs.convoy(id).unwrap();
        assert!(!group.combat);
        let progress = start.distance(destination) - group.position.distance(destination);
        assert!(progress > 10000.0, "Only travelled {progress:.0} m");
    }
}

#[test]
fn escorts_from_successive_boards_share_the_players_departure_queue() {
    let mut session = fixture();
    let origin = accept(&mut session, "escort").origin_position;
    relist(&mut session, 1);
    accept(&mut session, "escort");
    let index = account(&session).sector;
    let launch_tick = session.sectors.tick;
    let rules = &session.catalog.simulation;
    let interval = (rules.flight.station_launch_interval / rules.simulation_step).ceil() as u64;
    session.receive_input(
        1,
        InputPacket {
            tick: launch_tick,
            sequence: 1,
            input: Input {
                launch: true,
                ..Default::default()
            },
            offset: None,
        },
    );
    session.tick(1);
    assert!(ship(&mut session).craft.launching > 0.0);
    let pilot = &mut ship(&mut session).craft;
    pilot.launching = 0.0;
    pilot.object.velocity = Vector::ZERO;
    pilot.object.position = origin + Vector::new(425.0, 0.0);
    session.receive_input(
        1,
        InputPacket {
            tick: launch_tick + 1,
            sequence: 2,
            input: Input::default(),
            offset: None,
        },
    );
    session.tick(1);
    let transports: Vec<_> = log(&session)
        .active
        .iter()
        .rev()
        .map(|job| convoy_plan(job).state.transport.unwrap())
        .collect();
    assert_eq!(transports.len(), 2);
    for elapsed in 2..=interval * 2 + 30 {
        session.tick(1);
        let world = &session.sectors[index].running.world;
        for (slot, &id) in transports.iter().enumerate() {
            let transport = world.entity(id).and_then(ship_ref).unwrap();
            let due = interval * (slot as u64 + 1);
            assert_eq!(
                transport.craft.docked(),
                elapsed < due,
                "slot {slot}, tick {elapsed}"
            );
            if elapsed == due {
                assert!(transport.craft.launching > 0.0);
            }
        }
        assert!(!session.events.iter().any(|event| matches!(event,
            SimulationEvent::CollisionEvent { a, b, .. }
                if transports.contains(a) && transports.contains(b)
        )));
    }
}

#[test]
fn starter_escort_crosses_the_field_and_docks_without_contact() {
    let mut session = fixture();
    let (job, id) = launch(&mut session, "escort");
    let plan = convoy_plan(&job);
    let index = account(&session).sector;
    for _ in 0..(200.0 / session.catalog.simulation.simulation_step) as u64 {
        let world = &session.sectors[index].running.world;
        let transport = world.entity(id).and_then(ship_ref).unwrap();
        let position = transport.craft.object.position;
        let course = (plan.route[0].position - position).normalized();
        let player = ship(&mut session);
        player.craft.object.velocity = Vector::ZERO;
        player.craft.object.position = if position.distance(job.origin_position) < 900.0 {
            position + Vector::new(0.0, 380.0)
        } else {
            position.add_scaled(course, -350.0)
        };
        session.tick(1);
        assert!(
            !session.events.iter().any(|event| matches!(event,
                SimulationEvent::CollisionEvent { a, b, .. } if *a == id || *b == id
            )),
            "Transport made contact near {position:?}"
        );
        if log(&session).active.is_empty() {
            break;
        }
    }
    assert_eq!(log(&session).completed, 1);
}

fn destroy(transport: &mut Ship, by: i64) {
    transport.craft.destroyed_by = Some(by);
    for hull in &mut transport.craft.hulls {
        hull.health = 0.0;
    }
}

#[test]
fn ambush_pays_once_even_if_another_pilot_lands_every_hit() {
    let mut session = fixture();
    let second = dock(&mut session);
    let (job, id) = launch(&mut session, "ambush");
    let sector = account(&session).sector;
    let credits = account(&session).credits;
    let world = &mut session.sectors[sector].running.world;
    let transport = world.entity_mut(id).and_then(ship_mut).unwrap();
    transport.fuel = 0.0;
    session.tick(1);
    assert_eq!(log(&session).active.len(), 1);
    let world = &mut session.sectors[sector].running.world;
    let transport = world.entity_mut(id).and_then(ship_mut).unwrap();
    destroy(transport, second);
    session.tick(1);
    session.tick(1);
    assert!(log(&session).active.is_empty());
    assert_eq!(log(&session).completed, 1);
    assert_eq!(
        account(&session).credits,
        credits + f64::from(job.reward(&session.catalog))
    );
    assert!(session.sectors[sector].npcs.convoy(id).is_none());
}

#[test]
fn leaving_the_ring_pauses_the_escort_and_betrayal_leaves_real_gold() {
    let mut session = fixture();
    let (job, id) = launch(&mut session, "escort");
    let sector = account(&session).sector;
    let credits = account(&session).credits;
    let plan = convoy_plan(&job);
    let home = job.origin_position;
    ship(&mut session).craft.object.position = home + Vector::new(plan.radius + 200.0, 0.0);
    session.tick(1);
    assert!(matches!(
        session.sectors[sector].npcs.convoy(id).unwrap().order,
        Order::Wait
    ));
    ship(&mut session).craft.object.position = home + Vector::new(350.0, 0.0);
    session.tick(1);
    assert!(matches!(
        session.sectors[sector].npcs.convoy(id).unwrap().order,
        Order::Dock { .. }
    ));
    let world = &mut session.sectors[sector].running.world;
    let transport = world.entity_mut(id).and_then(ship_mut).unwrap();
    let gold = manifest(transport);
    assert!(!gold.is_empty());
    assert_eq!(gold.len(), plan.gold);
    destroy(transport, 1);
    session.tick(1);
    assert!(log(&session).active.is_empty());
    assert_eq!(log(&session).completed, 0);
    assert_eq!(account(&session).credits, credits);
    let world = &session.sectors[sector].running.world;
    assert!(gold.iter().all(|id| {
        world
            .entity(*id)
            .is_some_and(|e| e.model.object().price > 0.0)
    }));
}

#[test]
fn canceling_and_expiry_retire_the_convoy_without_spilling_the_manifest() {
    for cancel in [true, false] {
        let mut session = fixture();
        let (job, id) = launch(&mut session, "ambush");
        let sector = account(&session).sector;
        let world = &session.sectors[sector].running.world;
        let cargo = manifest(world.entity(id).and_then(ship_ref).unwrap());
        assert!(!cargo.is_empty());
        if cancel {
            ship(&mut session).craft.docked_to = Some(job.origin);
            session.mission_action(1, "ABANDON", &job.id);
        } else {
            session.accounts.get_mut(&1).unwrap().missions.log.active[0].expires_at = 1;
        }
        session.tick(1);
        assert!(log(&session).active.is_empty());
        let sector = &session.sectors[sector];
        assert!(sector.npcs.convoy(id).is_none());
        assert!(sector.running.world.entity(id).is_none());
        assert!(
            cargo
                .iter()
                .all(|id| sector.running.world.entity(*id).is_none())
        );
    }
}
