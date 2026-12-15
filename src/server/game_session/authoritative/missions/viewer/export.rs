use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::persistence::{SectorState, generation_digest, matches_pre_freight_world};

use super::*;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Deserialize, Default)]
struct Boards {
    round: u64,
    claimed: BTreeSet<String>,
    offers: HashMap<i64, Vec<Mission>>,
    removed: Vec<u32>,
    players: usize,
}

#[derive(Deserialize)]
struct Pilot {
    name: String,
    active: Vec<Mission>,
}

#[derive(Deserialize)]
struct Snapshot {
    seed: f64,
    tick: u64,
    sectors: BTreeMap<String, Boards>,
    pilots: BTreeMap<String, Pilot>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Assignment {
    #[serde(flatten)]
    offer: MissionOffer,
    pilot: String,
    expires_at: u64,
}

#[derive(Serialize)]
struct Board {
    id: i64,
    station: String,
    position: Vector,
    sector: String,
    round: u64,
    players: usize,
    offers: Vec<MissionOffer>,
    active: Vec<Assignment>,
}

impl Snapshot {
    fn saved(db: &Connection, catalog: &Catalog) -> Result<Self> {
        let (seed, tick, digest, states): (f64, u64, String, String) = db
            .query_row(
                "SELECT seed,tick,generation_digest,sectors FROM world WHERE id=1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get::<_, i64>(1)? as u64,
                        row.get(2)?,
                        row.get(3)?,
                    ))
                },
            )
            .optional()?
            .ok_or("This world has no saved checkpoint yet.")?;
        if digest != generation_digest(catalog)? && !matches_pre_freight_world(catalog, &digest)? {
            return Err("This world uses different generation rules.".into());
        }
        let states: BTreeMap<String, SectorState> = serde_json::from_str(&states)?;
        let mut sectors = BTreeMap::new();
        for (id, state) in states {
            sectors.insert(
                id,
                Boards {
                    round: saved_offer_round(&state, catalog),
                    offers: state.station_offers,
                    claimed: state.retired_offers,
                    ..Default::default()
                },
            );
        }
        let mut removed =
            db.prepare("SELECT sector,id FROM entities WHERE generated AND state IS NULL")?;
        let mut rows = removed.query([])?;
        while let Some(row) = rows.next()? {
            // The high bits of a generated ID are its sector offset.
            sectors
                .entry(row.get(0)?)
                .or_default()
                .removed
                .push(row.get::<_, i64>(1)? as u32);
        }
        Ok(Self {
            seed,
            tick,
            sectors,
            pilots: BTreeMap::new(),
        })
    }

    fn read(path: &Path, live: Option<Value>, catalog: &Catalog) -> Result<Self> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let db = db.transaction()?;
        let mut snapshot = match live {
            Some(value) => serde_json::from_value(value)?,
            None => Self::saved(&db, catalog)?,
        };
        // The server releases offline players after saving them. Take only
        // their mission logs, in the same read transaction as the boards.
        let mut assignments = db.prepare(
            "SELECT id,display_name,json_extract(ship,'$.missions') FROM players WHERE json_extract(ship,'$.missions') IS NOT NULL"
        )?;
        let mut rows = assignments.query([])?;
        while let Some(row) = rows.next()? {
            let key = pilot_key(row.get_ref(0)?.as_str()?);
            if let std::collections::btree_map::Entry::Vacant(entry) = snapshot.pilots.entry(key) {
                let log: MissionLog = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
                entry.insert(Pilot {
                    name: row.get(1)?,
                    active: log.active,
                });
            }
        }
        Ok(snapshot)
    }

    fn boards(mut self, catalog: Arc<Catalog>) -> Result<Vec<Board>> {
        let mut sectors = Sectors::new(self.seed, Arc::clone(&catalog))?;
        let mut active = HashMap::<i64, Vec<Assignment>>::new();
        for pilot in self.pilots.into_values() {
            for mut mission in pilot.active {
                if mission.expires_at != 0 && mission.expires_at <= self.tick {
                    continue;
                }
                mission.restore_site(&sectors.map, &catalog);
                let mut offer = mission.offer(&sectors.map, &catalog, &[], None);
                if mission.expires_at != 0 {
                    let seconds = (mission.expires_at - self.tick) as f64
                        * catalog.simulation.simulation_step;
                    offer.minutes_left = (seconds / 60.0).ceil() as u32;
                }
                active.entry(mission.origin).or_default().push(Assignment {
                    offer,
                    pilot: pilot.name.clone(),
                    expires_at: mission.expires_at,
                });
            }
        }

        // Restore all removals before planning the first intersector trip.
        for (id, boards) in &self.sectors {
            let index = sectors.index_of(id).ok_or("Unknown saved sector")?;
            sectors.load(index, Instant::now(), self.tick)?;
            for &removed in &boards.removed {
                sectors[index].regions.procedural.remove(removed);
            }
        }
        let mut result = Vec::new();
        for id in sectors.map.enabled.clone() {
            let index = sectors.index_of(&id).unwrap();
            sectors.load(index, Instant::now(), self.tick)?;
            let sector = &mut sectors[index];
            let boards = self.sectors.remove(&id).unwrap_or_default();
            sector.offer_round = boards.round;
            sector.retired_offers = boards.claimed;
            sector.station_offers = boards.offers;
            let offset = sector.regions.id_offset;
            for marker in sector.regions.procedural.map_stations().to_vec() {
                let origin = marker.id + offset;
                sectors.ensure_station_offers(index, origin, &catalog);
                let sector = &sectors[index];
                result.push(Board {
                    id: origin,
                    station: catalog.station_specs[&marker.definition_id].name.clone(),
                    position: marker.position,
                    sector: sector.sector.name.clone(),
                    round: sector.offer_round,
                    players: boards.players,
                    offers: sector.station_offers[&origin]
                        .iter()
                        .map(|job| job.offer(&sectors.map, &catalog, &[], None))
                        .collect(),
                    active: active.remove(&origin).unwrap_or_default(),
                });
            }
            // Keep only modified regions needed for subsequent destinations.
            if boards.removed.is_empty() {
                sectors.runtimes[index] = None;
            }
        }
        Ok(result)
    }
}

impl AuthoritativeSession {
    pub fn export_missions(
        path: &Path,
        live: Option<Value>,
        catalog: Arc<Catalog>,
    ) -> Result<Value> {
        let snapshot = Snapshot::read(path, live, &catalog)?;
        let seed = snapshot.seed;
        let tick = snapshot.tick;
        Ok(json!({ "seed": seed, "tick": tick, "boards": snapshot.boards(catalog)? }))
    }
}
