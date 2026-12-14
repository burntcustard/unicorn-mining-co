use std::io;
use std::sync::Arc;

use crate::objects::saved_ship::SavedShip;
use crate::objects::ship::Ship;
use crate::objects::station::Station;
use crate::protocol::{Input, ProtocolError, ServerControl, Snapshot};
use crate::replication::snapshot_writer::SnapshotBatch;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::streaming::StreamingWorld;
use crate::simulation::world::{Entity, EntityKind, Player, World};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;
use crate::websocket::WebSocket;

use super::{Account, AuthoritativeSession, send_control};

#[derive(Default)]
pub(super) struct Hangar {
    pub(super) no_ship: bool,
    stored: Vec<Entity>,
    pub(super) response: Option<&'static str>,
}

impl Hangar {
    pub(super) fn reconnect(&mut self) {
        self.response = (self.no_ship || !self.stored.is_empty()).then_some("");
    }

    pub(super) fn restore(
        &mut self,
        saved: &mut SavedShip,
        player: i64,
        world: &mut World,
    ) -> io::Result<()> {
        self.no_ship = saved.no_ship;
        self.stored.clear();
        for ship in saved.stored_ships.drain(..) {
            let ship = ship
                .restore(player, &world.catalog)
                .map_err(io::Error::other)?;
            world.ids.record_entity(ship.craft.object.id);
            self.stored
                .push(world.make_entity(EntityKind::Ship(Box::new(ship)), false));
        }
        self.reconnect();
        Ok(())
    }

    pub(super) fn capture(&self, ship: &Ship, catalog: &Catalog) -> SavedShip {
        let mut saved = SavedShip::capture(ship, catalog);
        saved.no_ship = self.no_ship;
        saved.stored_ships = self
            .stored
            .iter()
            .filter_map(ship_ref)
            .map(|ship| SavedShip::capture(ship, catalog))
            .collect();
        saved
    }

    pub(super) fn owned<'a>(&'a self, current: &'a Entity) -> impl Iterator<Item = &'a Entity> {
        (!self.no_ship)
            .then_some(current)
            .into_iter()
            .chain(&self.stored)
    }
}

impl AuthoritativeSession {
    pub(super) fn update_stored_ships(&mut self, tick: u64, duration: f64) {
        for account in self.accounts.values_mut() {
            if account.socket.is_none() && account.hidden.is_some() {
                continue;
            }
            if !account.hangar.no_ship
                && let Some(entity) = &mut account.hidden
            {
                update_docked_ship(entity, tick, duration);
            }
            for entity in &mut account.hangar.stored {
                update_docked_ship(entity, tick, duration);
            }
        }
    }

    pub(super) fn hangar_action(&mut self, id: i64, command: &str, ship_id: i64, value: &str) {
        let Some(account) = self.accounts.get_mut(&id) else {
            return;
        };
        let sector = account.sector;
        self.sectors.update_ids(sector);
        let previous = account.ship_id;
        let mut dispatches = Vec::new();
        if matches!(command, "SELL" | "SPECIAL")
            && let Some(current) = self.sectors[sector].running.world.entity(previous)
        {
            dispatches.extend(
                account
                    .hangar
                    .owned(current)
                    .filter(|entity| command == "SPECIAL" || entity.model.object().id == ship_id)
                    .filter_map(ship_ref)
                    .flat_map(Ship::dispatches),
            );
        }
        let outcome = apply(
            account,
            &mut self.sectors[sector].running.world,
            command,
            ship_id,
            value,
        );
        self.sectors.commit_ids(sector);
        account.hangar.response = Some(outcome.err().unwrap_or_default());
        if outcome.is_ok() && command != "LIST" {
            if account.ship_id != previous || account.hangar.no_ship {
                self.inputs.remove(&id);
            }
            account.delivery.require_load();
            self.sold_dispatches(dispatches);
            self.mark_dirty(id, false);
        }
        self.send_snapshot(id);
    }
}

fn update_docked_ship(entity: &mut Entity, tick: u64, duration: f64) {
    if let Some(ship) = ship_mut(entity)
        && !ship.craft.object.dead
        && ship.craft.docked()
    {
        ship.update_power(duration);
        ship.update_boosters(duration);
        ship.craft
            .update_modules(duration, ship.systems_power, Some(tick));
    }
}

pub(super) fn apply(
    account: &mut Account,
    world: &mut World,
    command: &str,
    ship_id: i64,
    value: &str,
) -> Result<(), &'static str> {
    let current = world
        .entity(account.ship_id)
        .ok_or("Dock at a station to use the hangar.")?;
    let ship = ship_ref(current).ok_or("Dock at a station to use the hangar.")?;
    let station_id = ship
        .craft
        .docked_to
        .filter(|&id| id != 0 && ship.craft.launching == 0.0)
        .ok_or("Dock at a station to use the hangar.")?;
    let station = world
        .entity(station_id)
        .and_then(station_ref)
        .ok_or("Station unavailable.")?;
    if command == "LIST" {
        return Ok(());
    }
    if account.missions.deliveries().any(|id| {
        ship.craft
            .cargo_contents
            .iter()
            .any(|cargo| cargo.id() == id)
    }) && (matches!(command, "BUY" | "SPECIAL" | "PILOT")
        || command == "SELL" && ship_id == account.ship_id)
    {
        return Err("Deliver the cargo or cancel the mission before switching ships.");
    }
    if matches!(command, "BUY" | "SPECIAL") {
        let special = command == "SPECIAL";
        let assets = if special {
            account
                .hangar
                .owned(current)
                .filter_map(ship_ref)
                .map(|ship| ship.sale_price(&world.catalog))
                .sum()
        } else {
            0.0
        };
        let offer = station.hangar_purchase(value, special, account.credits, assets)?;
        let new_id = world.ids.entity();
        let ship = Ship::new_player(
            new_id,
            value,
            ObjectProperties {
                player_number: Some(account.player_number),
                ..Default::default()
            },
            &world.catalog,
            || world.ids.object(),
        )
        .ok_or("This station does not sell that ship.")?;
        let new = world.make_entity(EntityKind::Ship(Box::new(ship)), false);
        if offer.replace_owned_ships {
            account.hangar.stored.clear();
            account.hangar.no_ship = true;
        }
        account.credits -= offer.price;
        pilot(account, world, new);
        return Ok(());
    }

    let active = !account.hangar.no_ship && current.model.object().id == ship_id;
    let stored = account
        .hangar
        .stored
        .iter()
        .position(|entity| entity.model.object().id == ship_id);
    if !active && stored.is_none() {
        return Err("You do not own that ship.");
    }

    if command == "PILOT" {
        if let Some(index) = stored {
            let next = account.hangar.stored.remove(index);
            pilot(account, world, next);
        }
        return Ok(());
    }
    if command == "SELL" {
        if let Some(index) = stored {
            let sold = account.hangar.stored.remove(index);
            account.credits += ship_ref(&sold)
                .expect("stored ship")
                .sale_price(&world.catalog);
        } else {
            account.credits += ship.sale_price(&world.catalog);
            account.hangar.no_ship = true;
            if account.hangar.stored.is_empty() {
                let active = world
                    .entity_mut(ship_id)
                    .and_then(ship_mut)
                    .expect("active ship");
                for index in 0..active.craft.mounts.len() {
                    if active.craft.mounts[index].module.is_some() {
                        active.fit(index, None);
                    }
                }
                active.craft.cargo_contents.clear();
                active.fly(0.0, 0.0);
                clear_inputs(account);
            } else {
                let next = account.hangar.stored.remove(0);
                pilot(account, world, next);
            }
        }
        return Ok(());
    }

    let catalog = Arc::clone(&world.catalog);
    let (ship, station) = if let Some(index) = stored {
        (
            ship_mut(&mut account.hangar.stored[index]).expect("stored ship"),
            world
                .entity_mut(station_id)
                .and_then(station_mut)
                .expect("docked station"),
        )
    } else {
        let (ship, station) = world
            .entities
            .get_pair_mut(&ship_id, &station_id)
            .expect("active ship and station");
        (
            ship_mut(ship).expect("active ship"),
            station_mut(station).expect("docked station"),
        )
    };
    ship.craft.docked_to = Some(station_id);
    match command {
        "RENAME" => ship.rename_in_hangar(value),
        "REPAIR" => ship.repair_in_hangar(&mut account.credits, &catalog),
        "REFUEL" => ship.refuel_in_hangar(&mut account.credits, station, &catalog),
        "PAINT" => ship.paint_in_hangar(
            value,
            account.unlocked_paints,
            &mut account.credits,
            &catalog,
        ),
        _ => Err("Unknown hangar action."),
    }
}

fn pilot(account: &mut Account, world: &mut World, mut next: Entity) {
    let mut previous = world.remove_entity(account.ship_id).expect("active ship");
    let old = ship_mut(&mut previous).expect("active ship");
    let ship = ship_mut(&mut next).expect("replacement ship");
    old.craft.object.target_label.clear();
    ship.craft.object.target_label.clone_from(&account.name);
    ship.craft.object.position = old.craft.object.position;
    ship.craft.object.rotation = old.craft.object.rotation;
    ship.craft.object.velocity = Vector::ZERO;
    ship.craft.object.spin = 0.0;
    ship.craft.docked_to = old.craft.docked_to;
    ship.craft.launching = 0.0;
    ship.fly(0.0, 0.0);
    account.ship_id = ship.craft.object.id;
    account
        .definition
        .clone_from(&ship.craft.object.definition_id);
    account.position = ship.craft.object.position;
    if !account.hangar.no_ship {
        account.hangar.stored.push(previous);
    }
    account.hangar.no_ship = false;
    next.replication = None;
    world.wake(next);
    world.set_player(Player {
        player_number: account.player_number,
        ship_id: account.ship_id,
        observer_range: 0.0,
    });
    clear_inputs(account);
    account.respawn_pending = true;
    account.delivery.require_load();
}

fn clear_inputs(account: &mut Account) {
    account.inputs.discard_pending(Input::default());
    account.inputs.clear_input_lead();
}

pub(super) fn send(
    account: &Account,
    world: &World,
    socket: &WebSocket,
    error: &str,
) -> Result<(), ProtocolError> {
    let Some(current) = world.entity(account.ship_id).or(account.hidden.as_ref()) else {
        return Ok(());
    };
    let catalog = &world.catalog;
    let mut batch = SnapshotBatch::default();
    batch.begin();
    let mut ranges = Vec::new();
    for entity in account.hangar.owned(current) {
        let mut record = entity.model.prepare_full_record(catalog, &batch)?;
        if let Some(range) = batch.fragment(&mut record, None, &catalog.protocol)? {
            ranges.push(range);
        }
    }
    let fragments = ranges
        .into_iter()
        .map(|range| batch.bytes(range))
        .collect::<Vec<_>>();
    let offers = ship_ref(current)
        .filter(|ship| ship.craft.launching == 0.0)
        .and_then(|ship| ship.craft.docked_to)
        .and_then(|id| world.entity(id))
        .and_then(station_ref)
        .map_or(&[][..], |station| station.ships_for_sale.as_slice());
    send_control(
        socket,
        ServerControl::Hangar {
            ship_id: account.ship_id as u64,
            credits: account.credits,
            hangar_error: error,
            ships_for_sale: offers,
            hangar_ships: Snapshot {
                fragments: Some(&fragments),
                tick: world.tick,
                load: true,
                next_entity_id: world.ids.next_entity as u64,
                ..Default::default()
            },
        },
        catalog,
    );
    Ok(())
}

pub(super) fn ship_ref(entity: &Entity) -> Option<&Ship> {
    match &entity.model {
        EntityKind::Ship(ship) => Some(ship),
        _ => None,
    }
}

pub(super) fn ship_mut(entity: &mut Entity) -> Option<&mut Ship> {
    match &mut entity.model {
        EntityKind::Ship(ship) => Some(ship),
        _ => None,
    }
}

pub(super) fn station_ref(entity: &Entity) -> Option<&Station> {
    match &entity.model {
        EntityKind::Station(station) => Some(station),
        _ => None,
    }
}

fn station_mut(entity: &mut Entity) -> Option<&mut Station> {
    match &mut entity.model {
        EntityKind::Station(station) => Some(station),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crate::specs::ShipOffer;

    use super::*;

    #[test]
    fn stored_and_empty_hangars_keep_the_docked_berth_through_save() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut world = World::new(25.0, Arc::clone(&catalog));
        let station = Station::new(
            1,
            "corral-5",
            Default::default(),
            Some(vec![]),
            &catalog,
            || 0,
        );
        let mut station = station.unwrap();
        station.ships_for_sale = vec![ShipOffer {
            ship: "mustang".into(),
            price: 5.0,
        }];
        world.add_entity(EntityKind::Station(Box::new(station)), true);
        let starter = world
            .spawn_player_ship(7, "mustang", Default::default())
            .unwrap();
        world
            .entity_mut(starter)
            .and_then(ship_mut)
            .unwrap()
            .craft
            .docked_to = Some(1);
        let entity = world.remove_entity(starter).unwrap();
        let mut account = Account::new(
            7,
            0,
            "fixture-player".into(),
            entity,
            Instant::now(),
            &catalog,
        );
        world.wake(account.hidden.take().unwrap());
        account.credits = 20.0;

        apply(&mut account, &mut world, "BUY", 0, "mustang").unwrap();
        let purchased = account.ship_id;
        assert_ne!(purchased, starter);
        assert_eq!(account.credits, 15.0);
        apply(&mut account, &mut world, "RENAME", starter, "Blue Finch-42").unwrap();
        for name in ["", "12345678901234567", "   ", "A_B", "🦄", "<", "&"] {
            assert!(apply(&mut account, &mut world, "RENAME", starter, name).is_err());
        }
        account.credits = 10_000.0;
        let stored = account
            .hangar
            .stored
            .first_mut()
            .and_then(ship_mut)
            .unwrap();
        stored.fuel -= 20.0;
        let hull = stored
            .craft
            .hulls
            .iter_mut()
            .find(|hull| hull.plan.health.is_some())
            .unwrap();
        hull.health -= 12.0;
        let service_cost = stored.refuel_cost() + stored.repair_cost(None);
        apply(&mut account, &mut world, "REFUEL", starter, "").unwrap();
        apply(&mut account, &mut world, "REPAIR", starter, "").unwrap();
        apply(&mut account, &mut world, "PAINT", starter, "2").unwrap();
        assert_eq!(account.credits, 10_000.0 - service_cost);
        apply(&mut account, &mut world, "PILOT", starter, "").unwrap();
        assert_eq!(account.ship_id, starter);
        let active = world.entity(starter).and_then(ship_ref).unwrap();
        assert_eq!(active.fuel, active.fuel_capacity);
        assert_eq!(active.repair_cost(None), 0.0);
        assert_eq!(
            active.craft.object.shades.as_ref(),
            Some(&catalog.paint_colors[2])
        );
        assert_eq!(active.craft.object.name, "Blue Finch-42");
        assert_eq!(world.player(7).unwrap().ship_id, starter);
        let mut saved = account.hangar.capture(active, &catalog);
        assert_eq!(saved.name.as_deref(), Some("Blue Finch-42"));
        let mut restored = Hangar::default();
        restored.restore(&mut saved, 7, &mut world).unwrap();
        assert_eq!(restored.stored.len(), 1);
        assert_eq!(restored.stored[0].model.object().id, purchased);

        apply(&mut account, &mut world, "SELL", starter, "").unwrap();
        assert_eq!(account.ship_id, purchased);
        apply(&mut account, &mut world, "SELL", purchased, "").unwrap();
        let berth = world.entity(purchased).and_then(ship_ref).unwrap();
        assert_eq!(berth.craft.docked_to, Some(1));
        assert!(
            berth
                .craft
                .mounts
                .iter()
                .all(|mount| mount.module.is_none())
        );
        assert!(account.hangar.no_ship);
        let mut saved = account.hangar.capture(berth, &catalog);
        restored.restore(&mut saved, 7, &mut world).unwrap();
        assert!(restored.no_ship);
        apply(&mut account, &mut world, "BUY", 0, "mustang").unwrap();
        assert!(!account.hangar.no_ship);
        assert_ne!(account.ship_id, purchased);
    }
}
