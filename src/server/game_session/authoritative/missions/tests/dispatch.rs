use super::*;

fn wreck_courier(session: &mut AuthoritativeSession) -> (Mission, i64) {
    relist(session, 3);
    let contract = accept(session, "delivery");
    let id = account(session).missions.deliveries().next().unwrap();
    let sell = DockAction::Sell {
        object_ids: vec![id],
    };
    session.dock(1, sell, 1);
    assert_eq!(cargo_ids(session), [id]);
    let catalog = Arc::clone(&session.catalog);
    let ship = ship(session);
    assert!(ship.releasable_item(&catalog).is_none());
    ship.craft.docked_to = None;
    ship.craft.object.position = Vector::ZERO;
    for hull in &mut ship.craft.hulls {
        hull.health = 0.0;
    }
    session.tick(1);
    assert_eq!(log(session).active[0].id, contract.id);
    let world = &session.sectors[account(session).sector].running.world;
    let diamond = world.entity(id).unwrap().model.object();
    assert_eq!(
        diamond.resource,
        Some(catalog.item_specs["diamond"].resource)
    );
    assert!(diamond.message.is_none() && !diamond.dead);
    (contract, id)
}

fn recover(session: &mut AuthoritativeSession, pilot: i64, id: i64) {
    let account = session.accounts.get(&pilot).unwrap();
    let running = &mut session.sectors[account.sector].running;
    let ship_id = account.ship_id;
    let ship = running
        .world
        .entity_mut(ship_id)
        .and_then(ship_mut)
        .unwrap();
    ship.craft.docked_to = None;
    ship.craft.set_module_active("cargoHatch", true);
    running.collect(ship_id, id, &mut session.events);
    assert!(running.world.entity(id).is_none());
}

#[test]
fn only_the_recovered_diamond_completes_the_contract() {
    let mut session = fixture();
    let (job, id) = wreck_courier(&mut session);
    session.respawn(1);
    recover(&mut session, 1, id);
    let target = arrive(&mut session, &job);
    let Objective::Deliver { station, .. } = job.objective else {
        unreachable!()
    };
    ship(&mut session).craft.docked_to = Some(session.sectors[target].regions.id_offset + station);
    let original = ship(&mut session).craft.cargo_contents.pop().unwrap();
    let other = Item::new(-3, "diamond", ObjectProperties::default(), &session.catalog).unwrap();
    ship(&mut session)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(other)));
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 0);
    let sector = &session.sectors[target];
    let status = job.status(
        sector
            .running
            .world
            .entity(account(&session).ship_id)
            .and_then(ship_ref),
        sector,
    );
    assert_eq!(status.collected, 0);
    ship(&mut session).craft.cargo_contents.push(original);
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 1);
    assert_eq!(cargo_ids(&mut session), [-3]);
}

#[tokio::test]
async fn selling_salvage_after_restart_fails_only_the_offline_couriers_contract() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let path = std::env::temp_dir().join(format!("unicorn-dispatch-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let open = || {
        let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
        session
            .open_player_accounts(path.join("world.sqlite"), path.join("backups"))
            .unwrap();
        session
    };
    let mut session = open();
    dock(&mut session);
    let owner = account(&session).player_id.clone();
    let survey = accept(&mut session, "survey");
    let (job, id) = wreck_courier(&mut session);
    let pilot = session.create_account(Instant::now()).unwrap();
    session.play(pilot);
    recover(&mut session, pilot, id);
    let seller = session.accounts.get(&pilot).unwrap();
    let player = seller.player_id.clone();
    let credits = seller.credits;
    let world = &mut session.sectors[seller.sector].running.world;
    world
        .entity_mut(seller.ship_id)
        .and_then(ship_mut)
        .unwrap()
        .craft
        .docked_to = Some(job.origin);
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    drop(session);

    let mut session = open();
    let pilot = session
        .load_account(&player, Instant::now())
        .unwrap()
        .unwrap();
    session.play(pilot);
    let sell = |object_ids| DockAction::Sell { object_ids };
    session.dock(pilot, sell(vec![id, id]), 1);
    assert_eq!(session.accounts.get(&pilot).unwrap().credits, credits);
    session.dock(pilot, sell(vec![id]), 2);
    assert_eq!(
        session.accounts.get(&pilot).unwrap().credits,
        credits + catalog.item_specs["diamond"].price.unwrap()
    );
    let owner = session
        .load_account(&owner, Instant::now())
        .unwrap()
        .unwrap();
    let log = &session.accounts.get(&owner).unwrap().missions.log;
    assert_eq!(log.active.len(), 1);
    assert_eq!(log.active[0].id, survey.id);
    assert_eq!(log.completed, 0);
    assert!(log.notice.contains("sold"));
    session
        .shutdown(tokio::time::Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    drop(session);
    std::fs::remove_dir_all(path).unwrap();
}
