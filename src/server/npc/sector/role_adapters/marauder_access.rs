use std::sync::Arc;

use crate::npc::roles::marauder::{self, MarauderEnvironment, MarauderSpawn};
use crate::npc::sector::flight_context::flight_context;
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::sector::world_access::add_ammunition;
use crate::npc::shared::pilot::{FlightContext, Movement};
use crate::objects::craft::InstalledModule;
use crate::objects::ship::Ship;
use crate::protocol::Input;
use crate::simulation::game_object::ObjectProperties;

impl MarauderEnvironment for WorldAccess<'_, '_> {
    fn tick(&self) -> u64 {
        self.tick()
    }

    fn players(&self) -> impl Iterator<Item = marauder::PlayerView<'_>> {
        self.world
            .players
            .iter()
            .filter(|player| player.in_sector)
            .map(|player| marauder::PlayerView {
                account: &player.account,
                observer_id: player.observer_id,
                ship_id: player.ship_id,
                connected: player.connected,
            })
    }

    fn observer_exists(&self, id: i64) -> bool {
        self.live().player(id).is_some()
    }

    fn ship(&self, id: i64) -> Option<&Ship> {
        self.live_ship(id)
    }

    fn other_npc_ships(&self) -> impl Iterator<Item = i64> {
        self.state.other_npcs.iter().copied()
    }

    fn can_see(&self, id: i64, target: i64) -> bool {
        self.can_see(id, target)
    }

    fn flight_context(&mut self, id: i64, target: Option<i64>) -> FlightContext<'_> {
        flight_context(
            self.world.running,
            self.state.obstacles.entry(id).or_default(),
            id,
            &Movement {
                target_id: target.unwrap_or_default(),
                pass_distance: self.world.running.world.catalog.marauder_spec.pass_distance,
                ..Movement::default()
            },
        )
    }

    fn spawn(&mut self, request: MarauderSpawn<'_>) -> Option<(i64, i64)> {
        self.spawn_ship(
            request.ship_spec,
            ObjectProperties {
                position: request.position,
                rotation: request.rotation,
                name: Some(request.name.into()),
                ..ObjectProperties::default()
            },
            None,
            |ship, world| {
                ship.craft.object.hostile = true;
                for _ in 0..request.weapons {
                    if let Some(spec) = world.catalog.module_specs.get(request.weapon) {
                        let module = InstalledModule::new(
                            world.ids.object(),
                            request.weapon.into(),
                            Arc::clone(spec),
                        );
                        if let Some(mount) = ship.craft.mounts.iter().position(|mount| {
                            mount.module.is_none() && mount.accepts(request.weapon)
                        }) {
                            ship.fit(mount, Some(module));
                        }
                    }
                    add_ammunition(ship, world, request.ammunition);
                }
                ship.craft.suppress_drops = true;
                ship.npc_state = "Pursuing";
                ship.craft.set_module_active("flightMode", true);
            },
        )
    }

    fn remove(&mut self, id: i64, observer: i64) {
        self.remove(id, observer);
    }
    fn set_state(&mut self, id: i64, activity: marauder::Activity) {
        self.set_state(id, activity.label());
    }
    fn set_input(&mut self, observer: i64, input: Input) {
        self.set_input(observer, input);
    }
}
