use super::*;

mod convoy_progress;
mod convoys;
mod dispatch;
mod persistence;
mod surveys;

fn fixture() -> AuthoritativeSession {
    let mut session = AuthoritativeSession::new(25.0, Arc::new(Catalog::load().unwrap())).unwrap();
    dock(&mut session);
    assert_eq!(offers(&session).len(), 7);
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
    let pilot = account(session);
    session.sectors.generate_station_offers(
        pilot.sector,
        pilot.missions.station.unwrap(),
        &session.catalog,
        &[tier],
        false,
        round,
    );
}

fn cargo_ids(session: &mut AuthoritativeSession) -> Vec<i64> {
    ship(session)
        .craft
        .cargo_contents
        .iter()
        .map(CargoObject::id)
        .collect()
}

fn offer(session: &AuthoritativeSession, kind: &str) -> Mission {
    offers(session)
        .iter()
        .find(|job| job.id.contains(kind))
        .unwrap()
        .clone()
}

fn accept(session: &mut AuthoritativeSession, kind: &str) -> Mission {
    let job = offer(session, kind);
    session.mission_action(1, "ACCEPT", &job.id);
    let active = log(session).active[0].clone();
    assert_eq!(active.id, job.id);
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
    assert_eq!(remaining.len(), 6);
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
    assert_eq!(session.sectors[start].station_offers[&job.origin].len(), 7);
}

#[test]
fn seven_pilots_can_empty_a_board_and_cannot_relist_cancelled_work() {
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
        let rows: Vec<_> = offers(session)
            .iter()
            .map(|job| job.offer(&session.sectors.map, &session.catalog, &[], None))
            .collect();
        let packet = encode_server_control(
            &ServerControl::Missions {
                offers: &rows,
                active: &[],
                error: "",
                notice: "",
            },
            &session.catalog.protocol,
        )
        .unwrap();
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
    assert_eq!(
        session
            .accounts
            .get(&other)
            .unwrap()
            .missions
            .log
            .active
            .len(),
        3
    );
}

#[test]
fn most_boards_mix_difficulties_and_hard_only_is_rare() {
    let mut session = fixture();
    let origin = offer(&session, "fetch").origin;
    let start = session.sectors.start;
    let mut mixed = 0;
    let mut hard_only = 0;
    for seed in 0..100 {
        session.sectors.generate_station_offers(
            start,
            origin,
            &session.catalog,
            planning::profile(seed),
            false,
            seed.into(),
        );
        let jobs = offers(&session);
        assert_eq!(jobs.len(), 7);
        if jobs
            .iter()
            .any(|job| job.difficulty() != jobs[0].difficulty())
        {
            mixed += 1;
        } else if jobs[0].difficulty() == Difficulty::Hard {
            hard_only += 1;
        }
    }
    assert!(mixed >= 90, "{mixed} mixed boards");
    assert!(hard_only <= 3, "{hard_only} hard-only boards");
}

#[test]
fn boards_stay_within_the_station_profile_and_fit_the_wire_format() {
    use Difficulty::*;
    let mut session = fixture();
    let origin = offer(&session, "fetch").origin;
    let start = session.sectors.start;
    let mut minerals = BTreeSet::new();
    for starter in [true, false] {
        for round in 0..12 {
            let tiers = if starter {
                &[Easy, Medium][..]
            } else {
                match round % 4 {
                    0 => &[Medium][..],
                    1 => &[Medium, Hard],
                    2 => &[Hard],
                    _ => &[Easy, Medium, Hard],
                }
            };
            session.sectors.generate_station_offers(
                start,
                origin,
                &session.catalog,
                tiers,
                starter,
                round,
            );
            let jobs = offers(&session);
            assert_eq!(jobs.len(), 7);
            if starter {
                let medium = jobs.iter().filter(|m| m.difficulty() == Medium).count();
                assert!((1..=2).contains(&medium));
            }
            let offers: Vec<_> = jobs
                .iter()
                .map(|mission| {
                    let tier = mission.difficulty();
                    assert!(tiers.contains(&tier));
                    let spec = mission.spec(&session.catalog);
                    assert_eq!(spec.difficulty, tier);
                    let row = mission.offer(&session.sectors.map, &session.catalog, &[], None);
                    assert_eq!(row.minutes_left, spec.time_limit_minutes);
                    assert!(!row.description.contains('{') && !row.short_description.contains('{'));
                    match &mission.objective {
                        Objective::Deliver { shipment, raid, .. } => {
                            assert_eq!(row.cargo_slots, shipment.slots);
                            assert_eq!(row.item, shipment.item);
                            assert_eq!(row.short_description.contains("High risk"), *raid);
                            assert_eq!(row.description.contains("interception"), *raid);
                            let valuable =
                                matches!(shipment.title.as_str(), "Courier diamond" | "Void opals");
                            assert_eq!(*raid, valuable && tier != Easy);
                            if shipment.title == "Void opals" {
                                assert!(
                                    row.description
                                        .contains(&format!("{} void opals", shipment.slots))
                                );
                            }
                        }
                        Objective::Fetch { required, .. } if tier == Easy => {
                            minerals.insert(row.item.clone());
                            match row.item.as_str() {
                                "gold" => assert!((8..=12).contains(required)),
                                "opal" => assert!((3..=5).contains(required)),
                                "diamond" => assert_eq!((*required, row.jumps), (1, 1)),
                                "amethyst" => assert!((4..=6).contains(required)),
                                _ => unreachable!(),
                            }
                            assert!(
                                row.reward
                                    < session.catalog.item_specs[&row.item].price.unwrap() as u32
                                        * *required as u32
                            );
                        }
                        Objective::Survey {
                            required,
                            targets,
                            positions,
                            ore_targets,
                            distance,
                            arrival,
                            risk,
                            raid,
                            ..
                        } => {
                            assert_eq!(
                                mission.waypoint.unwrap().distance(*arrival).round() as u32,
                                *distance
                            );
                            assert!(*required > 0);
                            assert!(
                                targets.is_empty()
                                    && positions.is_empty()
                                    && ore_targets.is_empty()
                            );
                            assert_eq!(risk, raid);
                            assert_eq!(row.short_description.contains("Pirate risk"), *risk);
                            assert_eq!(row.description.contains("Pirates"), *risk);
                            let km =
                                format!(", {}km from ", (f64::from(*distance) / 1_000.0).round());
                            assert!(row.short_description.contains(&km));
                            assert!(row.description.contains(&km));
                        }
                        Objective::Clear { required, .. } => {
                            let Task::Clear { max_asteroids } = spec.task else {
                                unreachable!()
                            };
                            assert!((1..=max_asteroids).contains(required));
                            assert!((spec.jumps.min..=spec.jumps.max).contains(&row.jumps));
                            assert_eq!(row.reward, 200 + 60 * row.jumps as u32);
                        }
                        _ => {}
                    }
                    row
                })
                .collect();
            encode_server_control(
                &ServerControl::Missions {
                    offers: &offers,
                    active: &[],
                    error: "",
                    notice: "",
                },
                &session.catalog.protocol,
            )
            .unwrap();
        }
    }
    assert_eq!(minerals.len(), 4);
}

#[test]
fn a_missing_local_survey_field_uses_another_allowed_tier_before_repeating_a_job() {
    let mut session = fixture();
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Survey { distance, .. } = &mut spec.task
            && spec.difficulty == Difficulty::Easy
        {
            distance.min = 1;
            distance.max = 1;
        }
    }
    let origin = offer(&session, "survey").origin;
    let start = session.sectors.start;
    session.sectors.generate_station_offers(
        start,
        origin,
        &session.catalog,
        &[Difficulty::Easy, Difficulty::Medium],
        true,
        0,
    );
    let kinds: BTreeSet<_> = offers(&session)
        .iter()
        .map(|m| m.objective.kind())
        .collect();
    assert_eq!(kinds.len(), 7);
    assert_eq!(offer(&session, "survey").difficulty(), Difficulty::Medium);
}

#[test]
fn survey_difficulty_controls_the_sample_trip_and_pirate_chance() {
    use Difficulty::*;
    let mut session = fixture();
    Arc::make_mut(&mut session.catalog)
        .mission_specs
        .retain(|spec| matches!(spec.task, Task::Survey { .. }));
    let start = session.sectors.start;
    let routes = board::routes(
        &session.sectors.map,
        start,
        offer(&session, "survey").origin_position,
    );
    for (tier, max_count, distances, jumps, chance) in [
        (Easy, 8, 15_000..=25_000, 0..=0, 0.0),
        (Medium, 16, 15_000..=35_000, 0..=1, 0.5),
        (Hard, 24, 25_000..=40_000, 1..=2, 1.0),
    ] {
        let mut counts = BTreeSet::new();
        let mut fields = BTreeSet::new();
        let mut trips = BTreeSet::new();
        let mut risks = BTreeSet::new();
        for round in 0..32 {
            list_tier(&mut session, tier, round);
            let job = offer(&session, "survey");
            assert_eq!(job.difficulty(), tier);
            let Task::Survey { pirate_chance, .. } = &job.spec(&session.catalog).task else {
                unreachable!()
            };
            assert_eq!(*pirate_chance, chance);
            let Objective::Survey {
                required,
                distance,
                arrival,
                risk,
                raid,
                ..
            } = job.objective
            else {
                unreachable!()
            };
            let target = session.sectors.index_of(&job.destination).unwrap();
            let route = routes[target].unwrap();
            assert_eq!((route.jumps, route.arrival), (job.jumps, arrival));
            assert!((3..=max_count).contains(&required));
            assert!(distances.contains(&distance));
            assert_eq!(risk, raid);
            counts.insert(required);
            fields.insert(distance);
            trips.insert(job.jumps);
            risks.insert(risk);
        }
        assert!(counts.len() > 3);
        assert!(fields.len() > 1, "{tier:?} should vary the field");
        assert_eq!(trips, jumps.collect());
        assert_eq!(risks.contains(&true), tier != Easy);
        assert_eq!(risks.contains(&false), tier != Hard);
    }
}

#[test]
fn offer_rotates_briefings_and_keeps_the_chosen_text_after_acceptance() {
    let mut session = fixture();
    let initial = offer(&session, "fetch");
    let mut briefs = BTreeSet::new();
    for completed in 0..8 {
        relist(&mut session, completed);
        let job = offer(&session, "fetch");
        let spec = job.spec(&session.catalog);
        let text = job.brief.as_ref().unwrap();
        assert!(spec.long_description.contains(text));
        briefs.insert(text.clone());
    }
    assert!(briefs.len() > 1);
    relist(&mut session, 0);
    let accepted = accept(&mut session, "fetch");
    assert_eq!(accepted.brief, initial.brief);
    let preview = initial.offer(&session.sectors.map, &session.catalog, &[], None);
    let sector = &session.sectors[session.sectors.start];
    let routes = board::routes(&session.sectors.map, session.sectors.start, Vector::ZERO);
    let active = accepted.offer(
        &session.sectors.map,
        &session.catalog,
        &routes,
        Some(accepted.status(None, sector)),
    );
    assert_eq!(active.description, preview.description);
    assert_eq!((preview.minutes_left, active.minutes_left), (60, 60));
}

#[test]
fn all_objectives_expire_on_their_own_world_tick_without_payment() {
    let mut catalog = Catalog::load().unwrap();
    for spec in &mut catalog.mission_specs {
        if matches!(spec.task, Task::Delivery { .. }) {
            spec.time_limit_minutes = 2;
        }
    }
    let mut session = AuthoritativeSession::new(25.0, Arc::new(catalog)).unwrap();
    dock(&mut session);
    let start = session.sectors.start;
    let minute = (60.0 / session.catalog.simulation.simulation_step).round() as u64;
    let credits = account(&session).credits;
    session.sectors[start].running.world.tick = 37;
    for kind in ["fetch", "bounty", "survey", "clear"] {
        let job = accept(&mut session, kind);
        assert_eq!(job.expires_at, 37 + 60 * minute);
    }
    let job = accept(&mut session, "delivery");
    assert_eq!(job.expires_at, 37 + 2 * minute);
    session.sectors[start].running.world.tick = job.expires_at - 1;
    session.update_missions(start);
    assert_eq!(log(&session).active.len(), 5);
    assert_eq!(job.status(None, &session.sectors[start]).minutes_left, 1);
    assert!(!cargo_ids(&mut session).is_empty());
    session.sectors[start].running.world.tick += 1;
    session.update_missions(start);
    assert!(cargo_ids(&mut session).is_empty());
    assert_eq!(log(&session).active.len(), 4);
    assert!(log(&session).notice.contains("Time limit"));
    session.sectors[start].running.world.tick = 37 + 60 * minute;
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
fn shipment_sizes_vary_with_the_seed_and_repeat_on_the_same_board() {
    let mut session = fixture();
    let origin = offer(&session, "delivery").origin;
    let start = session.sectors.start;
    let mut catalog = (*session.catalog).clone();
    // Put every shipment on the same board so each one sees the same seeds.
    catalog
        .mission_specs
        .retain(|spec| matches!(spec.task, Task::Delivery { .. }));
    let mut roll = |round| {
        session.sectors.generate_station_offers(
            start,
            origin,
            &catalog,
            &[Difficulty::Easy],
            false,
            round,
        );
        offers(&session)
            .iter()
            .map(|mission| {
                let Objective::Deliver { shipment, .. } = &mission.objective else {
                    unreachable!()
                };
                (shipment.title.clone(), shipment.slots)
            })
            .collect::<Vec<_>>()
    };
    let mut sizes = HashMap::<_, BTreeSet<_>>::new();
    for round in 0..32 {
        let offers = roll(round);
        assert_eq!(offers, roll(round));
        for (title, slots) in offers {
            sizes.entry(title).or_default().insert(slots);
        }
    }
    assert_eq!(sizes["Priority dispatch"], BTreeSet::from([1, 2]));
    assert_eq!(sizes["Replacement parts"], BTreeSet::from([3, 4, 5]));
    assert_eq!(sizes["Mining supplies"], BTreeSet::from([6, 7, 8]));
    assert_eq!(sizes["Courier diamond"], BTreeSet::from([1]));
    assert_eq!(sizes["Void opals"], BTreeSet::from([2, 3]));
}

#[test]
fn late_dispatch_pays_the_base_reward_and_cancelling_bulk_freight_keeps_other_cargo() {
    let mut session = fixture();
    relist(&mut session, 2);
    let bulk = offer(&session, "delivery");
    let slots = bulk
        .offer(&session.sectors.map, &session.catalog, &[], None)
        .cargo_slots;
    ship(&mut session).cargo_space = slots - 1;
    session.mission_action(1, "ACCEPT", &bulk.id);
    assert!(ship(&mut session).craft.cargo_contents.is_empty());
    ship(&mut session).cargo_space = slots;
    let bulk = accept(&mut session, "delivery");
    assert_eq!(account(&session).missions.deliveries().count(), slots);
    ship(&mut session).cargo_space = 12;
    relist(&mut session, 0);
    let express = accept(&mut session, "delivery");
    let Objective::Deliver {
        station,
        deadline,
        ref items,
        ..
    } = express.objective
    else {
        unreachable!()
    };
    assert_eq!(
        account(&session).missions.deliveries().count(),
        slots + items.len()
    );
    session.mission_action(1, "ABANDON", &bulk.id);
    assert_eq!(cargo_ids(&mut session), *items);
    let target = arrive(&mut session, &express);
    ship(&mut session).craft.docked_to = Some(station + session.sectors[target].regions.id_offset);
    assert!(deadline > 0);
    session.sectors[target].running.world.tick = deadline + 1;
    let credits = account(&session).credits;
    let sale = session.catalog.item_specs["dispatch"].price.unwrap() * items.len() as f64;
    session.mission_action(1, "COMPLETE", &express.id);
    assert_eq!(
        account(&session).credits,
        credits + sale + f64::from(express.reward(&session.catalog))
    );
    assert!(ship(&mut session).craft.cargo_contents.is_empty());
}

#[test]
fn offers_follow_enabled_gates_and_only_a_docked_pilot_can_accept() {
    let mut session = fixture();
    let map = &session.sectors.map;
    let home = &map.sectors[session.sectors.start];
    let routes = board::routes(map, session.sectors.start, Vector::ZERO);
    let mut difficulty = BTreeSet::new();
    for job in offers(&session) {
        let row = job.offer(map, &session.catalog, &routes, Some(Status::default()));
        assert!(!row.short_description.is_empty() && !row.description.contains('{'));
        assert_eq!(row.sector, map.sector(&job.destination).unwrap().name);
        assert_eq!(row.jumps, job.jumps);
        assert!(!row.faction.is_empty() && !row.description.is_empty() && row.reward > 0);
        assert!(map.enabled.contains(&job.destination));
        if job.jumps > 0 {
            assert!(
                home.gate_sites
                    .iter()
                    .any(|gate| Some(gate.position) == row.waypoint)
            );
            let adjacent = map.links.iter().any(|link| {
                link.sectors.contains(&home.id) && link.sectors.contains(&job.destination)
            });
            assert!(adjacent && (row.difficulty == "Medium" || row.item == "diamond"));
            assert_eq!(row.difficulty == "Hard", !adjacent);
        } else {
            assert_eq!(job.destination, home.id);
            assert_eq!(row.difficulty, "Easy");
        }
        difficulty.insert(row.difficulty);
    }
    assert_eq!(difficulty.len(), 2);
    assert_eq!(session.sectors.active().count(), 1);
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
    assert!((8..=12).contains(&required));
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
fn mining_route_follows_the_next_leg_and_cancel_preserves_the_pilots_cargo() {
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
    assert_eq!(job.jumps, 1);
    let target = arrive(&mut session, &job);
    let row = |session: &AuthoritativeSession| {
        let pilot = account(session);
        let mission = &pilot.missions.log.active[0];
        let sector = &session.sectors[target];
        let ship = sector
            .running
            .world
            .entity(pilot.ship_id)
            .and_then(ship_ref);
        let map = &session.sectors.map;
        mission.offer(
            map,
            &session.catalog,
            &board::routes(map, target, Vector::ZERO),
            Some(mission.status(ship, sector)),
        )
    };
    let local = row(&session);
    assert_eq!(local.sector, session.sectors[target].sector.name);
    assert_eq!(local.jumps, 0);
    assert!(local.waypoint.is_some());
    assert_eq!(local.waypoint, job.waypoint);
    let ore = add_gold(&mut session, &job);
    let home = row(&session);
    assert_eq!(home.sector, session.sectors[start].sector.name);
    assert_eq!(home.jumps, 1);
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
                object_ids: ids[..3].to_vec(),
            },
            2,
        );
        let active = &log(&session).active[0];
        assert!(matches!(active.objective, Objective::Fetch { sold: 3, .. }));
        let sector = &session.sectors[start];
        let status = active.status(
            sector
                .running
                .world
                .entity(account(&session).ship_id)
                .and_then(ship_ref),
            sector,
        );
        assert!(status.ready);
        assert_eq!(status.collected, ids.len() - 3);
        let row = active.offer(
            &session.sectors.map,
            &session.catalog,
            &board::routes(&session.sectors.map, start, Vector::ZERO),
            Some(status),
        );
        assert_eq!(row.waypoint, Some(job.origin_position));
        assert!(row.can_complete);
        if via_trade {
            session.dock(
                1,
                DockAction::Sell {
                    object_ids: ids[3..].to_vec(),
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
fn quantities_are_seeded_and_specs_control_the_contract() {
    let mut session = fixture();
    let initial = offer(&session, "fetch");
    let mut quantities = BTreeSet::new();
    for round in (0..32).step_by(2) {
        relist(&mut session, round);
        let job = offer(&session, "fetch");
        let Objective::Fetch { required, .. } = job.objective else {
            unreachable!()
        };
        assert!((8..=12).contains(&required));
        if round == 0 {
            assert!(matches!(initial.objective,Objective::Fetch{required:n,..} if n==required));
        }
        quantities.insert(required);
    }
    assert!(quantities.len() > 1);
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
    minerals[0].item_count.min = 7;
    minerals[0].item_count.max = 7;
    list_tier(&mut session, Difficulty::Hard, 0);
    let row = offer(&session, "fetch").offer(&session.sectors.map, &session.catalog, &[], None);
    assert_eq!(row.title, "Opal requisition");
    assert_eq!(row.difficulty, "Hard");
    assert!(row.short_description.contains("7 opal"));
    assert_eq!(row.reward, 127);
}

#[test]
fn deliveries_require_every_issued_item_at_the_exact_station() {
    let mut session = fixture();
    let job = offer(&session, "delivery");
    let space = ship(&mut session).cargo_space;
    ship(&mut session).cargo_space = 0;
    session.mission_action(1, "ACCEPT", &job.id);
    assert!(log(&session).active.is_empty());
    ship(&mut session).cargo_space = space;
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
    let target = arrive(&mut session, &job);
    let Objective::Deliver {
        station,
        ref items,
        ref shipment,
        ..
    } = job.objective
    else {
        unreachable!()
    };
    assert_ne!(items[0], id);
    assert_eq!(items.len(), shipment.slots);
    let dock = session.sectors[target].regions.id_offset + station;
    assert!(
        session.sectors[target]
            .running
            .world
            .entity(dock)
            .and_then(station_ref)
            .is_some()
    );
    ship(&mut session).craft.docked_to = Some(dock + 1);
    session.update_missions(target);
    session.mission_action(1, "COMPLETE", &job.id);
    assert!(!log(&session).active.is_empty());
    let missing = ship(&mut session).craft.cargo_contents.pop().unwrap();
    ship(&mut session).craft.docked_to = Some(dock);
    session.update_missions(target);
    session.mission_action(1, "COMPLETE", &job.id);
    assert!(!log(&session).active.is_empty());
    ship(&mut session).craft.cargo_contents.push(missing);
    session.update_missions(target);
    let before = account(&session).credits;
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
    let price = job.spec(catalog).payout(job.jumps)
        + (distance * 3 + 500) / 1_000
        + (6 * required + sides) as u32
        + 55;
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
    let routes = board::routes(map, index, site);
    let active = board.log.active[0].offer(map, &session.catalog, &routes, Some(Status::default()));
    assert_eq!(active.description, preview.description);
    assert_eq!(active.reward, price);
}

#[test]
fn accepted_local_survey_keeps_its_medium_terms_after_a_spec_edit() {
    use crate::specs::missions::Reward;

    let mut catalog = Catalog::load().unwrap();
    let medium = |catalog: &mut Catalog, risk: f64, count: usize, amount: u32, minutes: u32| {
        let spec = catalog
            .mission_specs
            .iter_mut()
            .find(|spec| {
                spec.difficulty == Difficulty::Medium && matches!(spec.task, Task::Survey { .. })
            })
            .unwrap();
        spec.jumps.max = 0;
        spec.time_limit_minutes = minutes;
        spec.reward = Reward::Unicredits {
            amount,
            per_jump: 0,
        };
        let Task::Survey {
            asteroid_count,
            pirate_chance,
            ..
        } = &mut spec.task
        else {
            unreachable!()
        };
        asteroid_count.min = count;
        asteroid_count.max = count;
        *pirate_chance = risk;
    };
    medium(&mut catalog, 1.0, 16, 900, 45);
    let mut session = AuthoritativeSession::new(25.0, Arc::new(catalog)).unwrap();
    dock(&mut session);
    list_tier(&mut session, Difficulty::Medium, 0);
    let job = accept(&mut session, "survey");
    assert_eq!(job.jumps, 0);
    assert!(matches!(
        job.objective,
        Objective::Survey {
            required: 16,
            risk: true,
            raid: true,
            ..
        }
    ));
    let map = &session.sectors.map;
    let preview = job.offer(map, &session.catalog, &[], None);
    assert_eq!(preview.difficulty, "Medium");
    assert!(preview.reward > 900);
    assert_eq!(preview.minutes_left, 45);
    let saved = serde_json::to_vec(log(&session)).unwrap();
    let mut changed = (*session.catalog).clone();
    medium(&mut changed, 0.0, 3, 10, 5);
    for spec in &mut changed.mission_specs {
        spec.title = "New title".into();
        spec.faction = "New faction".into();
        spec.short_description = "New description".into();
        if let Task::Survey { range, .. } = &mut spec.task {
            *range = 5;
        }
    }
    let mut board = MissionBoard::default();
    board.restore(serde_json::from_slice(&saved).unwrap(), map, &changed);
    let restored = &board.log.active[0];
    let sector = &session.sectors[session.sectors.start];
    let status = restored.status(None, sector);
    let routes = board::routes(map, session.sectors.start, job.origin_position);
    let active = restored.offer(map, &changed, &routes, Some(status));
    assert_eq!(active.difficulty, preview.difficulty);
    assert_eq!(active.title, preview.title);
    assert_eq!(active.short_description, preview.short_description);
    assert_eq!(active.faction, preview.faction);
    assert_eq!(active.description, preview.description);
    assert_eq!(restored.expires_at, job.expires_at);
    assert_eq!(active.minutes_left, preview.minutes_left);
    assert_eq!(active.reward, preview.reward);
    assert_eq!(
        board.mission_raid(&job.destination, map, job.origin_position),
        job.waypoint
    );
}

#[test]
fn survey_descriptions_round_half_kilometers_up() {
    let session = fixture();
    let mut job = offer(&session, "survey");
    for (meters, expected) in [(1_499, "1km"), (1_500, "2km"), (24_500, "25km")] {
        let Objective::Survey { distance, .. } = &mut job.objective else {
            unreachable!()
        };
        *distance = meters;
        let row = job.offer(&session.sectors.map, &session.catalog, &[], None);
        let label = format!(", {expected} from ");
        assert!(row.short_description.contains(&label));
        assert!(row.description.contains(&label));
    }
}

#[test]
fn survey_briefs_explain_the_trip_the_sample_and_how_to_finish_a_scan() {
    let mut session = fixture();
    for (tier, trip, sample) in [
        (
            Difficulty::Easy,
            "short flight",
            "spot check of just 3 rocks",
        ),
        (Difficulty::Hard, "long trip", "full survey of 24 asteroids"),
    ] {
        // Pin the sample to the configured endpoint and narrow the search
        // to real fields that qualify for the corresponding trip description.
        let spec = Arc::make_mut(&mut session.catalog)
            .mission_specs
            .iter_mut()
            .find(|spec| spec.difficulty == tier && matches!(spec.task, Task::Survey { .. }))
            .unwrap();
        let Task::Survey {
            asteroid_count,
            distance,
            ..
        } = &mut spec.task
        else {
            unreachable!()
        };
        if tier == Difficulty::Easy {
            asteroid_count.max = asteroid_count.min;
            distance.max = 20_000;
        } else {
            asteroid_count.min = asteroid_count.max;
            distance.min = 30_000;
        }
        list_tier(&mut session, tier, 0);
        let mut job = offer(&session, "survey");
        for brief in &job.spec(&session.catalog).long_description {
            job.brief = Some(brief.clone());
            let row = job.offer(&session.sectors.map, &session.catalog, &[], None);
            for detail in [
                trip,
                sample,
                "Sweep your search light",
                "100m",
                &job.origin_name,
            ] {
                assert!(row.description.contains(detail), "{}", row.description);
            }
        }
    }
}

#[test]
fn survey_requires_the_center_then_scans_then_a_return_to_the_issuer() {
    let mut session = fixture();
    let survey = accept(&mut session, "survey");
    let site = survey.waypoint.unwrap();
    let target = arrive(&mut session, &survey);
    let credits = account(&session).credits;
    assert!((15_000.0..=25_000.0).contains(&site.distance(survey.origin_position)));
    ship(&mut session).craft.object.position.x += 100.1;
    session.update_missions(target);
    assert!(matches!(
        log(&session).active[0].objective,
        Objective::Survey {
            arrived: false,
            scanned: 0,
            ..
        }
    ));
    ship(&mut session).craft.object.position = site + Vector::new(100.0, 0.0);
    session.update_missions(target);
    session.update_missions(target);
    assert!(matches!(
        log(&session).active[0].objective,
        Objective::Survey {
            arrived: true,
            scanned: 0,
            required: 3..=8,
            ..
        }
    ));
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
    let row = mission.offer(
        &session.sectors.map,
        &session.catalog,
        &board::routes(&session.sectors.map, target, site),
        Some(Status::default()),
    );
    assert_eq!(row.waypoint, Some(survey.origin_position));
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
    assert!(log(&session).notice.contains("Clearance failed"));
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
fn multiple_assignments_can_be_tracked_and_cancelled_away_from_home() {
    let mut session = fixture();
    let delivery = accept(&mut session, "delivery");
    let survey = accept(&mut session, "survey");
    let target = arrive(&mut session, &delivery);
    let Objective::Deliver { station, .. } = delivery.objective else {
        unreachable!()
    };
    ship(&mut session).craft.docked_to = Some(session.sectors[target].regions.id_offset + station);
    session.mission_action(1, "LIST", "");
    assert_eq!(log(&session).active.len(), 2);
    session.mission_action(1, "TRACK", &delivery.id);
    assert_eq!(log(&session).active[0].id, delivery.id);
    session.mission_action(1, "ABANDON", &delivery.id);
    assert!(ship(&mut session).craft.cargo_contents.is_empty());
    assert_eq!(log(&session).active[0].id, survey.id);
    session.mission_action(1, "ABANDON", &survey.id);
    assert!(log(&session).active.is_empty());
    assert_eq!(log(&session).completed, 0);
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
    assert!(
        board.log.active[1]
            .waypoint
            .unwrap()
            .distance(board.log.active[1].origin_position)
            >= 15_000.0
    );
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
    let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
    session
        .open_player_accounts(&db, path.join("backups"))
        .unwrap();
    let player = dock(&mut session);
    session.set_name(player, "Prospector".into());
    relist(&mut session, 2);
    let job = accept(&mut session, "survey");
    let expected: Vec<_> = offers(&session)
        .iter()
        .map(|m| m.offer(&session.sectors.map, &catalog, &[], None))
        .collect();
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
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    drop(session);
    check(None, 0);
    std::fs::remove_dir_all(path).unwrap();
}

#[tokio::test]
async fn assignments_survive_a_restart_and_bulk_cargo_is_dropped_on_ship_loss() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let path = std::env::temp_dir().join(format!("unicorn-missions-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let db = path.join("world.sqlite");
    let backups = path.join("backups");
    let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
    session.open_player_accounts(&db, backups.clone()).unwrap();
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
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    drop(session);

    let mut session = AuthoritativeSession::new(25.0, catalog).unwrap();
    session.open_player_accounts(&db, backups).unwrap();
    let player = session.load_account(&id, Instant::now()).unwrap().unwrap();
    session.play(player);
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
    assert_eq!(remaining.len(), 5);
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
    assert!(log(&session).notice.contains("2 missions failed"));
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
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    drop(session);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn bounty_waypoints_mark_distant_fields_even_for_legacy_assignments() {
    let mut session = fixture();
    let start = session.sectors.start;
    for (jumps, tier) in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]
        .into_iter()
        .enumerate()
    {
        list_tier(&mut session, tier, jumps as u64);
        let mut mission = offer(&session, "bounty");
        assert_eq!(mission.jumps, jumps);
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
        let description = regions
            .fields(field, 1.0)
            .into_iter()
            .find(|f| f.position == field && f.radius >= radius)
            .unwrap();
        assert!(!regions.field_asteroids(&description).is_empty());
        assert!(regions.station_markers(field, 3000.0 + radius).is_empty());
        assert!(
            sector
                .gate_sites
                .iter()
                .all(|gate| gate.arrival.distance(field) >= 3000.0 + radius)
        );
        let target = map.sector_index(&sector.id).unwrap();
        let arrival = board::routes(map, start, mission.origin_position)[target]
            .unwrap()
            .arrival;
        let distances = if jumps == 0 {
            8_000.0..=16_000.0
        } else {
            18_000.0..=32_000.0
        };
        assert!(distances.contains(&field.distance(arrival)));
        mission.waypoint = None;
        let mut restored = MissionBoard::default();
        restored.restore(
            MissionLog {
                active: vec![mission],
                completed: jumps as u32,
                ..Default::default()
            },
            map,
            catalog,
        );
        let routes = board::routes(map, target, field);
        let row = restored.log.active[0].offer(map, catalog, &routes, Some(Status::default()));
        assert!(distances.contains(&row.waypoint.unwrap().distance(arrival)));
        assert!(
            row.description
                .contains(["Courser", "Mustang", "Arrow"][jumps])
        );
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
