//! Only copy existing mission state on the game thread. The development tool
//! builds unopened station boards in its own process, including distant sectors.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;

#[cfg(any(test, feature = "mission-viewer"))]
mod export;

// Match loaded accounts to offline assignments even after a rename. Keep the
// actual login credentials inside the server and the local database.
fn pilot_key(id: &str) -> String {
    format!("{:x}", Sha256::digest(id))
}

impl AuthoritativeSession {
    pub(in crate::game_session::authoritative) fn mission_view(&self) -> Value {
        let mut players = vec![0; self.sectors.runtimes.len()];
        let mut pilots = serde_json::Map::new();
        for account in self.accounts.values() {
            if account.playing {
                players[account.sector] += 1;
            }
            pilots.insert(
                pilot_key(&account.player_id),
                json!({
                    "name": account.name,
                    "active": account.missions.log.active,
                }),
            );
        }
        let mut sectors = serde_json::Map::new();
        for index in self.sectors.indices() {
            let sector = &self.sectors[index];
            sectors.insert(
                sector.sector.id.clone(),
                json!({
                    "round": sector.offer_round,
                    "claimed": sector.claimed_missions,
                    "offers": sector.station_offers,
                    "removed": sector.regions.procedural.removed_ids().collect::<Vec<_>>(),
                    "players": players[index],
                }),
            );
        }
        json!({
            "seed": self.world_seed,
            "tick": self.sectors.tick,
            "sectors": sectors,
            "pilots": pilots,
        })
    }
}
