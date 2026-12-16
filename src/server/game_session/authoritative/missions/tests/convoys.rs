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
    let start = session.sectors.start;
    let routes = board::routes(&session.sectors.map, start, Vector::ZERO);
    let offset = session.sectors[start].regions.id_offset;
    let local = session.sectors[start]
        .regions
        .procedural
        .map_stations()
        .to_vec();
    for tier in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        list_tier(&mut session, tier, 0);
        let job = offer(&session, "escort");
        let map = &session.sectors.map;
        let saved = serde_json::to_value(&job).unwrap();
        let restored: Mission = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
        let plan = convoy_plan(&restored);
        let row = restored.offer(map, &session.catalog, &routes, Some(Status::default()));
        assert_eq!(row.jumps, job.jumps);
        assert_eq!(row.sector, map.sector(&job.destination).unwrap().name);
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
        for stops in plan.route.windows(2) {
            let index = map.sector_index(&stops[0].sector).unwrap();
            let next = map.sector_index(&stops[1].sector).unwrap();
            let gate = board::routes(map, index, from)[next].unwrap();
            assert_eq!(gate.jumps, 1);
            assert_eq!(gate.first_gate, stops[0].position);
            assert!(stops[0].station.is_none());
            distance += from.distance(gate.first_gate);
            from = gate.arrival;
        }
        let destination = &plan.route[job.jumps];
        assert_ne!(destination.station.unwrap(), job.origin);
        assert_eq!(destination.sector, job.destination);
        if tier == Difficulty::Hard {
            assert_eq!(job.jumps, 1);
            assert_ne!(job.destination, job.origin_sector);
        } else {
            assert_eq!(job.jumps, 0);
            assert_eq!(job.destination, job.origin_sector);
            let distances = local
                .iter()
                .filter(|marker| marker.id + offset != job.origin)
                .map(|marker| marker.position.distance(job.origin_position));
            let nearest = distances.clone().reduce(f64::min).unwrap();
            let farthest = distances.reduce(f64::max).unwrap();
            assert!(nearest < farthest);
            assert_eq!(
                plan.state.total,
                if tier == Difficulty::Easy {
                    nearest
                } else {
                    farthest
                }
            );
        }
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
fn hard_escort_crosses_one_gate_and_docks_with_the_same_transport() {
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
    assert_eq!(route.len(), 2);
    assert!(!raids.is_empty());
    let mut gates = 0;
    let mut waves = 0;
    let mut crossed = false;
    let mut pirates = BTreeSet::new();

    // The fixture moves only the escorting pilot and defeats each group on
    // contact. The transport has to navigate, open the gate and dock itself.
    while !log(&session).active.is_empty() && session.sectors.tick < job.expires_at {
        let plan = convoy_plan(&log(&session).active[0]);
        let stop_index = plan.state.next;
        assert_eq!(plan.state.transport, Some(id));
        assert_eq!(
            session
                .sectors
                .active()
                .flat_map(|sector| sector.npcs.convoys())
                .count(),
            1
        );
        let index = session.sectors.index_of(&route[stop_index].sector).unwrap();
        let sector = &session.sectors[index];
        let group = sector.npcs.convoy(id).unwrap();
        let transport = sector.running.world.entity(id).and_then(ship_ref).unwrap();
        let position = transport.craft.object.position;
        if stop_index > gates {
            assert!(crossed);
            assert_eq!(stop_index, gates + 1);
            // Until the pilot follows, route back to the transport, not the
            // station coordinates in the other sector.
            let guide = active_row(&session);
            assert_eq!(guide.sector, sector.sector.name);
            assert_eq!(guide.jumps, 1);
            assert_eq!(guide.waypoint, Some(route[0].position));
            assert!(guide.progress.starts_with("Rejoin "));
            assert!(guide.targets.is_empty());
            assert_eq!(guide.escort_radius, 0.0);
            assert_eq!(transport.craft.cargo_contents.len(), plan.gold);
            assert_eq!(
                session
                    .sectors
                    .active()
                    .filter(|sector| sector.running.world.entity(id).is_some())
                    .count(),
                1
            );
            gates = stop_index;
            crossed = false;
        }
        if !crossed && transport.craft.transit_time < 0.0 {
            let gate =
                portal(&sector.running.world, transport.craft.transit_gate.unwrap()).unwrap();
            assert!(gate.gate.is_some() && gate.opening > 0.0 && gate.connected.is_some());
            assert_eq!(gate.object.position, route[stop_index].position);
            assert_eq!(gate.destination_sector, route[stop_index + 1].sector);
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
                let course = (route[stop_index].position - position).normalized();
                pilot.craft.object.position = position.add_scaled(course, -360.0);
            } else {
                pilot.craft.object.position = route[stop_index - 1].position;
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

#[test]
fn escort_clears_the_asteroid_gap_between_the_acamas_gates() {
    // Recreate the two-jump contract from before hard escorts became one jump.
    let mut catalog = Catalog::load().unwrap();
    let hard = catalog
        .mission_specs
        .iter_mut()
        .find(|spec| {
            spec.difficulty == Difficulty::Hard && matches!(spec.task, Task::Escort { .. })
        })
        .unwrap();
    hard.jumps = CountRange { min: 2, max: 2 };
    let mut session = AuthoritativeSession::new(18.0, Arc::new(catalog)).unwrap();
    dock(&mut session);
    let start = session.sectors.start;
    let station = 293_003_103;
    let position = session.sectors[start]
        .regions
        .procedural
        .map_stations()
        .iter()
        .find(|marker| marker.id == station)
        .unwrap()
        .position;
    let pilot = ship(&mut session);
    pilot.craft.docked_to = Some(station);
    pilot.craft.object.position = position;
    session.sync_regions(start, None);
    relist(&mut session, 2);
    let job = accept(&mut session, "escort");
    assert_eq!(job.id, "293003103-escort-r2-3");
    let pilot = ship(&mut session);
    pilot.craft.docked_to = None;
    pilot.craft.object.position = job.origin_position + Vector::new(0.0, 400.0);
    session.tick(1);

    // Skip the first route section, keeping both ships and the original mission.
    let plan = convoy_plan(&log(&session).active[0]);
    let id = plan.state.transport.unwrap();
    let entry = plan.route[0].position;
    let target = plan.route[1].position;
    let pilot_id = account(&session).ship_id;
    let world = &mut session.sectors[start].running.world;
    let gate = world
        .portal_ids()
        .find(|&id| portal(world, id).unwrap().object.position == entry)
        .unwrap();
    for ship_id in [pilot_id, id] {
        let craft = &mut world.entity_mut(ship_id).and_then(ship_mut).unwrap().craft;
        craft.docked_to = None;
        craft.launching = 0.0;
        craft.object.position = entry;
        craft.transit_gate = Some(gate);
        craft.transit_time = -0.01;
    }
    session.tick(1);

    // Reproduce the stop between the rocks where this Kestrel used to wait
    // until the deadline despite having an intact engine and a nearby pilot.
    let index = account(&session).sector;
    assert_eq!(session.sectors[index].sector.id, "acamas");
    let gap = Vector::new(1894.0, -1891.0);
    let world = &mut session.sectors[index].running.world;
    for ship_id in [pilot_id, id] {
        let craft = &mut world.entity_mut(ship_id).and_then(ship_mut).unwrap().craft;
        craft.transit_gate = None;
        craft.transit_time = 0.0;
        craft.object.velocity = Vector::ZERO;
        craft.object.position = gap;
        craft.object.rotation = std::f64::consts::FRAC_PI_2;
    }
    session.sectors[index].npcs.convoy_mut(id).unwrap().position = gap;
    ship(&mut session).craft.object.position = gap.add_scaled((gap - target).normalized(), 360.0);
    session.sync_regions(index, None);

    // Advance one steering decision at a time. A detour must eventually
    // bring the transport closer to the next gate.
    let interval = session.catalog.npc_movement.decision_interval;
    let ticks = (interval / session.catalog.simulation.simulation_step).round() as u64;
    for _ in 0..(180.0 / interval) as u64 {
        let sector = &mut session.sectors[index];
        let position = sector
            .running
            .world
            .entity(id)
            .unwrap()
            .model
            .object()
            .position;
        if position.distance(target) + 800.0 < gap.distance(target) {
            return;
        }
        for enemy in sector.npcs.convoy(id).unwrap().wing_ids() {
            sector.running.world.destroy_entity(enemy);
        }
        let pilot = ship(&mut session);
        pilot.craft.object.position = position.add_scaled((position - target).normalized(), 360.0);
        pilot.craft.object.velocity = Vector::ZERO;
        session.tick(ticks);
    }
    panic!("Transport never cleared the rocks");
}
