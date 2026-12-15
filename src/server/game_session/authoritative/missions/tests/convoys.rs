use super::*;
use crate::objects::mission::Convoy;

pub(super) fn convoy_plan(job: &Mission) -> &Convoy {
    let Objective::Convoy(plan) = &job.objective else {
        panic!("Expected a convoy for {}", job.id);
    };
    plan
}

#[test]
fn saved_escorts_guide_the_pilot_through_real_gates_to_another_station() {
    let mut session = fixture();
    let routes = board::routes(&session.sectors.map, session.sectors.start, Vector::ZERO);
    for tier in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        list_tier(&mut session, tier, 0);
        let job = offer(&session, "escort");
        let map = &session.sectors.map;
        let saved = serde_json::to_value(&job).unwrap();
        let restored: Mission = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
        let plan = convoy_plan(&restored);
        let row = restored.offer(map, &session.catalog, &routes, Some(Status::default()));
        assert!(!plan.ambush && plan.radius > 0.0 && !plan.pilot.is_empty());
        assert_eq!(row.item, plan.ship);
        assert_eq!(row.escort_radius, plan.radius);
        assert_eq!(row.escort_pilot, plan.pilot);
        assert!(row.route.is_empty());
        assert_eq!(plan.raiders.len(), plan.raids);
        assert!(plan.raiders.iter().all(|&count| count > 0));
        assert_eq!(plan.route.len(), job.jumps + 1);
        assert_eq!(plan.route[0].sector, job.origin_sector);
        assert_eq!(row.waypoint, Some(plan.route[0].position));
        let mut distance = 0.0;
        let mut from = job.origin_position;
        for leg in plan.route.windows(2) {
            let index = map.sector_index(&leg[0].sector).unwrap();
            let next = map.sector_index(&leg[1].sector).unwrap();
            let gate = board::routes(map, index, from)[next].unwrap();
            assert_eq!(gate.jumps, 1);
            assert_eq!(gate.first_gate, leg[0].position);
            assert!(leg[0].station.is_none());
            distance += from.distance(gate.first_gate);
            from = gate.arrival;
        }
        let destination = &plan.route[job.jumps];
        assert_ne!(destination.station.unwrap(), job.origin);
        assert_eq!(destination.sector, job.destination);
        assert_eq!(
            distance + from.distance(destination.position),
            plan.state.total
        );
    }
    assert_eq!(session.sectors.active().count(), 1);
}

#[test]
fn ambush_loop_uses_distinct_stations_and_only_appears_in_its_sector() {
    let mut session = fixture();
    for tier in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        list_tier(&mut session, tier, 0);
        let job = offer(&session, "ambush");
        let plan = convoy_plan(&job);
        assert!(plan.ambush && plan.route.len() >= 3);
        assert!(
            plan.route
                .iter()
                .all(|stop| stop.sector == job.destination && stop.station != Some(job.origin))
        );
        let stations: BTreeSet<_> = plan.route.iter().filter_map(|stop| stop.station).collect();
        assert_eq!(stations.len(), plan.route.len());
        let local = session.sectors.index_of(&job.destination).unwrap();
        let map = &session.sectors.map;
        let row = |index| {
            let routes = board::routes(map, index, Vector::ZERO);
            job.offer(map, &session.catalog, &routes, Some(Status::default()))
        };
        let guide = row(local);
        assert!(
            guide
                .route
                .iter()
                .copied()
                .eq(plan.route.iter().map(|stop| stop.position))
        );
        assert_eq!(guide.item, plan.ship);
        assert_eq!(guide.escort_radius, 0.0);
        if local != session.sectors.start {
            let remote = row(session.sectors.start);
            assert!(remote.route.is_empty());
            assert_eq!(remote.jumps, job.jumps);
            assert!(remote.waypoint.is_some());
        }
    }
}

#[test]
fn escort_crosses_multiple_gates_and_docks_with_the_same_transport() {
    let mut session = fixture();
    list_tier(&mut session, Difficulty::Hard, 0);
    let job = accept(&mut session, "escort");
    let credits = account(&session).credits;
    let pilot = ship(&mut session);
    pilot.craft.docked_to = None;
    pilot.craft.object.position = job.origin_position + Vector::new(0.0, 400.0);
    session.tick(1);
    let plan = convoy_plan(&log(&session).active[0]);
    let id = plan.state.transport.unwrap();
    let route = plan.route.clone();
    let raids = plan.raiders.clone();
    assert!(route.len() > 2 && !raids.is_empty());
    let mut gates = 0;
    let mut waves = 0;
    let mut crossed = false;
    let mut pirates = BTreeSet::new();

    // The fixture moves only the escorting pilot and defeats each group on
    // contact. The transport has to navigate, open both gates and dock itself.
    while !log(&session).active.is_empty() && session.sectors.tick < job.expires_at {
        let plan = convoy_plan(&log(&session).active[0]);
        let leg = plan.state.next;
        assert_eq!(plan.state.transport, Some(id));
        assert_eq!(
            session
                .sectors
                .active()
                .flat_map(|sector| sector.npcs.convoys())
                .count(),
            1
        );
        let index = session.sectors.index_of(&route[leg].sector).unwrap();
        let sector = &session.sectors[index];
        let group = sector.npcs.convoy(id).unwrap();
        let transport = sector.running.world.entity(id).and_then(ship_ref).unwrap();
        let position = transport.craft.object.position;
        if leg > gates {
            assert!(crossed);
            assert_eq!(leg, gates + 1);
            assert_eq!(transport.craft.cargo_contents.len(), plan.gold);
            assert_eq!(
                session
                    .sectors
                    .active()
                    .filter(|sector| sector.running.world.entity(id).is_some())
                    .count(),
                1
            );
            gates = leg;
            crossed = false;
        }
        if !crossed && transport.craft.transit_time < 0.0 {
            let gate =
                portal(&sector.running.world, transport.craft.transit_gate.unwrap()).unwrap();
            assert!(gate.gate.is_some() && gate.opening > 0.0 && gate.connected.is_some());
            assert_eq!(gate.object.position, route[leg].position);
            assert_eq!(gate.destination_sector, route[leg + 1].sector);
            crossed = true;
        }
        if plan.state.intercepted > waves {
            assert_eq!(plan.state.intercepted, waves + 1);
            let wing = group.wing_ids().collect::<Vec<_>>();
            assert_eq!(wing.len(), raids[waves]);
            for enemy in wing {
                assert!(pirates.insert(enemy));
                session.sectors[index].running.world.destroy_entity(enemy);
            }
            waves += 1;
        }
        let here = account(&session).sector;
        let pilot = ship(&mut session);
        if pilot.craft.transit_time == 0.0 {
            pilot.craft.docked_to = None;
            pilot.craft.object.velocity = Vector::ZERO;
            if here == index {
                let course = (route[leg].position - position).normalized();
                pilot.craft.object.position = position.add_scaled(course, -360.0);
            } else {
                pilot.craft.object.position = route[leg - 1].position;
            }
        }
        session.tick(1);
    }
    assert_eq!(log(&session).completed, 1, "{}", log(&session).notice);
    assert_eq!(gates, route.len() - 1);
    assert_eq!(waves, raids.len());
    assert_eq!(
        account(&session).credits,
        credits + f64::from(job.reward(&session.catalog))
    );
    assert!(session.sectors.active().all(
        |sector| sector.npcs.convoy(id).is_none() && sector.running.world.entity(id).is_none()
    ));
}
