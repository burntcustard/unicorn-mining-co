use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::FlightContext;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[test]
fn miner_flies_around_the_station_to_a_bay_on_the_far_side() {
    use crate::npc::shared::docking::{DockingForecast, DockingGuide, DockingStation};
    use crate::npc::shared::perception::closest_point_on_segment;

    struct NoDirectDock;

    impl DockingForecast for NoDirectDock {
        fn controls(&mut self, _: f64) -> (f64, f64) {
            (1.0, 0.0)
        }

        fn reaches_bay(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
            false
        }
    }

    let catalog = Catalog::load().unwrap();
    let ship = ShipMotion {
        position: Vector::new(710.0, 506.0),
        model_radius: 40.0,
        maximum_speed: 255.0,
        drag: 0.56,
        ..ShipMotion::default()
    };
    let station = DockingStation {
        id: 1,
        position: Vector::ZERO,
        velocity: Vector::ZERO,
        rotation: -1.1,
        spin: -0.025,
        radius: 400.0,
        bays: &[0.0],
    };
    let movement = DockingGuide::miner().movement(
        FlightContext {
            ship,
            rules: catalog.npc_movement,
            tick: 0,
            simulation_step: catalog.simulation.simulation_step,
            launching: false,
            obstacles: &[],
            target: None,
        },
        station,
        None,
        &mut NoDirectDock,
    );
    let closest = closest_point_on_segment(station.position, ship.position, movement.position);
    assert!(closest.length() > station.radius + ship.model_radius * 2.0);
    assert!(ship.position.cross(movement.position) < 0.0);
}
