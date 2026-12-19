//! Provide the miner with live world queries and station services.

use std::sync::Arc;

use crate::npc::roles::miner::clearance::{staging_hatches_would_deflect, verified_pocket_escape};
use crate::npc::roles::miner::dispatch::DispatchEnvironment;
use crate::npc::roles::miner::dispatch::ready_to_mine;
use crate::npc::roles::miner::drilling::verified_drill_approach;
use crate::npc::roles::miner::{
    Activity, DrillApproach, DrillDetourFrame, MinerEnvironment, StationService,
};
use crate::npc::sector::world_access::WorldAccess;
use crate::npc::shared::forecast_contact::HeldControls;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::perception::SIGHT_RANGE;
use crate::npc::shared::perception::{physical_bounds, segment_distance_squared};
use crate::npc::shared::pilot::direction_of;
use crate::npc::shared::ship_status::as_ship;
use crate::npc::shared::ship_status::as_station;
use crate::objects::modules::search_light::{Illumination, SearchBeam};
use crate::objects::ship::{Ship, ShipLoadout};
use crate::objects::station::Station;
use crate::protocol::StationDescription;
use crate::simulation::asteroid::Asteroid;
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::world::EntityKind;
use crate::specs::Miner;
use crate::utilities::vector::Vector;

impl MinerEnvironment for WorldAccess<'_, '_> {
    fn repeat_trips(&self) -> bool {
        self.state.benchmark && self.state.launch_miners
    }

    fn drill_detour_frame(&self, ship: i64, target: i64) -> Option<DrillDetourFrame> {
        let ship = &self.live_ship(ship)?.craft.object;
        let parent = ship
            .local_movement
            .parent
            .filter(|_| ship.local_movement.rate == 1.0)?;
        let EntityKind::Asteroid(rock) = &self.live().entity(target)?.model else {
            return None;
        };
        let rock = &rock.object;
        if rock.dead
            || rock.local_movement.parent != Some(parent)
            || rock.local_movement.rate != 1.0
        {
            return None;
        }
        let station = &as_station(self.live().entity(parent)?)?.craft.object;
        (!station.dead).then_some(DrillDetourFrame {
            parent,
            position: station.position,
            rotation: station.rotation,
        })
    }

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

    fn share_planning(&self, id: i64) -> bool {
        if !self.state.shared_planning {
            return false;
        }
        let Some(ship) = self.live_ship(id) else {
            return false;
        };
        // Once the hold starts filling, give more planning time to finishing
        // the batch and getting a loaded ship out of the pocket.
        if ship.craft.cargo_contents.len() >= ship.cargo_space.div_ceil(2) {
            return false;
        }
        let object = &ship.craft.object;
        !self.world.players.iter().any(|player| {
            player.in_sector
                && self.live_ship(player.ship_id).is_some_and(|other| {
                    other.craft.docked_to.is_none()
                        && !other.craft.object.dead
                        && other
                            .craft
                            .object
                            .position
                            .distance_squared(object.position)
                            < SIGHT_RANGE.powi(2)
                })
        }) && crate::npc::roles::miner::retreat::incoming_projectiles(
            self.live(),
            object.position,
            object.velocity,
            object.radius,
            object.player_number,
        )
        .next()
        .is_none()
    }

    fn sharing_field(&self, ship: i64, position: Vector) -> bool {
        self.live().players().any(|pilot| {
            pilot.ship_id != ship
                && self.live_ship(pilot.ship_id).is_some_and(|other| {
                    let object = &other.craft.object;
                    !object.dead
                        && !object.hostile
                        && !other.craft.docked()
                        && other.craft.transit_time == 0.0
                        && object.position.distance_squared(position) < SIGHT_RANGE.powi(2)
                })
        })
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

    fn trace_light(&self, ship: &Ship, light: &SearchBeam) -> Illumination {
        light.trace(ship, self.live())
    }

    fn clear_view(&self, from: Vector, to: Vector, id: i64) -> bool {
        self.state.miner_sight.clear_view(self.live(), from, to, id)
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

    fn sample(&mut self) -> f64 {
        self.world.running.world.random.next_float()
    }

    fn mining_observers(&self) -> impl Iterator<Item = Vector> {
        let players = self
            .world
            .players
            .iter()
            .filter(|player| player.in_sector && player.connected)
            .filter_map(|player| {
                let ship = self.live_ship(player.ship_id)?;
                let object = &ship.craft.object;
                (!object.dead && object.player_number == Some(player.observer_id))
                    .then_some(object.position)
            });
        #[cfg(feature = "benchmark-fixtures")]
        let players = players.chain(self.state.benchmark_miner_positions.iter().copied());
        players
    }

    fn mining_stations(
        &mut self,
        origin: Vector,
        radius: f64,
    ) -> Vec<(i64, Arc<StationDescription>)> {
        if !self.state.launch_miners {
            return Vec::new();
        }
        self.world
            .regions
            .procedural
            .station_markers(origin, radius)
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
        // The mining benchmark follows a pilot named "miner" across trips.
        let name = if self.repeat_trips() {
            "miner".to_owned()
        } else {
            self.select_dialog(&rules.names)
        };
        self.launch_from_station(&rules.ship, name, home, home_id, |ship, _| {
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
        {
            return None;
        }
        let radius = self.live().catalog.ship_specs.get(&rules.ship)?.radius;
        if let Some(blocker) = self.departure_blocker(station, radius) {
            // Station traffic control speaks once while the same pilot holds up a departure.
            if !blocker.craft.docked()
                && blocker.craft.launching == 0.0
                && let Some(by) = blocker.craft.object.player_number
                && self.state.blocked_exits.get(&home_id) != Some(&by)
            {
                let catalog = Arc::clone(&self.live().catalog);
                if self.call_out(home_id, by, &catalog.miner_dialog.blocked_exit) {
                    self.state.blocked_exits.insert(home_id, by);
                }
            }
            return None;
        }
        self.state.blocked_exits.remove(&home_id);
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
    fn departure_blocker(&self, station: &Station, radius: f64) -> Option<&Ship> {
        let world = self.live();
        let slop = world.catalog.simulation.linear_slop;
        let origin = &station.craft.object;
        let distance = physical_bounds(station, false, slop).0 + radius;
        // Normal launch controls commit to a bay bearing before the miner can steer.
        let crossing_time = 1.0;
        world.entities().filter_map(as_ship).find(|&ship| {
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
                let heading = direction_of(origin.rotation + bay);
                let start = origin.position.add_scaled(heading, station.launch_offset);
                let exit = origin.position.add_scaled(heading, distance);
                segment_distance_squared(start, exit, other.position, end) < clearance.powi(2)
            })
        })
    }
}

#[cfg(test)]
#[test]
fn only_another_active_pilot_in_sight_shares_the_field() {
    use crate::npc::sector::SectorNpcs;
    use crate::npc::test_support::Fixture;
    use crate::specs::Catalog;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut fixture = Fixture::new(catalog);
    let miner = fixture.new_player(Vector::ZERO);
    let mut sharing = |fixture: &mut Fixture| {
        WorldAccess::new(fixture.context(), &mut npcs.access).sharing_field(miner, Vector::ZERO)
    };
    assert!(!sharing(&mut fixture));
    let other = fixture.new_player(Vector::new(150.0, 0.0));
    assert!(sharing(&mut fixture));
    fixture.ship_mut(other).craft.object.hostile = true;
    assert!(!sharing(&mut fixture));
    fixture.ship_mut(other).craft.object.hostile = false;
    fixture.ship_mut(other).craft.object.position.x = SIGHT_RANGE * 2.0;
    assert!(!sharing(&mut fixture));
}

#[cfg(test)]
#[test]
fn nearby_players_and_incoming_shots_keep_full_planning() {
    use crate::npc::sector::SectorNpcs;
    use crate::npc::test_support::Fixture;
    use crate::objects::projectile::Projectile;
    use crate::specs::Catalog;

    let catalog = Arc::new(Catalog::load().unwrap());
    let mut npcs = SectorNpcs::new(0, &catalog);
    let mut fixture = Fixture::new(Arc::clone(&catalog));
    let miner = fixture.new_player(Vector::ZERO);
    fixture.players.clear();
    let other = fixture.new_player(Vector::new(150.0, 0.0));
    let mut can_share = |fixture: &mut Fixture, busy| {
        npcs.access.shared_planning = busy;
        WorldAccess::new(fixture.context(), &mut npcs.access).share_planning(miner)
    };
    assert!(!can_share(&mut fixture, true));
    fixture.ship_mut(other).craft.object.position.x = SIGHT_RANGE * 2.0;
    assert!(!can_share(&mut fixture, false));
    for (x, allowed) in [(SIGHT_RANGE * 2.0, true), (150.0, false)] {
        let world = &mut fixture.running.world;
        let shot = Projectile::new(
            world.ids.entity(),
            "autogun",
            ObjectProperties {
                position: Vector::new(x, 0.0),
                velocity: Vector::new(-1000.0, 0.0),
                player_number: Some(6),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        world.add_entity(EntityKind::Projectile(Box::new(shot)), false);
        assert_eq!(can_share(&mut fixture, true), allowed);
    }
}
