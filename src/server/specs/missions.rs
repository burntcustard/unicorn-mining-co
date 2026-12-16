use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionSpec {
    pub title: String,
    pub short_description: String,
    pub long_description: Vec<String>,
    pub faction: String,
    pub difficulty: Difficulty,
    pub jumps: CountRange,
    pub time_limit_minutes: u32,
    pub reward: Reward,
    #[serde(flatten)]
    pub task: Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Reward {
    Unicredits { amount: u32, per_jump: u32 },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Task {
    Escort {
        pilots: Vec<String>,
        destination: Destination,
        ship: String,
        gold: usize,
        radius: f64,
        raids: CountRange,
        raiders: CountRange,
    },
    Ambush {
        pilots: Vec<String>,
        ship: String,
        gold: usize,
        jump_weights: Vec<u32>,
        stations: CountRange,
        guards: CountRange,
        turrets: CountRange,
    },
    Fetch {
        minerals: Vec<Mineral>,
        prospect_distance: f64,
    },
    Bounty {
        pirates: Vec<String>,
        ship: String,
        patrol_distance: PatrolDistance,
    },
    Delivery {
        shipments: Vec<Shipment<CountRange>>,
        destination: Destination,
        pirate_chance: f64,
    },
    Survey {
        range: u32,
        distance: CountRange,
        asteroid_count: CountRange,
        pirate_chance: f64,
        rates: SurveyRates,
    },
    Clear {
        max_asteroids: usize,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyRates {
    pub per_km: u32,
    pub per_asteroid: u32,
    pub per_side: u32,
    pub risk_premium: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct CountRange {
    pub min: usize,
    pub max: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Destination {
    Nearest,
    Any,
    Farthest,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatrolDistance {
    pub min: f64,
    pub max: f64,
    pub fallback_min: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mineral {
    pub item: String,
    pub item_count: CountRange,
    pub jumps: Option<CountRange>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shipment<Slots = usize> {
    #[serde(default = "message")]
    pub item: String,
    pub title: String,
    pub purpose: String,
    pub slots: Slots,
    #[serde(default)]
    pub bonus_percent: u32,
    #[serde(default)]
    pub risk_premium: u32,
}

// Saved dispatches issued before physical cargo always contain messages.
fn message() -> String {
    "message".into()
}

impl Default for Shipment {
    fn default() -> Self {
        Self {
            item: "dispatch".into(),
            title: "Sealed dispatch".into(),
            purpose: "Carry the station’s sealed message.".into(),
            slots: 1,
            bonus_percent: 0,
            risk_premium: 0,
        }
    }
}
