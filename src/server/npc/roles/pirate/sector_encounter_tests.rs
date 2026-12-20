use std::sync::Arc;

use crate::gameplay::collision_world::{ColliderPart, CollisionEntity};
use crate::npc::sector::{Bounty, SectorNpcs};
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::test_support::*;
use crate::objects::craft::CargoObject;
use crate::objects::item::Item;
use crate::objects::ship::Ship;
use crate::persistence::SectorState;
use crate::protocol::SimulationEvent;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::sector_generation::generate_sector_map;
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::world::EntityKind;
use crate::specs::{Catalog, InitialModule};
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::vector::Vector;

fn encounter(catalog: &Arc<Catalog>) -> (Fixture, SectorNpcs, i64) {
    let mut fixture = Fixture::new(Arc::clone(catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let pilot = fixture.new_player(home.position + Vector::new(1000.0, 0.0));
    let mut npcs = SectorNpcs::new(0, catalog);
    npcs.set_benchmark_miners(false);
    (fixture, npcs, pilot)
}

fn bounty_fixture(
    catalog: &Arc<Catalog>,
    hull: &str,
    loadout: usize,
) -> (Fixture, SectorNpcs, i64) {
    let (mut fixture, mut npcs, hunter) = encounter(catalog);
    let position = fixture.ship(hunter).craft.object.position;
    fixture
        .regions
        .sync(&mut fixture.running.world, &[position]);
    let player = &mut fixture.players[0];
    let field = fixture
        .regions
        .procedural
        .fields(position, 20_000.0)
        .into_iter()
        .filter(|field| field.position.distance(position) > 5000.0)
        .min_by_key(|field| field.position.distance_squared(position) as u64)
        .unwrap();
    player.bounty = Some(Bounty {
        name: "Captain Comet".into(),
        ship: hull.into(),
        loadout,
        field: field.position,
    });
    player.encounter_after = u64::MAX;
    fixture.ship_mut(hunter).craft.docked_to = Some(1);
    npcs.dispatch(fixture.context());
    assert!(npcs.pirates.ship_ids().next().is_none());
    fixture.ship_mut(hunter).craft.docked_to = None;
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    fixture.running.world.random = SeededRandom::new(402.0);
    npcs.dispatch(fixture.context());
    let pirate = npcs.pirates.bounty_ship("local-user").unwrap();
    (fixture, npcs, pirate)
}

fn reload_bounty(fixture: &mut Fixture, npcs: &mut SectorNpcs) -> (Fixture, SectorNpcs) {
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    let catalog = &fixture.running.world.catalog;
    let mut restored = Fixture::new(Arc::clone(catalog));
    restored.new_player(Vector::ZERO);
    restored.players[0].bounty = fixture.players[0].bounty.clone();
    let mut pilots = SectorNpcs::new(0, catalog);
    pilots.restore(restored.context(), &saved).unwrap();
    (restored, pilots)
}

fn ammo_packs(ship: &Ship) -> Vec<i32> {
    ship.craft
        .cargo_contents
        .iter()
        .filter_map(|entry| match entry {
            CargoObject::Item(item) => item.rounds,
            _ => None,
        })
        .collect()
}

#[test]
fn bounty_loadouts_hit_the_hunter_and_keep_remaining_ammo_after_reload() {
    let mut catalog = Arc::new(Catalog::load().unwrap());
    // Request the second option while keeping the encounter RNG fixed.
    for (hull, weapon, mounts, distance) in [
        ("courser", "cannonSm", &[0, 5][..], 250.0),
        ("mustang", "autogun", &[0], 250.0),
        ("mustang", "laser", &[0], 250.0),
        ("mustang", "plasmaAccelerator", &[0], 250.0),
        ("mustang", "plasmaAccelerator", &[0], 500.0),
        ("mustang", "plasmaAccelerator", &[0], SIGHT_RANGE),
        ("mustang", "autogunTurret", &[2], 250.0),
        ("arrow", "autogun", &[1, 6], 250.0),
    ] {
        let equipment = mounts
            .iter()
            .map(|&mount| InitialModule {
                mount,
                module: weapon.into(),
                ..Default::default()
            })
            .collect();
        Arc::make_mut(&mut catalog)
            .pirate_spec
            .bounty_loadouts
            .insert(hull.into(), vec![Vec::new(), equipment]);
        let (mut fixture, mut npcs, pirate) = bounty_fixture(&catalog, hull, 1);
        let ship = fixture.ship(pirate);
        let observer = ship.craft.object.player_number.unwrap();
        // The default Mustang has no explicit definition ID on its live object.
        assert_eq!(
            ship.craft.object.definition_id,
            if hull == "mustang" { "" } else { hull }
        );
        let tools: Vec<_> = catalog.ship_specs[hull]
            .initial_loadout
            .iter()
            .filter(|slot| matches!(slot.module.as_str(), "hornDrill" | "searchLight"))
            .cloned()
            .collect();
        let check_loadout = |ship: &Ship| {
            for tool in &tools {
                assert!(
                    ship.craft.mounts[tool.mount].module.is_none(),
                    "{hull} retained {}",
                    tool.module
                );
            }
            let weapons = intact_modules(ship)
                .filter(|m| matches!(m.spec.behavior.as_str(), "weapon" | "beam"));
            assert_eq!(weapons.count(), mounts.len());
            for &slot in mounts {
                let mount = &ship.craft.mounts[slot];
                assert!(mount.accepts(weapon));
                assert_eq!(mount.module.as_ref().unwrap().definition_id, weapon);
            }
        };
        check_loadout(ship);
        let loaded = ammo_packs(ship);
        assert_eq!(
            !loaded.is_empty(),
            catalog.module_specs[weapon].ammo.is_some()
        );
        // Give the controller a clear line of sight. Run actual NPC inputs,
        // power, activation and ammunition consumption through the simulation.
        let hunter = fixture.players[0].ship_id;
        let position = Vector::new(100_000.0, 0.0);
        fixture.ship_mut(hunter).craft.object.position = position;
        let object = &mut fixture.ship_mut(pirate).craft.object;
        object.position = position - Vector::new(distance, 0.0);
        object.rotation = 0.0;
        let timeout = ((catalog.pirate_spec.attack_delay + 15.0)
            / catalog.simulation.simulation_step) as usize;
        let mut volley = 0;
        let hit = (0..timeout).any(|_| {
            npcs.update(fixture.context());
            let events = fixture.step();
            if volley == 0 && weapon != "laser" {
                volley = fixture.running.world.entities().filter(|entity| {
                    matches!(&entity.model, EntityKind::Projectile(shot)
                        if shot.object.player_number == Some(observer) && shot.object.definition_id == weapon)
                }).count();
            }
            events.iter().filter_map(crate::npc::shared::combat_flight::hit)
                .any(|shot| shot == (hunter, observer))
        });
        assert!(
            hit,
            "{hull} did not hit the hunter with {weapon} from {distance}m"
        );
        if weapon != "laser" {
            assert_eq!(volley, mounts.len(), "{weapon}");
        }
        let remaining = ammo_packs(fixture.ship(pirate));
        if !loaded.is_empty() {
            assert!(remaining.iter().sum::<i32>() < loaded.iter().sum::<i32>());
        }
        // Older Mustang and Arrow patrols kept their stock mining equipment.
        let mut ids = fixture.running.world.ids;
        let ship = fixture.ship_mut(pirate);
        if !tools.is_empty() {
            ship.fit_loadout(&tools, &catalog, || ids.object()).unwrap();
        }
        ship.craft.mounts[mounts[0]].health = 1.0;
        let (restored, _) = reload_bounty(&mut fixture, &mut npcs);
        let ship = restored.ship(pirate);
        assert_eq!(ammo_packs(ship), remaining, "{weapon}");
        assert_eq!(ship.craft.mounts[mounts[0]].health, 1.0);
        check_loadout(ship);
    }
}

#[test]
fn bounty_patrol_visits_seeded_points_until_the_hunter_is_in_sight() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, pirate) = bounty_fixture(&catalog, "courser", 0);
    let hunter = fixture.players[0].ship_id;
    let home = fixture.ship(hunter).craft.object.position;
    let field = fixture.players[0].bounty.as_ref().unwrap().field;
    let start = fixture.ship(pirate).craft.object.position;
    let rules = &catalog.pirate_spec;
    assert!(start.distance(field) <= rules.patrol_radius);
    assert!(start.distance(home) >= rules.patrol_clearance);
    assert!(fixture.running.world.entities().any(|e| {
        matches!(&e.model, EntityKind::Asteroid(rock)
            if rock.object.position.distance(start) <= SIGHT_RANGE)
    }));

    let mut points = Vec::new();
    let mut peak = 0.0_f64;
    for _ in 0..(120.0 / catalog.simulation.simulation_step) as usize {
        npcs.update(fixture.context());
        let npc = &npcs.pirates.pirates[0];
        let object = &fixture.ship(pirate).craft.object;
        assert_eq!(npc.state.activity, super::Activity::Patrolling);
        assert!(npc.aggressors.is_empty());
        assert!(npc.state.input.target_id.is_none() && !npc.state.input.fire);
        peak = peak.max(object.velocity.length());
        let point = npc.state.destination;
        if points.last() != Some(&point) {
            if let Some(&last) = points.last() {
                assert!(
                    object.position.distance(last) < 100.0,
                    "missed {last:?} at {:?}",
                    object.position
                );
            }
            assert!(point.distance(field) <= rules.patrol_radius);
            points.push(point);
            if points.len() == 3 {
                break;
            }
        }
        fixture.step();
    }
    assert_eq!(points.len(), 3);
    assert!(
        (rules.patrol_speed * 0.5..rules.patrol_speed * 1.2).contains(&peak),
        "peak {peak}"
    );
    assert!(npcs.drain_messages().next().is_none());

    let (mut replay, mut pilots, other) = bounty_fixture(&catalog, "courser", 0);
    assert_eq!(replay.ship(other).craft.object.position, start);
    pilots.update(replay.context());
    assert_eq!(pilots.pirates.pirates[0].state.destination, points[0]);

    // When the hunter moves out of sight, resume patrolling the same field.
    let nearby = fixture.ship(pirate).craft.object.position + Vector::new(450.0, 0.0);
    for (position, visible) in [(nearby, true), (home, false)] {
        fixture.ship_mut(hunter).craft.object.position = position;
        fixture.running.world.tick += 30;
        npcs.update(fixture.context());
        let state = &npcs.pirates.pirates[0].state;
        assert_eq!(state.victim_visible, visible);
        assert_eq!(state.activity == super::Activity::Patrolling, !visible);
        assert!(state.destination.distance(field) <= rules.patrol_radius);
    }
}

#[test]
fn named_bounty_leaves_wreckage_and_only_credits_its_hunters_lethal_hit() {
    let catalog = Arc::new(Catalog::load().unwrap());
    for by_hunter in [false, true] {
        let (mut fixture, mut npcs, pirate) = bounty_fixture(&catalog, "courser", 0);
        let hunter = fixture.players[0].observer_id;
        let ship = fixture.ship(pirate);
        let observer = ship.craft.object.player_number.unwrap();
        assert_eq!(ship.craft.object.name, "Captain Comet");
        assert!(ship.craft.object.hostile);
        let start = ship.craft.object.position;
        for _ in 0..40 {
            npcs.dispatch(fixture.context());
            npcs.update(fixture.context());
            fixture.step();
        }
        assert_eq!(npcs.pirates.ship_ids().count(), 1);
        assert_ne!(fixture.ship(pirate).craft.object.position, start);
        assert!(
            npcs.drain_messages()
                .all(|message| message.cargo_demand.is_none())
        );

        let ship = fixture.ship_mut(pirate);
        let position = ship.craft.object.position;
        let radius = ship.craft.object.radius;
        let hulls = ship.craft.hulls.len();
        let cockpit = ship.craft.cockpit.unwrap();
        let mut target = None;
        ship.with_colliders(|colliders| {
            target = colliders
                .iter()
                .map(|hit| hit.user_data)
                .find(|hit| matches!(hit.part, ColliderPart::Hull(index) if index == cockpit));
        });
        let target = target.unwrap();
        ship.damage(target, 1.0, hunter, &mut Vec::new());
        let attacker = if by_hunter { hunter } else { 99 };
        ship.damage(target, 10_000.0, attacker, &mut Vec::new());
        assert!(!npcs.bounty_killed_by("local-user", hunter));
        fixture.step();
        for ship in fixture.running.world.take_destroyed_ships() {
            npcs.remember_destroyed_ship(&ship);
        }
        assert_eq!(npcs.bounty_killed_by("local-user", hunter), by_hunter);
        assert!(!npcs.bounty_killed_by("other-user", hunter));
        npcs.update(fixture.context());
        assert!(!npcs.bounty_killed_by("local-user", hunter));
        assert!(fixture.running.world.player(observer).is_none());
        assert!(!fixture.inputs.contains_key(&observer));
        let fragments = fixture.running.world.entities().filter(|entity| {
            matches!(&entity.model, EntityKind::Craft(craft)
                if craft.is_wreckage() && craft.object.position.distance(position) <= radius)
        });
        // Modules on the destroyed cockpit can break off in addition to the hull.
        assert!(fragments.count() >= hulls);
    }
}

#[test]
fn identical_bounties_belong_to_separate_hunters() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, first) = bounty_fixture(&catalog, "courser", 0);
    let hunter = fixture.players[0].ship_id;
    let position = fixture.ship(hunter).craft.object.position;
    fixture.new_player(position + Vector::new(200.0, 0.0));
    fixture.players[1].account = "second-user".into();
    fixture.players[1].bounty = fixture.players[0].bounty.clone();
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    npcs.dispatch(fixture.context());
    let second = npcs.pirates.bounty_ship("second-user").unwrap();
    assert_ne!(first, second);
    assert_eq!(npcs.pirates.ship_ids().count(), 2);
    fixture.players[0].bounty = None;
    npcs.update(fixture.context());
    assert!(fixture.running.world.entity(first).is_none());
    assert_eq!(npcs.pirates.ship_ids().collect::<Vec<_>>(), [second]);
}

#[test]
fn restored_bounty_retires_when_its_hunter_disconnects() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, pirate) = bounty_fixture(&catalog, "arrow", 0);
    let (mut restored, mut restored_npcs) = reload_bounty(&mut fixture, &mut npcs);
    restored_npcs.update(restored.context());
    assert_eq!(
        restored_npcs.pirates.bounty_ship("local-user"),
        Some(pirate)
    );
    restored.players[0].connected = false;
    restored_npcs.update(restored.context());
    assert!(restored.running.world.entity(pirate).is_none());
    assert!(restored_npcs.pirates.ship_ids().next().is_none());
}

#[test]
fn a_delivery_raid_cuts_across_the_gate_approach_and_attacks_without_a_cargo_demand() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, courier) = encounter(&catalog);
    let start = fixture.ship(courier).craft.object.position;
    fixture.players[0].encounter_after = u64::MAX;
    let gate = start + Vector::new(5000.0, 0.0);
    fixture.players[0].mission_raid = Some(gate);
    assert!(npcs.dispatch(fixture.context()).is_empty());

    let approach = gate - Vector::new(3800.0, 0.0);
    fixture.ship_mut(courier).craft.object.position = approach;
    fixture.ship_mut(courier).craft.transit_time = 1.0;
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    assert!(npcs.dispatch(fixture.context()).is_empty());
    fixture.ship_mut(courier).craft.transit_time = 0.0;
    fixture.players[0].mission_raid = None;
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    assert!(npcs.dispatch(fixture.context()).is_empty());
    assert!(npcs.pirates.pirates.is_empty());

    fixture.players[0].mission_raid = Some(gate);
    fixture.ship_mut(courier).craft.object.velocity = Vector::new(255.0, 0.0);
    let observer = fixture.players[0].observer_id;
    fixture.inputs.entry(observer).or_default().input.thrust = 1.0;
    fixture.running.world.tick = npcs.pirates.dispatch_at;
    let intercepted = npcs.dispatch(fixture.context());
    assert_eq!(intercepted, [observer]);
    fixture.players[0].mission_raid = None;
    let pirate = npcs.pirates.ship_ids().next().unwrap();
    let craft = &fixture.ship(pirate).craft;
    assert!(craft.docked_to.is_none() && craft.launching == 0.0);
    let position = craft.object.position;
    assert!(position.distance(gate) < approach.distance(gate));
    assert!((900.0..=1300.0).contains(&position.distance(approach)));
    assert!(fixture.running.world.entities().all(|entity| {
        let other = entity.model.object();
        other.id == pirate || other.position.distance(position) > other.radius + craft.object.radius
    }));

    let timeout = (12.0 / catalog.simulation.simulation_step) as usize;
    assert!((0..timeout).any(|_| {
        npcs.update(fixture.context());
        fixture.step();
        npcs.pirates.pirates[0].state.input.fire
    }));
    assert!(fixture.ship(courier).craft.object.position.x < gate.x);
    assert!(
        npcs.drain_messages()
            .all(|message| message.cargo_demand != Some(pirate))
    );
    fixture.ship_mut(courier).craft.docked_to = Some(1);
    npcs.update(fixture.context());
    assert_eq!(
        npcs.pirates.pirates[0].state.activity,
        super::Activity::Returning
    );
}

#[test]
fn a_docked_victim_escapes_once_while_another_ship_fights_the_pirate() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, courier) = encounter(&catalog);
    let start = fixture.ship(courier).craft.object.position;
    fixture.players[0].mission_raid = Some(start + Vector::new(3000.0, 0.0));
    npcs.dispatch(fixture.context());
    let greeting = npcs.drain_messages().next().unwrap();
    assert!(greeting.text.contains(&fixture.players[0].display_name));

    let pirate = &mut npcs.pirates.pirates[0];
    let position = fixture.ship(pirate.ship_id).craft.object.position;
    let defender = fixture.new_player(position + Vector::new(400.0, 0.0));
    fixture.players[1].account = "defender".into();
    pirate.aggressors.insert(fixture.players[1].observer_id);
    fixture.ship_mut(courier).craft.docked_to = Some(pirate.state.home_id);

    for tick in [1, 2, 300] {
        fixture.running.world.tick = tick;
        npcs.update(fixture.context());
    }
    let escaped =
        catalog.pirate_dialog.escaped[0].replace("{player}", &fixture.players[0].display_name);
    let messages: Vec<_> = npcs.drain_messages().collect();
    let replies = messages.iter().filter(|m| m.text == escaped);
    let cancellations = messages.iter().filter(|m| m.cargo_demand == Some(0));
    assert_eq!(replies.count(), 1);
    assert_eq!(cancellations.count(), 1);
    assert_eq!(
        npcs.pirates.pirates[0].state.input.target_id,
        Some(defender)
    );
}

#[test]
fn a_delivery_raid_can_intercept_between_gates_without_a_station_to_launch_from() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let map = generate_sector_map(1, &catalog).unwrap();
    let sector = map.sector("helenos").unwrap();
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    fixture.regions = StreamingRegions::new(1, &catalog, Some(sector));
    let gate = sector.gate_sites[0].position;
    let approach = gate + Vector::new(3800.0, 0.0);
    assert!(fixture.regions.nearest_station(approach).is_none());
    let courier = fixture.new_player(approach);
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.set_benchmark_miners(false);
    fixture.players[0].mission_raid = Some(gate);
    assert_eq!(
        npcs.dispatch(fixture.context()),
        [fixture.players[0].observer_id]
    );
    fixture.ship_mut(courier).craft.transit_time = 1.0;
    npcs.update(fixture.context());
    npcs.update(fixture.context());
    assert!(npcs.pirates.pirates.is_empty());
}

fn raider_with_dispatch(catalog: &Arc<Catalog>) -> (Fixture, SectorNpcs, i64, i64) {
    let (mut fixture, mut npcs, courier) = encounter(catalog);
    let position = fixture.ship(courier).craft.object.position;
    let id = fixture.running.world.ids.entity();
    let mut diamond = Item::new(id, "diamond", ObjectProperties::default(), catalog).unwrap();
    diamond.dispatch_owner = Some("local-user".into());
    fixture.ship_mut(courier).craft.cargo_contents = vec![CargoObject::Item(Box::new(diamond))];
    fixture.players[0].mission_raid = Some(position + Vector::new(3000.0, 0.0));
    npcs.dispatch(fixture.context());
    let pirate = npcs.pirates.ship_ids().next().unwrap();
    let observer = fixture.ship(pirate).craft.object.player_number.unwrap();
    let player = fixture.players[0].observer_id;
    fixture
        .inputs
        .entry(player)
        .or_default()
        .input
        .cargo_release = true;
    let timeout = (30.0 / catalog.simulation.simulation_step) as usize;
    assert!((0..timeout).any(|_| {
        npcs.update(fixture.context());
        let events = fixture.step();
        npcs.after_tick(fixture.context(), &events);
        events.iter().any(|event| matches!(event,
            SimulationEvent::ItemCollected { by, item_id, .. } if *by == observer && *item_id == id
        ))
    }));
    assert!(npcs.take_sold_dispatches().is_empty());
    assert!(fixture.running.world.lost_dispatches.is_empty());
    (fixture, npcs, pirate, id)
}

#[test]
fn raider_sells_a_captured_dispatch_after_reload_without_the_courier() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, pirate, id) = raider_with_dispatch(&catalog);
    let dock = npcs.pirates.pirates[0].state.home_id;
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();

    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.running.world.tick = fixture.running.world.tick;
    let mut pilots = SectorNpcs::new(restored.running.world.tick, &catalog);
    pilots.restore(restored.context(), &saved).unwrap();
    assert_eq!(
        restored.ship(pirate).dispatches().next(),
        Some((id, "local-user".into()))
    );
    let timeout = (120.0 / catalog.simulation.simulation_step) as usize;
    for step in 0..timeout {
        if step % 15 == 0 {
            restored.regions.sync(&mut restored.running.world, &[]);
        }
        restored.running.world.activate_station_physics(&[]);
        pilots.update(restored.context());
        if restored.running.world.entity(pirate).is_none() {
            break;
        }
        restored.step();
    }
    assert_eq!(pilots.take_sold_dispatches(), [(id, "local-user".into())]);
    assert!(restored.running.world.lost_dispatches.is_empty());
    let EntityKind::Station(station) = &restored.running.world.entity(dock).unwrap().model else {
        panic!("expected the home station");
    };
    assert!(
        station
            .craft
            .cargo_contents
            .iter()
            .any(|cargo| matches!(cargo,
                CargoObject::Item(item) if item.object.id == id && item.dispatch_owner.is_none()
            ))
    );
}

#[test]
fn destroying_a_raider_leaves_the_dispatch_for_recovery() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, pirate, id) = raider_with_dispatch(&catalog);
    for hull in &mut fixture.ship_mut(pirate).craft.hulls {
        hull.health = 0.0;
    }
    fixture.step();
    for ship in fixture.running.world.take_destroyed_ships() {
        npcs.remember_destroyed_ship(&ship);
    }
    npcs.update(fixture.context());
    assert!(fixture.running.world.entity(pirate).is_none());
    assert!(npcs.take_sold_dispatches().is_empty());
    assert!(fixture.running.world.lost_dispatches.is_empty());
    let EntityKind::Item(diamond) = &fixture.running.world.entity(id).unwrap().model else {
        panic!("expected the original diamond");
    };
    assert_eq!(diamond.dispatch_owner.as_deref(), Some("local-user"));
    assert!(!diamond.object.dead);
    let courier = fixture.players[0].ship_id;
    fixture
        .ship_mut(courier)
        .craft
        .set_module_active("cargoHatch", true);
    fixture.running.collect(courier, id, &mut Vec::new());
    assert_eq!(
        fixture.ship(courier).dispatches().next(),
        Some((id, "local-user".into()))
    );
}

#[test]
fn stationless_raider_keeps_the_dispatch_until_it_escapes() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let (mut fixture, mut npcs, pirate, id) = raider_with_dispatch(&catalog);
    let state = &mut npcs.pirates.pirates[0].state;
    state.home_id = 0;
    state.activity = super::Activity::Returning;
    npcs.update(fixture.context());
    assert!(fixture.running.world.entity(pirate).is_some());
    assert!(fixture.running.world.lost_dispatches.is_empty());
    let courier = fixture.players[0].ship_id;
    fixture.ship_mut(courier).craft.object.position.x +=
        2.0 * catalog.simulation.replication.entity_unload;
    npcs.update(fixture.context());
    assert!(fixture.running.world.entity(pirate).is_none());
    assert!(npcs.take_sold_dispatches().is_empty());
    assert_eq!(
        fixture.running.world.lost_dispatches,
        [(id, "local-user".into())]
    );
}

#[test]
fn pirates_launch_from_generated_stations_and_demand_cargo_privately() {
    let catalog = Arc::new(Catalog::load().unwrap());
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let home = fixture.regions.nearest_station(Vector::ZERO).unwrap();
    let position = home.position + Vector::new(1000.0, 0.0);
    let victim = fixture.new_player(position);
    let id = fixture.running.world.ids.entity();
    let mut cargo = Item::new(id, "diamond", ObjectProperties::default(), &catalog).unwrap();
    cargo.object.mined = true;
    cargo.object.price = catalog.pirate_spec.cargo_value_threshold + 1.0;
    fixture
        .ship_mut(victim)
        .craft
        .cargo_contents
        .push(CargoObject::Item(Box::new(cargo)));

    let mut npcs = SectorNpcs::new(fixture.running.world.tick, &catalog);
    npcs.set_benchmark_miners(true);
    npcs.dispatch(fixture.context());
    let pirate = npcs.pirates.ship_ids().next().unwrap();
    assert!(npcs.miners.is_empty(), "the home launch bay has a pirate");
    let observer = fixture.ship(pirate).craft.object.player_number.unwrap();
    assert_eq!(
        fixture
            .running
            .world
            .player(observer)
            .unwrap()
            .observer_range,
        SIGHT_RANGE
    );
    let craft = &fixture.ship(pirate).craft;
    let offset = catalog.station_specs[&home.definition_id].launch_offset;
    assert!((craft.object.position.distance(home.position) - offset).abs() < 1e-9);
    assert_eq!(craft.launching, catalog.simulation.flight.launch_duration);
    assert!(craft.object.hostile);
    assert!(
        matches!(craft.cargo_contents.as_slice(), [CargoObject::Item(ammo)] if ammo.rounds.is_some())
    );

    let craft = &mut fixture.ship_mut(pirate).craft;
    craft.object.position = position + Vector::new(100.0, 0.0);
    craft.launching = 0.0;
    npcs.update(fixture.context());
    assert_eq!(fixture.ship(pirate).npc_state, "Waiting");
    assert!(fixture.inputs.contains_key(&observer));
    let messages = npcs.drain_messages().collect::<Vec<_>>();
    assert!(messages.iter().any(|message| message.recipient.is_none()
        && message.role == "hostile"
        && message.text.contains(&fixture.players[0].display_name)));
    assert!(
        messages
            .iter()
            .any(|message| message.recipient.as_deref() == Some("local-user")
                && message.cargo_demand == Some(pirate))
    );
    fixture.ship_mut(pirate).craft.object.dead = true;
    fixture.running.world.destroy_entity(pirate);
    for ship in fixture.running.world.take_destroyed_ships() {
        npcs.remember_destroyed_ship(&ship);
    }
    npcs.update(fixture.context());
    assert!(fixture.running.world.player(observer).is_none());
    assert!(!fixture.inputs.contains_key(&observer));
    let messages = npcs.drain_messages().collect::<Vec<_>>();
    assert!(
        messages
            .iter()
            .any(|message| catalog.pirate_dialog.destroyed.contains(&message.text))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.recipient.as_deref() == Some("local-user")
                && message.cargo_demand == Some(0))
    );
    assert!(fixture.players[0].encounter_after > fixture.running.world.tick);
    fixture.running.world.tick = npcs.miner_dispatch_at;
    npcs.dispatch(fixture.context());
    assert_eq!(npcs.miners.len(), 1);
}
