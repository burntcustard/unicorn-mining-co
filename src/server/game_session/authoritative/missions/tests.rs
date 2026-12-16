use super::*;
use crate::specs::missions::CountRange;
use persistence::{open_session, resume, shutdown};
use planning::BOARD_SIZE;

mod convoy_progress;
mod convoys;
mod dispatch;
mod persistence;
mod surveys;

fn fixture() -> AuthoritativeSession {
    let mut session = AuthoritativeSession::new(25.0, Arc::new(Catalog::load().unwrap())).unwrap();
    dock(&mut session);
    session
}

fn dock(session: &mut AuthoritativeSession) -> i64 {
    let player = session.create_account(Instant::now()).unwrap();
    session.play(player);
    let start = session.sectors.start;
    let home = session.sectors[start]
        .regions
        .nearest_station(Vector::ZERO)
        .unwrap();
    let station = session.sectors[start].regions.id_offset + i64::from(home.id);
    let id = session.accounts.get(&player).unwrap().ship_id;
    let ship = session.sectors[start]
        .running
        .world
        .entity_mut(id)
        .and_then(ship_mut)
        .unwrap();
    ship.craft.object.position = home.position;
    ship.craft.docked_to = Some(station);
    session.mission_action(player, "LIST", "");
    player
}

fn account(session: &AuthoritativeSession) -> &Account {
    session.accounts.get(&1).unwrap()
}

fn log(session: &AuthoritativeSession) -> &MissionLog {
    &account(session).missions.log
}

fn ship(session: &mut AuthoritativeSession) -> &mut Ship {
    let pilot = account(session);
    let (index, id) = (pilot.sector, pilot.ship_id);
    session.sectors[index]
        .running
        .world
        .entity_mut(id)
        .and_then(ship_mut)
        .unwrap()
}

fn offers(session: &AuthoritativeSession) -> &[Mission] {
    let pilot = account(session);
    &session.sectors[pilot.sector].station_offers[&pilot.missions.station.unwrap()]
}

fn preview_rows(session: &AuthoritativeSession) -> Vec<MissionOffer> {
    offers(session)
        .iter()
        .map(|job| job.offer(&session.sectors.map, &session.catalog, &[], None))
        .collect()
}

fn board_packet(session: &AuthoritativeSession, rows: &[MissionOffer]) -> Vec<u8> {
    encode_server_control(
        &ServerControl::Missions {
            offers: rows,
            active: &[],
            error: "",
            notice: "",
        },
        &session.catalog.protocol,
    )
    .unwrap()
}

fn advance_to_round(session: &mut AuthoritativeSession, round: u64) {
    let tick = round * (600.0 / session.catalog.simulation.simulation_step).round() as u64;
    session.refresh_station_offers(tick);
    session.sectors.tick = tick;
    for sector in session.sectors.active_mut() {
        sector.running.world.tick = tick;
    }
}

fn relist(session: &mut AuthoritativeSession, round: u64) {
    advance_to_round(session, round);
    session.mission_action(1, "LIST", "");
}

fn list_tier(session: &mut AuthoritativeSession, tier: Difficulty, round: u64) {
    generate_board(session, &[tier], false, round);
}

fn generate_board(
    session: &mut AuthoritativeSession,
    tiers: &[Difficulty],
    starter: bool,
    round: u64,
) {
    let pilot = account(session);
    session.sectors.generate_station_offers(
        pilot.sector,
        pilot.missions.station.unwrap(),
        &session.catalog,
        tiers,
        starter,
        round,
    );
}

fn cargo_ids(session: &mut AuthoritativeSession) -> Vec<i64> {
    manifest(ship(session))
}

fn manifest(ship: &Ship) -> Vec<i64> {
    ship.craft
        .cargo_contents
        .iter()
        .map(CargoObject::id)
        .collect()
}

fn offer(session: &AuthoritativeSession, kind: &str) -> Mission {
    offers(session)
        .iter()
        .find(|job| job.objective.kind() == kind)
        .unwrap()
        .clone()
}

fn accept(session: &mut AuthoritativeSession, kind: &str) -> Mission {
    let job = offer(session, kind);
    session.mission_action(1, "ACCEPT", &job.id);
    assert_eq!(account(session).missions.pending, Some(""), "accept {kind}");
    let active = log(session).active[0].clone();
    assert_eq!(active.id, job.id);
    assert_eq!(
        active.reward(&session.catalog),
        job.reward(&session.catalog)
    );
    active
}

fn arrive(session: &mut AuthoritativeSession, job: &Mission) -> usize {
    let start = account(session).sector;
    let target = session.sectors.index_of(&job.destination).unwrap();
    session.sectors.load(target, Instant::now(), 0).unwrap();
    let id = account(session).ship_id;
    let world = &mut session.sectors[start].running.world;
    world.remove_player(1);
    let entity = world.remove_entity(id).unwrap();
    let world = &mut session.sectors[target].running.world;
    world.wake(entity);
    world.set_player(Player {
        player_number: 1,
        ship_id: id,
        observer_range: 0.0,
    });
    session.accounts.get_mut(&1).unwrap().sector = target;
    let ship = ship(session);
    ship.craft.docked_to = None;
    ship.craft.object.position = job.waypoint.unwrap_or(Vector::ZERO);
    session.sync_regions(target, None);
    target
}

fn dock_delivery(session: &mut AuthoritativeSession, job: &Mission) {
    let target = arrive(session, job);
    let Objective::Deliver { station, .. } = job.objective else {
        unreachable!()
    };
    ship(session).craft.docked_to = Some(session.sectors[target].regions.id_offset + station);
}

fn active_status(session: &AuthoritativeSession) -> Status {
    let pilot = account(session);
    let sector = &session.sectors[pilot.sector];
    let ship = sector
        .running
        .world
        .entity(pilot.ship_id)
        .and_then(ship_ref);
    log(session).active[0].status(ship, sector)
}

fn active_row(session: &AuthoritativeSession) -> MissionOffer {
    let map = &session.sectors.map;
    let routes = board::routes(map, account(session).sector, Vector::ZERO);
    log(session).active[0].offer(map, &session.catalog, &routes, Some(active_status(session)))
}

fn check_reward(session: &mut AuthoritativeSession, job: &Mission) {
    let sector = account(session).sector;
    let credits = account(session).credits;
    let completed = log(session).completed;
    session.update_missions(sector);
    session.update_missions(sector);
    let pilot = account(session);
    assert!(pilot.missions.log.active.is_empty());
    assert_eq!(pilot.missions.log.completed, completed + 1);
    assert_eq!(
        pilot.credits,
        credits + f64::from(job.reward(&session.catalog))
    );
    assert_eq!(
        pilot.missions.log.notice,
        format!("Mission complete +{}$", job.reward(&session.catalog))
    );
}

#[test]
fn only_sectors_with_players_refresh_even_if_other_sectors_are_loaded() {
    let mut session = fixture();
    let start = session.sectors.start;
    let other = dock(&mut session);
    session.leave_world(other, Instant::now());
    let job = accept(&mut session, "bounty");
    let away = arrive(&mut session, &job);
    assert_ne!(away, start);

    advance_to_round(&mut session, 1);
    assert_eq!(session.sectors[away].offer_round, 1);
    assert_eq!(session.sectors[start].offer_round, 0);
    let remaining = &session.sectors[start].station_offers[&job.origin];
    assert_eq!(remaining.len(), BOARD_SIZE - 1);
    let ids: Vec<_> = remaining.iter().map(|job| job.id.clone()).collect();

    // Reopening a board after a cache miss still uses the last occupied round.
    session.sectors[start].station_offers.clear();
    session.play(other);
    session.mission_action(other, "LIST", "");
    assert!(
        session.sectors[start].station_offers[&job.origin]
            .iter()
            .map(|job| &job.id)
            .eq(&ids)
    );
    advance_to_round(&mut session, 2);
    session.mission_action(other, "LIST", "");
    assert_eq!(session.sectors[start].offer_round, 2);
    assert_eq!(
        session.sectors[start].station_offers[&job.origin].len(),
        BOARD_SIZE
    );
}

#[test]
fn pilots_can_empty_a_board_and_cannot_relist_cancelled_work() {
    let mut session = fixture();
    let jobs = offers(&session).to_vec();
    for (i, job) in jobs.iter().enumerate() {
        let pilot = if i == 0 { 1 } else { dock(&mut session) };
        session.mission_action(pilot, "ACCEPT", &job.id);
        assert_eq!(
            session.accounts.get(&pilot).unwrap().missions.log.active[0].id,
            job.id
        );
        assert_eq!(offers(&session).len(), jobs.len() - 1 - i);
    }
    session.mission_action(1, "ABANDON", &jobs[0].id);
    // Older checkpoints can have claimed IDs without a saved board.
    let start = session.sectors.start;
    session.sectors[start].station_offers.clear();
    session.mission_action(1, "LIST", "");
    assert!(offers(&session).is_empty());
    relist(&mut session, 1);
    assert_eq!(offers(&session).len(), jobs.len());
    assert!(
        offers(&session)
            .iter()
            .all(|m| jobs.iter().all(|old| old.id != m.id))
    );
    assert_eq!(
        session.accounts.get(&2).unwrap().missions.log.active[0].id,
        jobs[1].id
    );
}

#[cfg(feature = "test-fixtures")]
#[test]
fn a_failed_send_keeps_the_notice_until_retry() {
    let session = fixture();
    let (sectors, catalog) = (&session.sectors, &session.catalog);
    let ship = account(&session).ship_id;
    let mut board = MissionBoard::default();
    let notice = "Delivery failed.";
    board.log.notice = notice.into();
    for (buffered, expected) in [(MAX_SOCKET_BUFFER, notice), (0, "")] {
        let mut socket = crate::websocket::FixtureSocket::new();
        socket.set_buffered_bytes(buffered);
        board.refresh_active();
        board.send(&socket.socket(), sectors, sectors.start, ship, catalog);
        assert_eq!(board.log.notice, expected);
    }
}

#[cfg(feature = "test-fixtures")]
#[test]
fn an_open_board_receives_claims_and_generates_the_next_round_only_on_list() {
    use crate::websocket::FixtureSocket;
    let mut session = fixture();
    let jobs = offers(&session).to_vec();
    let other = dock(&mut session);
    let mut socket = FixtureSocket::new();
    session.accounts.get_mut(&1).unwrap().socket = Some(Client {
        id: ClientId(1),
        socket: socket.socket(),
    });
    let received = |socket: &mut FixtureSocket, session: &AuthoritativeSession| {
        let packet = board_packet(session, &preview_rows(session));
        let mut found = false;
        socket.drain(|data| found |= data == packet);
        found
    };
    session.mission_action(1, "LIST", "");
    assert!(received(&mut socket, &session));
    for job in &jobs[..3] {
        session.mission_action(other, "ACCEPT", &job.id);
    }
    session.sectors.tick = (600.0 / session.catalog.simulation.simulation_step).round() as u64 - 2;
    session.tick(1);
    assert_eq!(offers(&session).len(), jobs.len() - 3);
    assert!(received(&mut socket, &session));
    session.mission_action(1, "ACCEPT", &jobs[2].id);
    assert!(log(&session).active.is_empty() && cargo_ids(&mut session).is_empty());
    session.tick(1);
    session.tick(1);
    let start = session.sectors.start;
    assert!(session.sectors[start].station_offers.is_empty());
    session.mission_action(1, "ACCEPT", &jobs[4].id);
    assert!(session.sectors[start].station_offers.is_empty());
    session.mission_action(1, "LIST", "");
    assert_eq!(offers(&session).len(), jobs.len());
    assert!(received(&mut socket, &session));
    session.mission_action(1, "ACCEPT", &jobs[4].id);
    assert!(log(&session).active.is_empty());
    let other = session.accounts.get(&other).unwrap();
    assert_eq!(other.missions.log.active.len(), 3);
}

#[test]
fn posted_jobs_respect_station_profiles_and_have_reachable_destinations() {
    use Difficulty::*;
    let mut session = fixture();
    let start = session.sectors.start;
    let routes = board::routes(
        &session.sectors.map,
        start,
        offers(&session)[0].origin_position,
    );
    let mut mixed = false;
    for round in 0..32 {
        for (tiers, starter) in [
            (&[Easy, Medium][..], true),
            (planning::profile(round), false),
            (&[Hard], false),
        ] {
            generate_board(&mut session, tiers, starter, round.into());
            let jobs = offers(&session);
            let rows = preview_rows(&session);
            board_packet(&session, &rows);
            assert_eq!(jobs.len(), BOARD_SIZE);
            let mut ids = BTreeSet::new();
            if starter {
                assert!(jobs.iter().any(|job| job.difficulty() == Easy));
            } else {
                mixed |= jobs
                    .iter()
                    .any(|job| job.difficulty() != jobs[0].difficulty());
            }
            for (job, row) in jobs.iter().zip(rows) {
                assert_eq!(row.id, job.id);
                assert!(ids.insert(row.id));
                let map = &session.sectors.map;
                let target = map.sector_index(&job.destination).unwrap();
                let route = routes[target].unwrap();
                assert!(map.enabled.contains(&job.destination));
                assert!(tiers.contains(&job.difficulty()));
                assert_eq!(row.sector, map.sectors[target].name);
                assert_eq!(row.jumps, route.jumps);
                let spec = job.spec(&session.catalog);
                assert_eq!(row.minutes_left, spec.time_limit_minutes);
                if let Task::Clear { max_asteroids } = spec.task {
                    let Objective::Clear { required, .. } = job.objective else {
                        unreachable!()
                    };
                    assert!((1..=max_asteroids).contains(&required));
                }
                assert_eq!(row.reward, job.reward(&session.catalog));
                assert!(!row.can_complete && row.waypoint.is_none());
                if let Objective::Deliver { shipment, raid, .. } = &job.objective {
                    assert_eq!(row.cargo_slots, shipment.slots);
                    assert_eq!(row.item, shipment.item);
                    assert_eq!(*raid, shipment.risk_premium > 0);
                    assert!(!raid || job.jumps > 0);
                }
                if let Objective::Survey {
                    arrival,
                    distance,
                    targets,
                    positions,
                    ore_targets,
                    ..
                } = &job.objective
                {
                    assert_eq!(*arrival, route.arrival);
                    assert_eq!(
                        *distance,
                        job.waypoint.unwrap().distance(*arrival).round() as u32
                    );
                    assert!(targets.is_empty() && positions.is_empty() && ore_targets.is_empty());
                }
            }
        }
    }
    assert!(mixed);
    assert_eq!(session.sectors.active().count(), 1);
}

#[test]
fn a_missing_local_survey_field_uses_another_allowed_tier_before_repeating_a_job() {
    let mut session = fixture();
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Survey { distance, .. } = &mut spec.task
            && spec.difficulty == Difficulty::Easy
        {
            *distance = CountRange { min: 1, max: 1 };
        }
    }
    generate_board(
        &mut session,
        &[Difficulty::Easy, Difficulty::Medium],
        true,
        0,
    );
    let kinds: BTreeSet<_> = offers(&session)
        .iter()
        .map(|m| m.objective.kind())
        .collect();
    assert_eq!(kinds.len(), BOARD_SIZE);
    assert_eq!(offer(&session, "survey").difficulty(), Difficulty::Medium);
}

#[test]
fn quantities_and_risk_vary_across_rounds_but_replay_for_the_same_board() {
    let mut session = fixture();
    // Give each generator the same small range, independent of authored quantities.
    let range = CountRange { min: 2, max: 4 };
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        match &mut spec.task {
            Task::Fetch { minerals, .. } => {
                minerals.truncate(1);
                minerals[0].item_count = range;
            }
            Task::Delivery { shipments, .. } => {
                shipments.truncate(1);
                shipments[0].slots = range;
            }
            Task::Survey {
                asteroid_count,
                pirate_chance,
                ..
            } => {
                spec.jumps = CountRange { min: 0, max: 1 };
                *asteroid_count = range;
                *pirate_chance = 0.5;
            }
            _ => {}
        }
    }
    let mut orders = BTreeSet::new();
    let mut loads = BTreeSet::new();
    let mut scans = BTreeSet::new();
    let mut risks = BTreeSet::new();
    let mut trips = BTreeSet::new();
    let mut fields = BTreeSet::new();
    for round in 0..32 {
        list_tier(&mut session, Difficulty::Medium, round);
        let posted = serde_json::to_value(offers(&session)).unwrap();
        list_tier(&mut session, Difficulty::Medium, round);
        assert_eq!(serde_json::to_value(offers(&session)).unwrap(), posted);
        for job in offers(&session) {
            match &job.objective {
                Objective::Fetch { required, .. } => {
                    orders.insert(*required);
                }
                Objective::Deliver { shipment, .. } => {
                    loads.insert(shipment.slots);
                }
                Objective::Survey {
                    required,
                    distance,
                    risk,
                    raid,
                    ..
                } => {
                    assert_eq!(risk, raid);
                    scans.insert(*required);
                    risks.insert(*risk);
                    trips.insert(job.jumps);
                    fields.insert(*distance);
                }
                _ => {}
            }
        }
    }
    let expected = (range.min..=range.max).collect::<BTreeSet<_>>();
    assert_eq!(orders, expected);
    assert_eq!(loads, expected);
    assert_eq!(scans, expected);
    assert_eq!(risks, BTreeSet::from([false, true]));
    assert_eq!(trips, BTreeSet::from([0, 1]));
    assert!(fields.len() > 1);
}

#[test]
fn all_objectives_expire_on_their_own_world_tick_without_payment() {
    let mut catalog = Catalog::load().unwrap();
    for spec in &mut catalog.mission_specs {
        spec.time_limit_minutes = if matches!(spec.task, Task::Delivery { .. }) {
            2
        } else {
            4
        };
    }
    let mut session = AuthoritativeSession::new(25.0, Arc::new(catalog)).unwrap();
    dock(&mut session);
    let start = session.sectors.start;
    let minute = (60.0 / session.catalog.simulation.simulation_step).round() as u64;
    let credits = account(&session).credits;
    session.sectors[start].running.world.tick = 37;
    let kinds = ["fetch", "bounty", "survey", "clear", "escort", "ambush"];
    for kind in kinds {
        let job = accept(&mut session, kind);
        assert_eq!(job.expires_at, 37 + 4 * minute);
    }
    let job = accept(&mut session, "delivery");
    assert_eq!(job.expires_at, 37 + 2 * minute);
    session.sectors[start].running.world.tick = job.expires_at - 1;
    session.update_missions(start);
    assert_eq!(log(&session).active.len(), kinds.len() + 1);
    assert_eq!(job.status(None, &session.sectors[start]).minutes_left, 1);
    assert!(!cargo_ids(&mut session).is_empty());
    session.sectors[start].running.world.tick += 1;
    session.update_missions(start);
    assert!(cargo_ids(&mut session).is_empty());
    assert_eq!(log(&session).active.len(), kinds.len());
    assert!(!log(&session).notice.is_empty());
    session.sectors[start].running.world.tick = 37 + 4 * minute;
    session.update_missions(start);
    assert!(log(&session).active.is_empty());
    assert_eq!(log(&session).completed, 0);
    assert_eq!(account(&session).credits, credits);
}

#[test]
fn reconnect_expires_cargo_and_gives_undated_saves_a_full_timer() {
    let mut session = fixture();
    let start = session.sectors.start;
    let cargo = accept(&mut session, "delivery");
    let survey = accept(&mut session, "survey");
    session.accounts.get_mut(&1).unwrap().missions.log.active[0].expires_at = 0;
    session.leave_world(1, Instant::now());
    session.sectors[start].running.world.tick = cargo.expires_at;
    session.play(1);
    let remaining = &log(&session).active;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, survey.id);
    assert_eq!(
        remaining[0].expires_at,
        cargo.expires_at + survey.expires_at
    );
    assert!(cargo_ids(&mut session).is_empty());
}

#[test]
fn tracking_and_cancelling_bulk_freight_away_from_home_preserves_other_cargo() {
    let mut session = fixture();
    relist(&mut session, 2);
    let bulk = offer(&session, "delivery");
    let slots = bulk
        .offer(&session.sectors.map, &session.catalog, &[], None)
        .cargo_slots;
    for space in [0, slots - 1] {
        ship(&mut session).cargo_space = space;
        session.mission_action(1, "ACCEPT", &bulk.id);
        assert!(log(&session).active.is_empty());
        assert!(cargo_ids(&mut session).is_empty());
    }
    ship(&mut session).cargo_space = slots;
    let bulk = accept(&mut session, "delivery");
    assert_eq!(account(&session).missions.deliveries().count(), slots);
    ship(&mut session).cargo_space = 12;
    relist(&mut session, 0);
    let survey = accept(&mut session, "survey");
    let express = accept(&mut session, "delivery");
    let Objective::Deliver { ref items, .. } = express.objective else {
        unreachable!()
    };
    assert_eq!(
        account(&session).missions.deliveries().count(),
        slots + items.len()
    );
    dock_delivery(&mut session, &express);
    session.mission_action(1, "LIST", "");
    assert_eq!(log(&session).active.len(), 3);
    session.mission_action(1, "TRACK", &bulk.id);
    assert_eq!(log(&session).active[0].id, bulk.id);
    session.mission_action(1, "ABANDON", &bulk.id);
    assert_eq!(log(&session).active[0].id, express.id);
    assert_eq!(cargo_ids(&mut session), *items);
    session.mission_action(1, "ABANDON", &express.id);
    assert!(cargo_ids(&mut session).is_empty());
    assert_eq!(log(&session).active[0].id, survey.id);
    session.mission_action(1, "ABANDON", &survey.id);
    assert!(log(&session).active.is_empty());
    assert_eq!(log(&session).completed, 0);
}

#[test]
fn only_a_docked_pilot_can_accept_a_listed_job() {
    let mut session = fixture();
    session.mission_action(1, "ACCEPT", "invented");
    assert!(log(&session).active.is_empty());
    ship(&mut session).craft.docked_to = None;
    let id = offer(&session, "fetch").id;
    session.mission_action(1, "ACCEPT", &id);
    assert!(log(&session).active.is_empty());
}

fn add_gold(session: &mut AuthoritativeSession, job: &Mission) -> Vec<i64> {
    let Objective::Fetch { required, .. } = job.objective else {
        unreachable!()
    };
    let mut ids = Vec::new();
    let mut cargo = vec![];
    // The first three drops are unrecorded, another player's, and a different resource.
    for i in 0..required + 3 {
        let id = 500 + i as i64;
        let mut item = Item::new(
            id,
            if i == 2 { "opal" } else { "gold" },
            ObjectProperties::default(),
            &session.catalog,
        )
        .unwrap();
        item.object.mined = true;
        cargo.push(CargoObject::Item(Box::new(item)));
        if i > 0 {
            session.events.push(SimulationEvent::ItemMined {
                asteroid_id: 5,
                source_id: 5,
                item_id: id,
                by: if i == 1 { 2 } else { 1 },
            });
        }
        if i >= 3 {
            ids.push(id);
        }
    }
    ship(session).craft.cargo_contents = cargo;
    session.update_missions(account(session).sector);
    session.events.clear();
    ids
}

#[test]
fn mining_route_follows_the_next_stop_and_cancel_preserves_the_pilots_cargo() {
    let mut session = fixture();
    let start = session.sectors.start;
    let survey = accept(&mut session, "survey");
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Fetch { minerals, .. } = &mut spec.task {
            minerals.truncate(1);
        }
    }
    list_tier(&mut session, Difficulty::Medium, 1);
    let job = accept(&mut session, "fetch");
    let outbound = active_row(&session);
    assert!(outbound.jumps > 0);
    assert!(
        session.sectors[start]
            .sector
            .gate_sites
            .iter()
            .any(|gate| Some(gate.position) == outbound.waypoint)
    );
    let target = arrive(&mut session, &job);
    let local = active_row(&session);
    assert_eq!(local.sector, session.sectors[target].sector.name);
    assert_eq!(local.jumps, 0);
    assert!(local.waypoint.is_some());
    assert_eq!(local.waypoint, job.waypoint);
    let ore = add_gold(&mut session, &job);
    let home = active_row(&session);
    assert_eq!(home.sector, session.sectors[start].sector.name);
    assert_eq!(home.jumps, outbound.jumps);
    assert_eq!(home.difficulty, local.difficulty);
    assert_eq!(home.reward, local.reward);
    assert!(
        session.sectors[target]
            .sector
            .gate_sites
            .iter()
            .any(|g| Some(g.position) == home.waypoint)
    );

    arrive(&mut session, &survey);
    let craft = &mut ship(&mut session).craft;
    craft.object.position = job.origin_position;
    craft.docked_to = Some(job.origin);
    session.sync_regions(start, None);
    let credits = account(&session).credits;
    session.mission_action(1, "TRACK", &survey.id);
    session.mission_action(1, "ABANDON", &job.id);
    let pilot = account(&session);
    assert_eq!(pilot.missions.log.completed, 0);
    assert_eq!(pilot.missions.log.active.len(), 1);
    assert_eq!(pilot.missions.log.active[0].id, survey.id);
    assert_eq!(pilot.credits, credits);
    let cargo = cargo_ids(&mut session);
    assert!(ore.iter().all(|id| cargo.contains(id)));
}

#[test]
fn stored_ore_stays_eligible_when_old_floating_drops_are_forgotten() {
    let mut session = fixture();
    let job = accept(&mut session, "fetch");
    let ore = add_gold(&mut session, &job);
    let original = account(&session).ship_id;
    session.accounts.get_mut(&1).unwrap().credits = 100_000.0;
    session.hangar_action(1, "BUY", 0, "mustang");
    assert_ne!(account(&session).ship_id, original);
    session.events = (1000..1300)
        .map(|item_id| SimulationEvent::ItemMined {
            asteroid_id: 5,
            source_id: 5,
            by: 1,
            item_id,
        })
        .collect();
    session.update_missions(session.sectors.start);
    let Objective::Fetch { mined, .. } = &log(&session).active[0].objective else {
        unreachable!()
    };
    assert!(ore.iter().all(|id| mined.contains(id)));
    assert!(!mined.contains(&1000));
    session.hangar_action(1, "PILOT", original, "");
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 1);
}

#[test]
fn fetch_completes_once_via_trade_or_button_with_the_same_credits_and_inventory() {
    for via_trade in [false, true] {
        let mut session = fixture();
        let job = accept(&mut session, "fetch");
        let credits = account(&session).credits;
        let ids = add_gold(&mut session, &job);
        let (partial, remaining) = ids.split_at(ids.len() / 2);
        let start = session.sectors.start;
        let station = job.origin;
        session.update_missions(start);
        assert_eq!(
            account(&session).credits,
            credits,
            "docking alone does not complete"
        );
        ship(&mut session).craft.docked_to = Some(station + 1);
        session.mission_action(1, "COMPLETE", &job.id);
        assert_eq!(log(&session).completed, 0);
        ship(&mut session).craft.docked_to = Some(station);
        let last = ship(&mut session).craft.cargo_contents.pop().unwrap();
        session.mission_action(1, "COMPLETE", &job.id);
        assert_eq!(log(&session).completed, 0);
        ship(&mut session).craft.cargo_contents.push(last);
        session.dock(
            1,
            DockAction::Sell {
                object_ids: vec![ids[0], ids[0]],
            },
            1,
        );
        assert_eq!(account(&session).credits, credits, "rejected sale");
        session.dock(
            1,
            DockAction::Sell {
                object_ids: partial.to_vec(),
            },
            2,
        );
        let active = &log(&session).active[0];
        assert!(matches!(active.objective, Objective::Fetch { sold, .. } if sold == partial.len()));
        let status = active_status(&session);
        assert!(status.ready);
        assert_eq!(status.collected, remaining.len());
        let row = active_row(&session);
        assert_eq!(row.waypoint, Some(job.origin_position));
        assert!(row.can_complete);
        if via_trade {
            session.dock(
                1,
                DockAction::Sell {
                    object_ids: remaining.to_vec(),
                },
                3,
            );
        } else {
            session.mission_action(1, "COMPLETE", &job.id);
        }
        session.mission_action(1, "COMPLETE", &job.id);
        let price = session.catalog.item_specs["gold"].price.unwrap();
        assert_eq!(
            account(&session).credits,
            credits + price * ids.len() as f64 + f64::from(job.reward(&session.catalog))
        );
        assert_eq!(log(&session).completed, 1);
        assert!(log(&session).active.is_empty());
        assert_eq!(cargo_ids(&mut session), [500, 501, 502]);
    }
}

#[test]
fn accepting_a_requisition_preserves_the_quoted_quantity_and_per_jump_pay() {
    let mut session = fixture();
    let spec = Arc::make_mut(&mut session.catalog)
        .mission_specs
        .iter_mut()
        .find(|s| s.difficulty == Difficulty::Hard && matches!(s.task, Task::Fetch { .. }))
        .unwrap();
    spec.reward = crate::specs::missions::Reward::Unicredits {
        amount: 123,
        per_jump: 2,
    };
    let Task::Fetch { minerals, .. } = &mut spec.task else {
        unreachable!()
    };
    minerals.retain(|mineral| mineral.item == "opal");
    spec.jumps = CountRange { min: 2, max: 2 };
    minerals[0].jumps = Some(CountRange { min: 1, max: 1 });
    minerals[0].item_count = CountRange { min: 7, max: 7 };
    list_tier(&mut session, Difficulty::Hard, 0);
    let posted = offer(&session, "fetch");
    let row = posted.offer(&session.sectors.map, &session.catalog, &[], None);
    assert_eq!((row.jumps, row.reward), (1, 125));
    let job = accept(&mut session, "fetch");
    assert!(
        matches!(job.objective, Objective::Fetch { required: 7, resource, .. } if resource == session.catalog.item_specs["opal"].resource)
    );
    assert_eq!(active_row(&session).reward, row.reward);
}

#[test]
fn deliveries_require_every_issued_item_at_the_exact_station() {
    let mut session = fixture();
    let job = accept(&mut session, "delivery");
    let id = account(&session).missions.deliveries().next().unwrap();
    session.dock(
        1,
        DockAction::Sell {
            object_ids: vec![id, id],
        },
        1,
    );
    assert_eq!(ship(&mut session).craft.cargo_contents[0].id(), id);
    assert_eq!(log(&session).active[0].id, job.id);
    session.mission_action(1, "ABANDON", &job.id);
    assert!(ship(&mut session).craft.cargo_contents.is_empty());
    assert!(log(&session).active.is_empty());
    relist(&mut session, 1);
    let job = accept(&mut session, "delivery");
    let Objective::Deliver {
        ref items,
        ref shipment,
        ..
    } = job.objective
    else {
        unreachable!()
    };
    assert_ne!(items[0], id);
    assert_eq!(items.len(), shipment.slots);
    // Try the issuing station while it is still loaded and the hold is full.
    let before = account(&session).credits;
    assert!(!active_status(&session).ready);
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(cargo_ids(&mut session), *items);
    dock_delivery(&mut session, &job);
    let target = account(&session).sector;
    assert!(active_status(&session).ready);
    let missing = ship(&mut session).craft.cargo_contents.pop().unwrap();
    session.update_missions(target);
    session.mission_action(1, "COMPLETE", &job.id);
    assert!(!active_status(&session).ready);
    assert_eq!(account(&session).credits, before);
    ship(&mut session).craft.cargo_contents.push(missing);
    session.update_missions(target);
    session.mission_action(1, "COMPLETE", &job.id);
    session.mission_action(1, "COMPLETE", &job.id);
    assert!(log(&session).active.is_empty());
    assert_eq!(
        account(&session).credits,
        before
            + session.catalog.item_specs[&shipment.item].price.unwrap() * items.len() as f64
            + f64::from(job.total_reward(&session.catalog, shipment.bonus_percent))
    );
    assert!(ship(&mut session).craft.cargo_contents.is_empty());
}

#[cfg(feature = "test-fixtures")]
#[test]
fn a_survey_prices_the_field_average_and_keeps_its_terms_after_interception() {
    let mut session = fixture();
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Survey { pirate_chance, .. } = &mut spec.task {
            *pirate_chance = 1.0;
        }
    }
    list_tier(&mut session, Difficulty::Hard, 0);
    let job = offer(&session, "survey");
    let Objective::Survey {
        required,
        ref targets,
        distance,
        ..
    } = job.objective
    else {
        unreachable!()
    };
    let site = job.waypoint.unwrap();
    let map = &session.sectors.map;
    let catalog = &session.catalog;
    let index = map.sector_index(&job.destination).unwrap();
    let sector = &map.sectors[index];
    assert!(targets.is_empty());
    let mut regions =
        crate::simulation::region_manager::RegionManager::new(sector.seed, catalog, Some(sector));
    let field = regions
        .fields(site, 1.0)
        .into_iter()
        .find(|f| f.position == site)
        .unwrap();
    let rocks = regions.field_asteroids(&field);
    let total: usize = rocks
        .iter()
        .map(|rock| {
            if rock.point_count == 0 {
                crate::simulation::asteroid_geometry::point_count_for(
                    rock.radius,
                    catalog.region_generation.asteroid_point_count_scale,
                )
            } else {
                rock.point_count as usize
            }
        })
        .sum();
    let sides = (total as f64 / rocks.len() as f64 * required as f64).round() as usize;
    let Task::Survey { rates, .. } = &job.spec(catalog).task else {
        unreachable!()
    };
    let price = job.spec(catalog).payout(job.jumps)
        + (distance * rates.per_km + 500) / 1_000
        + required as u32 * rates.per_asteroid
        + sides as u32 * rates.per_side
        + rates.risk_premium;
    let preview = job.offer(map, catalog, &[], None);
    assert_eq!(preview.reward, price);
    session.mission_action(1, "ACCEPT", &job.id);
    assert_eq!(arrive(&mut session, &job), index);
    let socket = crate::websocket::FixtureSocket::new();
    session.accounts.get_mut(&1).unwrap().socket = Some(Client {
        id: ClientId(1),
        socket: socket.socket(),
    });
    session.prepare_npc_players(index);
    assert_eq!(session.npc_players[0].mission_raid, Some(site));
    session.run_npcs(index, NpcPhase::Dispatch);

    let map = &session.sectors.map;
    let mut board = MissionBoard::default();
    let saved = serde_json::to_vec(log(&session)).unwrap();
    board.restore(
        serde_json::from_slice(&saved).unwrap(),
        map,
        &session.catalog,
    );
    assert_eq!(board.mission_raid(&job.destination, map, site), None);
    assert_eq!(board.log.active[0].reward(&session.catalog), price);
}

#[test]
fn local_survey_keeps_its_accepted_terms_when_reloaded_after_a_catalog_change() {
    let mut session = fixture();
    let tier = Difficulty::Medium;
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Survey { pirate_chance, .. } = &mut spec.task {
            spec.jumps = CountRange { min: 0, max: 0 };
            *pirate_chance = 1.0;
        }
    }
    list_tier(&mut session, tier, 0);
    let job = accept(&mut session, "survey");
    assert_eq!(job.jumps, 0);
    assert_eq!(job.difficulty(), tier);
    let saved = serde_json::to_value(log(&session)).unwrap();
    let mut changed = (*session.catalog).clone();
    for spec in &mut changed.mission_specs {
        spec.time_limit_minutes = 1;
        spec.reward = crate::specs::missions::Reward::Unicredits {
            amount: 1,
            per_jump: 0,
        };
        if let Task::Survey {
            range,
            pirate_chance,
            asteroid_count,
            ..
        } = &mut spec.task
        {
            *range = 5;
            *pirate_chance = 0.0;
            *asteroid_count = CountRange { min: 1, max: 1 };
        }
    }
    let map = &session.sectors.map;
    let mut board = MissionBoard::default();
    board.restore(
        serde_json::from_value(saved.clone()).unwrap(),
        map,
        &changed,
    );
    assert_eq!(serde_json::to_value(&board.log).unwrap(), saved);
    assert_eq!(
        board.log.active[0].reward(&changed),
        job.reward(&session.catalog)
    );
    assert_eq!(
        board.mission_raid(&job.destination, map, job.origin_position),
        job.waypoint
    );
}

#[test]
fn survey_requires_the_center_then_scans_then_a_return_to_the_issuer() {
    let mut session = fixture();
    let survey = accept(&mut session, "survey");
    let site = survey.waypoint.unwrap();
    let target = arrive(&mut session, &survey);
    let credits = account(&session).credits;
    let Objective::Survey { range, .. } = survey.objective else {
        unreachable!()
    };
    for (offset, expected) in [(0.1, false), (0.0, true)] {
        ship(&mut session).craft.object.position =
            site + Vector::new(f64::from(range) + offset, 0.0);
        session.update_missions(target);
        assert!(matches!(log(&session).active[0].objective,
            Objective::Survey { arrived, scanned: 0, .. } if arrived == expected
        ));
    }
    ship(&mut session).craft.object.position = survey.origin_position;
    ship(&mut session).craft.docked_to = Some(survey.origin);
    session.sync_regions(target, None);
    session.mission_action(1, "COMPLETE", &survey.id);
    assert_eq!(account(&session).credits, credits);
    let mission = &mut session.accounts.get_mut(&1).unwrap().missions.log.active[0];
    if let Objective::Survey {
        scanned, required, ..
    } = &mut mission.objective
    {
        *scanned = *required;
    }
    let row = active_row(&session);
    assert_eq!(row.waypoint, Some(survey.origin_position));
    assert!(row.can_complete);
    session.update_missions(target);
    assert_eq!(account(&session).credits, credits);
    session.mission_action(1, "COMPLETE", &survey.id);
    assert_eq!(
        account(&session).credits,
        credits + f64::from(survey.reward(&session.catalog))
    );
}

#[test]
fn clearance_keeps_its_lane_and_count_until_the_last_spare_is_lost() {
    let mut session = fixture();
    let job = accept(&mut session, "clear");
    let start = session.sectors.start;
    let credits = account(&session).credits;
    let Objective::Clear {
        endpoints,
        required,
        targets,
        ..
    } = &job.objective
    else {
        unreachable!()
    };
    let mut lost = BTreeSet::new();
    let mut mined = targets[0];
    loop {
        assert!(lost.insert(mined));
        session.sectors[start].running.world.remove_entity(mined);
        session.sectors[start].regions.restore_removal(mined);
        session.events = vec![SimulationEvent::AsteroidDestroyed {
            asteroid_id: mined,
            source_id: mined,
            by: 2,
            debris: false,
            contents: Vec::new(),
        }];
        session.update_missions(start);
        let Some(active) = log(&session).active.first() else {
            break;
        };
        assert_eq!(active.id, job.id);
        assert_eq!(active.waypoint, job.waypoint);
        assert_eq!(active.reward, job.reward);
        assert_eq!(active.expires_at, job.expires_at);
        let Objective::Clear {
            endpoints: route,
            required: count,
            targets: remaining,
            spares,
            ..
        } = &active.objective
        else {
            unreachable!()
        };
        assert_eq!(route, endpoints);
        assert_eq!(count, required);
        assert_eq!(remaining.len(), *required);
        assert!(targets[1..].iter().all(|id| remaining.contains(id)));
        assert_eq!(spares.len(), 1);
        mined = spares[0].0;
        assert!(remaining.contains(&mined));
    }
    assert!(lost.len() > 1);
    assert!(!log(&session).notice.is_empty());
    assert_eq!(account(&session).credits, credits);
    assert_eq!(log(&session).completed, 0);
}

#[test]
fn clearing_counts_personal_destructions() {
    let mut session = fixture();
    let clear = accept(&mut session, "clear");
    ship(&mut session).craft.docked_to = None;
    let Objective::Clear {
        ref targets,
        required,
        ..
    } = clear.objective
    else {
        unreachable!()
    };
    let destroyed = |by, source_id| SimulationEvent::AsteroidDestroyed {
        asteroid_id: source_id,
        source_id,
        by,
        debris: false,
        contents: Vec::new(),
    };
    session.events = targets[..required - 1]
        .iter()
        .map(|id| destroyed(1, *id))
        .collect();
    session.events.push(destroyed(2, targets[required - 1]));
    session.events.push(destroyed(1, 0));
    session.update_missions(session.sectors.start);
    assert!(!log(&session).active.is_empty());
    session.events = vec![destroyed(1, targets[required - 1])];
    check_reward(&mut session, &clear);
}

#[test]
fn older_field_surveys_keep_their_scans_and_remaining_targets() {
    let session = fixture();
    let job = offer(&session, "survey");
    let mut saved = serde_json::to_value(&job).unwrap();
    saved["objective"] = serde_json::json!({"FieldSurvey":{
        "arrived": true, "required": 4, "scanned": 2, "targets": [123, 456]
    }});
    let mut restored: Mission = serde_json::from_value(saved).unwrap();
    restored.restore_site(&session.sectors.map, &session.catalog);
    assert_eq!(restored.waypoint, job.waypoint);
    let Objective::Survey {
        arrived,
        scanned,
        required,
        targets,
        distance,
        coverage,
        ..
    } = restored.objective
    else {
        unreachable!()
    };
    assert!(arrived);
    assert_eq!((scanned, required), (2, 4));
    assert_eq!(targets, [123, 456]);
    assert!(distance > 0);
    assert_eq!(coverage.percent(), None);
}

#[test]
fn old_dispatches_keep_their_cargo_and_old_surveys_get_a_field() {
    let session = fixture();
    let mut dispatch = serde_json::to_value(offer(&session, "delivery")).unwrap();
    dispatch["objective"] =
        serde_json::json!({"Deliver":{"station":9,"name":"Corral-5","item":456}});
    let mut survey = serde_json::to_value(offer(&session, "survey")).unwrap();
    survey["objective"] = serde_json::json!("Survey");
    survey["waypoint"] = serde_json::json!({"x":1000.0,"y":1000.0});
    let mut board = MissionBoard::default();
    board.restore(
        serde_json::from_value(serde_json::json!({"completed":0,"active":[dispatch,survey]}))
            .unwrap(),
        &session.sectors.map,
        &session.catalog,
    );
    assert_eq!(board.deliveries().collect::<Vec<_>>(), vec![456]);
    assert!(
        matches!(&board.log.active[0].objective,Objective::Deliver{shipment,raid:false,..} if shipment.slots==1)
    );
    assert!(
        matches!(&board.log.active[1].objective,Objective::Survey{arrived:false,scanned:0,targets,..} if !targets.is_empty())
    );
    let site = board.log.active[1].waypoint.unwrap();
    assert_ne!(site, Vector::new(1000.0, 1000.0));
}

#[test]
fn previous_single_mission_and_empty_logs_load_in_the_new_format() {
    let session = fixture();
    let job = offer(&session, "fetch");
    let mut old = serde_json::to_value(&job).unwrap();
    let fields = old.as_object_mut().unwrap();
    fields.remove("reward");
    fields.remove("brief");
    fields.remove("expires_at");
    fields.remove("origin_name");
    fields.insert(
        "objective".into(),
        serde_json::json!({"Fetch": {"resource": 2, "mined": [12, 13]}}),
    );
    let restore = |active| {
        serde_json::from_value::<MissionLog>(serde_json::json!({
            "active": active,
            "completed": 3,
        }))
        .unwrap()
    };
    let log = restore(old);
    assert_eq!(log.completed, 3);
    assert_eq!(log.active.len(), 1);
    assert_eq!(log.active[0].id, job.id);
    assert!(matches!(&log.active[0].objective,
        Objective::Fetch { required: 4, sold: 0, mined, .. } if mined == &[12,13]
    ));
    assert!(restore(serde_json::Value::Null).active.is_empty());
}

#[tokio::test]
async fn viewer_matches_the_station_during_play_and_after_shutdown() {
    let mut catalog = Catalog::load().unwrap();
    catalog.sector_generation.enabled_count = 3;
    let catalog = Arc::new(catalog);
    let path = std::env::temp_dir().join(format!("mission-viewer-{}", uuid::Uuid::new_v4()));
    let db = path.join("world.sqlite");
    let mut session = open_session(&path, &catalog);
    let player = dock(&mut session);
    session.set_name(player, "Prospector".into());
    relist(&mut session, 2);
    let job = accept(&mut session, "survey");
    let expected = preview_rows(&session);
    let private_id = account(&session).player_id.clone();
    let check = |live, players| {
        let snapshot =
            AuthoritativeSession::export_missions(&db, live, Arc::clone(&catalog)).unwrap();
        assert!(!snapshot.to_string().contains(&private_id));
        let boards = snapshot["boards"].as_array().unwrap();
        let home = boards.iter().find(|b| b["id"] == job.origin).unwrap();
        assert_eq!(home["offers"], serde_json::to_value(&expected).unwrap());
        assert_eq!(home["active"].as_array().unwrap().len(), 1);
        assert_eq!(home["active"][0]["id"], job.id);
        assert_eq!(home["active"][0]["pilot"], "Prospector");
        assert_eq!(home["round"], 2);
        assert_eq!(home["players"], players);
        assert!(boards.iter().any(|b| b["sector"] != home["sector"]
            && b["round"] == 0
            && !b["offers"].as_array().unwrap().is_empty()));
    };
    let live = session.mission_snapshot();
    assert!(!live.to_string().contains(&private_id));
    check(Some(live), 1);
    assert_eq!(session.sectors.indices().count(), 1);
    shutdown(session).await;
    check(None, 0);
    std::fs::remove_dir_all(path).unwrap();
}

#[tokio::test]
async fn assignments_survive_a_restart_and_bulk_cargo_is_dropped_on_ship_loss() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let path = std::env::temp_dir().join(format!("unicorn-missions-{}", uuid::Uuid::new_v4()));
    let mut session = open_session(&path, &catalog);
    dock(&mut session);
    relist(&mut session, 2);
    let job = accept(&mut session, "delivery");
    let survey = accept(&mut session, "survey");
    session.mission_action(1, "TRACK", &job.id);
    let id = account(&session).player_id.clone();
    let Objective::Deliver {
        shipment, items, ..
    } = job.objective
    else {
        unreachable!()
    };
    assert!(items.len() > 1);
    assert_eq!(items.len(), shipment.slots);
    // The world clock advances while the station's round stays at 2.
    session.leave_world(1, Instant::now());
    advance_to_round(&mut session, 3);
    shutdown(session).await;

    let mut session = open_session(&path, &catalog);
    resume(&mut session, &id);
    assert_eq!(log(&session).active[0].id, job.id);
    assert_eq!(log(&session).active[1].id, survey.id);
    assert_eq!(log(&session).active[1].waypoint, survey.waypoint);
    let restored = &log(&session).active[0];
    let row = restored.offer(&session.sectors.map, &session.catalog, &[], None);
    assert_eq!(row.cargo_slots, shipment.slots);
    assert_eq!(restored.brief, job.brief);
    assert_eq!(restored.expires_at, job.expires_at);
    assert_eq!(row.targets, items);
    assert_eq!(cargo_ids(&mut session), items);
    // A second pilot sees only the unclaimed slots after the restart.
    dock(&mut session);
    let sector = account(&session).sector;
    let remaining = &session.sectors[sector].station_offers[&job.origin];
    assert_eq!(remaining.len(), BOARD_SIZE - 2);
    assert!(
        remaining
            .iter()
            .all(|m| m.id != job.id && m.id != survey.id)
    );
    let ship_id = account(&session).ship_id;
    ship(&mut session).craft.object.dead = true;
    session.sectors[sector]
        .running
        .world
        .destroy_entity(ship_id);
    session.keep_destroyed_ships(sector);
    assert!(log(&session).active.is_empty());
    assert!(!log(&session).notice.is_empty());
    for id in items {
        let entity = session.sectors[sector].running.world.entity(id).unwrap();
        let EntityKind::Item(item) = &entity.model else {
            unreachable!()
        };
        assert_eq!(
            item.dispatch_owner.as_deref(),
            Some(account(&session).player_id.as_str())
        );
        assert!(item.object.message.is_none() && !item.object.dead);
    }
    shutdown(session).await;
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn bounty_waypoints_mark_distant_fields_even_for_legacy_assignments() {
    let mut session = fixture();
    let start = session.sectors.start;
    for tier in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        list_tier(&mut session, tier, 0);
        let mut mission = offer(&session, "bounty");
        let field = mission.waypoint.unwrap();
        let map = &session.sectors.map;
        let sector = map.sector(&mission.destination).unwrap();
        let catalog = &session.catalog;
        let mut regions = crate::simulation::region_manager::RegionManager::new(
            sector.seed,
            catalog,
            Some(sector),
        );
        let radius = catalog.pirate_spec.patrol_radius;
        let clearance = radius + catalog.pirate_spec.patrol_clearance;
        let description = regions
            .fields(field, 1.0)
            .into_iter()
            .find(|f| f.position == field && f.radius >= radius)
            .unwrap();
        assert!(!regions.field_asteroids(&description).is_empty());
        assert!(regions.station_markers(field, clearance).is_empty());
        assert!(
            sector
                .gate_sites
                .iter()
                .all(|gate| gate.arrival.distance(field) >= clearance)
        );
        let target = map.sector_index(&sector.id).unwrap();
        let arrival = board::routes(map, start, mission.origin_position)[target]
            .unwrap()
            .arrival;
        let Task::Bounty {
            patrol_distance, ..
        } = &mission.spec(catalog).task
        else {
            unreachable!()
        };
        let distances = patrol_distance.fallback_min..=patrol_distance.max;
        assert!(distances.contains(&field.distance(arrival)));
        mission.waypoint = None;
        mission.restore_site(map, catalog);
        let routes = board::routes(map, target, field);
        let row = mission.offer(map, catalog, &routes, Some(Status::default()));
        assert!(distances.contains(&row.waypoint.unwrap().distance(arrival)));
    }
}

#[test]
fn bounty_dispatches_in_the_assigned_sector_and_pays_for_the_named_pirate() {
    let mut session = fixture();
    list_tier(&mut session, Difficulty::Medium, 1);
    let job = accept(&mut session, "bounty");
    let Objective::Bounty { ref pirate, .. } = job.objective else {
        unreachable!()
    };
    let start = session.sectors.start;
    assert!(
        account(&session)
            .missions
            .bounty(&session.sectors[start].sector.id)
            .is_none()
    );
    let target = arrive(&mut session, &job);
    session.prepare_npc_players(target);
    // Supply the connected player normally populated from the WebSocket.
    let bounty = account(&session)
        .missions
        .bounty(&session.sectors[target].sector.id)
        .map(|(name, ship, field, loadout)| crate::npc::sector::Bounty {
            name: name.into(),
            ship: ship.into(),
            field,
            loadout,
        });
    let pilot = &mut session.npc_players[0];
    pilot.connected = true;
    pilot.bounty = bounty;
    session.run_npcs(target, NpcPhase::Dispatch);
    let world = &mut session.sectors[target].running.world;
    let id = world
        .entities()
        .find(|entity| entity.model.object().name == *pirate)
        .unwrap()
        .model
        .object()
        .id;
    let wanted = world.entity_mut(id).and_then(ship_mut).unwrap();
    assert!(wanted.craft.object.hostile);
    wanted.craft.destroyed_by = Some(1);
    wanted.craft.object.dead = true;
    world.destroy_entity(id);
    session.keep_destroyed_ships(target);
    check_reward(&mut session, &job);
}

#[test]
fn hard_delivery_raid_is_spent_at_the_intermediate_gate_even_after_reload() {
    let mut session = fixture();
    let start = session.sectors.start;
    let mut job = (0..12)
        .find_map(|completed| {
            list_tier(&mut session, Difficulty::Hard, completed);
            offers(&session)
                .iter()
                .find(|m| matches!(m.objective, Objective::Deliver { raid: true, .. }))
                .cloned()
        })
        .expect("high-risk freight offer");
    session.mission_action(1, "ACCEPT", &job.id);
    let map = &session.sectors.map;
    let board = &account(&session).missions;
    assert!(
        board
            .mission_raid(&job.origin_sector, map, Vector::ZERO)
            .is_none()
    );

    let routes = board::routes(map, start, job.origin_position);
    let destination = map.sector_index(&job.destination).unwrap();
    let trip = routes[destination].unwrap();
    assert_eq!(trip.jumps, 2);
    let middle = routes
        .iter()
        .position(|route| route.is_some_and(|r| r.jumps == 1 && r.first_gate == trip.first_gate))
        .unwrap();
    let sector = &map.sectors[middle].id;
    let exit = board::routes(map, middle, Vector::ZERO)[destination]
        .unwrap()
        .first_gate;
    assert_eq!(board.mission_raid(sector, map, Vector::ZERO), Some(exit));

    // Approach the onward gate. The fixture has no WebSocket.
    job.destination.clone_from(sector);
    job.waypoint = Some(exit + Vector::new(3800.0, 0.0));
    assert_eq!(arrive(&mut session, &job), middle);
    session.prepare_npc_players(middle);
    let pilot = &mut session.npc_players[0];
    pilot.connected = true;
    pilot.mission_raid = Some(exit);
    session.run_npcs(middle, NpcPhase::Dispatch);

    let board = &account(&session).missions;
    let map = &session.sectors.map;
    let saved = serde_json::to_vec(&board.log).unwrap();
    let mut restored = MissionBoard::default();
    restored.restore(
        serde_json::from_slice(&saved).unwrap(),
        map,
        &session.catalog,
    );
    assert_eq!(restored.log.active[0].id, job.id);
    assert!(
        restored
            .mission_raid(&map.sectors[middle].id, map, Vector::ZERO)
            .is_none()
    );
    assert!(
        restored
            .mission_raid(&map.sectors[destination].id, map, Vector::ZERO)
            .is_none()
    );
}
