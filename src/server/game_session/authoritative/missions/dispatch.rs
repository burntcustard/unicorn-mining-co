//! Recoverable cargo keeps its original ID through ship loss and salvage.

use super::*;

impl World {
    // Normal hull damage has already released this cargo. A stranded pilot
    // can also respawn without the ship ever going through hull damage.
    pub(in crate::game_session::authoritative) fn drop_dispatches(&mut self, entity: &mut Entity) {
        let Some(ship) = ship_mut(entity) else {
            return;
        };
        for cargo in ship.craft.cargo_contents.extract_if(
            ..,
            |cargo| matches!(cargo, CargoObject::Item(item) if item.dispatch_owner.is_some()),
        ) {
            if let CargoObject::Item(mut item) = cargo {
                item.object.position = ship.craft.object.position;
                item.object.dead = false;
                self.add_entity(EntityKind::Item(item), false);
            }
        }
    }
}

impl Account {
    // Sold IDs leave the outstanding consignment permanently. The original
    // shipment size and quoted reward stay fixed across partial deliveries.
    pub(in crate::game_session::authoritative) fn dispatch_sale(
        &mut self,
        sector: &SectorRuntime,
        dock: i64,
        sold: &[i64],
    ) {
        let world = &sector.running.world;
        for index in (0..self.missions.log.active.len()).rev() {
            let mission = &mut self.missions.log.active[index];
            let Objective::Deliver {
                station,
                items,
                shipment,
                deadline,
                ..
            } = &mut mission.objective
            else {
                continue;
            };
            let before = items.len();
            items.retain(|id| !sold.contains(id));
            if items.len() == before {
                continue;
            }
            self.missions.pending = Some("");
            if mission.destination != sector.sector.id
                || dock != sector.regions.id_offset + *station
            {
                self.missions.log.active.remove(index);
                self.missions.log.notice =
                    "Delivery failed. Cargo sold at the wrong station.".into();
            } else if items.is_empty() {
                let bonus_percent = if world.tick < *deadline {
                    shipment.bonus_percent
                } else {
                    0
                };
                self.pay_mission(index, &world.catalog, bonus_percent);
            }
        }
    }
}

impl AuthoritativeSession {
    pub(in crate::game_session::authoritative) fn sold_dispatches(
        &mut self,
        sales: Vec<(i64, Box<str>)>,
    ) {
        self.fail_dispatches(sales, "Delivery failed. Another pilot sold the cargo.");
    }

    pub(in crate::game_session::authoritative) fn fail_dispatches(
        &mut self,
        lost: Vec<(i64, Box<str>)>,
        notice: &str,
    ) {
        for (item, owner) in lost {
            let id = match self.load_account(&owner, Instant::now()) {
                Ok(Some(id)) => id,
                Ok(None) => continue,
                Err(error) => {
                    eprintln!("load courier account for lost cargo: {error}");
                    continue;
                }
            };
            let board = &mut self.accounts.get_mut(&id).unwrap().missions;
            let Some(index) = board.log.active.iter().position(|mission| {
                matches!(&mission.objective, Objective::Deliver { items, .. } if items.contains(&item))
            }) else {
                continue;
            };
            board.log.active.remove(index);
            board.log.notice = notice.into();
            board.pending = Some("");
            self.mark_dirty(id, false);
        }
    }
}
