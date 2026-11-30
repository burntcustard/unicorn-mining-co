//! Dispatch collectors and apply their activity and dialog.

use std::sync::Arc;

use crate::npc::roles::collector as collector_control;
use crate::npc::roles::collector::{CollectorDispatchEnvironment, PickupItem};
use crate::npc::roles::collector::{CollectorEnvironment, Controller};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::ship_status::ShipStatus;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::protocol::{StationDescription, WorldRanges};
use crate::simulation::game_object::GameObject;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

impl CollectorDispatchEnvironment for WorldAccess<'_, '_> {
    fn items(&self) -> impl Iterator<Item = &GameObject> {
        self.live_items().chain(
            self.world
                .regions
                .sleeping_entities()
                .map(|entity| entity.model.object())
                .filter(|object| object.item),
        )
    }

    fn stations(&mut self, origin: Vector, marker_radius: f64) -> Vec<(i64, StationDescription)> {
        let ranges = WorldRanges {
            station_marker: marker_radius,
            ..WorldRanges::default()
        };
        self.world
            .regions
            .procedural
            .query(origin, Some(ranges))
            .station_markers
            .into_iter()
            .map(|station| (self.station_id(&station), (*station).clone()))
            .collect()
    }

    fn assigned(&self, home_id: i64) -> impl Iterator<Item = &PickupItem> {
        self.collectors
            .as_deref()
            .into_iter()
            .flatten()
            .filter(move |collector| {
                collector.state.home_id == home_id
                    && matches!(
                        collector.state.activity,
                        collector_control::Activity::Collecting
                            | collector_control::Activity::Inspecting
                    )
            })
            .flat_map(|collector| collector.state.items.iter())
    }

    fn sample(&mut self) -> f64 {
        self.world.running.world.random.next_float()
    }

    fn launch(&mut self, home: &StationDescription, home_id: i64, items: Vec<PickupItem>) {
        let catalog = Arc::clone(&self.live().catalog);
        self.launch_collector(
            &catalog,
            &catalog.collector_spec.ship,
            None,
            home,
            home_id,
            items,
        );
    }
}

impl WorldAccess<'_, '_> {
    pub(in crate::npc) fn launch_collector(
        &mut self,
        catalog: &Catalog,
        definition: &str,
        name: Option<String>,
        home: &StationDescription,
        home_id: i64,
        items: Vec<PickupItem>,
    ) -> Option<&mut Controller> {
        let rules = &catalog.collector_spec;
        let name = name.unwrap_or_else(|| self.select_dialog(&rules.names));
        let (ship_id, observer_id) =
            self.launch_from_station(definition, name, home, home_id, |ship, _| {
                ship.npc_state = "Collecting";
            })?;
        let (hull_segments, modules) = self
            .live_ship(ship_id)
            .map(ShipStatus::equipment)
            .unwrap_or_default();
        let controller = Controller::restore(
            ship_id,
            observer_id,
            collector_control::State {
                home: home.clone(),
                home_id,
                items,
                hull_segments,
                modules,
                ..collector_control::State::default()
            },
        );
        self.say(
            ship_id,
            "friendly",
            &catalog.collector_dialog.departure,
            &[],
        );
        let collectors = self.collectors.as_mut()?;
        collectors.push(controller);
        collectors.last_mut()
    }
}

impl CollectorEnvironment for WorldAccess<'_, '_> {
    fn set_state(&mut self, id: i64, activity: collector_control::Activity) {
        let label = match activity {
            collector_control::Activity::Collecting => "Collecting",
            collector_control::Activity::Inspecting => "Inspecting",
            collector_control::Activity::Returning => "Returning",
            collector_control::Activity::Stranded => "Stranded",
        };
        self.set_state(id, label);
    }

    fn say(&mut self, id: i64, lines: &[String], item_name: Option<&str>) {
        if let Some(item_name) = item_name {
            self.say(id, "friendly", lines, &[("{item_name}", item_name)]);
        } else {
            self.say(id, "friendly", lines, &[]);
        }
    }
}
