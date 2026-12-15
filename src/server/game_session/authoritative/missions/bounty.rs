//! Choose the patrol location and ship equipment once when the board is generated.

use crate::npc::sector::Bounty;
use crate::simulation::region_manager::RegionManager;
use crate::simulation::sector_generation::Sector;
use crate::specs::missions::PatrolDistance;

use super::*;

pub(super) fn field(
    regions: &mut RegionManager,
    sector: &Sector,
    arrival: Vector,
    range: &PatrolDistance,
    random: &mut SeededRandom,
    catalog: &Catalog,
) -> Option<Vector> {
    let rules = &catalog.pirate_spec;
    let clearance = rules.patrol_clearance + rules.patrol_radius;
    let distance = range.min + random.next_float() * (range.max - range.min);
    let mut fields = regions.fields(arrival, range.max);
    fields.retain(|field| {
        field.radius >= rules.patrol_radius
            && (range.fallback_min..=range.max).contains(&field.position.distance(arrival))
    });
    // Only consider closer fields after exhausting the preferred band.
    fields.sort_by_cached_key(|field| {
        let actual = field.position.distance(arrival);
        (actual < range.min, (actual - distance).abs() as u64)
    });
    for field in fields {
        let center = field.position;
        if sector
            .gate_sites
            .iter()
            .chain(&sector.wormhole_sites)
            .any(|gate| {
                center.distance(gate.arrival) < clearance
                    || center.distance(gate.position) < clearance
            })
            || !regions
                .station_markers(center, clearance + catalog.region_generation.station_radius)
                .is_empty()
        {
            continue;
        }
        if !regions.field_asteroids(&field).is_empty() {
            return Some(center);
        }
    }
    None
}

pub(super) fn roll_loadout(ship: &str, random: &mut SeededRandom, catalog: &Catalog) -> usize {
    catalog
        .pirate_spec
        .bounty_loadouts
        .get(ship)
        .map_or(0, |options| {
            (random.next_float() * options.len() as f64) as usize
        })
}

pub(super) fn armament(ship: &str, loadout: usize, catalog: &Catalog) -> String {
    let fitted = Bounty::equipment(ship, loadout, catalog);
    let mut weapons = Vec::new();
    for slot in catalog.ship_specs[ship]
        .initial_loadout
        .iter()
        .filter(|stock| !fitted.iter().any(|m| m.mount == stock.mount))
        .chain(fitted)
    {
        let module = &catalog.module_specs[&slot.module];
        if matches!(module.behavior.as_str(), "weapon" | "beam") {
            weapons.push(if slot.module == "cannonSm" {
                "small cannon".to_owned()
            } else {
                module.name.to_lowercase()
            });
        }
    }
    weapons.sort();
    weapons
        .chunk_by(|a, b| a == b)
        .map(|group| {
            let name = &group[0];
            match group.len() {
                1 if name.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("an {name}"),
                1 => format!("a {name}"),
                2 => format!("two {name}s"),
                count => format!("{count} {name}s"),
            }
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_briefings_include_both_weighted_autogun_entries_and_stock_weapons() {
        let catalog = Catalog::load().unwrap();
        assert_eq!(armament("courser", 0, &catalog), "two small cannons");
        assert_eq!(armament("arrow", 0, &catalog), "two autoguns");
        for (index, description) in [
            "an autogun",
            "an autogun",
            "a beam laser",
            "a plasma accelerator",
            "an autogun turret",
        ]
        .iter()
        .enumerate()
        {
            let mut random = SeededRandom::new(4500.0 + index as f64 * 9000.0);
            let chosen = roll_loadout("mustang", &mut random, &catalog);
            assert_eq!(chosen, index);
            assert_eq!(armament("mustang", chosen, &catalog), *description);
        }
    }

    #[test]
    fn patrols_follow_the_configured_distance_and_seed() {
        let catalog = Catalog::load().unwrap();
        let map = crate::simulation::sector_generation::generate_sector_map(25, &catalog).unwrap();
        let sector = map.sector(&catalog.starting_sector_id).unwrap();
        let mut regions = RegionManager::new(sector.seed, &catalog, Some(sector));
        let start = regions.map_stations()[0].position;
        let range = PatrolDistance {
            min: 12_000.0,
            max: 16_000.0,
            fallback_min: 8_000.0,
        };
        let select = |regions: &mut RegionManager| {
            field(
                regions,
                sector,
                start,
                &range,
                &mut SeededRandom::new(402.0),
                &catalog,
            )
            .unwrap()
        };
        let center = select(&mut regions);
        assert!((range.min..=range.max).contains(&start.distance(center)));
        assert_eq!(select(&mut regions), center);
    }
}
