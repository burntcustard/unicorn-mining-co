use std::{error::Error, io, sync::Arc};

use serde_json::json;
use unicorn_mining_server::objects::craft::{CargoObject, InstalledModule};
use unicorn_mining_server::objects::item::Item;
use unicorn_mining_server::objects::modules::WeaponTarget;
use unicorn_mining_server::objects::ship::Ship;
use unicorn_mining_server::simulation::asteroid::{Asteroid, AsteroidProperties};
use unicorn_mining_server::simulation::game_object::ObjectProperties;
use unicorn_mining_server::simulation::geometry::rotate_point;
use unicorn_mining_server::simulation::world::{EntityKind, World};
use unicorn_mining_server::test_fixtures::{
    FixtureReplication, illuminated_segments, load_example_catalog, update_ship_modules,
};
use unicorn_mining_server::utilities::vector::Vector;

fn ship(world: &mut World, id: i64) -> &mut Ship {
    let EntityKind::Ship(ship) = &mut world.entity_mut(id).expect("spawned ship").model else {
        panic!("fixture entity is not a ship");
    };
    ship
}

fn main() -> Result<(), Box<dyn Error>> {
    let catalog = Arc::new(load_example_catalog()?);
    let mut world = World::new(25.0, Arc::clone(&catalog));
    let target_position = Vector::new(430.0, 100.0);
    let observer = world
        .spawn_player_ship(
            1,
            "mustang",
            ObjectProperties {
                position: target_position,
                ..ObjectProperties::default()
            },
        )
        .expect("stock observer ship");
    let remote_id = world
        .spawn_player_ship(
            2,
            "mustang",
            ObjectProperties {
                position: Vector::new(100.0, 100.0),
                ..ObjectProperties::default()
            },
        )
        .expect("stock remote ship");
    let spec = &catalog.module_specs["laser"];
    let beam = InstalledModule::new(world.ids.object(), "laser".into(), Arc::clone(spec));
    let remote = ship(&mut world, remote_id);
    let mount = remote
        .craft
        .mounts
        .iter()
        .position(|mount| mount.accepts("laser"))
        .expect("stock Mustang has a laser mount");
    if let Some(displaced) = remote.fit(mount, Some(beam)) {
        remote
            .craft
            .cargo_contents
            .push(CargoObject::Module(displaced));
    }
    remote.craft.set_module_active("laser", true);
    update_ship_modules(remote, spec.activation_duration);

    let mut replica = FixtureReplication::new();
    let mut packets = vec![replica.packet(&mut world, observer, true)?];
    for firing in [true, false, true] {
        let remote = ship(&mut world, remote_id);
        remote.firing = firing;
        remote.update_weapon_aim(
            1.0,
            firing.then_some(WeaponTarget {
                position: target_position,
                velocity: Vector::ZERO,
            }),
        );
        world.tick += 1;
        packets.push(replica.packet(&mut world, observer, false)?);
    }
    let join = FixtureReplication::new().packet(&mut world, observer, true)?;
    let remote = ship(&mut world, remote_id);
    remote.craft.set_module_active("laser", false);
    remote.update_weapon_aim(1.0, None);
    world.tick += 1;
    packets.push(replica.packet(&mut world, observer, false)?);

    let mut scans = Vec::new();
    let rock_id = world.ids.entity();
    let rock = Asteroid::new(
        rock_id,
        AsteroidProperties {
            object: ObjectProperties {
                radius: Some(54.0),
                ..Default::default()
            },
            contents: vec![0, 1, 2, 0, 2],
            ..Default::default()
        },
        &catalog,
        &mut Default::default(),
    );
    world.add_entity(EntityKind::Asteroid(Box::new(rock)), false);
    let position = ship(&mut world, remote_id).craft.object.position;
    ship(&mut world, remote_id)
        .craft
        .set_module_active("searchLight", true);
    update_ship_modules(ship(&mut world, remote_id), 1.0);
    for (i, blocker) in [
        "clear",
        "diamond",
        "amethyst",
        "hull-shadow",
        "partial",
        "clear",
    ]
    .into_iter()
    .enumerate()
    {
        let angle = 0.37 * i as f64;
        let at = |x, y| position + rotate_point(Vector::new(x, y), angle);
        ship(&mut world, remote_id).craft.object.rotation = angle;
        ship(&mut world, observer).craft.object.position = if blocker == "hull-shadow" {
            at(82.0, 0.0)
        } else {
            at(-92.0, 0.0)
        };
        let object = world.entity_mut(rock_id).unwrap().model.object_mut();
        object.position = at(273.0, if i == 5 { 39.0 } else { 0.0 });
        object.rotation = -0.29 * i as f64;
        let item_id = world.ids.entity();
        if matches!(blocker, "diamond" | "amethyst" | "partial") {
            let item = Item::new(
                item_id,
                if blocker == "amethyst" {
                    "amethyst"
                } else {
                    "diamond"
                },
                ObjectProperties {
                    position: if blocker == "partial" {
                        at(132.0, 3.0)
                    } else {
                        at(39.0, 0.0)
                    },
                    rotation: angle,
                    ..Default::default()
                },
                &catalog,
            )
            .unwrap();
            world.add_entity(EntityKind::Item(Box::new(item)), false);
        }
        world.tick += 1;
        let EntityKind::Ship(source) = &world.entity(remote_id).unwrap().model else {
            unreachable!()
        };
        let EntityKind::Asteroid(rock) = &world.entity(rock_id).unwrap().model else {
            unreachable!()
        };
        let visible = illuminated_segments(&world, source, rock);
        let packet = FixtureReplication::new().packet(&mut world, observer, true)?;
        scans.push(json!([blocker, packet, visible]));
        world.remove_entity(item_id);
    }

    serde_json::to_writer(
        io::stdout().lock(),
        &json!({
            "scans": scans, "rockId": rock_id, "packets": packets, "join": join, "observerId": observer, "remoteId": remote_id,
        }),
    )?;
    Ok(())
}
