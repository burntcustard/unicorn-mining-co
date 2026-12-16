use super::*;

pub(super) fn open_session(path: &std::path::Path, catalog: &Arc<Catalog>) -> AuthoritativeSession {
    let mut session = AuthoritativeSession::new(25.0, Arc::clone(catalog)).unwrap();
    session
        .open_player_accounts(path.join("world.sqlite"), path.join("backups"))
        .unwrap();
    session
}

pub(super) fn resume(session: &mut AuthoritativeSession, id: &str) -> i64 {
    let pilot = session.load_account(id, Instant::now()).unwrap().unwrap();
    session.play(pilot);
    pilot
}

pub(super) async fn shutdown(mut session: AuthoritativeSession) {
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
}

#[tokio::test]
async fn restarting_preserves_the_ordered_offers_and_empty_boards() {
    let mut catalog = Catalog::load().unwrap();
    catalog.sector_generation.enabled_count = 3;
    let catalog = Arc::new(catalog);
    let path = std::env::temp_dir().join(format!("mission-boards-{}", uuid::Uuid::new_v4()));
    let db = path.join("world.sqlite");
    let mut session = open_session(&path, &catalog);
    dock(&mut session);
    let origin = accept(&mut session, "fetch").origin;
    let start = session.sectors.start;
    let invalid = offer(&session, "survey");
    for id in surveys::field_ids(&mut session, &invalid) {
        session.sectors[start].regions.restore_removal(id);
    }
    session.mission_action(1, "LIST", "");
    let replacement = offer(&session, "survey");
    assert_ne!(replacement.id, invalid.id);
    let sector = &mut session.sectors[start];
    // Give the board a price and ordering the generator could never reproduce.
    let remaining = sector.station_offers.get_mut(&origin).unwrap();
    remaining.reverse();
    remaining[0].reward = Some(12_345);
    let expected = serde_json::to_value(remaining).unwrap();

    let offset = sector.regions.id_offset;
    let empty = sector
        .regions
        .procedural
        .map_stations()
        .iter()
        .map(|station| station.id + offset)
        .find(|&id| id != origin)
        .unwrap();
    sector.station_offers.insert(empty, Vec::new());
    shutdown(session).await;

    let saved = AuthoritativeSession::export_missions(&db, None, Arc::clone(&catalog)).unwrap();
    let boards = saved["boards"].as_array().unwrap();
    let board = |id: i64| boards.iter().find(|board| board["id"] == id).unwrap();
    assert_eq!(board(origin)["offers"][0]["reward"], 12_345);
    assert!(board(empty)["offers"].as_array().unwrap().is_empty());

    let mut session = open_session(&path, &catalog);
    assert_eq!(session.sectors[start].station_offers.len(), 2);
    dock(&mut session);
    assert_eq!(serde_json::to_value(offers(&session)).unwrap(), expected);
    session.mission_action(1, "ACCEPT", &invalid.id);
    assert!(log(&session).active.is_empty());
    assert_eq!(offer(&session, "survey").id, replacement.id);
    session
        .sectors
        .ensure_station_offers(start, empty, &catalog);
    assert!(session.sectors[start].station_offers[&empty].is_empty());
    relist(&mut session, 1);
    assert!(!session.sectors[start].station_offers.contains_key(&empty));
    assert_eq!(offers(&session).len(), BOARD_SIZE);
    shutdown(session).await;
    std::fs::remove_dir_all(path).unwrap();
}

#[tokio::test]
async fn mining_before_restart_preserves_the_board_and_acceptance_uses_surviving_asteroids() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let path = std::env::temp_dir().join(format!("mission-survey-{}", uuid::Uuid::new_v4()));
    let mut session = open_session(&path, &catalog);
    dock(&mut session);
    let posted = serde_json::to_value(offers(&session)).unwrap();
    let survey = offer(&session, "survey");
    let Objective::Survey {
        targets, required, ..
    } = &survey.objective
    else {
        unreachable!()
    };
    assert!(targets.is_empty());
    let center = survey.waypoint.unwrap();
    let start = session.sectors.start;
    let sector = &mut session.sectors[start];
    let regions = &mut sector.regions.procedural;
    let field = regions
        .fields(center, 1.0)
        .into_iter()
        .find(|f| f.position == center)
        .unwrap();
    let rocks = regions.field_asteroids(&field);
    assert!(rocks.len() > *required);
    let nearest = rocks
        .iter()
        .min_by_key(|rock| center.distance_squared(rock.position) as u64)
        .unwrap();
    let mined = sector.regions.id_offset + i64::from(nearest.id);
    sector
        .regions
        .sync(&mut sector.running.world, &[nearest.position]);
    sector.running.world.remove_entity(mined).unwrap();
    sector.regions.removed(mined);
    shutdown(session).await;

    let mut session = open_session(&path, &catalog);
    assert!(
        session.sectors[start]
            .regions
            .procedural
            .was_removed(nearest.id)
    );
    dock(&mut session);
    assert_eq!(serde_json::to_value(offers(&session)).unwrap(), posted);
    let pilot = account(&session).player_id.clone();
    let accepted = accept(&mut session, "survey");
    let Objective::Survey { targets, .. } = &accepted.objective else {
        unreachable!()
    };
    assert_eq!(targets.len(), *required);
    assert!(!targets.contains(&mined));
    assert_eq!(accepted.reward, survey.reward);
    assert!(accepted.expires_at > session.sectors.tick);
    advance_to_round(&mut session, 1);
    shutdown(session).await;

    let mut session = open_session(&path, &catalog);
    resume(&mut session, &pilot);
    assert_eq!(
        serde_json::to_value(&log(&session).active[0]).unwrap(),
        serde_json::to_value(accepted).unwrap()
    );
    shutdown(session).await;
    std::fs::remove_dir_all(path).unwrap();
}
