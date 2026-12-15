//! Station offers, current assignments and authoritative mission payments.

#[cfg(all(feature = "benchmark-fixtures", feature = "test-fixtures"))]
pub(super) mod benchmark;
mod board;
mod bounty;
mod dispatch;
mod lanes;
mod planning;
mod progress;
mod survey;
mod viewer;

use crate::objects::item::Item;
use crate::objects::mission::{Mission, MissionLog, Objective};
use crate::protocol::MissionOffer;
use crate::simulation::sector_generation::SectorMap;
use crate::specs::missions::{Difficulty, Task};

use super::hangar::{ship_mut, ship_ref, station_ref};
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Status {
    collected: usize,
    sweep: Option<(i64, usize)>,
    ready: bool,
    minutes_left: u32,
    bonus_left: u64,
    bonus: u32,
    unload: bool,
}

#[derive(Default)]
pub(super) struct MissionBoard {
    pub(super) log: MissionLog,
    station: Option<i64>,
    last_sent: Vec<Status>,
    highlights: Vec<i64>,
    pending: Option<&'static str>,
}

fn docked_at(ship: &Ship) -> Option<i64> {
    ship.craft
        .docked_to
        .filter(|_| !ship.craft.object.dead && ship.craft.launching == 0.0)
}

fn docked_station(world: &World, ship: Option<&Ship>) -> Option<i64> {
    docked_at(ship?).filter(|&id| world.entity(id).and_then(station_ref).is_some())
}

// A dispatch is the station's property. Both cancellation and successful
// delivery return just the items issued for this assignment.
fn return_dispatch(world: &mut World, ship_id: i64, items: &[i64]) {
    let Some(ship) = world.entity_mut(ship_id).and_then(ship_mut) else {
        return;
    };
    ship.craft
        .cargo_contents
        .retain(|cargo| !items.contains(&cargo.id()));
}

impl MissionBoard {
    pub(super) fn restore(&mut self, log: MissionLog, map: &SectorMap, catalog: &Catalog) {
        self.log = log;
        for mission in &mut self.log.active {
            mission.restore_site(map, catalog);
        }
    }

    pub(super) fn refresh_active(&mut self) {
        if !self.log.active.is_empty() || !self.log.notice.is_empty() {
            self.pending = Some("");
        }
    }

    pub(super) fn bounty<'a>(
        &'a self,
        sector: &str,
        catalog: &'a Catalog,
    ) -> Option<(&'a str, &'a str, Vector, usize)> {
        self.log.active.iter().find_map(|m| {
            let Objective::Bounty { pirate, loadout } = &m.objective else {
                return None;
            };
            if m.destination != sector {
                return None;
            }
            let hull = m.spec(catalog).bounty_ship();
            Some((pirate.as_str(), hull, m.waypoint?, *loadout))
        })
    }

    pub(super) fn deliveries(&self) -> impl Iterator<Item = i64> + '_ {
        self.log
            .active
            .iter()
            .flat_map(|mission| match &mission.objective {
                Objective::Deliver { items, .. } => items.as_slice(),
                _ => &[],
            })
            .copied()
    }

    // Several contracts can be active together. Dispatch for the closest
    // eligible approach and spend only that raid after a successful spawn.
    fn pending_raid(
        &self,
        sector: &str,
        map: &SectorMap,
        position: Vector,
    ) -> Option<(usize, Vector)> {
        let mut routes = None;
        self.log
            .active
            .iter()
            .enumerate()
            .filter_map(|(index, m)| {
                let point = match m.objective {
                    Objective::Survey {
                        raid: true,
                        scanned,
                        required,
                        ..
                    } if m.destination == sector && scanned < required => m.waypoint?,
                    Objective::Deliver { raid: true, .. } if m.origin_sector != sector => {
                        if m.destination == sector {
                            m.waypoint?
                        } else {
                            let start = map.sector_index(sector)?;
                            let routes = routes
                                .get_or_insert_with(|| board::routes(map, start, Vector::ZERO));
                            routes[map.sector_index(&m.destination)?]?.first_gate
                        }
                    }
                    _ => return None,
                };
                Some((index, point))
            })
            .min_by(|(_, a), (_, b)| {
                a.distance_squared(position)
                    .total_cmp(&b.distance_squared(position))
            })
    }

    pub(super) fn mission_raid(
        &self,
        sector: &str,
        map: &SectorMap,
        position: Vector,
    ) -> Option<Vector> {
        self.pending_raid(sector, map, position)
            .map(|(_, point)| point)
    }

    pub(super) fn mark_raided(&mut self, sector: &str, map: &SectorMap, position: Vector) {
        if let Some((i, _)) = self.pending_raid(sector, map, position)
            && let Objective::Deliver { raid, .. } | Objective::Survey { raid, .. } =
                &mut self.log.active[i].objective
        {
            *raid = false;
        }
    }

    pub(super) fn ship_lost(&mut self) {
        let active = &mut self.log.active;
        let before = active.len();
        active.retain(|m| {
            !matches!(&m.objective, Objective::Deliver { shipment, .. } if shipment.item == "message")
        });
        if active.len() != before {
            self.log.notice = "Delivery failed. The sealed cargo was lost.".into();
            self.pending = Some("");
        }
    }

    fn available(&self, offer: &Mission) -> bool {
        !self.log.active.iter().any(|m| {
            if m.id == offer.id {
                return true;
            }
            if m.destination != offer.destination {
                return false;
            }
            match (&m.objective, &offer.objective) {
                (Objective::Fetch { resource: a, .. }, Objective::Fetch { resource: b, .. }) => {
                    m.origin == offer.origin && a == b
                }
                (Objective::Bounty { .. }, Objective::Bounty { .. }) => true,
                (Objective::Clear { .. }, Objective::Clear { .. })
                | (Objective::Survey { .. }, Objective::Survey { .. }) => {
                    m.waypoint == offer.waypoint
                }
                (
                    Objective::Deliver { shipment: a, .. },
                    Objective::Deliver { shipment: b, .. },
                ) => m.origin == offer.origin && m.waypoint == offer.waypoint && a.title == b.title,
                _ => false,
            }
        })
    }

    pub(super) fn send(
        &mut self,
        socket: &WebSocket,
        sectors: &mut Sectors,
        index: usize,
        ship_id: i64,
        catalog: &Catalog,
    ) {
        let Some(error) = self.pending.take() else {
            return;
        };
        let sector = &sectors[index];
        let ship = sector.running.world.entity(ship_id).and_then(ship_ref);
        let dock = docked_station(&sector.running.world, ship);
        let map = &sectors.map;
        let routes = if self.log.active.is_empty() {
            Vec::new()
        } else {
            board::routes(map, index, Vector::ZERO)
        };
        self.last_sent.clear();
        let mut active: Vec<_> = self
            .log
            .active
            .iter()
            .map(|mission| {
                let status = mission.status(ship, sector);
                self.last_sent.push(status);
                mission.offer(map, catalog, &routes, Some(status))
            })
            .collect();

        // Only the tracked assignment draws markers in this sector.
        self.highlights.clear();
        if let Some(mission) = self.log.active.first()
            && mission.destination == sector.sector.id
        {
            match &mission.objective {
                Objective::Clear { targets, .. } => {
                    self.highlights = lanes::highlights(sector, targets);
                    active[0].targets.clone_from(&self.highlights);
                }
                Objective::Survey {
                    arrived: true,
                    targets,
                    required,
                    scanned,
                    positions,
                    coverage,
                    ..
                } => {
                    let marked = required.saturating_sub(*scanned);
                    active[0].targets.extend(targets.iter().take(marked));
                    if let Some(ship) = ship
                        && let Some((_, point)) = targets
                            .iter()
                            .take(marked)
                            .enumerate()
                            .filter_map(|(i, &id)| {
                                let point = sector
                                    .running
                                    .world
                                    .entity(id)
                                    .map(|e| e.model.object().position)
                                    .or_else(|| positions.get(i).copied())?;
                                Some((id, point))
                            })
                            .min_by_key(|(id, point)| {
                                (
                                    Some(*id) != coverage.current(),
                                    point.distance_squared(ship.craft.object.position) as u64,
                                )
                            })
                    {
                        active[0].waypoint = Some(point);
                    }
                }
                _ => {}
            }
        }
        let mut offers = Vec::new();
        self.station = dock;
        if let Some(station) = dock {
            sectors.ensure_station_offers(index, station, catalog);
            offers.extend(
                sectors[index].station_offers[&station]
                    .iter()
                    .map(|m| m.offer(&sectors.map, catalog, &[], None)),
            );
        }
        send_control(
            socket,
            ServerControl::Missions {
                offers: &offers,
                active: &active,
                error,
                notice: &self.log.notice,
            },
            catalog,
        );
        self.log.notice.clear();
    }

    fn current(&self, id: &str) -> Result<usize, &'static str> {
        self.log
            .active
            .iter()
            .position(|m| m.id == id)
            .ok_or("This mission is no longer active.")
    }

    fn accept(
        &mut self,
        sector: &mut SectorRuntime,
        station: i64,
        ship_id: i64,
        player_id: &str,
        id: &str,
    ) -> Result<(), &'static str> {
        let offers = sector.station_offers.get_mut(&station).unwrap();
        let slot = offers
            .iter()
            .position(|offer| offer.id == id)
            .ok_or("This mission is no longer available.")?;
        if !self.available(&offers[slot]) {
            return Err("You already have a mission for this target.");
        }
        let mission = &mut offers[slot];
        let world = &mut sector.running.world;
        if let Objective::Deliver {
            items,
            name,
            shipment,
            deadline,
            bonus_seconds,
            ..
        } = &mut mission.objective
        {
            let ship = world.entities.get_mut(&ship_id).and_then(ship_mut).unwrap();
            if ship.craft.cargo_contents.len() + shipment.slots > ship.cargo_space {
                return Err("Free enough cargo slots for the entire shipment.");
            }
            if shipment.bonus > 0 {
                *deadline = world.tick
                    + (*bonus_seconds as f64 / world.catalog.simulation.simulation_step).round()
                        as u64;
            }
            for _ in 0..shipment.slots {
                let id = world.ids.entity();
                let mut item = Item::new(
                    id,
                    &shipment.item,
                    ObjectProperties::default(),
                    &world.catalog,
                )
                .ok_or("Delivery cargo unavailable.")?;
                if shipment.item == "message" {
                    item.object.message = Some(format!("{} for {name}.", shipment.title));
                } else {
                    item.dispatch_owner = Some(player_id.into());
                }
                item.object.dead = true;
                items.push(id);
                ship.craft
                    .cargo_contents
                    .push(CargoObject::Item(Box::new(item)));
            }
        }
        mission.start_timer(world);
        sector.claimed_missions.insert(mission.id.clone());
        self.log.active.insert(0, offers.remove(slot));
        Ok(())
    }
}

impl Account {
    fn apply_mission(
        &mut self,
        sectors: &mut Sectors,
        catalog: &Catalog,
        command: &str,
        id: &str,
    ) -> Result<(), &'static str> {
        let index = self.sector;
        let world = &sectors[index].running.world;
        let ship = world.entity(self.ship_id).and_then(ship_ref);
        let station =
            docked_station(world, ship).ok_or("Dock at a station to use the mission board.")?;
        if self.hangar.no_ship && matches!(command, "ACCEPT" | "COMPLETE") {
            return Err("Pilot a ship to accept or complete a mission.");
        }

        let board = &mut self.missions;
        match command {
            "LIST" | "ACCEPT" => {
                board.station = Some(station);
                sectors.ensure_station_offers(index, station, catalog);
                if command == "ACCEPT" {
                    board.accept(
                        &mut sectors[index],
                        station,
                        self.ship_id,
                        &self.player_id,
                        id,
                    )?;
                }
            }
            "TRACK" => {
                let current = board.current(id)?;
                board.log.active[..=current].rotate_right(1);
            }
            "ABANDON" => {
                let current = board.current(id)?;
                if let Objective::Deliver { items, .. } = board.log.active.remove(current).objective
                {
                    return_dispatch(&mut sectors[index].running.world, self.ship_id, &items);
                }
            }
            "COMPLETE" => self.complete_mission(id, &mut sectors[index], catalog)?,
            _ => return Err("Unknown mission action."),
        }
        Ok(())
    }
}

fn offer_round(tick: u64, catalog: &Catalog) -> u64 {
    tick / (600.0 / catalog.simulation.simulation_step).round() as u64
}

pub(super) fn saved_offer_round(state: &crate::persistence::SectorState, catalog: &Catalog) -> u64 {
    // Older saves rotated all boards together, even in empty sectors.
    state
        .offer_round
        .unwrap_or_else(|| offer_round(state.tick, catalog))
}

impl AuthoritativeSession {
    pub(super) fn refresh_station_offers(&mut self, end_tick: u64) {
        let round = offer_round(end_tick, &self.catalog);
        if offer_round(self.sectors.tick, &self.catalog) == round {
            return;
        }
        for account in self.accounts.values_mut().filter(|a| a.playing) {
            let sector = &mut self.sectors[account.sector];
            if sector.offer_round != round {
                sector.offer_round = round;
                sector.station_offers.clear();
                sector.claimed_missions.clear();
            }
            if account.missions.station.is_some() {
                account.missions.pending.get_or_insert("");
            }
        }
    }

    pub(super) fn mission_action(&mut self, id: i64, command: &str, mission_id: &str) {
        let Some(account) = self.accounts.get_mut(&id) else {
            return;
        };
        let index = account.sector;
        let expired = account.expire_missions(&mut self.sectors[index].running.world);
        let deliveries = account.missions.deliveries().count();
        self.sectors.update_ids(index);
        let result = account.apply_mission(&mut self.sectors, &self.catalog, command, mission_id);
        self.sectors.commit_ids(index);
        account.missions.pending = Some(result.err().unwrap_or_default());
        let changed = result.is_ok() && command != "LIST";
        if changed && (command == "COMPLETE" || account.missions.deliveries().count() != deliveries)
        {
            account.hangar.response = Some("");
            account.delivery.require_load();
        }
        if changed && command == "ACCEPT" {
            let station = account.missions.station;
            for other in self.accounts.values_mut() {
                if other.sector == index && other.missions.station == station {
                    other.missions.pending.get_or_insert("");
                }
            }
        }
        if expired || changed {
            self.mark_dirty(id, false);
        }
        self.send_snapshot(id);
    }

    pub(super) fn update_missions(&mut self, index: usize) {
        let sector = &mut self.sectors[index];
        let mut changed = SmallVec::<[i64; 4]>::new();
        for account in self
            .accounts
            .values_mut()
            .filter(|a| a.sector == index && a.playing && !a.missions.log.active.is_empty())
        {
            if account.advance_missions(sector, &self.events, &self.catalog) {
                changed.push(account.player_number);
            }
        }
        for player in changed {
            self.mark_dirty(player, false);
        }
    }
}

#[cfg(test)]
mod tests;
