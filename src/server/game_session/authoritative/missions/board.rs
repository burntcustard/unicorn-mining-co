//! Plan trips from the generated map without starting distant sector simulations.

use std::collections::VecDeque;

use crate::simulation::sector_generation::SectorMap;
use crate::specs::missions::{MissionSpec, Reward, Task};

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Route {
    pub(super) jumps: usize,
    pub(super) first_gate: Vector,
    pub(super) arrival: Vector,
    pub(super) distance: f64,
}

// Only enabled Jump Gates are public routes. A pilot can still take a shortcut
// through a wormhole and get fresh directions on arrival.
pub(super) fn routes(map: &SectorMap, start: usize, position: Vector) -> Vec<Option<Route>> {
    let mut routes = vec![None; map.sectors.len()];
    routes[start] = Some(Route {
        jumps: 0,
        distance: 0.0,
        first_gate: position,
        arrival: position,
    });
    let mut queue = VecDeque::from([start]);
    while let Some(index) = queue.pop_front() {
        let route = routes[index].unwrap();
        let sector = &map.sectors[index];
        for link in &map.links {
            let Some(end) = link.sectors.iter().position(|id| id == &sector.id) else {
                continue;
            };
            let id = &link.sectors[1 - end];
            let Some(next) = map.sector_index(id) else {
                continue;
            };
            if routes[next].is_some() || !map.enabled.contains(id) {
                continue;
            }
            let gate = sector.gate_sites[link.sites[end]].position;
            routes[next] = Some(Route {
                jumps: route.jumps + 1,
                distance: route.distance + route.arrival.distance(gate),
                first_gate: if index == start {
                    gate
                } else {
                    route.first_gate
                },
                arrival: map.sectors[next].gate_sites[link.sites[1 - end]].arrival,
            });
            queue.push_back(next);
        }
    }
    routes
}

fn duration(seconds: u64) -> String {
    format!("{}min {}s", seconds / 60, seconds % 60)
}

impl MissionSpec {
    pub(super) fn bounty_ship(&self) -> &str {
        let Task::Bounty { ship, .. } = &self.task else {
            unreachable!()
        };
        ship
    }

    pub(super) fn payout(&self, jumps: usize) -> u32 {
        match self.reward {
            Reward::Unicredits { amount, per_jump } => amount + per_jump * jumps as u32,
        }
    }
}

impl Objective {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Fetch { .. } => "fetch",
            Self::Bounty { .. } => "bounty",
            Self::Deliver { .. } => "delivery",
            Self::Survey { .. } | Self::LegacySurvey => "survey",
            Self::Clear { .. } => "clear",
        }
    }
}

impl Mission {
    pub(super) fn spec<'a>(&self, catalog: &'a Catalog) -> &'a MissionSpec {
        let difficulty = self.difficulty();
        catalog
            .mission_specs
            .iter()
            .find(|spec| {
                spec.difficulty == difficulty
                    && matches!(
                        (&self.objective, &spec.task),
                        (Objective::Fetch { .. }, Task::Fetch { .. })
                            | (Objective::Bounty { .. }, Task::Bounty { .. })
                            | (Objective::Deliver { .. }, Task::Delivery { .. })
                            | (
                                Objective::Survey { .. } | Objective::LegacySurvey,
                                Task::Survey { .. }
                            )
                            | (Objective::Clear { .. }, Task::Clear { .. })
                    )
            })
            .expect("catalog includes every mission type")
    }

    pub(super) fn difficulty(&self) -> Difficulty {
        self.difficulty.unwrap_or(match self.jumps {
            0 => Difficulty::Easy,
            1 => Difficulty::Medium,
            _ => Difficulty::Hard,
        })
    }

    pub(super) fn reward(&self, catalog: &Catalog) -> u32 {
        self.reward
            .unwrap_or_else(|| self.spec(catalog).payout(self.jumps))
    }

    pub(super) fn offer(
        &self,
        map: &SectorMap,
        catalog: &Catalog,
        routes: &[Option<Route>],
        status: Option<Status>,
    ) -> MissionOffer {
        let active = status.is_some();
        let status = status.unwrap_or_default();
        let Status {
            collected,
            ready: can_complete,
            minutes_left,
            bonus_left,
            bonus,
            unload,
            ..
        } = status;
        let sector = &map.sector(&self.destination).unwrap().name;
        let home = &map.sector(&self.origin_sector).unwrap().name;
        let origin = if self.origin_name.is_empty() {
            "the issuing station"
        } else {
            &self.origin_name
        };
        let mut target = &self.destination;
        let mut waypoint = self.waypoint;
        let site = waypoint.unwrap_or_default();
        let position = format!("{:.0} / {:.0}", site.x, site.y);
        let mut values = vec![
            ("{sector}", sector.clone()),
            ("{home}", home.clone()),
            ("{origin}", origin.to_owned()),
            ("{position}", position),
        ];
        let mut item = String::new();
        let mut cargo_slots = 0;
        let reward = self.reward(catalog) + bonus;
        let mut targets = Vec::new();
        let mut progress = match &self.objective {
            Objective::Fetch {
                resource,
                required,
                sold,
                ..
            } => {
                item = catalog.item_ids[*resource as usize].clone();
                let name = &catalog.item_specs[&item].name;
                let mut ore = name.to_lowercase();
                if *required > 1 && matches!(item.as_str(), "diamond" | "opal") {
                    ore.push('s');
                }
                values.extend([
                    ("{Item}", name.clone()),
                    ("{ore}", ore.clone()),
                    ("{itemCount}", required.to_string()),
                ]);
                let count = sold + collected;
                if count >= *required || unload {
                    target = &self.origin_sector;
                    waypoint = Some(self.origin_position);
                    if collected == 1 && ore.ends_with('s') {
                        ore.pop();
                    }
                    if unload {
                        format!(
                            "Hold full. Sell {collected} {ore} at {origin} in {home} via Trade ({count}/{required})"
                        )
                    } else {
                        format!("Return {collected} {ore} to {origin} in {home}")
                    }
                } else {
                    format!("Mine and collect {ore} in {sector} ({count}/{required})")
                }
            }
            Objective::Bounty {
                pirate,
                ship,
                loadout,
            } => {
                let name = &catalog.ship_specs[ship].name;
                let article = if name.starts_with(['A', 'E', 'I', 'O', 'U']) {
                    "an"
                } else {
                    "a"
                };
                values.extend([
                    ("{pirate}", pirate.clone()),
                    ("{ship}", format!("{article} {name}")),
                    ("{armament}", bounty::armament(ship, *loadout, catalog)),
                ]);
                format!("Defeat {pirate} in {sector}")
            }
            Objective::Deliver {
                name,
                shipment,
                items,
                bonus_seconds,
                ..
            } => {
                item.clone_from(&shipment.item);
                cargo_slots = if items.is_empty() {
                    shipment.slots
                } else {
                    items.len()
                };
                targets.clone_from(items);
                let slots = if shipment.slots == 1 {
                    "1 cargo slot".into()
                } else {
                    format!("{} cargo slots", shipment.slots)
                };
                let premium = shipment.risk_premium;
                let (risk, mut terms) = if premium > 0 {
                    (
                        " High risk.",
                        format!(" Pirate interception. Includes {premium}$ hazard pay."),
                    )
                } else {
                    ("", String::new())
                };
                let mut progress = if active && collected < cargo_slots {
                    let missing = cargo_slots - collected;
                    let cargo = if shipment.item == "diamond" {
                        "the original diamond".into()
                    } else if missing == 1 {
                        "1 missing item".into()
                    } else {
                        format!("{missing} missing items")
                    };
                    format!("Recover {cargo}, then deliver to {name} in {sector}")
                } else if cargo_slots < shipment.slots {
                    format!(
                        "Deliver the remaining cargo to {name} in {sector} ({}/{})",
                        shipment.slots - cargo_slots,
                        shipment.slots
                    )
                } else {
                    format!("Deliver to {name} in {sector}")
                };
                let bonus = shipment.bonus;
                if bonus > 0 {
                    let limit = duration(*bonus_seconds);
                    terms.push_str(&format!(
                        " +{bonus}$ if delivered within {limit} of acceptance."
                    ));
                    if bonus_left == 0 {
                        progress.push_str(" (speed bonus expired)");
                    } else {
                        progress.push_str(&format!(" (+{bonus}$ within {})", duration(bonus_left)));
                    }
                }
                values.extend([
                    ("{shipment}", shipment.title.clone()),
                    ("{station}", name.clone()),
                    ("{purpose}", shipment.purpose.clone()),
                    ("{itemCount}", shipment.slots.to_string()),
                    ("{slots}", slots),
                    ("{risk}", risk.into()),
                    ("{bonus}", terms),
                ]);
                progress
            }
            Objective::LegacySurvey => unreachable!("migrated on load"),
            Objective::Survey {
                required,
                range,
                scanned,
                arrived,
                distance,
                risk,
                coverage,
                ..
            } => {
                let from = if self.jumps == 0 {
                    origin
                } else {
                    "the arrival gate"
                };
                let sample = match *required {
                    3 => "a spot check of just 3 rocks".into(),
                    18.. => format!("a full survey of {required} asteroids"),
                    _ => format!("scans of {required} asteroids"),
                };
                let scope = match *distance {
                    1..=20_000 => format!("It’s a short flight. We need {sample}."),
                    30_000.. => format!("It’s a long trip out there for {sample}."),
                    _ => format!("We need {sample}."),
                };
                let distance = if *distance == 0 {
                    // Older accepted surveys did not record their outbound leg.
                    String::new()
                } else {
                    let km = (u64::from(*distance) + 500) / 1_000;
                    format!(", {km}km from {from}")
                };
                let (risk, warning) = if *risk {
                    (
                        " Pirate risk.",
                        " Pirates may intercept you at the field. Hazard pay included.",
                    )
                } else {
                    ("", "")
                };
                values.extend([
                    ("{range}", range.to_string()),
                    ("{scope}", scope),
                    ("{distance}", distance),
                    ("{risk}", risk.into()),
                    ("{warning}", warning.into()),
                    ("{asteroidCount}", required.to_string()),
                ]);
                if scanned >= required {
                    target = &self.origin_sector;
                    waypoint = Some(self.origin_position);
                    format!("Return the survey to {origin} in {home}")
                } else if *arrived {
                    let mut progress = format!(
                        "Scan marked asteroids with your search light ({scanned}/{required})"
                    );
                    if let Some(percent) = coverage.percent() {
                        progress.push_str(&format!(" - current scan {percent}%"));
                    }
                    progress
                } else {
                    format!("Fly within {range}m of the field center in {sector}")
                }
            }
            Objective::Clear {
                destroyed,
                lane,
                required,
                ..
            } => {
                values.extend([
                    ("{lane}", lane.clone()),
                    ("{asteroidCount}", required.to_string()),
                ]);
                format!("Clear marked obstructions ({destroyed}/{required})")
            }
        };
        // The trip and waypoint follow the current objective, while difficulty
        // and reward stay fixed at the values offered when the pilot accepted.
        let target_index = map.sector_index(target).unwrap();
        let mut jumps = self.jumps;
        if !active {
            progress.clear();
            waypoint = None;
        } else if let Some(route) = routes[target_index] {
            jumps = route.jumps;
            if jumps > 0 {
                waypoint = Some(route.first_gate);
                let unit = if jumps == 1 { "jump" } else { "jumps" };
                progress.push_str(&format!(" - {jumps} {unit}"));
            }
        } else {
            waypoint = None;
        }
        if can_complete {
            progress = if bonus_left > 0 {
                format!(
                    "Complete within {} for the speed bonus",
                    duration(bonus_left)
                )
            } else {
                "Ready to complete at this station".into()
            };
        }
        let render = |template: &str| {
            values
                .iter()
                .fold(template.to_owned(), |text, (key, value)| {
                    if text.contains(key) {
                        text.replace(key, value)
                    } else {
                        text
                    }
                })
        };
        MissionOffer {
            targets,
            cargo_slots,
            id: self.id.clone(),
            kind: self.objective.kind().into(),
            title: render(&self.terms.title),
            short_description: render(&self.terms.short_description),
            description: render(
                self.brief
                    .as_deref()
                    .unwrap_or_else(|| &self.spec(catalog).long_description[0]),
            ),
            minutes_left: if active {
                minutes_left
            } else {
                self.terms.time_limit_minutes
            },
            faction: self.terms.faction.clone(),
            sector: map.sectors[target_index].name.clone(),
            jumps,
            item,
            difficulty: match self.difficulty() {
                Difficulty::Easy => "Easy",
                Difficulty::Medium => "Medium",
                Difficulty::Hard => "Hard",
            }
            .into(),
            reward,
            progress,
            waypoint,
            can_complete,
        }
    }
}
