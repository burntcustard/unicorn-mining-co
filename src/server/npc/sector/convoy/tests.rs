use super::*;
use crate::npc::shared::ship_status::intact_modules;
use crate::npc::test_support::Fixture;
use crate::objects::craft::CargoObject;
use crate::persistence::SectorState;
use crate::protocol::SimulationEvent;
use crate::specs::Catalog;
use crate::utilities::seeded_random::SeededRandom;
use std::sync::Arc;

const START: Vector = Vector {
    x: 100_000.0,
    y: 0.0,
};
const END: Vector = Vector {
    x: 120_000.0,
    y: 0.0,
};

fn convoy(ambush: bool, difficulty: Difficulty) -> (Fixture, SectorNpcs, i64) {
    let mut fixture = Fixture::new(Arc::new(Catalog::load().unwrap()));
    fixture.new_player(START + Vector::new(0.0, 550.0));
    let (npcs, id) = spawn(&mut fixture, ambush, difficulty);
    (fixture, npcs, id)
}

fn spawn(fixture: &mut Fixture, ambush: bool, difficulty: Difficulty) -> (SectorNpcs, i64) {
    let mut npcs = SectorNpcs::new(0, &fixture.running.world.catalog);
    let plan = mission::Convoy {
        ambush,
        pilot: "Rory".into(),
        guards: match (ambush, difficulty) {
            (false, _) => 0,
            (true, Difficulty::Hard) => 2,
            _ => 1,
        },
        turrets: if ambush && difficulty == Difficulty::Hard {
            2
        } else {
            0
        },
        ship: if difficulty == Difficulty::Easy {
            "finch"
        } else {
            "kestrel"
        }
        .into(),
        gold: 4,
        ..Default::default()
    };
    let id = npcs
        .spawn_convoy(
            fixture.context(),
            Spawn {
                owner: "local-user",
                difficulty,
                plan: &plan,
                position: START,
                station: None,
                destination: END,
            },
        )
        .unwrap();
    let ship = fixture.ship(id);
    assert!(intact_modules(ship).any(|module| module.spec.behavior == "cargoHatch"));
    assert_eq!(
        intact_modules(ship).filter(|m| m.spec.turret).count(),
        plan.turrets
    );
    let group = npcs.convoy(id).unwrap();
    assert_eq!(group.wing.len(), plan.guards);
    for member in std::iter::once(id).chain(group.wing_ids()) {
        assert!(!has_mining_equipment(fixture.ship(member)));
    }
    (npcs, id)
}

fn clear_rocks(fixture: &mut Fixture) {
    let obstacles: Vec<_> = fixture
        .running
        .world
        .entities()
        .filter(|e| e.model.object().kind == "asteroid")
        .map(|e| e.model.object().id)
        .collect();
    for asteroid in obstacles {
        fixture.running.world.remove_entity(asteroid);
    }
}

fn hit(target_id: i64) -> SimulationEvent {
    SimulationEvent::LaserDamage {
        target_id,
        by: 1,
        damage: 1.0,
        color: String::new(),
        position: START,
    }
}

fn has_mining_equipment(ship: &Ship) -> bool {
    intact_modules(ship)
        .any(|module| matches!(module.spec.behavior.as_str(), "hornDrill" | "searchLight"))
}

#[test]
fn easy_guards_can_retaliate_with_each_loadout() {
    let catalog = Arc::new(Catalog::load().unwrap());
    for seed in [402, 30_000, 25_000] {
        let mut fixture = Fixture::new(Arc::clone(&catalog));
        let hunter = fixture.new_player(START + Vector::new(500.0, 0.0));
        fixture.running.world.random = SeededRandom::new(f64::from(seed));
        let (mut npcs, id) = spawn(&mut fixture, true, Difficulty::Easy);
        let group = npcs.convoy_mut(id).unwrap();
        group.order = Order::Loop(END);
        let guard = fixture.ship(group.wing[0].id);
        let observer = group.wing[0].observer;
        assert!(guard.engine().is_some());
        assert!(intact_modules(guard).any(|module| module.spec.behavior == "cargoHatch"));
        let position = guard.craft.object.position;
        fixture.ship_mut(hunter).craft.object.position = position + Vector::new(580.0, 0.0);
        // Keep a clear line of sight regardless of the formation spacing.
        clear_rocks(&mut fixture);
        npcs.after_tick(fixture.context(), &[hit(id)]);
        let timeout = (15.0 / catalog.simulation.simulation_step) as usize;
        let retaliated = (0..timeout).any(|_| {
            npcs.update(fixture.context());
            fixture
                .step()
                .iter()
                .filter_map(crate::npc::shared::combat_flight::hit)
                .any(|shot| shot == (hunter, observer))
        });
        assert!(retaliated, "No retaliation for seed {seed}");
    }
}

#[test]
fn restored_transports_and_escorts_lose_only_their_mining_equipment() {
    for ambush in [false, true] {
        let (mut fixture, mut npcs, id) = convoy(ambush, Difficulty::Medium);
        let catalog = Arc::clone(&fixture.running.world.catalog);
        let mut ids = fixture.running.world.ids;
        let ships = std::iter::once(id)
            .chain(npcs.convoy(id).unwrap().wing_ids())
            .collect::<Vec<_>>();
        // Older saves included the standard Kestrel and Arrow mining modules.
        for &ship_id in &ships {
            let ship = fixture.ship_mut(ship_id);
            let stock = &catalog.ship_specs[&ship.craft.object.definition_id].initial_loadout;
            ship.fit_loadout(stock, &catalog, || ids.object()).unwrap();
            assert!(has_mining_equipment(ship));
        }
        let mut saved = SectorState::default();
        npcs.capture(fixture.context(), &mut saved).unwrap();
        let mut restored = Fixture::new(Arc::clone(&catalog));
        SectorNpcs::new(0, &catalog)
            .restore(restored.context(), &saved)
            .unwrap();
        for ship_id in ships {
            let ship = restored.ship(ship_id);
            assert!(!has_mining_equipment(ship));
            assert!(ship.engine().is_some());
            let original = fixture.ship(ship_id);
            assert!(
                ship.craft
                    .cargo_contents
                    .iter()
                    .map(CargoObject::id)
                    .eq(original.craft.cargo_contents.iter().map(CargoObject::id))
            );
        }
    }
}

#[test]
fn escort_waits_with_real_cargo_and_only_the_pirate_hit_switches_targets() {
    let (mut fixture, mut npcs, id) = convoy(false, Difficulty::Hard);
    let ship = fixture.ship(id);
    let observer = ship.craft.object.player_number.unwrap();
    let gold = fixture.running.world.catalog.item_specs["gold"].resource;
    assert_eq!(ship.craft.cargo_contents.len(), 4);
    assert!(
        ship.craft.cargo_contents.iter().all(
            |item| matches!(item, CargoObject::Item(item) if item.object.resource == Some(gold))
        )
    );
    npcs.convoy_mut(id).unwrap().order = Order::Fly(END);
    npcs.update(fixture.context());
    assert!(fixture.inputs[&observer].input.thrust > 0.0);
    npcs.convoy_mut(id).unwrap().order = Order::Wait;
    npcs.update(fixture.context());
    assert_eq!(fixture.inputs[&observer].input.thrust, 0.0);
    npcs.after_tick(fixture.context(), &[hit(id), hit(id)]);
    assert_eq!(
        npcs.drain_messages()
            .filter(|m| m.role == "friendly")
            .count(),
        1
    );
    npcs.convoy_mut(id).unwrap().order = Order::Fly(END);
    assert!(npcs.raid_convoy(fixture.context(), id, 3));
    assert!(!npcs.raid_convoy(fixture.context(), id, 3));
    let group = npcs.convoy(id).unwrap();
    assert_eq!(group.wing.len(), 3);
    let pirate = group.wing[0].id;
    let player = fixture.players[0].ship_id;
    fixture.ship_mut(player).craft.object.position = START + Vector::new(700.0, 200.0);
    npcs.after_tick(fixture.context(), &[hit(pirate)]);
    let catalog = &fixture.running.world.catalog;
    fixture.running.world.tick =
        ((catalog.pirate_spec.attack_delay + 1.0) / catalog.simulation.simulation_step) as u64;
    npcs.update(fixture.context());
    let group = npcs.convoy(id).unwrap();
    assert_eq!(group.wing[0].input.target_id, Some(player));
    assert_eq!(group.wing[1].input.target_id, Some(id));
    let moved = npcs.take_convoy(fixture.context(), id).unwrap();
    assert!(fixture.running.world.entity(pirate).is_none());
    assert!(fixture.running.world.entity(id).is_some());
    npcs.add_convoy(moved);
    npcs.remove_convoy(fixture.context(), id);
    assert!(fixture.running.world.entity(id).is_none());
}

#[test]
fn transport_only_tries_a_moving_pass_after_a_sustained_station_approach() {
    let (mut fixture, mut npcs, id) = convoy(false, Difficulty::Hard);
    let step = fixture.running.world.catalog.simulation.simulation_step;
    let order = Order::Dock {
        station: -1,
        position: START + Vector::new(600.0, 0.0),
    };
    let mut careful = |seconds: f64, order| {
        fixture.running.world.tick = (seconds / step).round() as u64;
        npcs.convoy_mut(id).unwrap().order = order;
        npcs.update(fixture.context());
        npcs.convoy(id).unwrap().docking.careful
    };
    assert!(careful(0.0, order));
    assert!(careful(9.0, order));
    assert!(!careful(10.0, order));
    assert!(careful(11.0, Order::Wait));
    assert!(careful(30.0, order));
    assert!(!careful(46.0, order));
    assert!(careful(60.0, order));
    assert!(!careful(70.0, order));
    assert!(careful(71.0, Order::Wait));
}

#[test]
fn escorts_slow_down_in_fields_by_the_same_fraction_on_every_difficulty() {
    let mut baseline = None;
    for difficulty in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        let (mut fixture, mut npcs, id) = convoy(false, difficulty);
        let step = fixture.running.world.catalog.simulation.simulation_step;
        // Keep the rocks unloaded so only the field's speed limit affects the pilot.
        let field = fixture.regions.procedural.fields(Vector::ZERO, 10_000.0)[0].position;
        let [open, belt] = [Vector::ZERO, field].map(|start| {
            let ship = fixture.ship_mut(id);
            ship.craft.object.position = start;
            ship.craft.object.velocity = Vector::ZERO;
            npcs.convoy_mut(id).unwrap().order = Order::Dock {
                station: -1,
                position: start + Vector::new(20_000.0, 0.0),
            };
            for _ in 0..(4.0 / step) as usize {
                npcs.update(fixture.context());
                fixture.step();
            }
            let ship = fixture.ship(id);
            ship.craft.object.velocity.length() / ship.max_speed()
        });
        assert!(0.0 < belt && belt < open && open < 1.0);
        let [normal, slow] = *baseline.get_or_insert([open, belt]);
        assert!(
            (normal - open).abs() < 0.02 && (slow - belt).abs() < 0.02,
            "{difficulty:?} escort at {open} in space and {belt} in the belt"
        );
    }
}

#[test]
fn guards_form_up_then_break_on_damage_and_resume_after_losing_sight() {
    let (mut fixture, mut npcs, id) = convoy(true, Difficulty::Hard);
    npcs.convoy_mut(id).unwrap().order = Order::Loop(END);
    let ids: Vec<_> = npcs.convoy(id).unwrap().wing_ids().collect();
    let step = fixture.running.world.catalog.simulation.simulation_step;
    clear_rocks(&mut fixture);
    for _ in 0..(9.0 / step) as usize {
        npcs.update(fixture.context());
        fixture.step();
    }
    let ship = fixture.ship(id);
    let center = ship.craft.object.position;
    assert!(center.x > START.x + 1000.0);
    let pace = ship.craft.object.velocity.length();
    for &guard in &ids {
        let speed = fixture.ship(guard).craft.object.velocity.length();
        assert!(
            (speed - pace).abs() < 20.0,
            "Guard at {speed} m/s, transport at {pace} m/s"
        );
    }
    assert!(fixture.ship(ids[0]).craft.object.position.x > center.x + 75.0);
    assert!(fixture.ship(ids[1]).craft.object.position.x < center.x - 75.0);
    let player = fixture.players[0].ship_id;
    fixture.ship_mut(player).craft.object.position = center + Vector::new(0.0, 500.0);
    assert!(!npcs.convoy(id).unwrap().combat);
    npcs.after_tick(fixture.context(), &[hit(ids[0])]);
    npcs.update(fixture.context());
    let group = npcs.convoy(id).unwrap();
    assert!(group.combat);
    assert!(group.input.fire && group.input.thrust == 0.0);
    assert!(
        group
            .wing
            .iter()
            .all(|guard| guard.input.target_id == Some(player))
    );
    fixture.ship_mut(player).craft.object.position = END;
    fixture.running.world.tick += (29.0 / step) as u64;
    npcs.update(fixture.context());
    assert!(npcs.convoy(id).unwrap().combat);
    // They finished the fight on opposite sides from their launch slots.
    fixture.ship_mut(ids[0]).craft.object.position = center - Vector::new(SPACING, 0.0);
    fixture.ship_mut(ids[1]).craft.object.position = center + Vector::new(SPACING, 0.0);
    fixture.running.world.tick += (2.0 / step) as u64;
    npcs.update(fixture.context());
    let group = npcs.convoy(id).unwrap();
    assert!(!group.combat && !group.regrouping);
    assert_eq!(group.wing[0].offset, -SPACING);
    assert_eq!(group.wing[1].offset, SPACING);
}

#[test]
fn a_single_guard_changes_sides_as_the_convoy_turns() {
    let (mut fixture, mut npcs, id) = convoy(true, Difficulty::Easy);
    let group = npcs.convoy_mut(id).unwrap();
    let center = fixture.ship(id).craft.object.position;
    let guard = group.wing[0].id;
    for direction in [1.0, -1.0, 1.0] {
        npcs.convoy_mut(id).unwrap().order =
            Order::Loop(center + Vector::new(direction * 2000.0, 0.0));
        npcs.update(fixture.context());
        let group = npcs.convoy(id).unwrap();
        assert_eq!(group.wing[0].id, guard);
        assert_eq!(group.wing[0].offset, SPACING * direction);
    }
}

#[test]
fn restored_convoy_uses_new_observers_and_removes_surviving_guards_after_loot_defense() {
    let (mut fixture, mut npcs, id) = convoy(true, Difficulty::Medium);
    let mut saved = SectorState::default();
    npcs.capture(fixture.context(), &mut saved).unwrap();
    assert_eq!(saved.npcs.len(), 2);
    let catalog = Arc::clone(&fixture.running.world.catalog);
    let mut restored = Fixture::new(Arc::clone(&catalog));
    restored.next_observer_id = 100;
    let mut npcs = SectorNpcs::new(0, &catalog);
    npcs.restore(restored.context(), &saved).unwrap();
    npcs.update(restored.context());
    let group = npcs.convoy(id).unwrap();
    assert_eq!(group.owner, "local-user");
    let guard = &group.wing[0];
    assert!(guard.observer >= 100);
    assert!(restored.inputs.contains_key(&guard.observer));
    let guard_id = guard.id;
    let destroyed = restored.running.world.remove_entity(id).unwrap();
    npcs.remember_destroyed_ship(&destroyed);
    npcs.remove_convoy(restored.context(), id);
    assert!(npcs.convoys().next().is_none());
    assert!(restored.running.world.entity(guard_id).is_some());
    restored.running.world.tick += (31.0 / catalog.simulation.simulation_step) as u64;
    npcs.update(restored.context());
    assert!(restored.running.world.entity(guard_id).is_none());
}
