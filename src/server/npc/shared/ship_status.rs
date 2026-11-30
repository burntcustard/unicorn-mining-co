//! Observe ship equipment, power, launch status, and cargo.

use crate::npc::shared::forecast_motion::ShipMotion;
use crate::objects::craft::CargoObject;
use crate::objects::craft::InstalledModule;
use crate::objects::ship::Ship;
use crate::objects::station::Station;
use crate::simulation::world::{Entity, EntityKind};
use crate::specs::Catalog;

pub struct ShipStatus {
    pub motion: ShipMotion,
    pub docked_to: Option<i64>,
    pub stranded: bool,
    pub launching: bool,
    pub cargo_contents: Vec<i64>,
    pub cargo_space: usize,
    pub hull_segments: usize,
    pub modules: usize,
}

impl ShipStatus {
    pub fn observe(ship: &Ship, catalog: &Catalog) -> Self {
        let (hull_segments, modules) = Self::equipment(ship);
        Self {
            motion: ShipMotion::from_ship(ship, catalog, ship.craft.object.radius),
            docked_to: ship.craft.docked_to,
            stranded: ship.stranded()
                || (ship.thruster_power == 0.0
                    && ship.stored_power == 0.0
                    && ship.power_rates().generation == 0.0),
            launching: ship.craft.launching > 0.0,
            cargo_contents: ship
                .craft
                .cargo_contents
                .iter()
                .map(CargoObject::id)
                .collect(),
            cargo_space: ship.cargo_space,
            hull_segments,
            modules,
        }
    }

    pub fn equipment(ship: &Ship) -> (usize, usize) {
        let hulls = ship
            .craft
            .hulls
            .iter()
            .filter(|hull| hull.present && hull.health >= 1.0)
            .count();
        let modules = ship
            .craft
            .mounts
            .iter()
            .filter(|mount| mount.module.is_some() && mount.health >= 1.0)
            .count();
        (hulls, modules)
    }
}
pub(in crate::npc) fn as_ship(entity: &Entity) -> Option<&Ship> {
    if let EntityKind::Ship(ship) = &entity.model {
        Some(ship)
    } else {
        None
    }
}

pub(in crate::npc) fn as_station(entity: &Entity) -> Option<&Station> {
    if let EntityKind::Station(station) = &entity.model {
        Some(station)
    } else {
        None
    }
}

pub(in crate::npc) fn intact_modules(ship: &Ship) -> impl Iterator<Item = &InstalledModule> {
    ship.craft.mounts.iter().filter_map(|mount| {
        let hull = &ship.craft.hulls[mount.hull];
        let module = mount.module.as_ref()?;
        (hull.present && hull.health >= 1.0 && mount.health >= 1.0 && !module.parts.is_empty())
            .then_some(module)
    })
}
