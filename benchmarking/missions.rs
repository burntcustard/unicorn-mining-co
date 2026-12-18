//! Run independent station contracts using the authoritative fixed-step simulation.

use std::process::ExitCode;
use std::sync::Arc;

use unicorn_mining_server::game_session::authoritative::{run_escort, run_mission};
use unicorn_mining_server::specs::{
    Catalog,
    missions::Difficulty::{Hard, Medium},
};

fn main() -> ExitCode {
    let catalog = Arc::new(Catalog::load().unwrap());
    let filters: Vec<_> = std::env::args().skip(1).collect();
    let mut success = true;
    let mut ran = false;
    // Keep the CPU diagnostic separate from the default mission suite.
    if filters.iter().any(|name| name == "escort") {
        ran = true;
        for (tier, station, round) in [
            (Medium, 4_057_430_279, 0),
            (Medium, 2_219_482_918, 0),
            (Medium, 3_975_901_303, 0),
            (Medium, 1_357_933_383, 0),
            (Medium, 3_545_071_155, 0),
            (Hard, 3_682_209_681, 9),
            (Hard, 3_646_502_402, 0),
        ] {
            match run_escort(Arc::clone(&catalog), tier, station, round) {
                Ok(report) => println!("PASS escort {report}"),
                Err(error) => {
                    eprintln!("FAIL {tier:?} escort station {station} round {round} {error}");
                    success = false;
                }
            }
        }
    }
    // Select a seeded rotation (also the delivery variant) and a route length.
    for (kind, completed, jumps) in [
        ("bounty", 0, 0),
        ("bounty", 1, 1),
        ("bounty", 2, 2),
        ("delivery", 0, 0),
        ("delivery", 1, 1),
        ("delivery", 2, 1),
        ("delivery", 3, 1),
        ("delivery", 3, 2),
        ("delivery", 4, 0),
        ("delivery", 4, 1),
        ("survey", 0, 2),
        ("survey", 1, 0),
        ("survey", 1, 1),
        ("clear", 0, 0),
        ("clear", 1, 1),
        ("clear", 2, 2),
        ("fetch", 0, 0),
        ("fetch", 1, 1),
    ] {
        if !filters.is_empty() && !filters.iter().any(|name| name == kind) {
            continue;
        }
        ran = true;
        let mut run = |specs, label: &str| match run_mission(specs, kind, completed, jumps) {
            Ok(report) => println!("PASS {kind}{label} {report}"),
            Err(error) => {
                eprintln!("FAIL {kind}{label} ({jumps} jumps) {error}");
                success = false;
            }
        };
        if kind == "bounty" && jumps == 1 {
            // Exercise each distinct Mustang loadout once, regardless of its weight.
            let mut seen = std::collections::BTreeSet::new();
            for loadout in &catalog.pirate_spec.bounty_loadouts["mustang"] {
                let weapon = &loadout[0].module;
                if seen.insert(weapon) {
                    let mut specs = (*catalog).clone();
                    specs
                        .pirate_spec
                        .bounty_loadouts
                        .insert("mustang".into(), vec![loadout.clone()]);
                    run(Arc::new(specs), &format!(" ({weapon})"));
                }
            }
        } else {
            run(Arc::clone(&catalog), "");
        }
    }
    if !ran {
        eprintln!("Choose fetch, delivery, survey, clear, bounty or escort.");
    }
    if ran && success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
