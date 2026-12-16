//! Coordinate mission progress with physical NPC ships, including across sector changes.
use super::*;
use crate::npc::sector::{
    NpcWorld, SectorNpcs,
    convoy::{Order, Spawn},
};
use crate::objects::mission::Convoy;
use crate::objects::portal::Portal;

impl MissionBoard {
    pub(in crate::game_session::authoritative) fn tracked_transport(
        &self,
        world: &World,
    ) -> Option<(i64, Vector)> {
        let Objective::Convoy(plan) = &self.log.active.first()?.objective else {
            return None;
        };
        let id = plan.state.transport?;
        Some((id, world.entity(id)?.model.object().position))
    }

    // The portal pulls a pilot to its center, which can stretch the escort
    // gap. Let a transport already on the same gate's approach follow.
    pub(in crate::game_session::authoritative) fn follow_gate(
        &mut self,
        world: &World,
        gate: &Portal,
    ) -> bool {
        let Some(rules) = &gate.gate else {
            return false;
        };
        let mut following = false;
        for mission in &mut self.log.active {
            if let Objective::Convoy(plan) = &mut mission.objective
                && plan.uses_gate(gate)
                && let Some(ship) = plan.state.transport.and_then(|id| world.entity(id))
            {
                let distance = ship.model.object().position.distance(gate.object.position);
                plan.state.following_gate = distance <= rules.approach_radius;
                following |= plan.state.following_gate;
            }
        }
        following
    }

    pub(in crate::game_session::authoritative) fn crossing_transport(
        &mut self,
        id: i64,
        gate: &Portal,
    ) -> Option<&mut Convoy> {
        self.log
            .active
            .iter_mut()
            .find_map(|mission| match &mut mission.objective {
                Objective::Convoy(plan)
                    if plan.state.transport == Some(id) && plan.uses_gate(gate) =>
                {
                    Some(plan.as_mut())
                }
                _ => None,
            })
    }
}

impl Convoy {
    fn uses_gate(&self, gate: &Portal) -> bool {
        let Some([stop, next, ..]) = self.route.get(self.state.next..) else {
            return false;
        };
        !self.ambush
            && gate.gate.is_some()
            && stop.station.is_none()
            && stop.position == gate.object.position
            && next.sector == gate.destination_sector
    }

    // Distribute waves along the full trip, with more weight around the middle
    // of each interval. Waiting, detouring and crossing a gate earn no distance.
    fn schedule(&mut self, id: i64) {
        let mut random = SeededRandom::new(id as f64);
        let stretch = 1.0 / (self.raids + 1) as f64;
        self.state.triggers = (1..=self.raids)
            .map(|i| {
                let jitter =
                    (random.next_float() + random.next_float() + random.next_float() - 1.5) * 0.3;
                self.state.total * stretch * (i as f64 + jitter)
            })
            .collect();
    }

    fn launch(
        &mut self,
        difficulty: Difficulty,
        owner: &str,
        origin: i64,
        npcs: &mut SectorNpcs,
        world: NpcWorld<'_>,
    ) -> bool {
        let (position, station, next) = if self.ambush {
            let a = self.route[0].position;
            let b = self.route[1].position;
            // Start in open space, beyond the station's movement boundary.
            let direction = (b - a).normalized();
            let mut spawn = a.add_scaled(direction, 1600.0);
            for _ in 0..8 {
                if !npcs
                    .convoys()
                    .any(|other| other.position.distance(spawn) < 1000.0)
                {
                    break;
                }
                spawn = spawn.add_scaled(direction, 1100.0);
            }
            (spawn, None, 1)
        } else {
            (self.state.section_start, Some(origin), 0)
        };
        let Some(id) = npcs.spawn_convoy(
            world,
            Spawn {
                owner,
                difficulty,
                plan: self,
                position,
                station,
                destination: self.route[next].position,
            },
        ) else {
            return false;
        };
        self.state.next = next;
        self.state.transport = Some(id);
        self.schedule(id);
        true
    }

    fn order(&mut self, world: &World, position: Vector, pilot: Option<Vector>) -> (Order, bool) {
        let state = &mut self.state;
        let stop = &self.route[state.next];
        if self.ambush {
            // A flyby, never a docking approach through the station hull.
            let reached = position.distance(stop.position) < 1050.0;
            if reached {
                state.next = (state.next + 1) % self.route.len();
            }
            return (Order::Loop(self.route[state.next].position), reached);
        }
        // Clear the exit before waiting for the pilot to follow.
        if state.next > 0
            && let Some(gate) = world
                .portal_ids()
                .filter_map(|id| portal(world, id))
                .find(|gate| {
                    gate.gate.is_some()
                        && gate.destination_sector == self.route[state.next - 1].sector
                        && position.distance(gate.object.position) < 570.0
                })
        {
            let (sin, cos) = gate.object.rotation.sin_cos();
            let axis = Vector::new(-sin, cos);
            let exit = gate.object.position;
            let sign = (stop.position - exit).dot(axis).signum();
            return (Order::Fly(exit.add_scaled(axis, sign * 680.0)), false);
        }
        // Once inside the gate, finish crossing before waiting for the pilot.
        let entering = stop.station.is_none()
            && position.distance_squared(stop.position)
                < world.catalog.jump_gate_spec.radius.powi(2);
        if !entering
            && !state.following_gate
            && !pilot.is_some_and(|p| p.distance_squared(position) <= self.radius * self.radius)
        {
            return (Order::Wait, false);
        }
        let order = match stop.station {
            Some(station) => Order::Dock {
                station,
                position: stop.position,
            },
            None => Order::Gate(stop.position),
        };
        (order, false)
    }

    fn raid_due(&self, position: Vector) -> bool {
        let state = &self.state;
        let Some(trigger) = state.triggers.get(state.intercepted) else {
            return false;
        };
        let end = self.route[state.next].position;
        let displacement = end - state.section_start;
        let along = (position - state.section_start).dot(displacement.normalized());
        let clearance = (displacement.length() * 0.15).min(2000.0);
        along >= clearance
            && along <= displacement.length() - clearance
            && state.traveled + along >= *trigger
    }
}

impl NpcWorld<'_> {
    fn reborrow(&mut self) -> NpcWorld<'_> {
        NpcWorld {
            running: self.running,
            regions: self.regions,
            players: self.players,
            next_observer_id: self.next_observer_id,
            inputs: self.inputs,
        }
    }
}

impl AuthoritativeSession {
    pub(in crate::game_session::authoritative) fn update_convoys(&mut self, index: usize) {
        let sector = &mut self.sectors[index];
        let tick = sector.running.world.tick;
        let mut changed = SmallVec::<[i64; 4]>::new();
        let mut active = SmallVec::<[i64; 4]>::new();
        let mut world = NpcWorld {
            running: &mut sector.running,
            regions: &mut sector.regions,
            players: &mut self.npc_players,
            next_observer_id: &mut self.next_player_number,
            inputs: &mut self.inputs,
        };
        for account in self.accounts.values_mut() {
            for slot in (0..account.missions.log.active.len()).rev() {
                let mission = &mut account.missions.log.active[slot];
                let difficulty = mission.difficulty();
                let Objective::Convoy(plan) = &mut mission.objective else {
                    continue;
                };
                if plan.route[plan.state.next].sector != sector.sector.id {
                    continue;
                }
                if tick >= mission.expires_at {
                    account.missions.log.active.remove(slot);
                    account.missions.log.notice = "Mission failed. Time limit reached.".into();
                    account.missions.pending = Some("");
                    changed.push(account.player_number);
                    continue;
                }
                let pilot = (account.sector == index && account.playing)
                    .then(|| {
                        world
                            .running
                            .world
                            .entity(account.ship_id)
                            .and_then(ship_ref)
                    })
                    .flatten()
                    .filter(|ship| ship.craft.docked_to.is_none() && !ship.craft.object.dead)
                    .map(|ship| ship.craft.object.position);
                if plan.state.transport.is_none() {
                    // Let the escort clear the departure bay before launching the transport.
                    if !plan.ambush
                        && pilot.is_none_or(|p| p.distance(mission.origin_position) < 300.0)
                    {
                        continue;
                    }
                    if !plan.launch(
                        difficulty,
                        &account.player_id,
                        mission.origin,
                        &mut sector.npcs,
                        world.reborrow(),
                    ) {
                        continue;
                    }
                    account.missions.pending = Some("");
                    changed.push(account.player_number);
                }
                let id = plan.state.transport.unwrap();
                let ship = world.running.world.entity(id).and_then(ship_ref);
                let destroyed = sector.npcs.convoy(id).is_some_and(|group| group.destroyed)
                    || ship.is_some_and(|s| s.craft.object.dead);
                let docked = !plan.ambush
                    && ship.and_then(docked_at).is_some_and(|station| {
                        plan.route.last().is_some_and(|stop| {
                            stop.station == Some(station) && stop.sector == sector.sector.id
                        })
                    });
                if destroyed || docked {
                    if docked || plan.ambush {
                        account.pay_mission(slot, &self.catalog, 0);
                    } else {
                        account.missions.log.active.remove(slot);
                        account.missions.log.notice =
                            "Escort failed. The transport was destroyed.".into();
                        account.missions.pending = Some("");
                    }
                    changed.push(account.player_number);
                    continue;
                }
                active.push(id);
                let Some(ship) = ship else { continue };
                let position = ship.craft.object.position;
                let Some(npc) = sector.npcs.convoy_mut(id) else {
                    continue;
                };
                let (order, advanced) = plan.order(&world.running.world, position, pilot);
                npc.order = order;
                if advanced {
                    changed.push(account.player_number);
                }
                if !npc.combat
                    && order != Order::Wait
                    && plan.raid_due(position)
                    && sector.npcs.raid_convoy(
                        world.reborrow(),
                        id,
                        plan.raiders[plan.state.intercepted],
                    )
                {
                    plan.state.intercepted += 1;
                    changed.push(account.player_number);
                }
            }
        }
        let retired = sector
            .npcs
            .convoys()
            .filter(|npc| !active.contains(&npc.ship_id))
            .map(|npc| npc.ship_id)
            .collect::<SmallVec<[i64; 4]>>();
        for id in retired {
            sector.npcs.remove_convoy(world.reborrow(), id);
        }
        for id in changed {
            self.mark_dirty(id, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::mission::{ConvoyProgress, ConvoyStop};

    #[test]
    fn interception_windows_are_separated_and_centered_on_the_journey() {
        for waves in 1..=3 {
            let mut plan = Convoy {
                raids: waves,
                ..Default::default()
            };
            plan.state.total = 100_000.0;
            let mut average = 0.0;
            for n in 1..=500 {
                plan.schedule(123456 * n);
                assert_eq!(plan.state.triggers.len(), waves);
                assert!(plan.state.triggers.windows(2).all(|w| w[1] - w[0] > 2000.0));
                average += plan.state.triggers.iter().sum::<f64>() / waves as f64;
            }
            assert!((average / 500.0 - 50_000.0).abs() < 1000.0);
        }
    }

    #[test]
    fn raid_progress_ignores_lateral_detours_and_gate_approaches() {
        let plan = Convoy {
            route: vec![ConvoyStop {
                sector: "patroclus".into(),
                name: "Gate".into(),
                station: None,
                position: Vector::new(10_000.0, 0.0),
            }],
            state: ConvoyProgress {
                traveled: 20_000.0,
                triggers: vec![25_000.0],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!plan.raid_due(Vector::new(0.0, 9000.0)));
        assert!(plan.raid_due(Vector::new(5400.0, 15.0)));
        assert!(!plan.raid_due(Vector::new(9800.0, 0.0)));
    }
}
