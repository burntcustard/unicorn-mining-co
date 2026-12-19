//! A fixture pilot uses ordinary controls on a fresh, fully simulated board.

pub mod escort;
mod mining;
mod survey;

use super::*;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::perception::can_see;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::objects::craft::InstalledModule;
use crate::websocket::FixtureSocket;

fn account(session: &AuthoritativeSession) -> &Account {
    session.accounts.get(&1).unwrap()
}

fn equip(world: &mut World, id: i64, station: i64, position: Vector, kind: &str) {
    let ship = world.entities.get_mut(&id).and_then(ship_mut).unwrap();
    ship.craft.object.position = position;
    ship.craft.docked_to = Some(station);
    let loadout: &[_] = if kind == "bounty" {
        &[
            (2, "shieldGeneratorSm"),
            (3, "powerPlant2A"),
            (0, "laser"),
            (6, "laser"),
        ]
    } else {
        &[(2, "laserTurret"), (3, "powerPlant2A")]
    };
    for &(mount, module) in loadout {
        assert!(ship.craft.mounts[mount].accepts(module));
        ship.fit(
            mount,
            Some(InstalledModule::new(
                world.ids.object(),
                module.into(),
                Arc::clone(&world.catalog.module_specs[module]),
            )),
        );
    }
    ship.stored_power = ship.power_rates().capacity;
}

fn start(
    session: &mut AuthoritativeSession,
    kind: &str,
    completed: u32,
    jumps: usize,
) -> Result<Mission, String> {
    let player = session.accounts.get_mut(&1).unwrap();
    player.missions.log.completed = completed;
    let sector = &mut session.sectors[player.sector];
    let home = sector.regions.nearest_station(Vector::ZERO).unwrap();
    let world = &mut sector.running.world;
    let origin = sector.regions.id_offset + i64::from(home.id);
    equip(world, player.ship_id, origin, home.position, kind);
    let tier = [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard][jumps];
    // The starter board intentionally has no hard work. Request the case's
    // station tier and cargo variant, retaining normal map and offer generation.
    let mut specs = (*session.catalog).clone();
    // Preserve the original seeded boards for the existing benchmark cases.
    specs
        .mission_specs
        .retain(|spec| !matches!(spec.task, Task::Escort { .. } | Task::Ambush { .. }));
    for spec in &mut specs.mission_specs {
        match &mut spec.task {
            Task::Fetch { minerals, .. } if kind == "fetch" => {
                minerals.retain(|m| m.item == "gold")
            }
            Task::Survey { .. } if kind == "survey" && spec.difficulty == tier => {
                // The benchmark measures a specific trip length inside the tier.
                assert!((spec.jumps.min..=spec.jumps.max).contains(&jumps));
                spec.jumps.min = jumps;
                spec.jumps.max = jumps;
            }
            Task::Delivery { shipments, .. } if kind == "delivery" => {
                let choice = completed as usize % shipments.len();
                *shipments = vec![shipments[choice].clone()];
            }
            _ => {}
        }
    }
    let index = player.sector;
    session.sectors.generate_station_offers(
        index,
        origin,
        &specs,
        &[tier],
        false,
        completed.into(),
    );
    accept(session, origin, kind)
}

fn accept(session: &mut AuthoritativeSession, origin: i64, kind: &str) -> Result<Mission, String> {
    let index = account(session).sector;
    session.mission_action(1, "LIST", "");
    let job = session.sectors[index].station_offers[&origin]
        .iter()
        .find(|m| m.objective.kind() == kind)
        .ok_or("missing offer")?
        .clone();
    session.mission_action(1, "ACCEPT", &job.id);
    Ok(job)
}

// Stop just outside the gate while it opens. On arrival, fly out along the
// passage before turning toward the next waypoint.
fn gate_movement(
    world: &World,
    position: Vector,
    row: &MissionOffer,
) -> Option<(Movement, Option<u64>)> {
    let gates = || {
        world
            .portal_ids()
            .filter_map(|id| portal(world, id))
            .filter(|g| g.gate.is_some())
    };
    let exit = gates().find(|gate| {
        Some(gate.object.position) != row.waypoint
            && position.distance(gate.object.position) < 540.0
    });
    let gate = exit.or_else(|| gates().find(|g| Some(g.object.position) == row.waypoint))?;
    let (sin, cos) = gate.object.rotation.sin_cos();
    let axis = Vector::new(-sin, cos);
    let center = gate.object.position;
    let offset = position - center;
    let mut movement = Movement {
        position: center,
        ignore_id: gate.object.id,
        ..Movement::default()
    };
    let mut request = None;
    if exit.is_some() {
        let destination = row.waypoint.unwrap_or(Vector::ZERO);
        movement.position += axis * (1250.0 * (destination - center).dot(axis).signum());
    } else if gate.opening < 1.0 {
        movement.position += axis * (600.0 * offset.dot(axis).signum());
        if gate.opening_target == 0.0
            && offset.length() <= gate.gate.as_ref().unwrap().approach_radius
        {
            request = Some(gate.object.id as u64);
        }
    }
    Some((movement, request))
}

pub fn run_mission(
    catalog: Arc<Catalog>,
    kind: &str,
    completed: u32,
    jumps: usize,
) -> Result<String, String> {
    let mut session =
        AuthoritativeSession::new(25.0, Arc::clone(&catalog)).map_err(|e| e.to_string())?;
    let mut socket = FixtureSocket::new();
    let client = Client {
        id: ClientId(1),
        socket: socket.socket(),
    };
    session.receive(&client, Control::Hello { player_id: None });
    let job = start(&mut session, kind, completed, jumps)?;
    if job.jumps != jumps {
        return Err(format!("expected {jumps} jumps, got {}", job.jumps));
    }
    let offer = job.offer(&session.sectors.map, &catalog, &[], None);
    let initial = account(&session).credits;
    let Some(contract) = account(&session).missions.log.active.first() else {
        return Err("could not accept mission".into());
    };
    let mut reward = offer.reward;
    let mut sale = 0.0;
    let mut detail = match &job.objective {
        Objective::Fetch { required, .. } => {
            sale = catalog.item_specs[&offer.item].price.unwrap() * *required as f64;
            format!("{required} {} (+{sale}$ sale)", offer.item)
        }
        Objective::Deliver { name, shipment, .. } => {
            sale = catalog.item_specs[&shipment.item].price.unwrap() * shipment.slots as f64;
            let unit = if shipment.slots == 1 { "slot" } else { "slots" };
            format!(
                "{} to {name} ({} {unit}, +{sale}$ sale)",
                shipment.title, shipment.slots
            )
        }
        Objective::Clear { required, .. } => format!("{required} whole asteroids"),
        Objective::Survey { required, .. } => format!("{required} asteroids scanned and returned"),
        Objective::LegacySurvey | Objective::Convoy(_) => unreachable!(),
        Objective::Bounty { .. } => String::new(),
    };
    let step = catalog.simulation.simulation_step;
    let mut pilot = Pilot::miner();
    let mut guide = DockingGuide::default();
    let mut miner = mining::Miner::default();
    let mut surveyor = survey::Surveyor::default();
    let mut progress = String::new();

    for tick in 0..contract.expires_at {
        socket.drain(|_| {});
        let player = session.accounts.get(&1).unwrap();
        let id = player.ship_id;
        let index = player.sector;
        let sector = session.sectors.runtimes[index].as_mut().unwrap();
        let world = &sector.running.world;
        let Some(ship) = world
            .entity(id)
            .and_then(ship_ref)
            .filter(|s| !s.craft.object.dead)
        else {
            return Err(format!(
                "ship lost after {:.1}s, {progress}",
                tick as f64 * step
            ));
        };
        // Ship loss also clears active contracts. Check survival before payout.
        let Some(mission) = player.missions.log.active.first() else {
            let paid = player.credits - initial - sale;
            if player.missions.log.completed != completed + 1 || paid != f64::from(reward) {
                return Err(format!("expected one {reward}$ reward, received {paid}$"));
            }
            if kind == "bounty" && detail.is_empty() {
                return Err("never saw the named pirate".into());
            }
            return Ok(format!(
                "{} in {} | {:.1}s | +{paid}$ {detail}",
                offer.difficulty,
                offer.sector,
                session.sectors.tick as f64 * step
            ));
        };
        // Keep normal encounter timing and miner assignments while using
        // fast docking for background traffic on each route section.
        sector.npcs.use_fast_docking();
        let status = mission.status(Some(ship), sector);
        if status.unload && ship.craft.docked_to == Some(mission.origin) {
            let object_ids = ship
                .craft
                .cargo_contents
                .iter()
                .filter(|c| mission.eligible(c))
                .map(CargoObject::id)
                .collect();
            session.dock(1, DockAction::Sell { object_ids }, tick + 1);
            continue;
        }
        if status.ready {
            if matches!(&mission.objective, Objective::Deliver { raid: true, .. }) {
                return Err("high risk shipment arrived without interception".into());
            }
            reward = mission.total_reward(&catalog, status.bonus_percent);
            session.mission_action(1, "COMPLETE", &job.id);
            if !account(&session).missions.log.active.is_empty() {
                return Err("hand-in rejected".into());
            }
            continue;
        }
        let position = ship.craft.object.position;
        let map = &session.sectors.map;
        let routes = board::routes(map, index, position);
        let row = mission.offer(map, &catalog, &routes, Some(status));
        let gate = gate_movement(world, position, &row);
        progress = row.progress;
        let mining = match mission.objective {
            Objective::Clear { .. } => true,
            Objective::Fetch { required, sold, .. } => {
                !status.unload && sold + status.collected < required
            }
            _ => false,
        };
        // Keep flying the route and let the courier's turret defend it.
        let attacker = (kind == "delivery")
            .then(|| {
                world
                    .entities()
                    .filter_map(ship_ref)
                    .find(|s| s.craft.object.hostile && can_see(ship, s, true, world.entities()))
                    .map(|s| s.craft.object.id)
            })
            .flatten();
        let mut input = if ship.craft.docked() {
            Input {
                launch: true,
                ..Default::default()
            }
        } else if ship.craft.launching > 0.0 || ship.craft.transit_time != 0.0 {
            Input::default()
        } else if let Some((movement, request)) = gate {
            let controls = sector.npcs.benchmark_steer(
                &mut sector.running,
                &mut sector.regions,
                id,
                &mut pilot,
                &movement,
                None,
            );
            if let Some(gate_id) = request {
                session.receive(&client, Control::GateAccess { gate_id });
            }
            controls
        } else if row.jumps > 0 {
            return Err("missing gate".into());
        } else if matches!(mission.objective, Objective::Survey {required,scanned,..} if scanned < required)
        {
            surveyor.steer(sector, id, mission, &mut pilot)
        } else if mining {
            miner.input(sector, id, mission)
        } else if let Objective::Bounty { pirate, .. } = &mission.objective
            && let Some(target) = world
                .entities()
                .filter_map(ship_ref)
                .filter(|s| s.craft.object.hostile && s.craft.object.name == *pirate)
                .find(|s| can_see(ship, s, true, world.entities()))
                .map(|s| &s.craft.object)
        {
            if detail.is_empty() {
                let hull = match target.definition_id.as_str() {
                    "" => "mustang",
                    other => other,
                };
                if Some(&hull) != ["courser", "mustang", "arrow"].get(jumps) {
                    return Err(format!("unexpected bounty ship {hull}"));
                }
                detail = format!("{pirate} ({hull})");
            }
            sector
                .npcs
                .benchmark_attack(&sector.running, ship, target.id, &mut pilot)
        } else {
            let station = match mission.objective {
                Objective::Deliver { station, .. } => Some(sector.regions.id_offset + station),
                Objective::Fetch { .. } | Objective::Survey { .. } => Some(job.origin),
                _ => None,
            };
            let movement = Movement {
                position: row.waypoint.unwrap_or(Vector::ZERO),
                ..Default::default()
            };
            sector.npcs.benchmark_steer(
                &mut sector.running,
                &mut sector.regions,
                id,
                &mut pilot,
                &movement,
                station.map(|id| (&mut guide, id)),
            )
        };
        if let Some(id) = attacker {
            input.target_id = Some(id);
            input.laser_active = true;
            input.fire = true;
        }
        session.receive(
            &client,
            Control::Input {
                tick,
                sequence: tick + 1,
                input,
                offset: None,
            },
        );
        session.tick(1);
    }
    Err(format!("timed out, {progress}"))
}
