//! Only new convoys receive their full equipment and cargo.

use super::{Difficulty, Ship, World, add_item, mission};
use crate::specs::InitialModule;

pub(super) fn remove_mining_equipment(ship: &mut Ship) {
    for index in 0..ship.craft.mounts.len() {
        if let Some(module) = &ship.craft.mounts[index].module
            && matches!(module.spec.behavior.as_str(), "hornDrill" | "searchLight")
        {
            ship.fit(index, None);
        }
    }
}

pub(super) fn transport(
    ship: &mut Ship,
    world: &mut World,
    plan: &mission::Convoy,
    difficulty: Difficulty,
) {
    remove_mining_equipment(ship);
    if plan.ship == "finch" {
        fit(ship, world, &[(2, "thrusterSingleSm")]);
    }
    if difficulty == Difficulty::Hard {
        fit(
            ship,
            world,
            &[(0, "shieldGeneratorLg"), (1, "powerPlant3A")],
        );
    }
    for &mount in [6, 10].iter().take(plan.turrets) {
        fit(ship, world, &[(mount, "autogunTurret")]);
        add_item(ship, world, "autogunAmmo");
    }
    for _ in 0..plan
        .gold
        .min(ship.cargo_space - ship.craft.cargo_contents.len())
    {
        add_item(ship, world, "gold");
    }
}

pub(super) fn guard(ship: &mut Ship, world: &mut World, hull: &str, difficulty: Difficulty) {
    remove_mining_equipment(ship);
    let packs = match (difficulty, hull) {
        // Courser mounts take a small cannon and a single thruster only.
        (Difficulty::Easy, "courser") => {
            ship.fit(5, None);
            1
        }
        (Difficulty::Easy, _) => {
            let guns = ["autogun", "autogun", "laser"];
            let gun = guns[(world.random.next_float() * guns.len() as f64) as usize];
            fit(ship, world, &[(0, gun), (1, "thrusterDualSm")]);
            if gun == "autogun" { 2 } else { 0 }
        }
        (Difficulty::Medium, "arrow") => {
            fit(ship, world, &[(1, "autogun"), (6, "autogun")]);
            3
        }
        (Difficulty::Medium, _) => {
            fit(ship, world, &[(0, "autogun"), (1, "thrusterSingleMd")]);
            2
        }
        (Difficulty::Hard, _) => {
            fit(
                ship,
                world,
                &[
                    (0, "autogun"),
                    (1, "thrusterSingleMd"),
                    (2, "shieldGeneratorSm"),
                    (3, "powerPlant2A"),
                    (6, "autogun"),
                ],
            );
            3
        }
    };
    for _ in 0..packs {
        add_item(ship, world, "autogunAmmo");
    }
}

fn fit(ship: &mut Ship, world: &mut World, modules: &[(usize, &str)]) {
    for &(mount, id) in modules {
        let entry = InitialModule {
            mount,
            module: id.into(),
            shades: None,
        };
        debug_assert!(ship.craft.mounts[mount].accepts(id));
        ship.fit_loadout(&[entry], &world.catalog, || world.ids.object())
            .expect("valid convoy module");
    }
}
