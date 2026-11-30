//! Provide the miner with live world queries and station services.

use std::sync::Arc;

use crate::npc::roles::miner::clearance::{staging_hatches_would_deflect, verified_pocket_escape};
use crate::npc::roles::miner::dispatch::DispatchEnvironment;
use crate::npc::roles::miner::dispatch::ready_to_mine;
use crate::npc::roles::miner::drilling::verified_drill_approach;
use crate::npc::roles::miner::{Activity, DrillApproach, MinerEnvironment, StationService};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::forecast_contact::HeldControls;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::perception::{physical_bounds, segment_distance_squared};
use crate::npc::shared::pilot::direction_of;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::ship_status::as_station;
use crate::objects::ship::{Ship, ShipLoadout};
use crate::objects::station::Station;
use crate::protocol::StationDescription;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Miner;
use crate::utilities::vector::Vector;

impl MinerEnvironment for WorldAccess<'_, '_> {
    fn approaching_shot(&self, ship: &Ship, checked: i64) -> Option<i64> {
        let object = &ship.craft.object;
        if !self.pirate_near(object.position, SIGHT_RANGE) {
            return None;
        }
        crate::npc::roles::miner::retreat::incoming_projectiles(
            self.live(),
            object.position,
            object.velocity,
            object.radius,
            object.player_number,
        )
        .map(|(_, shot)| shot.object.id)
        .filter(|&id| id > checked)
        .max()
    }

    fn verified_drill_approach(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        face: Vector,
        protected_item: Option<i64>,
        remaining: Option<DrillApproach>,
    ) -> Option<DrillApproach> {
        verified_drill_approach(
            self.world.running,
            id,
            ship,
            obstruction,
            face,
            protected_item,
            remaining,
        )
    }

    fn verified_pocket_escape(
        &self,
        id: i64,
        ship: ShipMotion,
        obstruction: i64,
        pickup: Option<Vector>,
        remaining: Option<(HeldControls, f64)>,
    ) -> Option<(HeldControls, Vector)> {
        verified_pocket_escape(self.world.running, id, ship, obstruction, pickup, remaining)
    }

    fn staging_hatches_would_deflect(
        &self,
        id: i64,
        ship: ShipMotion,
        item: i64,
        input: (f64, f64),
    ) -> bool {
        staging_hatches_would_deflect(self.world.running, id, ship, item, input)
    }

    fn departure_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector> {
        if !self
            .mining_observers()
            .any(|observer| observer.distance_squared(home.position) <= SIGHT_RANGE.powi(2))
        {
            return None;
        }
        self.home_prospect(home, home_id, rules)
    }

    fn service_miner(
        &mut self,
        id: i64,
        credits: &mut f64,
        starting_ship: Option<&ShipLoadout>,
    ) -> Option<StationService> {
        let home = self.live_ship(id)?.craft.docked_to?;
        let world = &mut self.world.running.world;
        let catalog = &world.catalog;
        let (ship, station) = world.entities.get_pair_mut(&id, &home)?;
        let (EntityKind::Ship(ship), EntityKind::Station(station)) =
            (&mut ship.model, &mut station.model)
        else {
            return None;
        };
        let repair = ship.total_repair_cost();
        if *credits < ship.refuel_cost() + repair {
            let stock;
            let loadout = if let Some(loadout) = starting_ship {
                loadout
            } else {
                // Saves from before replacements used the stock loadout.
                stock = ShipLoadout::stock(ship, catalog)?;
                &stock
            };
            let object = &ship.craft.object;
            let observer = object.player_number?;
            let mut ids = world.ids;
            let new_id = ids.entity();
            let mut replacement = loadout.build(
                new_id,
                ObjectProperties {
                    position: object.position,
                    rotation: object.rotation,
                    name: Some(object.name.clone()),
                    player_number: Some(observer),
                    ..ObjectProperties::default()
                },
                catalog,
                || ids.object(),
            )?;
            replacement.craft.docked_to = Some(home);
            replacement.craft.object.hostile = object.hostile;
            replacement
                .craft
                .object
                .target_label
                .clone_from(&object.target_label);
            replacement.craft.suppress_drops = ship.craft.suppress_drops;
            replacement.npc_state = Activity::Docked.label();

            let mut player = *world.player(observer)?;
            player.ship_id = new_id;
            world.remove_entity(id)?;
            world.ids = ids;
            world.add_entity(EntityKind::Ship(Box::new(replacement)), false);
            world.set_player(player);
            self.state.obstacles.remove(&id);
            // Like the starter discount, the trade-in uses the available balance.
            *credits = 0.0;
            return Some(StationService::Replaced(new_id));
        }
        let before = *credits;
        ship.refuel_in_hangar(credits, station, catalog).ok()?;
        let after_fuel = *credits;
        if repair > 0.0 {
            ship.repair_in_hangar(credits, catalog).ok()?;
        }
        Some(StationService::Maintained {
            fuel: before - after_fuel,
            repair: after_fuel - *credits,
        })
    }

    fn can_keep_mining(&self, id: i64) -> bool {
        self.live_ship(id).is_some_and(ready_to_mine)
    }

    fn asteroids(&self) -> impl Iterator<Item = &Asteroid> {
        self.live()
            .entities()
            .filter_map(|entity| match &entity.model {
                EntityKind::Asteroid(rock) => Some(rock.as_ref()),
                _ => None,
            })
    }

    fn asteroid(&self, id: i64) -> Option<&Asteroid> {
        match &self.live().entity(id)?.model {
            EntityKind::Asteroid(rock) => Some(rock),
            _ => None,
        }
    }

    fn has_asteroid_source(&self, source: i64) -> bool {
        self.live()
            .entities()
            .chain(self.world.regions.sleeping_entities())
            .any(|entity| {
                matches!(&entity.model, EntityKind::Asteroid(rock)
                    if rock.source_id == source && !rock.object.dead && !rock.decaying())
            })
    }

    fn clear_view(&self, from: Vector, to: Vector, id: i64) -> bool {
        crate::npc::shared::perception::clear_sight(from, to, id, self.live().entities())
    }

    fn pirate_near(&self, position: Vector, radius: f64) -> bool {
        self.pirates.is_some_and(|pirates| {
            pirates.ship_ids().any(|id| {
                self.live_ship(id).is_some_and(|ship| {
                    let object = &ship.craft.object;
                    !object.dead
                        && ship.craft.docked_to.is_none()
                        && ship.craft.transit_time == 0.0
                        && object.position.distance_squared(position) <= radius * radius
                })
            })
        })
    }

    fn set_miner_state(&mut self, id: i64, activity: Activity) {
        self.set_state(id, activity.label());
    }
}

impl DispatchEnvironment for WorldAccess<'_, '_> {
    fn tick(&self) -> u64 {
        self.tick()
    }

    fn mining_observers(&self) -> impl Iterator<Item = Vector> {
        self.world
            .players
            .iter()
            .filter(|player| player.in_sector && player.connected)
            .filter_map(|player| {
                let ship = self.live_ship(player.ship_id)?;
                let object = &ship.craft.object;
                (!object.dead && object.player_number == Some(player.observer_id))
                    .then_some(object.position)
            })
    }

    fn mining_stations(&mut self, origin: Vector) -> Vec<(i64, Arc<StationDescription>)> {
        self.world
            .regions
            .procedural
            .station_markers(origin, SIGHT_RANGE)
            .into_iter()
            .map(|home| (self.station_id(&home), home))
            .collect()
    }

    fn launch_miner(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<(i64, i64)> {
        self.launch_from_station(&rules.ship, rules.name.clone(), home, home_id, |ship, _| {
            ship.npc_state = Activity::default().label()
        })
    }

    fn home_prospect(
        &mut self,
        home: &StationDescription,
        home_id: i64,
        rules: &Miner,
    ) -> Option<Vector> {
        let station = self.live().entity(home_id).and_then(as_station)?;
        if station.craft.object.dead
            || station.docking_bays.is_empty()
            || self.pirate_near(home.position, rules.threat_radius)
            || !self.departure_lane_clear(station, rules)
        {
            return None;
        }
        let sight = SIGHT_RANGE.min(rules.operating_radius);
        let nearby_rock = self
            .asteroids()
            .filter(|rock| !rock.object.dead)
            .map(|rock| rock.object.position)
            .filter(|position| position.distance_squared(home.position) <= sight.powi(2))
            .min_by(|a, b| {
                a.distance_squared(home.position)
                    .total_cmp(&b.distance_squared(home.position))
            });
        nearby_rock.or_else(|| {
            let catalog = &self.world.running.world.catalog;
            self.world.regions.procedural.mining_field(
                home.position,
                rules.operating_radius,
                rules.item_filter.as_deref(),
                catalog,
            )
        })
    }
}
impl WorldAccess<'_, '_> {
    fn departure_lane_clear(&self, station: &Station, rules: &Miner) -> bool {
        let world = self.live();
        let Some(spec) = world.catalog.ship_specs.get(&rules.ship) else {
            return false;
        };
        let radius = spec.radius;
        let slop = world.catalog.simulation.linear_slop;
        let origin = &station.craft.object;
        let distance = physical_bounds(station, false, slop).0 + radius;
        // Normal launch controls commit to a bay bearing before the miner can steer.
        let crossing_time = 1.0;
        !world.entities().filter_map(as_ship).any(|ship| {
            let other = &ship.craft.object;
            if other.dead {
                return false;
            }
            if let Some(dock) = ship.craft.docked_to {
                return dock == origin.id
                    && other
                        .player_number
                        .and_then(|observer| self.world.inputs.get(&observer))
                        .is_some_and(|frame| {
                            frame.input.launch || frame.changes.iter().any(|step| step.input.launch)
                        });
            }
            let velocity = other.velocity - origin.velocity;
            let reach = distance + radius + other.radius + velocity.length() * crossing_time;
            if origin.position.distance_squared(other.position) > reach.powi(2) {
                return false;
            }
            let clearance = radius + physical_bounds(ship, false, slop).0 + 2.0 * slop;
            let end = other.position.add_scaled(velocity, crossing_time);
            station.docking_bays.iter().any(|bay| {
                let exit = origin
                    .position
                    .add_scaled(direction_of(origin.rotation + bay), distance);
                segment_distance_squared(origin.position, exit, other.position, end)
                    < clearance.powi(2)
            })
        })
    }
}
