//! Save and restore the NPC controllers and their ships.

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde::Serialize;

use crate::npc::roles::collector::StationDispatch;
use crate::npc::roles::collector::{CollectorEnvironment, Controller};
use crate::npc::roles::marauder::{self};
use crate::npc::roles::pirate::{self};
use crate::npc::roles::{collector as collector_control, miner};
use crate::npc::sector::convoy::Convoy;
use crate::npc::sector::world_access::{WorldAccess, remove_mining_equipment};
use crate::npc::sector::{NpcWorld, SectorNpcs};
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::persistence::{SavedNpc, SectorState};
use crate::simulation::saved_entity::SavedModel;
use crate::simulation::world::{EntityKind, Player, World};

impl SectorNpcs {
    pub fn capture(&mut self, world: NpcWorld<'_>, saved: &mut SectorState) -> Result<(), String> {
        let access = WorldAccess::new(world, &mut self.access);
        let world = access.live();
        let mut npcs = Vec::new();
        for pirate in self.pirates.capture(&access) {
            capture_npc(world, "pirate", pirate.ship_id, &pirate, &mut npcs)?;
        }
        for collector in &self.collectors {
            capture_npc(
                world,
                "collector",
                collector.ship_id,
                &collector.state,
                &mut npcs,
            )?;
        }
        for (id, marauder) in self.marauders.states(&access) {
            capture_npc(world, "marauder", id, marauder, &mut npcs)?;
        }
        for miner in &self.miners {
            capture_npc(world, "miner", miner.ship_id, &miner.state, &mut npcs)?;
        }
        for group in self.convoys.iter().filter(|group| !group.destroyed) {
            capture_npc(world, "convoy", group.ship_id, group, &mut npcs)?;
            for id in group.wing_ids() {
                capture_npc(world, "convoyWing", id, &(), &mut npcs)?;
            }
        }
        saved.miner_dispatch_at = self.miner_dispatch_at;
        saved.miner_launches.clone_from(&self.miner_launches);
        // A restart disconnects human pilots. Only NPCs keep their place,
        // but even an empty queue still enforces the last departure's delay.
        saved.launches.clone_from(&world.launches);
        for queue in saved.launches.values_mut() {
            queue
                .waiting
                .retain(|&id| npcs.iter().any(|npc| npc.id == id));
        }
        saved.pirate_dispatch_at = self.pirates.dispatch_at;
        saved.npc_dispatch = serde_json::to_value(self.collector_dispatch.stations())
            .map_err(|error| error.to_string())?;
        saved.marauder_dispatch =
            serde_json::to_value(&self.marauders.dispatch).map_err(|error| error.to_string())?;
        saved.npcs = npcs;
        Ok(())
    }

    pub fn restore(&mut self, world: NpcWorld<'_>, saved: &SectorState) -> Result<(), String> {
        let mut access = WorldAccess::new(world, &mut self.access);
        self.pirates.dispatch_at = saved.pirate_dispatch_at;
        self.miner_dispatch_at = saved.miner_dispatch_at;
        self.miner_launches.clone_from(&saved.miner_launches);
        access
            .world
            .running
            .world
            .launches
            .clone_from(&saved.launches);
        if !saved.npc_dispatch.is_null() {
            let stations: Vec<StationDispatch> = serde_json::from_value(saved.npc_dispatch.clone())
                .map_err(|error| format!("collector dispatch: {error}"))?;
            self.collector_dispatch.restore(stations);
        }
        self.marauders = marauder::Manager::new(access.tick(), &access.live().catalog);
        if !saved.marauder_dispatch.is_null() {
            self.marauders.dispatch = serde_json::from_value(saved.marauder_dispatch.clone())
                .map_err(|error| format!("marauder dispatch: {error}"))?;
        }
        let world = &mut access.world.running.world;
        let mut controllers = Vec::with_capacity(saved.npcs.len());
        for entry in &saved.npcs {
            let controller = SavedController::decode(entry)?;
            let bytes = STANDARD_NO_PAD
                .decode(&entry.model)
                .map_err(|error| error.to_string())?;
            let snapshot: SavedModel =
                ciborium::from_reader(bytes.as_slice()).map_err(|error| error.to_string())?;
            let mut model = snapshot.restore(&world.catalog, &mut world.outlines)?;
            let EntityKind::Ship(ship) = &mut model else {
                return Err(format!("NPC {} must restore to a ship", entry.id));
            };
            if ship.craft.object.id != entry.id || world.entity(entry.id).is_some() {
                return Err(format!("invalid NPC ship ID {}", entry.id));
            }
            if let SavedController::Pirate(pirate) = &controller
                && pirate.state.bounty
            {
                remove_mining_equipment(ship);
            }
            let observer = *access.world.next_observer_id;
            *access.world.next_observer_id = observer.wrapping_add(1);
            ship.craft.object.player_number = Some(observer);
            ship.craft.object.hostile = matches!(
                controller,
                SavedController::Pirate(_) | SavedController::Marauder(_)
            );
            world.ids.record_entity(entry.id);
            world.add_entity(model, false);
            world.set_player(Player {
                player_number: observer,
                ship_id: entry.id,
                observer_range: SIGHT_RANGE,
            });
            controllers.push((entry.id, observer, controller));
        }

        // All restored observers are present before restoring cross-NPC aggressors.
        let mut pirates = Vec::new();
        for (id, observer, controller) in controllers {
            match controller {
                SavedController::Pirate(state) => pirates.push((id, observer, state)),
                SavedController::Collector(state) => {
                    CollectorEnvironment::set_state(&mut access, id, state.activity);
                    self.collectors
                        .push(Controller::restore(id, observer, state));
                }
                SavedController::Marauder(state) => {
                    self.marauders.restore(&mut access, id, observer, state)
                }
                SavedController::Miner(state) => {
                    access.set_state(id, state.activity.label());
                    self.miners
                        .push(miner::Controller::restore(id, observer, state));
                }
                SavedController::Convoy(mut group) => {
                    group.restore(observer, &mut access);
                    self.convoys.push(*group);
                }
                SavedController::ConvoyWing => {}
            }
        }
        access.miners = (!self.miners.is_empty()).then_some(&mut self.miners);
        for (id, observer, state) in pirates {
            if !self.pirates.restore(observer, state, &mut access) {
                access.remove(id, observer);
            }
        }
        Ok(())
    }
}
fn capture_npc(
    world: &World,
    kind: &str,
    id: i64,
    state: &impl Serialize,
    result: &mut Vec<SavedNpc>,
) -> Result<(), String> {
    let Some(entity) = world
        .entity(id)
        .filter(|entity| !entity.model.object().dead)
    else {
        return Ok(());
    };
    let mut bytes = Vec::new();
    let model = SavedModel::capture(&entity.model, &world.catalog);
    ciborium::into_writer(&model, &mut bytes).map_err(|error| error.to_string())?;
    result.push(SavedNpc {
        kind: kind.to_owned(),
        id,
        state: serde_json::to_value(state).map_err(|error| error.to_string())?,
        model: STANDARD_NO_PAD.encode(bytes),
    });
    Ok(())
}

enum SavedController {
    Convoy(Box<Convoy>),
    ConvoyWing,
    Pirate(pirate::SavedPirate),
    Collector(collector_control::State),
    Marauder(marauder::State),
    Miner(miner::State),
}

impl SavedController {
    fn decode(entry: &SavedNpc) -> Result<Self, String> {
        let state = entry.state.clone();
        let controller = match entry.kind.as_str() {
            "convoy" => serde_json::from_value(state).map(Self::Convoy),
            "convoyWing" => Ok(Self::ConvoyWing),
            "pirate" => serde_json::from_value(state).map(Self::Pirate),
            "collector" => serde_json::from_value(state).map(Self::Collector),
            "marauder" => serde_json::from_value(state).map(Self::Marauder),
            "miner" => serde_json::from_value(state).map(Self::Miner),
            kind => return Err(format!("unknown NPC role {kind:?}")),
        }
        .map_err(|error| format!("NPC {}: {error}", entry.id))?;
        if matches!(&controller, Self::Pirate(pirate) if pirate.ship_id != entry.id)
            || matches!(&controller, Self::Convoy(group) if group.ship_id != entry.id)
        {
            return Err(format!(
                "NPC controller ID does not match ship {}",
                entry.id
            ));
        }
        Ok(controller)
    }
}
