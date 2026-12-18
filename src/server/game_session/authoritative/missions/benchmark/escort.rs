//! Measure authoritative ticks with two pilots accompanying a mission transport.

use super::*;
use crate::game_session::server_load::process_cpu_seconds;

struct EscortPilot {
    client: Client,
    socket: FixtureSocket,
    snapshots: u64,
}

impl EscortPilot {
    fn join(session: &mut AuthoritativeSession, number: u64) -> Self {
        let mut socket = FixtureSocket::new();
        socket.enable_station_replication();
        let client = Client {
            id: ClientId(number),
            socket: socket.socket(),
        };
        session.receive(&client, Control::Hello { player_id: None });
        Self {
            client,
            socket,
            snapshots: 0,
        }
    }

    fn drain(&mut self, session: &mut AuthoritativeSession) {
        self.socket.drain(|packet| {
            // Snapshot sequence advances on every packet. Only some request
            // receipts. Without those, replication stalls after two snapshots.
            if let [b'U', b'M', 1, flags, ..] = packet {
                self.snapshots += 1;
                if flags & 16 != 0 {
                    session.receive(
                        &self.client,
                        Control::SnapshotAck {
                            sequence: self.snapshots,
                        },
                    );
                }
            }
        });
    }

    fn ship<'a>(
        &self,
        session: &'a mut AuthoritativeSession,
    ) -> Result<(usize, &'a mut Ship), String> {
        let number = session
            .sockets
            .get(&self.client.id)
            .ok_or("disconnected pilot")?;
        let player = session.accounts.get(number).unwrap();
        let ship = session.sectors[player.sector]
            .running
            .world
            .entity_mut(player.ship_id)
            .and_then(ship_mut)
            .filter(|ship| !ship.craft.object.dead)
            .ok_or_else(|| format!("lost pilot {number}"))?;
        Ok((player.sector, ship))
    }
}

fn start_escort(
    session: &mut AuthoritativeSession,
    tier: Difficulty,
    station: i64,
    round: u64,
) -> Result<Mission, String> {
    let index = session.sectors.start;
    let id = account(session).ship_id;
    let sector = &mut session.sectors[index];
    let origin = sector
        .regions
        .procedural
        .map_stations()
        .iter()
        .find(|marker| marker.id + sector.regions.id_offset == station)
        .ok_or("missing issuer")?
        .position;
    equip(&mut sector.running.world, id, station, origin, "escort");
    session.sync_regions(index, None);
    session.sectors.generate_station_offers(
        index,
        station,
        &session.catalog,
        &[tier],
        false,
        round,
    );
    accept(session, station, "escort")
}

fn describe_sector(sector: &SectorRuntime, position: Vector) -> String {
    let world = &sector.running.world;
    let rocks = world
        .entities()
        .filter(|entity| {
            matches!(&entity.model, EntityKind::Asteroid(_))
                && entity.model.object().position.distance_squared(position) < 1100.0_f64.powi(2)
        })
        .count();
    let miners = sector
        .npcs
        .benchmark_miners()
        .filter_map(|id| world.entity(id).and_then(ship_ref))
        .map(|ship| ship.npc_state)
        .collect::<Vec<_>>();
    format!("rocks {rocks} miners {miners:?}")
}

pub fn run_escort(
    catalog: Arc<Catalog>,
    tier: Difficulty,
    station: i64,
    round: u64,
) -> Result<String, String> {
    let mut session =
        AuthoritativeSession::new(25.0, Arc::clone(&catalog)).map_err(|e| e.to_string())?;
    let mut pilots = [1, 2].map(|number| EscortPilot::join(&mut session, number));
    let job = start_escort(&mut session, tier, station, round)?;
    let origin = job.origin_position;
    let Objective::Convoy(plan) = &job.objective else {
        return Err("expected a convoy".into());
    };
    let owner = account(&session);
    let deadline = owner
        .missions
        .log
        .active
        .first()
        .ok_or("escort rejected")?
        .expires_at;
    let expected = owner.credits + f64::from(job.reward(&catalog));
    for (pilot, side) in pilots.iter().zip([1.0, -1.0]) {
        let (_, ship) = pilot.ship(&mut session)?;
        ship.craft.docked_to = None;
        ship.craft.object.position = origin + Vector::new(0.0, 400.0 * side);
    }
    session.tick(1);

    let step = catalog.simulation.simulation_step;
    let second = (1.0 / step).round() as u64;
    let trace = std::env::var_os("ESCORT_TRACE").is_some();
    let mut phases = vec![(0_u64, 0.0); plan.raids + 1];
    let mut cpu_ms = 0.0;
    let mut peak = (0.0, 0);
    let mut slowest = (0.0, 0);
    let mut over_step = 0;
    let destination = session.sectors.map.sector(&job.destination).unwrap();
    println!(
        "{tier:?} {} to {} | raiders {:?}",
        job.id, destination.name, plan.raiders
    );
    for tick in 1..=deadline {
        let Some(mission) = account(&session).missions.log.active.first() else {
            break;
        };
        let Objective::Convoy(active) = &mission.objective else {
            unreachable!()
        };
        let state = &active.state;
        let stop = &plan.route[state.next];
        let index = session.sectors.index_of(&stop.sector).unwrap();
        let sector = &session.sectors[index];
        let id = state.transport.ok_or("transport did not launch")?;
        let group = sector.npcs.convoy(id).ok_or("missing convoy")?;
        let target_id = group.wing_ids().next();
        let raiders = group.wing_ids().count();
        let phase = if raiders > 0 { state.intercepted } else { 0 };
        let world = &sector.running.world;
        let position = world
            .entity(id)
            .ok_or("lost transport")?
            .model
            .object()
            .position;
        let course = (stop.position - position).normalized();
        let sample =
            (trace && tick.is_multiple_of(second)).then(|| describe_sector(sector, position));
        // Follow as in the gate-crossing test. Only the players are moved by
        // the fixture. The transport, raiders and station traffic fly normally.
        for (pilot, side) in pilots.iter_mut().zip([1.0, -1.0]) {
            pilot.drain(&mut session);
            let (here, ship) = pilot.ship(&mut session)?;
            if ship.craft.transit_time == 0.0 {
                ship.craft.docked_to = None;
                ship.craft.object.velocity = Vector::ZERO;
                ship.craft.object.position = if here != index {
                    // The only cross-sector cases have one gate.
                    plan.route[0].position
                } else if position.distance(origin) < 900.0 {
                    position + Vector::new(0.0, 380.0 * side)
                } else {
                    position
                        .add_scaled(course, -350.0)
                        .add_scaled(Vector::new(-course.y, course.x), side * 135.0)
                };
            }
            session.receive(
                &pilot.client,
                Control::Input {
                    tick,
                    sequence: tick + 1,
                    offset: None,
                    input: Input {
                        target_id,
                        fire: target_id.is_some(),
                        laser_active: true,
                        ..Input::default()
                    },
                },
            );
        }
        let start = process_cpu_seconds().map_err(|e| e.to_string())?;
        session.tick(1);
        let ms = (process_cpu_seconds().map_err(|e| e.to_string())? - start) * 1000.0;
        phases[phase].0 += 1;
        phases[phase].1 += ms;
        if ms > slowest.0 {
            slowest = (ms, tick);
        }
        if ms > step * 1000.0 {
            over_step += 1;
        }
        cpu_ms += ms;
        if tick.is_multiple_of(second) {
            if let Some(sample) = sample {
                println!(
                    "{}s wave {phase} raiders {raiders} {sample} {cpu_ms:.2} CPU ms",
                    tick / second
                );
            }
            if cpu_ms > peak.0 {
                peak = (cpu_ms, tick / second);
            }
            cpu_ms = 0.0;
        }
    }
    let owner = account(&session);
    if owner.missions.log.completed != 1 || owner.credits != expected {
        return Err(format!(
            "escort did not pay out. {}",
            owner.missions.log.notice
        ));
    }
    for pilot in &mut pilots {
        pilot.drain(&mut session);
        if pilot.snapshots < session.sectors.tick {
            return Err(format!(
                "only {} snapshots over {} ticks",
                pilot.snapshots, session.sectors.tick
            ));
        }
    }
    for (wave, (ticks, ms)) in phases.into_iter().enumerate() {
        if ticks == 0 {
            return Err(format!("missing phase {wave}"));
        }
        let label = if wave == 0 {
            "Travel".into()
        } else {
            format!("Raid {wave}")
        };
        let seconds = ticks as f64 * step;
        println!("  {label} | {seconds:.1}s | {:.2} CPU ms/s", ms / seconds);
    }
    Ok(format!(
        "{} | peak {:.1} CPU ms at {}s | slowest tick {} took {:.1} CPU ms | {over_step} over budget",
        job.id, peak.0, peak.1, slowest.1, slowest.0
    ))
}
