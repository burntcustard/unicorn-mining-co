//! The first assignment in a pilot's saved list is tracked on the HUD.

use serde::{Deserialize, Deserializer, Serialize};

use super::modules::search_light::coverage::SurveyCoverage;
use crate::specs::missions::{Difficulty, Shipment};
use crate::utilities::vector::Vector;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MissionLog {
    #[serde(default, deserialize_with = "assignments")]
    pub active: Vec<Mission>,
    pub completed: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notice: String,
}

// Earlier accounts stored one assignment or null in the same field.
fn assignments<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<Mission>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Assignments {
        List(Vec<Mission>),
        Single(Option<Box<Mission>>),
    }
    Ok(match Assignments::deserialize(reader)? {
        Assignments::List(list) => list,
        Assignments::Single(old) => old.into_iter().map(|entry| *entry).collect(),
    })
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Mission {
    pub id: String,
    #[serde(default)]
    pub terms: MissionTerms,
    pub brief: Option<String>,
    // Absolute simulation tick. Zero until accepted, or for an older save.
    #[serde(default)]
    pub expires_at: u64,
    pub origin: i64,
    #[serde(default)]
    pub origin_name: String,
    pub origin_sector: String,
    pub origin_position: Vector,
    pub destination: String,
    pub waypoint: Option<Vector>,
    pub jumps: usize,
    #[serde(default)]
    pub difficulty: Option<Difficulty>,
    pub objective: Objective,
    #[serde(default)]
    pub reward: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MissionTerms {
    pub title: String,
    pub short_description: String,
    pub faction: String,
    pub time_limit_minutes: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ConvoyStop {
    pub sector: String,
    // Global station ID, or None for a Jump Gate on the way to the next stop.
    pub station: Option<i64>,
    pub name: String,
    pub position: Vector,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ConvoyProgress {
    pub transport: Option<i64>,
    pub next: usize,
    #[serde(default)]
    pub following_gate: bool,
    pub intercepted: usize,
    pub triggers: Vec<f64>,
    pub traveled: f64,
    pub total: f64,
    pub section_start: Vector,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Convoy {
    pub ambush: bool,
    pub pilot: String,
    pub ship: String,
    pub route: Vec<ConvoyStop>,
    pub guards: usize,
    pub turrets: usize,
    pub gold: usize,
    pub radius: f64,
    pub raids: usize,
    pub raiders: Vec<usize>,
    #[serde(default)]
    pub state: ConvoyProgress,
}

// Keep the contracted quantities even after a spec edit or a restart.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Objective {
    Convoy(Box<Convoy>),
    Fetch {
        resource: i32,
        mined: Vec<i64>,
        #[serde(default = "legacy_quantity")]
        required: usize,
        #[serde(default)]
        sold: usize,
    },
    Bounty {
        pirate: String,
        #[serde(default)]
        ship: String,
        #[serde(default)]
        loadout: usize,
    },
    Deliver {
        station: i64,
        name: String,
        #[serde(alias = "item", deserialize_with = "consignment")]
        items: Vec<i64>,
        #[serde(default, deserialize_with = "saved_shipment")]
        shipment: Shipment,
        #[serde(default)]
        raid: bool,
        #[serde(default)]
        bonus_seconds: u64,
        // Optional speed bonus cutoff, independent of mission expiry.
        #[serde(default)]
        deadline: u64,
    },
    #[serde(rename = "Survey")]
    LegacySurvey,
    #[serde(rename = "FieldSurvey")]
    Survey {
        required: usize,
        #[serde(default)]
        range: u32,
        scanned: usize,
        arrived: bool,
        targets: Vec<i64>,
        // Completed scans and rocks that drifted out of this field cannot be
        // chosen again when a marked rock needs replacing.
        #[serde(default)]
        excluded: Vec<i64>,
        #[serde(default)]
        positions: Vec<Vector>,
        #[serde(default)]
        ore_targets: Vec<i64>,
        #[serde(default)]
        found_ore: bool,
        #[serde(default)]
        distance: u32,
        #[serde(default)]
        arrival: Vector,
        #[serde(default)]
        risk: bool,
        #[serde(default)]
        raid: bool,
        #[serde(default)]
        coverage: SurveyCoverage,
    },
    Clear {
        destroyed: usize,
        #[serde(default)]
        lane: String,
        #[serde(default)]
        endpoints: [Vector; 2],
        // Replacement obstructions can be farther along the original lane.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spares: Vec<(i64, Vector)>,
        #[serde(default)]
        targets: Vec<i64>,
        #[serde(default)]
        required: usize,
    },
}

fn legacy_quantity() -> usize {
    4
}

// Old boards and assignments used message placeholders for physical freight.
fn saved_shipment<'de, D: Deserializer<'de>>(reader: D) -> Result<Shipment, D::Error> {
    #[derive(Deserialize)]
    struct SavedShipment {
        #[serde(flatten)]
        shipment: Shipment,
        #[serde(default)]
        bonus: u32,
    }
    let SavedShipment {
        mut shipment,
        bonus,
    } = SavedShipment::deserialize(reader)?;
    // Only priority dispatches used to offer a flat speed bonus.
    if bonus > 0 {
        shipment.bonus_percent = 10;
    }
    if shipment.item == "message" {
        shipment.item = match shipment.title.as_str() {
            "Courier diamond" => "diamond",
            "Replacement parts" => "parts",
            "Mining supplies" => "supplies",
            "Void opals" => "opal",
            _ => "dispatch",
        }
        .into();
    }
    Ok(shipment)
}

// Older dispatches held a single sealed message.
fn consignment<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<i64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Cargo {
        One(i64),
        Many(Vec<i64>),
    }
    Ok(match Cargo::deserialize(reader)? {
        Cargo::One(id) => vec![id],
        Cargo::Many(items) => items,
    })
}
