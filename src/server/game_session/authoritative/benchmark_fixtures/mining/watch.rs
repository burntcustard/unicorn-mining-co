use std::collections::BTreeMap;
use std::error::Error;

use serde_json::json;

use crate::game_session::authoritative::SectorRuntime;
use crate::protocol::{ServerControl, encode_server_control};
use crate::replication::snapshot_writer::{SnapshotMetadata, SnapshotWriter};
use crate::replication::{ObserverSelection, SelectOptions};
use crate::specs::{Catalog, Simulation};
use crate::utilities::vector::Vector;
use crate::websocket::FixtureSocket;

use super::{Evidence, MinerContact, RecordSink};
use crate::gameplay::collision_world::ColliderPart;

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DrillWork {
    hits: u32,
    damage: f64,
    last_tick: u64,
    last_position: Vector,
    last_segment: Option<usize>,
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OreBatch {
    released: usize,
    remaining_seams: usize,
    deferred_fragments: usize,
}

pub(super) struct MiningWatch<'a> {
    sink: &'a mut RecordSink<'a>,
    selection: ObserverSelection,
    writer: SnapshotWriter,
    rules: Simulation,
    progress: Option<[usize; 4]>,
    previous_activity: Option<&'static str>,
    previous_pickup_plan: Option<&'static str>,
    previous_light: bool,
    previous_evasion: bool,
    previous_terrain_turn_action: Option<&'static str>,
    previous_pickup_phase: Option<u64>,
    drill_work: BTreeMap<i64, DrillWork>,
    sample_rate: u64,
    ticks_per_second: u64,
}

impl<'a> MiningWatch<'a> {
    pub(super) fn new(
        catalog: &Catalog,
        sink: &'a mut RecordSink<'a>,
        samples_per_second: u32,
    ) -> Self {
        Self {
            sink,
            selection: ObserverSelection::new(true),
            writer: SnapshotWriter::default(),
            rules: catalog.simulation.clone(),
            progress: None,
            previous_activity: None,
            previous_pickup_plan: None,
            previous_light: false,
            previous_evasion: false,
            previous_terrain_turn_action: None,
            previous_pickup_phase: None,
            drill_work: BTreeMap::new(),
            sample_rate: u64::from(samples_per_second),
            ticks_per_second: (1.0 / catalog.simulation.simulation_step).round().max(1.0) as u64,
        }
    }

    pub(super) fn frame(
        &mut self,
        tick: u64,
        socket: &mut FixtureSocket,
        sector: &mut SectorRuntime,
        home_id: i64,
        observer_ship: i64,
    ) -> Result<(), Box<dyn Error>> {
        // Forward the actual player's Welcome, chat and world sounds. The watch
        // has its own ordered snapshot history, so it needs no client receipts.
        let mut written = Ok(());
        socket.drain(|packet| {
            if written.is_ok() && packet.starts_with(b"UC") {
                written = (self.sink)(1, tick, packet);
            }
        });
        written?;
        sector.prepare_replication();
        let focus = sector
            .npcs
            .benchmark_miner(home_id)
            .map_or(observer_ship, |miner| miner.ship_id);
        let world = &mut sector.running.world;
        let catalog = world.catalog.clone();
        if tick == 0 {
            let profile = encode_server_control(
                &ServerControl::Profile {
                    display_name: "Observer",
                },
                &catalog.protocol,
            )?;
            (self.sink)(1, tick, &profile)?;
        }
        let position = |id| {
            world
                .entity(id)
                .map(|entity| entity.model.object().position)
        };
        let observer = position(observer_ship).unwrap_or(Vector::ZERO);
        let center = position(focus).unwrap_or(observer);
        // Retain the real local player even when the miner prospects far from
        // home. Only packet selection uses this range and camera center.
        let distance = center.distance(observer).ceil() + 1.0;
        let range = catalog.simulation.replication;
        self.rules.replication.entity_load = distance.max(range.entity_load);
        self.rules.replication.entity_unload = distance.max(range.entity_unload);
        let selection = self.selection.select(
            &mut sector.view,
            &self.rules,
            SelectOptions {
                tick: world.tick,
                load: tick == 0,
                players: world.players.len(),
                position: center,
                owned: focus,
                force_update: &[focus],
            },
        );
        let packet = self.writer.encode(
            selection,
            SnapshotMetadata {
                load: tick == 0,
                tick: world.tick,
                next_entity_id: world.ids.next_entity as u64,
                ..Default::default()
            },
            &mut sector.batch,
            &catalog.protocol,
            world,
        )?;
        (self.sink)(1, tick, packet)?;
        Ok(())
    }

    pub(super) fn sample(
        &mut self,
        tick: u64,
        pilot: &super::Controller,
        ship: &super::Ship,
        sector: &SectorRuntime,
        input: Option<crate::protocol::Input>,
        events: &[super::SimulationEvent],
    ) -> Result<(), Box<dyn Error>> {
        let world = &sector.running.world;
        let id = pilot.ship_id;
        let target_id = pilot.state.target_id;
        let contacts: Vec<_> = events
            .iter()
            .filter_map(|event| MinerContact::from_event(event, id, world, events))
            .filter(|contact| contact.damage > 0.0 || contact.kind == Some("item"))
            .collect();
        let mut released = Vec::new();
        let mut release_sources = BTreeMap::new();
        let mut collected = Vec::new();
        let mut drill_hits = Vec::new();
        for event in events {
            match *event {
                super::SimulationEvent::ItemMined {
                    by,
                    item_id,
                    source_id,
                    ..
                } if by == pilot.observer_id => {
                    released.push(item_id);
                    release_sources.insert(item_id, source_id);
                }
                super::SimulationEvent::ItemCollected { by, item_id, .. }
                    if by == pilot.observer_id =>
                {
                    collected.push(item_id);
                }
                super::SimulationEvent::DrillDamage {
                    by,
                    target_id,
                    damage,
                    asteroid_segment,
                    position,
                    ..
                } if by == pilot.observer_id && damage > 0.0 => {
                    drill_hits.push(target_id);
                    let work = self.drill_work.entry(target_id).or_default();
                    work.hits += 1;
                    work.damage += damage;
                    work.last_tick = world.tick;
                    work.last_position = position;
                    work.last_segment = asteroid_segment;
                }
                _ => {}
            }
        }
        let same_activity = self.previous_activity.replace(ship.npc_state) == Some(ship.npc_state);
        let same_pickup_plan = std::mem::replace(&mut self.previous_pickup_plan, pilot.pickup_plan)
            == pilot.pickup_plan;
        let light = input.is_some_and(|input| input.search_light);
        let same_light = std::mem::replace(&mut self.previous_light, light) == light;
        let evading = pilot.evading_fire();
        let same_evasion = std::mem::replace(&mut self.previous_evasion, evading) == evading;
        let terrain_turn_action = pilot.terrain_turn_action();
        let same_terrain_turn =
            std::mem::replace(&mut self.previous_terrain_turn_action, terrain_turn_action)
                == terrain_turn_action;
        let pickup_forecast = pilot.pickup_forecast();
        let pickup_phase = pickup_forecast.and_then(|forecast| forecast.next_phase_tick);
        let same_pickup_phase =
            std::mem::replace(&mut self.previous_pickup_phase, pickup_phase) == pickup_phase;
        let projectile_forecast = pilot.projectile_forecast();
        let object = &ship.craft.object;
        let mut nearby_shots = Vec::new();
        if pilot.state.activity == crate::npc::miner::Activity::Returning {
            nearby_shots.extend(world.entities().filter_map(|entity| {
                let crate::simulation::world::EntityKind::Projectile(shot) = &entity.model else {
                    return None;
                };
                let projectile = &shot.object;
                (!projectile.dead
                    && projectile.position.distance_squared(object.position) <= 1200.0_f64.powi(2))
                .then(|| {
                    json!({
                        "id": projectile.id,
                        "by": projectile.player_number,
                        "position": projectile.position,
                        "velocity": projectile.velocity,
                        "radius": projectile.radius,
                        "health": projectile.health,
                    })
                })
            }));
        }
        let samples = |tick: u64| tick * self.sample_rate / self.ticks_per_second;
        let regular_sample = samples(tick) != samples(tick.saturating_sub(1));
        if same_activity
            && same_pickup_plan
            && same_light
            && same_evasion
            && same_terrain_turn
            && same_pickup_phase
            && !regular_sample
            && nearby_shots.is_empty()
            && projectile_forecast.is_none()
            && contacts.is_empty()
            && released.is_empty()
            && collected.is_empty()
        {
            return Ok(());
        }
        let poses: Vec<_> = world
            .entities()
            .map(|e| e.model.object())
            .filter(|body| {
                !body.dead
                    && body.position.distance(object.position)
                        <= self.rules.replication.entity_load + body.radius
            })
            .map(|body| (body.id, body.position.x, body.position.y, body.rotation))
            .collect();
        let describe = |id| {
            world.entity(id).map(|e| {
                let o = e.model.object();
                let (source, coverage) = match &e.model {
                    crate::simulation::world::EntityKind::Asteroid(rock) => (
                        Some(rock.source_id),
                        if pilot.state.activity == crate::npc::miner::Activity::Scanning {
                            pilot.survey_progress(rock)
                        } else {
                            None
                        },
                    ),
                    _ => (None, None),
                };
                json!({
                    "id": id,
                    "asteroidSource": source,
                    "surveyCoverage": coverage,
                    "kind": o.kind,
                    "position": o.position,
                    "velocity": o.velocity,
                    "motionParent": o.local_movement.parent,
                    "rotation": o.rotation,
                    "spin": o.spin,
                    "radius": o.radius,
                    "saleValue": o.item.then_some(o.price),
                })
            })
        };
        let approach = pilot.decision.and_then(|(_, id)| describe(id));
        let objective = match pilot.state.activity {
            crate::npc::miner::Activity::Scanning => approach.clone(),
            crate::npc::miner::Activity::Returning => describe(pilot.state.home_id),
            _ => target_id.and_then(describe),
        };
        let mut horn = None;
        if matches!(
            pilot.state.activity,
            crate::npc::miner::Activity::Clearing | crate::npc::miner::Activity::Mining
        ) {
            ship.craft.with_hitboxes(|hitboxes| {
                horn = hitboxes
                    .iter()
                    .find(|hitbox| matches!(hitbox.user_data.part, ColliderPart::DrillTip { .. }))
                    .map(|hitbox| {
                        json!({
                            "position": hitbox.pose.position,
                            "radius": hitbox.radius,
                            "active": ship.craft.module_active("hornDrill"),
                        })
                    });
            });
        }
        let mut hatch_colliders = Vec::new();
        if matches!(
            pilot.state.activity,
            crate::npc::miner::Activity::Collecting | crate::npc::miner::Activity::Clearing
        ) {
            ship.craft.with_hitboxes(|hitboxes| {
                hatch_colliders.extend(hitboxes.iter().filter_map(|hitbox| {
                    let ColliderPart::Module { mount, model_part } = hitbox.user_data.part else {
                        return None;
                    };
                    let module = ship.craft.mounts.get(mount)?.module.as_ref()?;
                    (module.spec.behavior == "cargoHatch").then(|| {
                        json!({
                            "mount": mount,
                            "modelPart": model_part,
                            "position": hitbox.pose.position,
                            "rotation": hitbox.pose.rotation,
                            "radius": hitbox.radius,
                            "enabled": hitbox.collides,
                            "physical": hitbox.physical,
                            "catches": hitbox.catches,
                        })
                    })
                }));
            });
        }
        let surveying = input.is_some_and(|input| input.search_light)
            || pilot.state.activity == crate::npc::miner::Activity::Scanning;
        let surveyed_rocks: Vec<_> = world
            .entities()
            .filter_map(|entity| {
                let crate::simulation::world::EntityKind::Asteroid(rock) = &entity.model else {
                    return None;
                };
                let reach = world.catalog.module_specs["searchLight"].reach + object.radius;
                if !surveying
                    || rock.object.dead
                    || rock.exposed_contents()
                    || rock.object.position.distance_squared(object.position)
                        > (reach + rock.object.radius).powi(2)
                {
                    return None;
                }
                let coverage = pilot.survey_progress(rock)?;
                (coverage[0] > 0).then(|| {
                    json!({
                        "id": rock.object.id,
                        "source": rock.source_id,
                        "coverage": coverage,
                    })
                })
            })
            .collect();
        let work_plan = pilot.recorded_work_plan();
        let ore_target = target_id
            .or_else(|| work_plan["releasedSite"].as_i64())
            .and_then(|id| world.entity(id))
            .map(|entity| entity.model.object())
            .filter(|item| {
                item.item
                    && item.position.distance_squared(object.position)
                        < (object.radius * 20.0).powi(2)
            });
        let working_pickup = matches!(
            pilot.state.activity,
            crate::npc::miner::Activity::Clearing | crate::npc::miner::Activity::Collecting
        );
        let rock_detail_reach = object.radius
            * match pilot.state.activity {
                // The pilot can see obstacles past the edge of the camera.
                crate::npc::miner::Activity::Returning => 20.0,
                // Keep the terrain around alternate hatches, viewpoints and
                // cutting approaches, including when no item is targeted.
                _ if working_pickup || work_plan["oreStage"].is_object() => 12.0,
                _ => 3.0,
            };
        let nearby_rocks = match pilot.state.activity {
            crate::npc::miner::Activity::Clearing
            | crate::npc::miner::Activity::Collecting
            | crate::npc::miner::Activity::Mining
            | crate::npc::miner::Activity::Returning
            | crate::npc::miner::Activity::Scanning => world
                .entities()
                .filter_map(|entity| match &entity.model {
                    crate::simulation::world::EntityKind::Asteroid(rock)
                        if !rock.object.dead
                            && (object.position.distance_squared(rock.object.position)
                                <= (rock.object.radius + rock_detail_reach).powi(2)
                                || ore_target.is_some_and(|item| {
                                    item.position.distance_squared(rock.object.position)
                                        <= (rock.object.radius + object.radius * 5.0).powi(2)
                                })) =>
                    {
                        Some(json!({
                            "id": rock.object.id,
                            "source": rock.source_id,
                            "sourceOffset": rock.source_offset,
                            "position": rock.object.position,
                            "velocity": rock.object.velocity,
                            "rotation": rock.object.rotation,
                            "spin": rock.object.spin,
                            "radius": rock.object.radius,
                            "mass": rock.object.mass,
                            "angularDrag": rock.object.angular_drag,
                            "decay": rock.object.decay,
                            "health": rock.object.health,
                            "outline": rock.outline().points,
                            "observedSeams": pilot.recorded_seams(rock, &world.catalog)
                                .map(|(local, resources)| json!({ "local": local, "resources": resources }))
                                .collect::<Vec<_>>(),
                            "segments": rock.segments().map(|parts| parts.iter().map(|part| json!({
                                "outline": part.outline.points,
                                "health": part.health,
                                "maxHealth": part.max_health,
                                "mass": part.mass,
                            })).collect::<Vec<_>>()),
                        }))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let nearby_craft: Vec<_> = world
            .entities()
            .filter_map(|entity| {
                let crate::simulation::world::EntityKind::Ship(ship) = &entity.model else {
                    return None;
                };
                let other = &ship.craft.object;
                (!other.dead
                    && other.id != id
                    && other.position.distance_squared(object.position) <= 1_000.0_f64.powi(2))
                .then(|| {
                    json!({
                        "id": other.id,
                        "kind": other.kind,
                        "name": other.name,
                        "pilot": other.player_number,
                        "position": other.position,
                        "velocity": other.velocity,
                        "rotation": other.rotation,
                        "spin": other.spin,
                        "thrust": ship.forward,
                        "turn": ship.turn,
                        "activity": ship.npc_state,
                    })
                })
            })
            .collect();
        let pirate = sector
            .npcs
            .benchmark_mining_encounter(id)
            .map(|(id, state)| {
                let position = world
                    .entity(id)
                    .map(|entity| entity.model.object().position);
                json!({
                    "id": id,
                    "activity": state.activity,
                    "spawnedAt": state.spawned_at,
                    "position": position,
                    "distance": position.map(|position| position.distance(object.position)),
                    "hasSight": state.victim_visible,
                    "destination": state.destination,
                })
            });
        let mut batches = BTreeMap::<i64, OreBatch>::new();
        for source in pilot.waiting_batches() {
            batches.entry(source).or_default().released += 1;
        }
        if !batches.is_empty() {
            let now = world.tick as f64 * self.rules.simulation_step;
            for entity in world.entities() {
                if let crate::simulation::world::EntityKind::Asteroid(rock) = &entity.model
                    && !rock.object.dead
                    && let Some(batch) = batches.get_mut(&rock.source_id)
                {
                    let (seams, deferred) = pilot.batch_fragment_status(rock, &world.catalog, now);
                    batch.remaining_seams += seams;
                    batch.deferred_fragments += usize::from(deferred);
                }
            }
        }
        let loose_ore_reach = object.radius * if working_pickup { 12.0 } else { 9.0 };
        let mut loose_ore: Vec<_> = pilot
            .released_ore()
            .filter_map(|(id, source, last_seen)| {
                let item = world.entity(id)?.model.object();
                (!item.dead
                    && !item.buried
                    && object.position.distance_squared(item.position) <= loose_ore_reach.powi(2))
                .then(|| {
                    (
                        id,
                        json!({
                            "id": id,
                            "source": source,
                            "lastSeen": last_seen,
                            "position": item.position,
                            "velocity": item.velocity,
                            "saleValue": item.price,
                        }),
                    )
                })
            })
            .collect();
        loose_ore.sort_unstable_by_key(|(id, _)| *id);
        let loose_ore: Vec<_> = loose_ore.into_iter().map(|(_, item)| item).collect();
        let mut sample = json!({
            "worldTick": world.tick,
            "poses": poses,
            "seconds": tick as f64 * self.rules.simulation_step,
            "activity": ship.npc_state,
            "ship": id,
            "position": object.position,
            "velocity": object.velocity,
            "motionParent": object.local_movement.parent,
            "rotation": object.rotation,
            "spin": object.spin,
            "input": input.unwrap_or_default(),
            "nominalControls": pilot.nominal_controls(),
            "assistedCutApproach": pilot.assisted_cut_approach(),
            "terrainTurnAction": terrain_turn_action,
            "horn": horn,
            "drillHits": drill_hits,
            "drillWork": std::mem::take(&mut self.drill_work),
            "released": released,
            "releaseSources": release_sources,
            "waitingBatches": batches,
            "collected": collected,
            "cargoDemanded": pilot.state.cargo_demanded,
            "pirate": pirate,
            "pirateEligibleTick": pilot.state.encounter_after,
            "evadingFire": evading,
            "projectileForecast": projectile_forecast,
            "nearbyShots": nearby_shots,
            "target": objective,
            "oreSeam": target_id.and_then(|id| world.entity(id)).and_then(|entity| {
                if let crate::simulation::world::EntityKind::Asteroid(rock) = &entity.model {
                    pilot.observed_seam(rock)
                } else {
                    None
                }
            }),
            "waypoint": pilot.decision.map(|(point,_)| point),
            "route": pilot.route_waypoint(),
            "pickupForecast": pickup_forecast,
            "pickupPlan": pilot.pickup_plan,
            "approachObject": approach,
            "nearbyRocks": nearby_rocks,
            "surveyedRocks": surveyed_rocks,
            "nearbyCraft": nearby_craft,
            "cargo": ship.craft.cargo_contents.len(),
            "cargoSpace": ship.cargo_space,
            "minedCargoValue": ship.mined_cargo_value(),
            "contacts": contacts
        });
        sample["shipMotion"] = json!({
            "thrust": ship.forward,
            "turn": ship.turn,
            "mass": object.mass,
            "fuel": ship.fuel,
        });
        sample["cargoHatches"] = json!(
            ship.craft
                .mounts
                .iter()
                .enumerate()
                .filter_map(|(mount, socket)| {
                    let module = socket.module.as_ref()?;
                    (module.spec.behavior == "cargoHatch").then(|| {
                        json!({
                            "mount": mount,
                            "parts": module.parts.iter().map(|part| {
                                [part.active, part.activation_progress]
                            }).collect::<Vec<_>>(),
                        })
                    })
                },)
                .collect::<Vec<_>>()
        );
        sample["nearbyOre"] = json!(loose_ore);
        sample["hatchColliders"] = json!(hatch_colliders);
        sample["workPlan"] = work_plan;
        (self.sink)(4, tick, &serde_json::to_vec(&sample)?)?;
        Ok(())
    }

    pub(super) fn progress(
        &mut self,
        tick: u64,
        score: &Evidence,
        net: f64,
        repair_cost: f64,
        repair_count: u64,
    ) -> Result<(), Box<dyn Error>> {
        let counts = [
            score.mined.len(),
            score.pickups.len(),
            score.sold.len(),
            score.launches,
        ];
        let seconds = tick as f64 * self.rules.simulation_step;
        if self.progress != Some(counts)
            || tick.is_multiple_of((1.0 / self.rules.simulation_step).round() as u64)
        {
            let [mined, collected, sold, trip] = counts;
            let rate = if seconds > 0.0 {
                net * 60.0 / seconds
            } else {
                0.0
            };
            let update = json!({
                "trip": trip,
                "mined": mined,
                "collected": collected,
                "sold": sold,
                "repairCost": repair_cost,
                "repairCount": repair_count,
                "netUnicreditsPerMinute": rate,
                "targetNetUnicreditsPerMinute": super::TARGET_NET_UNICREDITS_PER_MINUTE,
            });
            (self.sink)(3, tick, &serde_json::to_vec(&update)?)?;
            self.progress = Some(counts);
        }
        Ok(())
    }
}
