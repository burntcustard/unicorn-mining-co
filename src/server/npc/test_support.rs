use std::collections::HashMap;
use std::sync::Arc;

use crate::npc::sector::{NpcPlayer, NpcWorld};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::ship_status::as_ship;
use crate::objects::item::Item;
use crate::objects::ship::Ship;
use crate::protocol::{InputFrame, SimulationEvent};
use crate::simulation::asteroid::{Asteroid, AsteroidProperties};
use crate::simulation::game_object::ObjectProperties;
use crate::simulation::polygon::ShapeOutline;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::update_world::WorldStepOptions;
use crate::simulation::world::{Entity, EntityKind, World};
use crate::specs::Catalog;
use crate::specs::Point;
use crate::utilities::vector::Vector;

pub(in crate::npc) struct Fixture {
    pub(in crate::npc) running: RunningWorld,
    pub(in crate::npc) regions: StreamingRegions<Entity>,
    pub(in crate::npc) players: Vec<NpcPlayer>,
    pub(in crate::npc) next_observer_id: i64,
    pub(in crate::npc) inputs: HashMap<i64, InputFrame>,
}

impl Fixture {
    pub(in crate::npc) fn new(catalog: Arc<Catalog>) -> Self {
        let mut regions = StreamingRegions::new(402, &catalog, None);
        regions.id_offset = 1_i64 << 34;
        Self {
            running: RunningWorld::new(402.0, catalog),
            regions,
            players: Vec::new(),
            next_observer_id: 1,
            inputs: HashMap::new(),
        }
    }

    pub(in crate::npc) fn new_player(&mut self, position: Vector) -> i64 {
        let observer_id = self.next_observer_id;
        self.next_observer_id += 1;
        let ship_id = self
            .running
            .world
            .spawn_player_ship(
                observer_id,
                "mustang",
                ObjectProperties {
                    position,
                    ..ObjectProperties::default()
                },
            )
            .unwrap();
        self.players.push(NpcPlayer {
            account: "local-user".to_owned(),
            display_name: "Prospector".to_owned(),
            observer_id,
            ship_id,
            ship_dead: false,
            connected: true,
            encounter_after: 0,
            in_sector: true,
        });
        ship_id
    }

    pub(in crate::npc) fn context(&mut self) -> NpcWorld<'_> {
        NpcWorld {
            running: &mut self.running,
            regions: &mut self.regions,
            players: &mut self.players,
            next_observer_id: &mut self.next_observer_id,
            inputs: &mut self.inputs,
        }
    }

    pub(in crate::npc) fn warm_up(&mut self) {
        self.running
            .update(WorldStepOptions::default(), &mut Vec::new());
    }

    pub(in crate::npc) fn step(&mut self) -> Vec<SimulationEvent> {
        let mut events = Vec::new();
        self.running.update(
            WorldStepOptions {
                inputs: Some(&self.inputs),
                ..Default::default()
            },
            &mut events,
        );
        events
    }

    pub(in crate::npc) fn ship(&self, id: i64) -> &Ship {
        self.running.world.entity(id).and_then(as_ship).unwrap()
    }

    pub(in crate::npc) fn ship_mut(&mut self, id: i64) -> &mut Ship {
        let EntityKind::Ship(ship) = &mut self.running.world.entity_mut(id).unwrap().model else {
            panic!("entity was not a ship")
        };
        ship
    }
}

pub(in crate::npc) fn shape_outline(points: Vec<Point>) -> ShapeOutline {
    ShapeOutline {
        points,
        edges: None,
    }
}

pub(in crate::npc) fn add_rock(world: &mut World, id: Option<i64>, properties: AsteroidProperties) {
    let id = id.unwrap_or_else(|| world.ids.entity());
    let rock = Asteroid::new(id, properties, &world.catalog, &mut world.outlines);
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
}

pub(in crate::npc) fn add_mined_gold(world: &mut World, id: i64, properties: ObjectProperties) {
    let mut item = Item::new(id, "gold", properties, &world.catalog).unwrap();
    item.object.mined = true;
    world.add_entity(EntityKind::Item(Box::new(item)), false);
}

pub(in crate::npc) fn ship_motion(catalog: &Catalog) -> ShipMotion {
    let mut id = -1;
    let mut ship = Ship::new_player(1, "courser", ObjectProperties::default(), catalog, || {
        id -= 1;
        id
    })
    .unwrap();
    ship.craft.launching = 0.0;
    ShipMotion::from_ship(&ship, catalog, 55.0)
}
