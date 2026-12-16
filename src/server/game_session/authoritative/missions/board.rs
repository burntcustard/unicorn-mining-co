//! Plan trips from the generated map without starting distant sector simulations.

use std::collections::VecDeque;

use crate::simulation::sector_generation::SectorMap;
use crate::specs::missions::{MissionSpec, Reward, Task};

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Route {
    pub(super) jumps: usize,
    // Source sector and departure gate of the last jump. Follow these
    // backwards to recover the exact route used to price a trip with multiple stops.
    pub(super) via: Option<(usize, Vector)>,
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
        via: None,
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
                via: Some((index, gate)),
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

fn bonus_time_left(minutes: u32) -> String {
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!("{minutes} {unit} left")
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
            Self::Convoy(c) if c.ambush => "ambush",
            Self::Convoy(_) => "escort",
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
                    && match &spec.task {
                        Task::Escort { .. } => {
                            matches!(&self.objective, Objective::Convoy(c) if !c.ambush)
                        }
                        Task::Ambush { .. } => {
                            matches!(&self.objective, Objective::Convoy(c) if c.ambush)
                        }
                        Task::Fetch { .. } => matches!(self.objective, Objective::Fetch { .. }),
                        Task::Bounty { .. } => matches!(self.objective, Objective::Bounty { .. }),
                        Task::Delivery { .. } => {
                            matches!(self.objective, Objective::Deliver { .. })
                        }
                        Task::Survey { .. } => matches!(
                            self.objective,
                            Objective::Survey { .. } | Objective::LegacySurvey
                        ),
                        Task::Clear { .. } => matches!(self.objective, Objective::Clear { .. }),
                    }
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

    pub(super) fn total_reward(&self, catalog: &Catalog, bonus_percent: u32) -> u32 {
        let reward = self.reward(catalog);
        reward + ((u64::from(reward) * u64::from(bonus_percent) + 50) / 100) as u32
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
            bonus_minutes_left,
            bonus_percent,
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
        let reward = self.total_reward(catalog, bonus_percent);
        let mut targets = Vec::new();
        let mut route = Vec::new();
        let mut escort_radius = 0.0;
        let mut escort_pilot = String::new();
        let mut progress = match &self.objective {
            Objective::Convoy(convoy) => {
                item.clone_from(&convoy.ship);
                let ship = &catalog.ship_specs[&item].name;
                let pilot = &convoy.pilot;
                let local = |id: &str| {
                    active
                        && map
                            .sector_index(id)
                            .and_then(|index| routes.get(index).copied().flatten())
                            .is_some_and(|trip| trip.jumps == 0)
                };
                values.extend([("{pilot}", pilot.clone()), ("{ship}", ship.clone())]);
                if convoy.ambush {
                    let guards = if convoy.guards == 1 {
                        "one guard".to_owned()
                    } else {
                        format!("{} guards", convoy.guards)
                    };
                    let defenses = match convoy.turrets {
                        0 => "",
                        1 => " and a turret on the transport",
                        _ => ", two turrets on the transport and shields on every ship",
                    };
                    values.extend([
                        ("{stationCount}", convoy.route.len().to_string()),
                        ("{guards}", guards),
                        ("{defenses}", defenses.to_owned()),
                    ]);
                    if local(target) {
                        targets.extend(convoy.state.transport);
                        route.extend(convoy.route.iter().map(|stop| stop.position));
                    }
                    format!("Destroy {pilot}’s {ship} in {sector}")
                } else {
                    let station = &convoy.route.last().unwrap().name;
                    let (risk, warning) = match convoy.raids {
                        0 => ("", ""),
                        1 => (" High risk.", " Expect a pirate interception."),
                        _ => (
                            " High risk.",
                            " Expect several groups of pirates along the route.",
                        ),
                    };
                    values.extend([
                        ("{station}", station.clone()),
                        ("{radius}", convoy.radius.to_string()),
                        ("{risk}", risk.into()),
                        ("{warning}", warning.into()),
                    ]);
                    let stop_index = convoy.state.next;
                    let stop = &convoy.route[stop_index];
                    let next = convoy.route.get(stop_index + 1);
                    if !active {
                        String::new()
                    } else if local(&stop.sector) {
                        targets.extend(convoy.state.transport);
                        escort_radius = convoy.radius;
                        escort_pilot.clone_from(pilot);
                        waypoint = Some(stop.position);
                        if let Some(next) = next {
                            target = &next.sector;
                            format!("Escort {pilot} through the Jump Gate to {}", stop.name)
                        } else {
                            format!("Escort {pilot} to {station} in {sector}")
                        }
                    } else {
                        // If the pilot went first, the transport may already be
                        // following. Don't send the pilot back through the exit.
                        let rendezvous =
                            next.filter(|_| convoy.state.following_gate).unwrap_or(stop);
                        target = &rendezvous.sector;
                        waypoint = None;
                        if local(target) {
                            format!("Wait for {pilot} just outside the Jump Gate")
                        } else {
                            format!("Rejoin {pilot} in {}", map.sector(target).unwrap().name)
                        }
                    }
                }
            }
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
                let percent = shipment.bonus_percent;
                if percent > 0 {
                    let limit = bonus_minutes(*bonus_seconds);
                    terms.push_str(&format!(
                        " {percent}% bonus reward if delivered within {limit} minutes of mission start."
                    ));
                    if bonus_minutes_left == 0 {
                        progress.push_str(" (speed bonus expired)");
                    } else {
                        progress.push_str(&format!(
                            " ({percent}% bonus, {})",
                            bonus_time_left(bonus_minutes_left)
                        ));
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
                    // Older accepted surveys did not record their outbound route.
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
            if jumps > 0 && escort_radius == 0.0 {
                waypoint = Some(route.first_gate);
                let unit = if jumps == 1 { "jump" } else { "jumps" };
                progress.push_str(&format!(" - {jumps} {unit}"));
            }
        } else {
            waypoint = None;
        }
        if can_complete {
            progress = if bonus_percent > 0 {
                format!(
                    "Complete mission for a {bonus_percent}% bonus ({})",
                    bonus_time_left(bonus_minutes_left)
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
            route,
            escort_radius,
            escort_pilot,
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
