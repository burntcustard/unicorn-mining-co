use super::*;

pub(super) fn field_ids(session: &mut AuthoritativeSession, job: &Mission) -> Vec<i64> {
    let center = job.waypoint.unwrap();
    let target = session.sectors.index_of(&job.destination).unwrap();
    session.sectors.load(target, Instant::now(), 0).unwrap();
    let regions = &mut session.sectors[target].regions;
    let field = regions
        .procedural
        .fields(center, 1.0)
        .into_iter()
        .find(|field| field.position == center)
        .unwrap();
    regions
        .procedural
        .field_asteroids(&field)
        .iter()
        .map(|rock| regions.id_offset + i64::from(rock.id))
        .collect()
}

#[test]
fn listing_replaces_only_the_invalid_survey_and_a_stale_click_cannot_accept_it() {
    let mut session = fixture();
    let other = dock(&mut session);
    let claimed = accept(&mut session, "bounty");
    let job = offer(&session, "survey");
    let Objective::Survey { required, .. } = job.objective else {
        unreachable!()
    };
    let before = offers(&session).to_vec();
    let start = session.sectors.start;
    let ids = field_ids(&mut session, &job);
    for &id in &ids[required - 1..] {
        session.sectors[start].regions.restore_removal(id);
    }
    session.mission_action(other, "LIST", "");
    let replacement = offer(&session, "survey");
    assert_ne!(replacement.id, job.id);
    assert_ne!(replacement.waypoint, job.waypoint);
    assert_eq!(offers(&session).len(), before.len());
    for (old, new) in before.iter().zip(offers(&session)) {
        assert_ne!(new.id, claimed.id);
        if old.id != job.id {
            assert_eq!(
                serde_json::to_value(old).unwrap(),
                serde_json::to_value(new).unwrap()
            );
        }
    }
    session.mission_action(1, "ACCEPT", &job.id);
    assert_eq!(log(&session).active.len(), 1);
    session.mission_action(1, "LIST", "");
    assert_eq!(offer(&session, "survey").id, replacement.id);
    assert_eq!(accept(&mut session, "survey").id, replacement.id);
}

#[test]
fn accepting_rechecks_a_distant_field_mined_out_since_listing() {
    let mut session = fixture();
    list_tier(&mut session, Difficulty::Hard, 0);
    let job = offer(&session, "survey");
    let target = session.sectors.index_of(&job.destination).unwrap();
    assert!(session.sectors.runtimes[target].is_none());
    for id in field_ids(&mut session, &job) {
        session.sectors[target].regions.restore_removal(id);
    }
    session.mission_action(1, "ACCEPT", &job.id);
    assert!(log(&session).active.is_empty());
    assert_eq!(offers(&session).len(), BOARD_SIZE);
    assert!(!offers(&session).iter().any(|m| m.id == job.id));
    let replacement = offer(&session, "survey");
    session.mission_action(1, "LIST", "");
    assert_eq!(accept(&mut session, "survey").id, replacement.id);
}

#[test]
fn accepted_survey_uses_unscanned_spares_in_the_same_field_then_fails_without_payment() {
    let mut session = fixture();
    let job = accept(&mut session, "survey");
    let start = session.sectors.start;
    let ids = field_ids(&mut session, &job);
    let credits = account(&session).credits;
    // Simulate a completed scan. That surviving rock cannot be marked again.
    let active = &mut session.accounts.get_mut(&1).unwrap().missions.log.active[0];
    let Objective::Survey {
        scanned,
        targets,
        excluded,
        positions,
        ore_targets,
        ..
    } = &mut active.objective
    else {
        unreachable!()
    };
    let completed = targets.remove(1);
    positions.remove(1);
    ore_targets.retain(|&id| id != completed);
    excluded.push(completed);
    *scanned = 1;
    let mined = targets[0];
    let survivors = targets[1..].to_vec();
    session.sectors[start].regions.restore_removal(mined);
    session.update_missions(start);
    let revised = &log(&session).active[0];
    assert_eq!(revised.id, job.id);
    assert_eq!(revised.waypoint, job.waypoint);
    assert_eq!(revised.reward, job.reward);
    assert_eq!(revised.expires_at, job.expires_at);
    let Objective::Survey {
        targets,
        scanned,
        required,
        ..
    } = &revised.objective
    else {
        unreachable!()
    };
    assert_eq!(*scanned, 1);
    assert_eq!(targets.len(), required - 1);
    assert!(targets.starts_with(&survivors));
    assert!(
        targets
            .iter()
            .all(|&id| ids.contains(&id) && id != completed && id != mined)
    );

    for id in ids {
        if id != completed {
            session.sectors[start].regions.restore_removal(id);
        }
    }
    session.update_missions(start);
    assert!(log(&session).active.is_empty());
    assert!(!log(&session).notice.is_empty());
    assert_eq!(account(&session).credits, credits);
    assert_eq!(log(&session).completed, 0);
    session.mission_action(1, "LIST", "");
    assert_eq!(offers(&session).len(), BOARD_SIZE - 1);
}
