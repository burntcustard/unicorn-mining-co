use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionSpec {
    pub title: String,
    pub short_description: String,
    pub long_description: Vec<String>,
    pub faction: String,
    pub difficulties: Vec<Difficulty>,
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

impl Difficulty {
    pub fn jumps(self) -> usize {
        match self {
            Self::Easy => 0,
            Self::Medium => 1,
            Self::Hard => 2,
        }
    }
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
    Fetch {
        minerals: Vec<Mineral>,
    },
    Bounty {
        pirates: Vec<String>,
        ships: ByDifficulty<String>,
        patrol_distance: ByDifficulty<PatrolDistance>,
    },
    Delivery {
        shipments: Vec<Shipment<CountRange>>,
    },
    Survey {
        range: u32,
        asteroid_count: CountRange,
    },
    Clear {
        asteroid_count: usize,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CountRange {
    pub min: usize,
    pub max: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ByDifficulty<T> {
    pub easy: T,
    pub medium: T,
    pub hard: T,
}

impl<T> ByDifficulty<T> {
    pub fn get(&self, difficulty: Difficulty) -> &T {
        match difficulty {
            Difficulty::Easy => &self.easy,
            Difficulty::Medium => &self.medium,
            Difficulty::Hard => &self.hard,
        }
    }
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
    #[serde(default)]
    pub adjacent: bool,
    pub item_count: ByDifficulty<CountRange>,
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
    pub bonus: u32,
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
            item: message(),
            title: "Sealed dispatch".into(),
            purpose: "Carry the station’s sealed message.".into(),
            slots: 1,
            bonus: 0,
            risk_premium: 0,
        }
    }
}
