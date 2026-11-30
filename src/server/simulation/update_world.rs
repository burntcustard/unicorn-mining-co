use std::collections::HashMap;

use crate::protocol::{InputFrame, SimulationEvent};
use crate::specs::Simulation;

use super::update_tier::{MovementHandle, MovementSchedule, MovementWorld, UpdateEntities};

/// Entity IDs enter snapshots. Locally mounted objects use negative IDs.
#[derive(Clone, Copy, Debug)]
pub struct WorldIds {
    pub next_entity: i64,
    /// The most recently issued negative object ID.
    pub last_object: i64,
}

impl Default for WorldIds {
    fn default() -> Self {
        Self {
            next_entity: 1,
            last_object: 0,
        }
    }
}

impl WorldIds {
    pub fn record_entity(&mut self, id: i64) {
        self.next_entity = self.next_entity.max(id.saturating_add(1));
    }

    pub fn entity(&mut self) -> i64 {
        let id = self.next_entity;
        self.next_entity = id.wrapping_add(1);
        id
    }

    pub fn object(&mut self) -> i64 {
        self.last_object = self.last_object.wrapping_sub(1);
        self.last_object
    }
}

/// Gameplay owns entity handles and the collision state. All callbacks run on
/// the same world owner, enabling creation or removal during any phase.
pub trait SteppedWorld: MovementWorld {
    type Contact;

    fn tick(&self) -> u64;
    fn set_tick(&mut self, tick: u64);
    fn players_in_order(&self) -> impl Iterator<Item = (i64, Self::Entity)>;
    fn reset_biting(&mut self);
    fn capture_projectile_sweeps(&mut self);
    fn capture_collision_poses(&mut self);

    fn collide(
        &mut self,
        dt: f64,
        events: &mut Vec<SimulationEvent>,
        contacts: &mut Vec<Self::Contact>,
    );
    /// Iterate current projectiles, including those added during iteration.
    fn resolve_projectile_hits(&mut self, dt: f64, events: &mut Vec<SimulationEvent>);

    fn contact_owners(contact: &Self::Contact) -> [Option<Self::Entity>; 2];
    /// Return true when this is the first contact for an eligible handler.
    fn queue_contact(&mut self, entity: Self::Entity, contact: &Self::Contact) -> bool;
    fn handle_docking_contacts(
        &mut self,
        entity: Self::Entity,
        dt: f64,
        events: &mut Vec<SimulationEvent>,
    );
    fn handle_contacts(&mut self, entity: Self::Entity, dt: f64, events: &mut Vec<SimulationEvent>);
    fn clear_contacts(&mut self, entity: Self::Entity);
    fn round_motion(&mut self);
}

#[derive(Default)]
pub struct WorldStepOptions<'a> {
    /// Zero advances one tick.
    pub ticks: u64,
    pub duration: Option<f64>,
    pub inputs: Option<&'a HashMap<i64, InputFrame>>,
}

pub struct WorldStep<Entity, Contact> {
    movement: MovementSchedule<Entity>,
    player_ships: Vec<(i64, Entity)>,
    contacts: Vec<Contact>,
    contact_handlers: Vec<Entity>,
}

impl<Entity, Contact> Default for WorldStep<Entity, Contact> {
    fn default() -> Self {
        Self {
            movement: MovementSchedule::default(),
            player_ships: Vec::new(),
            contacts: Vec::new(),
            contact_handlers: Vec::new(),
        }
    }
}

impl<Entity: Copy, Contact> WorldStep<Entity, Contact> {
    pub fn update<W: SteppedWorld<Entity = Entity, Contact = Contact>>(
        &mut self,
        world: &mut W,
        rules: &Simulation,
        options: WorldStepOptions<'_>,
        events: &mut Vec<SimulationEvent>,
    ) {
        let ticks = options.ticks.max(1);
        let dt = options.duration.unwrap_or(rules.simulation_step);
        let tick = world.tick();
        events.clear();

        world.reset_biting();

        self.player_ships.clear();
        self.player_ships.extend(world.players_in_order());
        for &(player, ship) in &self.player_ships {
            if world.object(MovementHandle::by_id(ship)).is_some() && world.is_controlled_ship(ship)
            {
                let input = options
                    .inputs
                    .and_then(|inputs| inputs.get(&player))
                    .map(|frame| frame.input)
                    .unwrap_or_default();
                world.control(ship, input, events);
            }
        }

        world.capture_projectile_sweeps();
        world.capture_collision_poses();

        for index in 0..ticks {
            self.movement.update(
                world,
                rules,
                UpdateEntities {
                    entities: None,
                    tick: tick.wrapping_add(index),
                    duration: Some(dt / ticks as f64),
                    inputs: options.inputs,
                    input_offset: index as f64 * dt / ticks as f64,
                },
                events,
            );
        }

        self.contacts.clear();
        world.collide(dt, events, &mut self.contacts);
        world.resolve_projectile_hits(dt, events);
        self.contact_handlers.clear();
        for contact in &self.contacts {
            for entity in W::contact_owners(contact).into_iter().flatten() {
                if world.queue_contact(entity, contact) {
                    self.contact_handlers.push(entity);
                }
            }
        }

        // Settle docking before processing cargo pickup and drilling contacts.
        for &entity in &self.contact_handlers {
            world.handle_docking_contacts(entity, dt, events);
        }
        for &entity in &self.contact_handlers {
            world.handle_contacts(entity, dt, events);
        }
        for &entity in &self.contact_handlers {
            world.clear_contacts(entity);
        }

        world.round_motion();
        world.set_tick(tick.wrapping_add(ticks));
    }
}
