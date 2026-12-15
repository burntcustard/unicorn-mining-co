use crate::simulation::game_object::{GameObject, ObjectProperties};
use crate::simulation::geometry::{direction_of, rotate_point};
use crate::specs::Catalog;

use super::craft::CargoObject;
use super::craft_damage::CraftSpawn;
use super::item::Item;
use super::ship::Ship;

impl CargoObject {
    /// Cargo leaves a hatch and a destroyed hull in the same physical form.
    pub(super) fn into_spawn(
        self,
        catalog: &Catalog,
        mut next_id: impl FnMut() -> i64,
        launch: impl FnOnce(&mut GameObject),
    ) -> CraftSpawn {
        match self {
            Self::Item(mut item) => {
                if item.object.id < 0 {
                    item.object.id = next_id();
                }
                item.object.dead = false;
                item.object.local_movement = Default::default();
                launch(&mut item.object);
                CraftSpawn::Item(item)
            }
            Self::Module(mut module) => {
                // Use the parts crate for pickup and rendering. Keep the actual
                // module (including paint and cooldowns) inside for collection.
                module.id = next_id();
                let mut object = Item::new(
                    module.id,
                    "parts",
                    ObjectProperties {
                        name: Some(module.spec.name.clone()),
                        ..Default::default()
                    },
                    catalog,
                )
                .expect("parts crate")
                .object;
                object.price = module.spec.price;
                launch(&mut object);
                CraftSpawn::Module {
                    object: Box::new(object),
                    module,
                }
            }
        }
    }
}

impl Ship {
    pub fn releasing_cargo(&self) -> bool {
        self.releasing_cargo
    }

    pub fn cancel_cargo_release(&mut self) {
        self.cargo_release_held = false;
        self.releasing_cargo = false;
        self.cargo_release_time = 0.0;
    }

    pub fn mined_cargo_value(&self) -> f64 {
        self.craft
            .cargo_contents
            .iter()
            .filter_map(|object| match object {
                CargoObject::Item(item)
                    if item.object.mined && item.rounds.is_none() && item.object.price > 0.0 =>
                {
                    Some(item.object.price)
                }
                _ => None,
            })
            .sum()
    }

    pub fn cargo_release(&mut self) {
        if self.craft.object.dead
            || self.craft.docked_to.is_some()
            || self.craft.transit_time != 0.0
            || self.releasing_cargo
        {
            return;
        }
        self.craft.set_module_active("cargoHatch", true);
        if self.craft.module_active("cargoHatch") && !self.craft.cargo_contents.is_empty() {
            self.releasing_cargo = true;
            self.cargo_release_time = 0.0;
        }
    }

    pub fn update_cargo_release(
        &mut self,
        duration: f64,
        tick: u64,
        catalog: &Catalog,
        next_entity_id: impl FnMut() -> i64,
    ) -> Option<CraftSpawn> {
        if self.craft.object.dead
            || self.craft.docked_to.is_some()
            || self.craft.transit_time != 0.0
        {
            self.cancel_cargo_release();
            return None;
        }

        if !self.releasing_cargo {
            if !self.cargo_release_held {
                return None;
            }
            self.cargo_release();
            if !self.releasing_cargo {
                return None;
            }
        }
        self.cargo_release_time -= duration;
        if self.cargo_release_time > 1e-9 {
            return None;
        }

        if self.craft.cargo_contents.is_empty() {
            self.releasing_cargo = false;
            return None;
        }
        let mut hatches = smallvec::SmallVec::<[_; 4]>::new();
        for mount in &self.craft.mounts {
            if !self.craft.hulls[mount.hull].present || mount.health < 1.0 {
                continue;
            }
            let Some(module) = &mount.module else {
                continue;
            };
            if module.spec.behavior != "cargoHatch" {
                continue;
            }
            for (index, (part, model)) in module.parts.iter().zip(&module.spec.model).enumerate() {
                if model.catches && part.active != 0.0 && part.activation_progress >= 1.0 {
                    hatches.push((
                        module.spec.z_index.unwrap_or(crate::specs::HULL_Z_INDEX),
                        module.fitted_order,
                        index,
                        part.position,
                    ));
                }
            }
        }
        if hatches.is_empty() {
            return None;
        }

        hatches.sort_unstable_by_key(|&(z, order, index, _)| (z, order, index));
        let mount_position = hatches[self.cargo_release_hatch % hatches.len()].3;
        self.cargo_release_hatch = self.cargo_release_hatch.wrapping_add(1);
        let cargo = self.craft.cargo_contents.remove(0);
        let ship = &self.craft.object;
        let direction = direction_of(ship.rotation);
        let position = ship.position + rotate_point(mount_position, ship.rotation);
        self.cargo_release_time = 0.5;
        Some(cargo.into_spawn(catalog, next_entity_id, |object| {
            object.position = position.add_scaled(direction, object.radius + 2.0);
            object.velocity = ship.velocity.add_scaled(direction, 35.0);
            object.dropped_by = ship.player_number;
            object.pickup_after =
                tick.wrapping_add((3.0 / catalog.simulation.simulation_step) as u64);
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use crate::objects::craft::InstalledModule;
    use crate::protocol::{Input, InputFrame, SimulationEvent};
    use crate::simulation::running_world::RunningWorld;
    use crate::simulation::update_world::WorldStepOptions;
    use crate::simulation::world::EntityKind;
    use crate::utilities::vector::Vector;

    use super::*;

    #[test]
    fn release_preserves_hold_order_and_alternates_throats()
    -> Result<(), crate::specs::CatalogError> {
        let catalog = Catalog::load()?;
        let mut next_module = 0;
        let mut ship = Ship::new_player(
            1,
            "mustang",
            ObjectProperties {
                player_number: Some(9),
                velocity: Vector::new(2.0, -1.0),
                ..ObjectProperties::default()
            },
            &catalog,
            || {
                next_module -= 1;
                next_module
            },
        )
        .expect("stock ship");
        let mut ammo =
            Item::new(4, "autogunAmmo", ObjectProperties::default(), &catalog).expect("stock ammo");
        ammo.rounds = Some(1);
        ship.craft
            .cargo_contents
            .push(CargoObject::Item(Box::new(ammo)));
        let mut delivery = Item::new(8, "diamond", ObjectProperties::default(), &catalog).unwrap();
        delivery.dispatch_owner = Some("courier".into());
        delivery.object.dead = true;
        let gold = Item::new(-50, "gold", ObjectProperties::default(), &catalog).unwrap();
        ship.craft.cargo_contents.extend([
            CargoObject::Item(Box::new(delivery)),
            CargoObject::Item(Box::new(gold)),
        ]);

        let mut events = Vec::new();
        ship.control(
            Input {
                cargo_release: true,
                ..Input::default()
            },
            None,
            &mut events,
        );
        assert_eq!(
            events,
            [SimulationEvent::ModuleChanged {
                module: "cargoHatch".into(),
                player_number: 9,
                active: true
            }]
        );
        assert!(
            ship.update_cargo_release(0.01, 40, &catalog, || 100)
                .is_none()
        );
        ship.craft.update_modules(5.0, 1.0, Some(40));
        let Some(CraftSpawn::Item(first)) = ship.update_cargo_release(0.01, 40, &catalog, || 100)
        else {
            panic!("expected partial ammo");
        };
        assert_eq!(first.object.id, 4);
        assert_eq!(first.rounds, Some(1));
        assert_eq!(first.object.velocity, Vector::new(37.0, -1.0));
        assert_eq!(first.object.dropped_by, Some(9));
        assert_eq!(first.object.pickup_after, 130);

        assert!(
            ship.update_cargo_release(0.49, 41, &catalog, || 100)
                .is_none()
        );
        let Some(CraftSpawn::Item(second)) = ship.update_cargo_release(0.01, 42, &catalog, || 100)
        else {
            panic!("expected dispatch");
        };
        assert_eq!(second.object.id, 8);
        assert!(!second.object.dead);
        assert_eq!(second.dispatch_owner.as_deref(), Some("courier"));
        assert_ne!(first.object.position.y, second.object.position.y);
        let Some(CraftSpawn::Item(third)) = ship.update_cargo_release(0.5, 43, &catalog, || 100)
        else {
            panic!("expected gold");
        };
        assert_eq!(third.object.id, 100);
        assert!(ship.craft.cargo_contents.is_empty());
        assert!(
            ship.update_cargo_release(0.5, 44, &catalog, || 101)
                .is_none()
        );
        assert!(!ship.releasing_cargo());

        let mut running = RunningWorld::new(25.0, Arc::new(catalog));
        running.world.tick = first.object.pickup_after;
        running
            .world
            .add_entity(EntityKind::Ship(Box::new(ship)), false);
        running.world.add_entity(EntityKind::Item(first), false);
        running.collect(1, 4, &mut events);
        let craft = running.world.entity(1).unwrap().model.craft().unwrap();
        let [CargoObject::Item(ammo)] = craft.cargo_contents.as_slice() else {
            panic!("expected recovered ammo");
        };
        assert_eq!(ammo.object.id, 4);
        assert_eq!(ammo.rounds, Some(1));
        Ok(())
    }

    #[test]
    fn collecting_a_world_message_leaves_no_cargo_to_release() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut running = RunningWorld::new(25.0, Arc::clone(&catalog));
        let id = running
            .world
            .spawn_player_ship(1, "mustang", ObjectProperties::default())
            .unwrap();
        let message = Item::new(
            running.world.ids.entity(),
            "message",
            ObjectProperties {
                message: Some("Coordinates".into()),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        let message_id = message.object.id;
        running
            .world
            .add_entity(EntityKind::Item(Box::new(message)), false);
        let EntityKind::Ship(ship) = &mut running.world.entity_mut(id).unwrap().model else {
            unreachable!()
        };
        ship.craft.set_module_active("cargoHatch", true);
        ship.cargo_space = 0;
        let mut events = Vec::new();
        running.collect(id, message_id, &mut events);
        assert!(running.world.entity(message_id).is_none());
        assert!(
            matches!(events.as_slice(), [SimulationEvent::ItemCollected { message: Some(text), .. }] if text == "Coordinates")
        );
        let EntityKind::Ship(ship) = &mut running.world.entity_mut(id).unwrap().model else {
            unreachable!()
        };
        assert!(ship.craft.cargo_contents.is_empty());
        ship.cargo_release();
        assert!(!ship.releasing_cargo());
    }

    #[test]
    fn a_spare_module_can_be_released_and_recovered() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut running = RunningWorld::new(25.0, Arc::clone(&catalog));
        let ship_id = running
            .world
            .spawn_player_ship(1, "mustang", ObjectProperties::default())
            .unwrap();
        let mut module = InstalledModule::new(
            running.world.ids.object(),
            "thrustBooster".into(),
            Arc::clone(&catalog.module_specs["thrustBooster"]),
        );
        module.charge_cooldown = 1.25;
        let EntityKind::Ship(ship) = &mut running.world.entity_mut(ship_id).unwrap().model else {
            unreachable!()
        };
        ship.craft.cargo_contents.push(CargoObject::Module(module));
        ship.craft.set_module_active("cargoHatch", true);
        ship.craft.update_modules(5.0, 1.0, Some(0));
        let inputs = HashMap::from([(
            1,
            InputFrame {
                input: Input {
                    cargo_release: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )]);
        let id = running.world.ids.next_entity;
        let mut events = Vec::new();
        running.update(
            WorldStepOptions {
                inputs: Some(&inputs),
                ..Default::default()
            },
            &mut events,
        );
        let EntityKind::Module { object, module } = &running.world.entity(id).unwrap().model else {
            panic!("expected a loose module");
        };
        assert_eq!(module.id, id);
        assert!(object.item && object.hitbox().is_some());
        assert_eq!(object.resource, Some(catalog.item_specs["parts"].resource));
        assert_eq!(object.name, module.spec.name);
        let pickup = object.pickup_after;
        running.collect(ship_id, id, &mut events);
        assert!(running.world.entity(id).is_some());
        running.world.tick = pickup;
        running.collect(ship_id, id, &mut events);
        assert!(running.world.entity(id).is_none());
        let craft = running
            .world
            .entity(ship_id)
            .unwrap()
            .model
            .craft()
            .unwrap();
        let [CargoObject::Module(recovered)] = craft.cargo_contents.as_slice() else {
            panic!("expected the module back in the hold");
        };
        assert_eq!(recovered.id, id);
        assert_eq!(recovered.definition_id, "thrustBooster");
        assert_eq!(recovered.charge_cooldown, 1.25);
    }
}
