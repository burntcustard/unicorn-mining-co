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

impl AuthoritativeSession {
    // Only an accepted trade or ship sale can end another pilot's contract.
    pub(in crate::game_session::authoritative) fn sold_dispatches(
        &mut self,
        sales: Vec<(i64, Box<str>)>,
    ) {
        for (item, owner) in sales {
            let id = match self.load_account(&owner, Instant::now()) {
                Ok(Some(id)) => id,
                Ok(None) => continue,
                Err(error) => {
                    eprintln!("load courier account for sold cargo: {error}");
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
            board.log.notice = "Delivery failed. Another pilot sold the diamond.".into();
            board.pending = Some("");
            self.mark_dirty(id, false);
        }
    }
}
