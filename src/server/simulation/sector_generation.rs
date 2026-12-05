use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::specs::{Catalog, SectorGeneration};
use crate::utilities::round_ties_up;
use crate::utilities::seeded_random::SeededRandom;
use crate::utilities::sin_cos::sin_cos;
use crate::utilities::vector::Vector;
use crate::utilities::vector_math::RotValue;

use super::mix;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorConnectionSite {
    pub id: String,
    pub position: Vector,
    pub arrival: Vector,
    pub radius: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sector {
    pub id: String,
    pub name: String,
    pub seed: u32,
    pub radius_x: f64,
    pub radius_y: f64,
    pub rotation: f64,
    pub gate_sites: Vec<SectorConnectionSite>,
    pub wormhole_sites: Vec<SectorConnectionSite>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorLink {
    pub id: String,
    pub sectors: [String; 2],
    pub sites: [usize; 2],
    pub rotation: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorMap {
    pub sectors: Vec<Sector>,
    pub links: Vec<SectorLink>,
    pub wormhole_links: Vec<SectorLink>,
    pub enabled: Vec<String>,
    // The viewer projects cells in the order they were placed.
    pub cells: Vec<(String, [i32; 2])>,
}

impl SectorMap {
    pub(crate) fn sector_index(&self, id: &str) -> Option<usize> {
        self.sectors.iter().position(|sector| sector.id == id)
    }

    pub(crate) fn sector(&self, id: &str) -> Option<&Sector> {
        self.sector_index(id).map(|index| &self.sectors[index])
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LinkKind {
    Gate,
    Wormhole,
}

impl LinkKind {
    fn sites_mut(self, sector: &mut Sector) -> &mut Vec<SectorConnectionSite> {
        match self {
            Self::Gate => &mut sector.gate_sites,
            Self::Wormhole => &mut sector.wormhole_sites,
        }
    }
}

pub(super) fn named_seed(seed: u32, name: &str) -> u32 {
    let mut hash = 0x811c9dc5_u32;
    for character in name.chars() {
        hash = (hash ^ u32::from(character)).wrapping_mul(0x01000193);
    }
    mix(seed ^ hash)
}

fn named_sample(seed: u32, name: &str) -> f64 {
    SeededRandom::new(f64::from(named_seed(seed, name))).next_float()
}

fn connection_site(
    sector: &Sector,
    index: usize,
    kind: LinkKind,
    spec: &SectorGeneration,
) -> SectorConnectionSite {
    let (name, direction, radius, minimum, spread) = match kind {
        LinkKind::Gate => (
            "gate",
            [0, 4, 2, 6, 3, 7][index],
            spec.gate_radius,
            spec.gate_distance,
            spec.gate_distance_range,
        ),
        LinkKind::Wormhole => (
            "wormhole",
            [1, 5, 3, 7, 2, 6][index],
            spec.wormhole_radius,
            spec.wormhole_distance,
            spec.wormhole_distance_range,
        ),
    };
    let rotation = named_sample(sector.seed, "connections") * PI * 2.0;
    let (axis_sin, axis_cos) = sin_cos(rotation + f64::from(direction) * PI / 4.0);
    let ray = Vector::new(axis_cos * sector.radius_x, axis_sin * sector.radius_y);
    let maximum = (minimum + spread).min(spec.max_connection_distance / ray.length());
    let inner = minimum.min(maximum);
    let sample = named_sample(sector.seed, &format!("{name}:{index}"));
    let distance = match kind {
        LinkKind::Gate => inner + sample * (maximum - inner),
        LinkKind::Wormhole => (inner * inner + sample * (maximum * maximum - inner * inner)).sqrt(),
    };
    let projected = RotValue::new(sector.rotation).rotate(ray) * distance;
    let position = Vector::new(round_ties_up(projected.x), round_ties_up(projected.y));
    let arrival_scale = 1.0 - spec.gate_arrival_distance / position.length();
    let arrival = Vector::new(
        round_ties_up(position.x * arrival_scale),
        round_ties_up(position.y * arrival_scale),
    );
    SectorConnectionSite {
        id: format!("{}:{name}:{index}", sector.id),
        position,
        arrival,
        radius,
    }
}

fn sector_geometry(world_seed: u32, id: String, name: &str, spec: &SectorGeneration) -> Sector {
    let seed = named_seed(world_seed, &id);
    let mut random = SeededRandom::new(f64::from(seed));
    let size = random.next_float();
    let radius_x = round_ties_up(
        spec.cruise_speed * 60.0 * (spec.crossing_minutes + size * spec.crossing_minutes_range)
            / 2.0,
    );
    let radius_y = round_ties_up(
        radius_x * (spec.aspect_ratio + random.next_float() * spec.aspect_ratio_range),
    );
    let rotation = round_ties_up(random.next_float() * 360.0) * PI / 180.0;
    Sector {
        id,
        name: name.to_owned(),
        seed,
        radius_x,
        radius_y,
        rotation,
        gate_sites: Vec::new(),
        wormhole_sites: Vec::new(),
    }
}

#[derive(Debug)]
pub enum SectorMapError {
    DuplicateSector(String),
    MissingGraphAnchor,
}

impl std::fmt::Display for SectorMapError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateSector(id) => write!(formatter, "duplicate sector ID {id}"),
            Self::MissingGraphAnchor => formatter.write_str("missing graph anchor"),
        }
    }
}

impl std::error::Error for SectorMapError {}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Cell(i32, i32);

const DIRECTIONS: [Cell; 6] = [
    Cell(1, 0),
    Cell(0, 1),
    Cell(-1, 1),
    Cell(-1, 0),
    Cell(0, -1),
    Cell(1, -1),
];

impl Cell {
    fn key(self) -> String {
        format!("{},{}", self.0, self.1)
    }

    fn neighbors(self) -> impl Iterator<Item = Self> {
        DIRECTIONS
            .into_iter()
            .map(move |direction| Self(self.0 + direction.0, self.1 + direction.1))
    }

    fn distance(self) -> i32 {
        self.0.abs().max(self.1.abs()).max((self.0 + self.1).abs())
    }

    fn parent(self, seed: u32) -> Option<Self> {
        let closer: Vec<_> = self
            .neighbors()
            .filter(|candidate| candidate.distance() < self.distance())
            .collect();
        if closer.is_empty() {
            return None;
        }
        Some(closer[named_seed(seed, &self.key()) as usize % closer.len()])
    }

    fn linked_neighbors(self, seed: u32, chance: f64) -> impl Iterator<Item = (usize, Self)> {
        let parent = self.parent(seed);
        self.neighbors()
            .enumerate()
            .filter_map(move |(index, next)| {
                if parent != Some(next)
                    && next.parent(seed) != Some(self)
                    && f64::from(named_seed(seed, &link_id(&self.key(), &next.key())))
                        / 4_294_967_296.0
                        >= chance
                {
                    return None;
                }
                Some((index, next))
            })
    }

    fn priority(self, seed: u32) -> f64 {
        let x = f64::from(self.0) + f64::from(self.1) / 2.0;
        let y = f64::from(self.1) * 0.87 * (1.0 + 0.7 * (1.0 - x.abs() / 4.0).max(0.0));
        x * x / 4.0
            + y * y
            + 2.0 * f64::from(named_seed(seed, &format!("position:{}", self.key())))
                / 4_294_967_296.0
    }
}

fn link_id(a: &str, b: &str) -> String {
    format!("{}/{}", a.min(b), a.max(b))
}

fn reserve_site(sector: &mut Sector, kind: LinkKind, spec: &SectorGeneration) -> usize {
    let index = kind.sites_mut(sector).len();
    let site = connection_site(sector, index, kind, spec);
    kind.sites_mut(sector).push(site);
    index
}

fn sector_link(world_seed: u32, from: (&Sector, usize), to: (&Sector, usize)) -> SectorLink {
    let (a, b) = (&from.0.id, &to.0.id);
    let id = link_id(a, b);
    let rotation = named_sample(world_seed, &id) * PI * 2.0;
    SectorLink {
        id,
        sectors: [a.clone(), b.clone()],
        sites: [from.1, to.1],
        rotation,
    }
}

fn has_short_gate_route(parents: &[Option<usize>], from: usize, to: usize, minimum: usize) -> bool {
    let ancestors = |sector| std::iter::successors(Some(sector), |&sector| parents[sector]);
    ancestors(from)
        .take(minimum)
        .enumerate()
        .any(|(steps, sector)| {
            ancestors(to)
                .take(minimum - steps)
                .any(|other| other == sector)
        })
}

pub fn generate_sector_map(
    world_seed: u32,
    catalog: &Catalog,
) -> Result<SectorMap, SectorMapError> {
    let spec = &catalog.sector_generation;
    let mut display_names: Vec<_> = catalog.sector_names.iter().collect();
    let name_count = catalog.sector_name_shuffle_count.min(display_names.len());
    let mut random = SeededRandom::new(f64::from(named_seed(world_seed, "galactic-sector-label")));
    // Sattolo's shuffle moves every name, including the starting sector's.
    for index in (1..name_count).rev() {
        let swap = (random.next_float() * index as f64) as usize;
        display_names.swap(index, swap);
    }
    let sectors: Vec<_> = catalog
        .sector_names
        .iter()
        .zip(display_names)
        .map(|(name, display_name)| {
            sector_geometry(world_seed, name.to_lowercase(), display_name, spec)
        })
        .collect();
    let mut ids = HashSet::with_capacity(sectors.len());
    for sector in &sectors {
        if !ids.insert(sector.id.as_str()) {
            return Err(SectorMapError::DuplicateSector(sector.id.clone()));
        }
    }
    let mut map = SectorMap {
        cells: Vec::with_capacity(sectors.len()),
        sectors,
        ..Default::default()
    };
    let anchor = map
        .sector_index(&spec.graph_anchor)
        .ok_or(SectorMapError::MissingGraphAnchor)?;
    let ordered =
        std::iter::once(anchor).chain((0..map.sectors.len()).filter(|&index| index != anchor));
    let mut frontier = HashMap::from([(Cell(0, 0), [None; DIRECTIONS.len()])]);
    let mut placed: HashMap<Cell, usize> = HashMap::new();
    let mut gate_parents = vec![None; map.sectors.len()];
    let mut linked_dead_ends = HashSet::new();

    for index in ordered {
        let cell = frontier
            .keys()
            .copied()
            .min_by(|a, b| {
                a.priority(world_seed)
                    .total_cmp(&b.priority(world_seed))
                    .then_with(|| a.key().cmp(&b.key()))
            })
            .expect("the connected lattice always has another adjacent cell");
        let incoming = frontier.remove(&cell).expect("selected frontier cell");
        for (direction, next) in cell.linked_neighbors(world_seed, spec.map_shortcut_chance) {
            let reserved = incoming[direction];
            // A wormhole can open a cell only after all its neighbors are
            // discovered, so it cannot open a separate jump-gate network.
            let kind = match reserved {
                Some((_, _, kind)) => kind,
                None if frontier.contains_key(&next) => LinkKind::Wormhole,
                None if direction % 3 == world_seed as usize % 3
                    && next
                        .linked_neighbors(world_seed, spec.map_shortcut_chance)
                        .all(|(_, neighbor)| {
                            neighbor == cell
                                || frontier.contains_key(&neighbor)
                                || placed.contains_key(&neighbor)
                        }) =>
                {
                    LinkKind::Wormhole
                }
                None => LinkKind::Gate,
            };
            // A reserved site keeps its index when a later sector attaches.
            let site_index = reserve_site(&mut map.sectors[index], kind, spec);
            let Some((other, other_site, _)) = reserved else {
                // The neighbor's opposite direction leads back to this site.
                frontier.entry(next).or_default()[(direction + 3) % DIRECTIONS.len()] =
                    Some((index, site_index, kind));
                continue;
            };
            let link = sector_link(
                world_seed,
                (&map.sectors[other], other_site),
                (&map.sectors[index], site_index),
            );
            match kind {
                LinkKind::Gate => {
                    gate_parents[index] = Some(other);
                    map.links.push(link);
                }
                LinkKind::Wormhole => map.wormhole_links.push(link),
            }
        }

        // Shortcuts span unused lattice edges, with one per gate dead end.
        for (direction, next) in cell.neighbors().enumerate() {
            let Some(&other) = placed.get(&next) else {
                continue;
            };
            if incoming[direction].is_some()
                || map.sectors[index].gate_sites.is_empty()
                || map.sectors[other].gate_sites.is_empty()
            {
                continue;
            }

            let dead_ends = [index, other]
                .into_iter()
                .filter(|&end| map.sectors[end].gate_sites.len() == 1);
            let minimum_detour = if dead_ends.clone().next().is_some() {
                3
            } else {
                6
            };
            if dead_ends.clone().any(|end| linked_dead_ends.contains(&end))
                || has_short_gate_route(&gate_parents, index, other, minimum_detour)
            {
                continue;
            }
            linked_dead_ends.extend(dead_ends);

            let from = reserve_site(&mut map.sectors[other], LinkKind::Wormhole, spec);
            let to = reserve_site(&mut map.sectors[index], LinkKind::Wormhole, spec);
            map.wormhole_links.push(sector_link(
                world_seed,
                (&map.sectors[other], from),
                (&map.sectors[index], to),
            ));
        }
        placed.insert(cell, index);
        map.cells
            .push((map.sectors[index].id.clone(), [cell.0, cell.1]));
    }

    map.enabled = map
        .cells
        .iter()
        .take(spec.enabled_count.max(1))
        .map(|(id, _)| id.clone())
        .collect();
    Ok(map)
}

pub fn sector_density(
    sector: &Sector,
    position: Vector,
    kind: usize,
    spec: &SectorGeneration,
) -> f64 {
    let falloff = spec.density[kind];
    let local = RotValue::new(sector.rotation).unrotate(position);
    let x = local.x / (sector.radius_x * falloff.scale);
    let y = local.y / (sector.radius_y * falloff.scale);
    let distance = x * x + y * y;
    let edge = if falloff.cutoff == 0.0 {
        0.0
    } else {
        (-(falloff.cutoff * falloff.cutoff)).exp2()
    };
    let density = ((-distance).exp2() - edge) / (1.0 - edge);
    round_ties_up((falloff.floor + (falloff.peak - falloff.floor) * density.max(0.0)) * 1e9) / 1e9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_and_appending_sectors_preserve_the_existing_map() {
        let mut catalog = Catalog::load().unwrap();
        let enabled_count = 20;
        catalog.sector_generation.enabled_count = enabled_count;
        let existing = generate_sector_map(25, &catalog).unwrap();

        catalog.sector_generation.enabled_count = catalog.sector_names.len();
        let mut all_enabled = generate_sector_map(25, &catalog).unwrap();
        assert_eq!(all_enabled.enabled.len(), existing.sectors.len());
        all_enabled.enabled.truncate(existing.enabled.len());
        assert_eq!(all_enabled, existing);

        catalog.sector_generation.enabled_count = enabled_count;
        catalog.sector_names.push("Future".into());
        let expanded = generate_sector_map(25, &catalog).unwrap();
        assert!(expanded.cells.starts_with(&existing.cells));
        assert!(expanded.links.starts_with(&existing.links));
        assert!(
            expanded
                .wormhole_links
                .starts_with(&existing.wormhole_links)
        );
        assert_eq!(expanded.enabled, existing.enabled);

        for (mut sector, previous) in expanded.sectors.into_iter().zip(existing.sectors) {
            assert!(sector.gate_sites.starts_with(&previous.gate_sites));
            assert!(sector.wormhole_sites.starts_with(&previous.wormhole_sites));
            sector.gate_sites.truncate(previous.gate_sites.len());
            sector
                .wormhole_sites
                .truncate(previous.wormhole_sites.len());
            assert_eq!(sector, previous);
        }
    }

    #[test]
    fn reordering_sectors_preserves_their_geometry_and_common_sites() {
        let mut catalog = Catalog::load().unwrap();
        let existing = generate_sector_map(25, &catalog).unwrap();
        catalog.sector_names.reverse();
        let reordered = generate_sector_map(25, &catalog).unwrap();

        for sector in &existing.sectors {
            let other = reordered.sector(&sector.id).unwrap();
            assert_eq!(sector.seed, other.seed);
            assert_eq!(sector.radius_x, other.radius_x);
            assert_eq!(sector.radius_y, other.radius_y);
            assert_eq!(sector.rotation, other.rotation);
            for site in sector.gate_sites.iter().chain(&sector.wormhole_sites) {
                if let Some(matching) = other
                    .gate_sites
                    .iter()
                    .chain(&other.wormhole_sites)
                    .find(|item| item.id == site.id)
                {
                    assert_eq!(matching, site);
                }
            }
        }
    }
}
