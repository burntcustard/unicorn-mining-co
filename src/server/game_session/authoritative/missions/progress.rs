//! Surveys and cargo require a station hand-in. Bounties and clearances pay in flight.

use super::*;

impl Mission {
    pub(super) fn start_timer(&mut self, world: &World) {
        let minutes = self.spec(&world.catalog).time_limit_minutes;
        let step = world.catalog.simulation.simulation_step;
        self.expires_at = world.tick + (f64::from(minutes) * 60.0 / step).ceil() as u64;
    }

    pub(super) fn eligible(&self, cargo: &CargoObject) -> bool {
        matches!((&self.objective, cargo), (Objective::Fetch { mined, resource, .. }, CargoObject::Item(item))
            if item.object.mined && item.object.resource == Some(*resource) && mined.contains(&item.object.id))
    }

    pub(super) fn status(&self, ship: Option<&Ship>, sector: &SectorRuntime) -> Status {
        let world = &sector.running.world;
        let ticks = self.expires_at.saturating_sub(world.tick);
        let step = world.catalog.simulation.simulation_step;
        let status = Status {
            minutes_left: (ticks as f64 * step / 60.0).ceil() as u32,
            ..Default::default()
        };
        let Some(ship) = ship else { return status };
        let dock = docked_at(ship);
        let at_origin = dock == Some(self.origin) && sector.sector.id == self.origin_sector;
        let cargo = &ship.craft.cargo_contents;
        match &self.objective {
            Objective::Fetch { required, sold, .. } => {
                let remaining = required - sold;
                let collected = cargo
                    .iter()
                    .filter(|c| self.eligible(c))
                    .take(remaining)
                    .count();
                Status {
                    unload: collected > 0
                        && collected < remaining
                        && cargo.len() >= ship.cargo_space,
                    collected,
                    ready: collected == remaining && at_origin,
                    ..status
                }
            }
            Objective::Deliver {
                station,
                items,
                deadline,
                shipment,
                ..
            } => {
                let collected = cargo
                    .iter()
                    .filter(
                        |c| matches!(c, CargoObject::Item(item) if items.contains(&item.object.id)),
                    )
                    .count();
                let ready = self.destination == sector.sector.id
                    && dock == Some(sector.regions.id_offset + station)
                    && items.len() == shipment.slots
                    && collected == shipment.slots;
                let ticks = deadline.saturating_sub(world.tick);
                Status {
                    ready,
                    collected,
                    bonus_left: (ticks as f64 * step).ceil() as u64,
                    bonus: if ready && ticks > 0 {
                        shipment.bonus
                    } else {
                        0
                    },
                    ..status
                }
            }
            Objective::Survey {
                required,
                scanned,
                coverage,
                ..
            } => Status {
                // Save every advance, but avoid resending the mission log for every sample.
                sweep: coverage
                    .current()
                    .zip(coverage.percent().map(|percent| percent / 5)),
                ready: scanned >= required && at_origin,
                ..status
            },
            _ => status,
        }
    }
}

impl Account {
    // The world clock survives sector changes and server restarts. Check on
    // login as well as during play, before any expired job can earn credit.
    pub(in crate::game_session::authoritative) fn expire_missions(
        &mut self,
        world: &mut World,
    ) -> bool {
        let log = &mut self.missions.log;
        let before = log.active.len();
        let mut migrated = false;
        log.active.retain_mut(|mission| {
            if mission.expires_at == 0 {
                mission.start_timer(world);
                migrated = true;
            }
            if world.tick < mission.expires_at {
                return true;
            }
            if let Objective::Deliver { items, .. } = &mission.objective {
                return_dispatch(world, self.ship_id, items);
                self.hangar.response = Some("");
                self.delivery.require_load();
            }
            false
        });
        log.notice = match before - log.active.len() {
            0 => return migrated,
            1 => "Mission failed. Time limit reached.".into(),
            count => format!("{count} missions expired."),
        };
        self.missions.pending = Some("");
        true
    }

    fn pay_mission(&mut self, index: usize, catalog: &Catalog, bonus: u32) {
        let board = &mut self.missions;
        let mission = board.log.active.remove(index);
        let reward = mission.reward(catalog) + bonus;
        self.credits += f64::from(reward);
        self.progress_pending = true;
        board.log.notice = format!("Mission complete +{reward}$");
        board.log.completed += 1;
        board.pending = Some("");
    }

    pub(super) fn complete_mission(
        &mut self,
        id: &str,
        sector: &mut SectorRuntime,
        catalog: &Catalog,
    ) -> Result<(), &'static str> {
        let index = self.missions.current(id)?;
        let mission = &self.missions.log.active[index];
        let ship = sector
            .running
            .world
            .entity(self.ship_id)
            .and_then(ship_ref)
            .ok_or("Ship unavailable.")?;
        let status = mission.status(Some(ship), sector);
        if !status.ready {
            return Err("The mission requirements have not been met at this station.");
        }
        if let Objective::Fetch { required, sold, .. } = &mission.objective {
            // Use the same trade path and sale credit as the Trade tab.
            let object_ids = ship
                .craft
                .cargo_contents
                .iter()
                .filter(|c| mission.eligible(c))
                .take(required - sold)
                .map(CargoObject::id)
                .collect();
            if !apply_dock(
                self,
                sector,
                catalog,
                &DockAction::Sell { object_ids },
                &[],
                0,
            ) {
                return Err("Could not sell the requested ore.");
            }
        } else {
            if let Objective::Deliver { items, .. } = &mission.objective {
                return_dispatch(&mut sector.running.world, self.ship_id, items);
            }
            self.pay_mission(index, catalog, status.bonus);
        }
        Ok(())
    }

    /// Capture eligible units before a sale, while their ownership and mined
    /// flags are available. Stale or rejected trades never apply this credit.
    pub(in crate::game_session::authoritative) fn requisition_sale(
        &self,
        station: i64,
        ship: &Ship,
        ids: &[i64],
    ) -> Vec<(usize, usize)> {
        self.missions
            .log
            .active
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                if m.origin != station || !matches!(m.objective, Objective::Fetch { .. }) {
                    return None;
                }
                let count = ship
                    .craft
                    .cargo_contents
                    .iter()
                    .filter(|c| ids.contains(&c.id()) && m.eligible(c))
                    .count();
                (count > 0).then_some((i, count))
            })
            .collect()
    }

    pub(in crate::game_session::authoritative) fn credit_sale(
        &mut self,
        index: usize,
        count: usize,
        catalog: &Catalog,
    ) {
        if let Objective::Fetch { sold, required, .. } =
            &mut self.missions.log.active[index].objective
        {
            *sold += count;
            if *sold >= *required {
                self.pay_mission(index, catalog, 0);
            }
            self.missions.pending = Some("");
        }
    }

    pub(super) fn advance_missions(
        &mut self,
        sector: &mut SectorRuntime,
        events: &[SimulationEvent],
        catalog: &Catalog,
    ) -> bool {
        let mut changed = self.expire_missions(&mut sector.running.world);
        let tick = sector.running.world.tick;
        let periodic = tick.is_multiple_of(120);
        for i in (0..self.missions.log.active.len()).rev() {
            let m = &mut self.missions.log.active[i];
            let entity = sector.running.world.entity(self.ship_id);
            let ship = entity.and_then(ship_ref);
            let status = m.status(ship, sector);
            if self.missions.last_sent.get(i) != Some(&status) {
                self.missions.pending = Some("");
            }
            if m.destination != sector.sector.id {
                continue;
            }
            let difficulty = m.difficulty();
            match &mut m.objective {
                Objective::Fetch { mined, .. } => {
                    if let Some(current) = entity {
                        changed |= record_drops(
                            mined,
                            events,
                            self.player_number,
                            self.hangar.owned(current),
                        );
                    }
                    continue;
                }
                Objective::Deliver { .. } => continue,
                Objective::Bounty { .. } => {
                    if !sector
                        .npcs
                        .bounty_killed_by(&self.player_id, self.player_number)
                    {
                        continue;
                    }
                    self.pay_mission(i, catalog, 0);
                }
                Objective::LegacySurvey => unreachable!("migrated on load"),
                Objective::Survey {
                    arrived,
                    targets,
                    required,
                    scanned,
                    coverage,
                    positions,
                    ore_targets,
                    distance,
                    arrival,
                    ..
                } => {
                    let remaining = required.saturating_sub(*scanned);
                    if remaining == 0 {
                        continue;
                    }
                    if targets.len() < remaining {
                        if !periodic {
                            continue;
                        }
                        let Some(site) = survey::replacement(
                            sector,
                            survey::Search {
                                arrival: *arrival,
                                previous: m.waypoint,
                                required: remaining,
                                difficulty,
                            },
                        ) else {
                            continue;
                        };
                        *arrived = false;
                        *targets = site.targets;
                        *positions = site.positions;
                        *ore_targets = site.ore_targets;
                        *distance = site.distance;
                        *coverage = Default::default();
                        m.waypoint = Some(site.center);
                    } else if let Some(site) = m.waypoint {
                        if *arrived {
                            let before = targets.len();
                            changed |= survey::scan(sector, self.ship_id, site, &mut m.objective);
                            if let Objective::Survey { targets, .. } = &m.objective
                                && targets.len() == before
                            {
                                continue;
                            }
                        } else if survey::reached(sector, self.ship_id, site, difficulty) {
                            *arrived = true;
                        } else {
                            continue;
                        }
                    } else {
                        continue;
                    }
                }
                Objective::Clear {
                    destroyed,
                    targets,
                    required,
                    lane,
                } => {
                    if i == 0
                        && (periodic || lanes::rocks_changed(events))
                        && lanes::highlights(sector, targets) != self.missions.highlights
                    {
                        self.missions.pending = Some("");
                    }
                    let count = lanes::advance(sector, targets, self.player_number, events);
                    *destroyed += count;
                    let remaining = required.saturating_sub(*destroyed);
                    if remaining == 0 {
                        self.pay_mission(i, catalog, 0);
                    } else if (periodic || targets.is_empty() && m.waypoint.is_some())
                        && lanes::depleted(sector, targets, remaining)
                    {
                        // Other pilots can exhaust the lane. Preserve personal progress.
                        if let Some(next) =
                            lanes::replacement(sector, m.origin, m.jumps, m.waypoint, remaining)
                        {
                            m.waypoint = Some(next.position);
                            *lane = next.name;
                            *required = *destroyed + next.targets.len();
                            *targets = next.targets;
                        } else if m.waypoint.take().is_none() && count == 0 {
                            continue;
                        }
                    } else if count == 0 {
                        continue;
                    }
                }
            }
            self.missions.pending = Some("");
            changed = true;
        }
        changed
    }
}

// Only drops produced by the pilot in the assigned sector are eligible.
// Keep carried items and bound the history of drops left floating in space.
fn record_drops<'a>(
    mined: &mut Vec<i64>,
    events: &[SimulationEvent],
    player: i64,
    ships: impl Iterator<Item = &'a Entity>,
) -> bool {
    let before = mined.len();
    mined.extend(events.iter().filter_map(|event| match event {
        SimulationEvent::ItemMined { item_id, by, .. } if *by == player => Some(*item_id),
        _ => None,
    }));
    if before == mined.len() {
        return false;
    }
    if mined.len() > 256 {
        let cutoff = mined[mined.len() - 128];
        let carried: BTreeSet<_> = ships
            .filter_map(ship_ref)
            .flat_map(|ship| &ship.craft.cargo_contents)
            .map(CargoObject::id)
            .collect();
        mined.retain(|&id| id >= cutoff || carried.contains(&id));
    }
    true
}
