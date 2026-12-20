//! Forward simulation events and chat to the appropriate NPCs.

use std::sync::Arc;

use crate::npc::roles::pirate::{PilotId, ShipView};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::sector::{NpcMessage, NpcWorld, SectorNpcs};
use crate::npc::shared::ship_status::as_ship;
use crate::protocol::SimulationEvent;
use crate::simulation::world::Entity;

impl SectorNpcs {
    pub fn after_tick(&mut self, world: NpcWorld<'_>, events: &[SimulationEvent]) {
        let catalog = Arc::clone(&world.running.world.catalog);
        let mut access = WorldAccess::new(world, &mut self.access);
        access.miners = (!self.miners.is_empty()).then_some(&mut self.miners);
        for group in &mut self.convoys {
            group.hits(&mut access, events);
        }
        self.pirates.items_collected(events, &catalog, &mut access);
        for controller in &mut self.collectors {
            controller.items_collected(events);
        }
        self.collector_dispatch.items_collected(events);
        self.pirates.hits(events, &catalog, &mut access);
        if let Some(miners) = access.miners.take()
            && events.iter().any(|event| {
                matches!(
                    event,
                    SimulationEvent::DrillDamage { .. }
                        | SimulationEvent::AsteroidSplit { .. }
                        | SimulationEvent::AsteroidDestroyed { .. }
                        | SimulationEvent::ItemMined { .. }
                        | SimulationEvent::ItemCollected { .. }
                )
            })
        {
            let now = access.tick() as f64 * catalog.simulation.simulation_step;
            for miner in miners {
                let thieves = miner.observe_mining_events(now, &access, events);
                if thieves
                    .into_iter()
                    .rev()
                    .any(|by| access.call_out(miner.ship_id, by, &catalog.miner_dialog.stolen))
                {
                    // A single pass can scoop up several pieces of the same seam.
                    miner.complain_after = now + 10.0;
                }
            }
        }
    }

    pub fn drain_messages(&mut self) -> impl Iterator<Item = NpcMessage> + '_ {
        self.access.messages.drain(..)
    }

    pub(crate) fn take_sold_dispatches(&mut self) -> Vec<(i64, Box<str>)> {
        std::mem::take(&mut self.access.sold_dispatches)
    }

    pub fn bounty_killed_by(&self, account: &str, observer: i64) -> bool {
        self.pirates
            .bounty_ship(account)
            .and_then(|id| self.access.destroyed_pirates.get(&id))
            .is_some_and(|ship| ship.destroyed_by == Some(observer))
    }

    /// The world removes destroyed entities before the next controller step.
    pub fn remember_destroyed_ship(&mut self, entity: &Entity) {
        let object = entity.model.object();
        if let Some(group) = self.convoy_mut(object.id) {
            group.position = object.position;
            group.destroyed = true;
            group.destroyed_by = as_ship(entity).and_then(|ship| ship.craft.destroyed_by);
        }
        if self.pirates.ship_ids().any(|id| id == object.id) {
            self.access.destroyed_pirates.insert(
                object.id,
                ShipView {
                    id: object.id,
                    name: object.name.clone(),
                    observer_id: object.player_number.unwrap_or_default(),
                    dead: true,
                    destroyed_by: as_ship(entity).and_then(|ship| ship.craft.destroyed_by),
                    ..ShipView::default()
                },
            );
        }
    }
}

impl WorldAccess<'_, '_> {
    pub(super) fn call_out(&mut self, sender: i64, by: i64, lines: &[String]) -> bool {
        let Some(player) = self
            .world
            .players
            .iter()
            .find(|player| player.observer_id == by && player.connected && player.in_sector)
        else {
            return false;
        };
        let name = player.display_name.clone();
        self.say(sender, "friendly", lines, &[("{player}", &name)]);
        true
    }

    pub(super) fn queue_cargo_demand(&mut self, id: i64, victim: &PilotId, active: bool) {
        let victim = match victim {
            PilotId::Miner(ship) => {
                let now = self.tick() as f64 * self.live().catalog.simulation.simulation_step;
                if active && let Some(miner) = self.miner_mut(*ship) {
                    miner.receive_cargo_demand(id, now);
                }
                return;
            }
            PilotId::Account(account) => account,
        };
        if let Some(sender) = self.speaker_name(id).map(str::to_owned)
            && self
                .world
                .players
                .iter()
                .any(|player| &player.account == victim && player.connected)
        {
            self.state.messages.push(NpcMessage {
                recipient: Some(victim.to_owned()),
                sender,
                role: "hostile",
                text: String::new(),
                cargo_demand: Some(if active { id } else { 0 }),
            });
        }
    }
}
