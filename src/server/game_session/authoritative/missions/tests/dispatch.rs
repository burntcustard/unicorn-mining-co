use super::*;

// Select freight by item so changing the station rotation does not change the scenario.
fn list_shipment(session: &mut AuthoritativeSession, item: &str, tier: Difficulty) {
    for spec in &mut Arc::make_mut(&mut session.catalog).mission_specs {
        if let Task::Delivery { shipments, .. } = &mut spec.task {
            shipments.retain(|shipment| shipment.item == item);
        }
    }
    list_tier(session, tier, 0);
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

fn release_first(session: &mut AuthoritativeSession) -> i64 {
    let ship = ship(session);
    let id = ship.craft.cargo_contents[0].id();
    ship.craft.docked_to = None;
    ship.craft.object.position = Vector::ZERO;
    ship.cargo_release();
    ship.craft.update_modules(5.0, 1.0, None);
    session.tick(1);
    let sector = &session.sectors[account(session).sector];
    let entity = sector.running.world.entity(id).unwrap();
    let EntityKind::Item(item) = &entity.model else {
        unreachable!()
    };
    assert_eq!(
        item.dispatch_owner.as_deref(),
        Some(account(session).player_id.as_str())
    );
    assert!(item.object.price > 0.0 && item.object.message.is_none() && !item.object.dead);
    id
}

#[test]
fn priority_dispatch_deadline_counts_whole_minutes_from_acceptance() {
    for tier in [Difficulty::Easy, Difficulty::Medium] {
        let mut session = fixture();
        list_shipment(&mut session, "dispatch", tier);
        let start = session.sectors.start;
        let minute = (60.0 / session.catalog.simulation.simulation_step).round() as u64;
        let accepted_at = 37;
        session.sectors[start].running.world.tick = accepted_at;
        let job = accept(&mut session, "delivery");
        let Objective::Deliver {
            bonus_seconds,
            deadline,
            ..
        } = job.objective
        else {
            unreachable!()
        };
        let minutes = bonus_seconds / 60;
        assert!(minutes >= 3);
        assert_eq!(bonus_seconds, minutes * 60);
        assert_eq!(deadline, accepted_at + minutes * minute);
    }
}

#[test]
fn saved_dispatches_round_up_once_without_restarting_the_clock() {
    let session = fixture();
    let step = session.catalog.simulation.simulation_step;
    let ticks = |seconds: u64| (seconds as f64 / step).round() as u64;
    let mut saved = serde_json::to_value(offer(&session, "delivery")).unwrap();
    let delivery = &mut saved["objective"]["Deliver"];
    delivery["shipment"]
        .as_object_mut()
        .unwrap()
        .remove("bonusPercent");
    delivery["shipment"]["bonus"] = 30.into();
    for (seconds, minutes) in [(60, 3), (140, 3), (180, 3), (181, 4)] {
        saved["objective"]["Deliver"]["bonus_seconds"] = seconds.into();
        let mut job: Mission = serde_json::from_value(saved.clone()).unwrap();
        let Objective::Deliver {
            deadline, shipment, ..
        } = &mut job.objective
        else {
            unreachable!()
        };
        // A nonzero legacy flat bonus migrates to a percentage.
        assert_eq!(shipment.bonus_percent, 10);
        *deadline = 37 + ticks(seconds);
        for _ in 0..2 {
            job.restore_site(&session.sectors.map, &session.catalog);
            let Objective::Deliver { deadline, .. } = job.objective else {
                unreachable!()
            };
            assert_eq!(deadline, 37 + ticks(minutes * 60));
        }
    }
}

#[test]
fn priority_dispatch_pays_the_displayed_bonus_only_before_the_deadline() {
    for (offset, via_trade) in [(-1, false), (-1, true), (0, true), (1, false)] {
        let on_time = offset < 0;
        let mut session = fixture();
        list_shipment(&mut session, "dispatch", Difficulty::Easy);
        // Exercise half-credit rounding, from the posted terms through to payment.
        let start = session.sectors.start;
        let station = account(&session).missions.station.unwrap();
        let offers = session.sectors[start]
            .station_offers
            .get_mut(&station)
            .unwrap();
        for job in offers {
            if let Objective::Deliver { shipment, .. } = &mut job.objective {
                shipment.bonus_percent = 10;
                job.reward = Some(65);
            }
        }
        let job = accept(&mut session, "delivery");
        let target = arrive(&mut session, &job);
        let Objective::Deliver {
            station,
            deadline,
            items,
            ..
        } = job.objective
        else {
            unreachable!()
        };
        assert!(deadline > 0);
        session.sectors[target].running.world.tick = deadline.checked_add_signed(offset).unwrap();
        let flight = active_status(&session);
        assert_eq!(flight.bonus_minutes_left, u32::from(on_time));
        assert_eq!(flight.bonus_percent, 0);
        assert_eq!(active_row(&session).reward, 65);
        ship(&mut session).craft.docked_to =
            Some(session.sectors[target].regions.id_offset + station);
        let ready = active_row(&session);
        assert!(ready.can_complete);
        assert_eq!(ready.reward, if on_time { 72 } else { 65 });
        let before = account(&session).credits;
        let sale = session.catalog.item_specs["dispatch"].price.unwrap() * items.len() as f64;
        if via_trade {
            session.dock(1, DockAction::Sell { object_ids: items }, 1);
        } else {
            session.mission_action(1, "COMPLETE", &job.id);
        }
        assert!(cargo_ids(&mut session).is_empty());
        assert_eq!(
            account(&session).credits,
            before + sale + f64::from(ready.reward)
        );
        assert_eq!(log(&session).completed, 1);
    }
}

#[test]
fn another_pilot_can_recover_both_freight_and_valuable_cargo() {
    for item in ["supplies", "diamond"] {
        let mut session = fixture();
        list_shipment(&mut session, item, Difficulty::Easy);
        let contract = accept(&mut session, "delivery");
        let id = release_first(&mut session);
        assert!(!cargo_ids(&mut session).contains(&id));
        let other = dock(&mut session);
        recover(&mut session, other, id);
        assert_eq!(log(&session).active[0].id, contract.id);
        let pilot = session.accounts.get(&other).unwrap();
        let other_ship = session.sectors[pilot.sector]
            .running
            .world
            .entity(pilot.ship_id)
            .and_then(ship_ref)
            .unwrap();
        assert_eq!(other_ship.dispatches().next().unwrap().0, id);
        assert_eq!(manifest(other_ship), [id]);
    }
}

#[test]
fn selling_a_courier_diamond_pays_once_and_only_the_destination_completes_it() {
    for destination in [true, false] {
        let mut session = fixture();
        list_shipment(&mut session, "diamond", Difficulty::Easy);
        let other = accept(&mut session, "survey");
        let contract = accept(&mut session, "delivery");
        let id = cargo_ids(&mut session)[0];
        if destination {
            dock_delivery(&mut session, &contract);
        }
        let price = session.catalog.item_specs["diamond"].price.unwrap();
        let before = account(&session).credits;
        let sale = DockAction::Sell {
            object_ids: vec![id],
        };
        session.dock(1, sale.clone(), 1);
        session.dock(1, sale, 2);
        session.mission_action(1, "COMPLETE", &contract.id);
        let reward = if destination {
            contract.reward(&session.catalog)
        } else {
            0
        };
        assert_eq!(
            account(&session).credits,
            before + price + f64::from(reward)
        );
        assert_eq!(log(&session).completed, u32::from(destination));
        assert_eq!(log(&session).active.len(), 1);
        assert_eq!(log(&session).active[0].id, other.id);
        assert!(cargo_ids(&mut session).is_empty());
        let dock = ship(&mut session).craft.docked_to.unwrap();
        let station = session.sectors[account(&session).sector]
            .running
            .world
            .entity(dock)
            .and_then(station_ref)
            .unwrap();
        assert!(station.craft.cargo_contents.iter().any(|entry| {
            matches!(entry, CargoObject::Item(item) if item.object.id == id && item.dispatch_owner.is_none())
        }));
    }
}

#[test]
fn partial_sales_count_only_original_items_and_pay_the_reward_on_the_last_one() {
    let mut session = fixture();
    list_shipment(&mut session, "opal", Difficulty::Easy);
    let job = accept(&mut session, "delivery");
    dock_delivery(&mut session, &job);
    let Objective::Deliver {
        ref items,
        ref shipment,
        ..
    } = job.objective
    else {
        unreachable!()
    };
    assert!(items.len() > 1);
    let price = session.catalog.item_specs[&shipment.item].price.unwrap();
    let before = account(&session).credits;
    session.dock(
        1,
        DockAction::Sell {
            object_ids: vec![items[0]],
        },
        1,
    );
    assert_eq!(account(&session).credits, before + price);
    let remaining = &log(&session).active[0];
    let offer = remaining.offer(&session.sectors.map, &session.catalog, &[], None);
    assert_eq!(offer.targets, items[1..]);
    assert_eq!(offer.cargo_slots, items.len() - 1);
    session.dock(
        1,
        DockAction::BuyStock {
            object_ids: vec![items[0]],
        },
        2,
    );
    assert_eq!(account(&session).credits, before);
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 1);
    assert_eq!(
        account(&session).credits,
        before + price * (items.len() - 1) as f64 + f64::from(job.reward(&session.catalog))
    );
    assert_eq!(cargo_ids(&mut session), [items[0]]);
}

#[test]
fn destroying_a_released_item_fails_only_its_contract() {
    let mut session = fixture();
    let survey = accept(&mut session, "survey");
    let contract = accept(&mut session, "delivery");
    let id = release_first(&mut session);
    assert_eq!(log(&session).active[0].id, contract.id);
    let sector = account(&session).sector;
    session.sectors[sector].running.world.destroy_entity(id);
    session.tick(1);
    assert_eq!(log(&session).active.len(), 1);
    assert_eq!(log(&session).active[0].id, survey.id);
    assert!(!log(&session).notice.is_empty());
}

#[test]
fn only_the_recovered_diamond_completes_the_contract() {
    let mut session = fixture();
    list_shipment(&mut session, "diamond", Difficulty::Easy);
    let job = accept(&mut session, "delivery");
    let id = release_first(&mut session);
    let world = &session.sectors[account(&session).sector].running.world;
    let cooldown = world.entity(id).unwrap().model.object().pickup_after - world.tick;
    for _ in 0..cooldown {
        session.tick(1);
    }
    recover(&mut session, 1, id);
    dock_delivery(&mut session, &job);
    let original = ship(&mut session).craft.cargo_contents.pop().unwrap();
    let other = Item::new(-3, "diamond", ObjectProperties::default(), &session.catalog).unwrap();
    ship(&mut session)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(other)));
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 0);
    assert_eq!(active_status(&session).collected, 0);
    ship(&mut session).craft.cargo_contents.push(original);
    session.mission_action(1, "COMPLETE", &job.id);
    assert_eq!(log(&session).completed, 1);
    assert_eq!(cargo_ids(&mut session), [-3]);
}

#[tokio::test]
async fn old_world_and_message_freight_upgrade_without_changing_assigned_ids() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut previous = (*catalog).clone();
    previous.item_ids.truncate(6);
    for spec in &mut previous.mission_specs {
        if let Task::Delivery { shipments, .. } = &mut spec.task {
            for shipment in shipments {
                shipment.item = "message".into();
            }
        }
    }
    let path = std::env::temp_dir().join(format!("unicorn-old-freight-{}", uuid::Uuid::new_v4()));
    let mut session = open_session(&path, &Arc::new(previous));
    dock(&mut session);
    relist(&mut session, 2);
    let contract = accept(&mut session, "delivery");
    let ids = cargo_ids(&mut session);
    let owner = account(&session).player_id.clone();
    for entry in &mut ship(&mut session).craft.cargo_contents {
        let CargoObject::Item(item) = entry else {
            unreachable!()
        };
        item.object.message = Some("Mining supplies".into());
        item.dispatch_owner = None;
    }
    shutdown(session).await;

    let mut session = open_session(&path, &catalog);
    resume(&mut session, &owner);
    assert_eq!(log(&session).active[0].id, contract.id);
    assert_eq!(cargo_ids(&mut session), ids);
    assert_eq!(ship(&mut session).dispatches().count(), ids.len());
    let released = release_first(&mut session);
    assert_eq!(released, ids[0]);
    let world = &session.sectors[account(&session).sector].running.world;
    assert_eq!(
        world.entity(released).unwrap().model.object().resource,
        Some(catalog.item_specs["supplies"].resource)
    );
    shutdown(session).await;
    std::fs::remove_dir_all(path).unwrap();
}

#[tokio::test]
async fn selling_salvage_after_restart_fails_only_the_offline_couriers_contract() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let path = std::env::temp_dir().join(format!("unicorn-dispatch-{}", uuid::Uuid::new_v4()));
    let mut session = open_session(&path, &catalog);
    dock(&mut session);
    let owner = account(&session).player_id.clone();
    let survey = accept(&mut session, "survey");
    list_shipment(&mut session, "diamond", Difficulty::Easy);
    let job = accept(&mut session, "delivery");
    let id = release_first(&mut session);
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
    shutdown(session).await;

    let mut session = open_session(&path, &catalog);
    let pilot = resume(&mut session, &player);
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
    assert!(!log.notice.is_empty());
    shutdown(session).await;
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn death_and_stranded_respawn_fail_all_jobs_but_leave_recoverable_cargo() {
    for stranded in [false, true] {
        let mut session = fixture();
        accept(&mut session, "survey");
        list_shipment(&mut session, "diamond", Difficulty::Easy);
        let job = accept(&mut session, "delivery");
        let id = account(&session).missions.deliveries().next().unwrap();
        assert_eq!(cargo_ids(&mut session), [id]);
        assert_eq!(log(&session).active.len(), 2);
        let pilot = ship(&mut session);
        pilot.craft.docked_to = None;
        pilot.craft.object.position = Vector::ZERO;
        if stranded {
            pilot.fuel = 0.0;
        } else {
            for hull in &mut pilot.craft.hulls {
                hull.health = 0.0;
            }
            session.tick(1);
            assert!(log(&session).active.is_empty());
            let world = &session.sectors[account(&session).sector].running.world;
            let diamond = world.entity(id).unwrap().model.object();
            assert_eq!(
                diamond.resource,
                Some(session.catalog.item_specs["diamond"].resource)
            );
            assert!(diamond.message.is_none() && !diamond.dead);
        }
        session.respawn(1);
        assert!(log(&session).active.is_empty());
        assert!(!log(&session).notice.is_empty());
        recover(&mut session, 1, id);
        assert!(cargo_ids(&mut session).contains(&id));
        session.mission_action(1, "COMPLETE", &job.id);
        assert_eq!(log(&session).completed, 0);
    }
}
