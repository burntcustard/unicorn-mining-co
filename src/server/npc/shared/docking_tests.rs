use crate::npc::shared::docking::{DockingForecast, DockingGuide, DockingStation};
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::FlightContext;
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

struct BayForecast(bool);

impl DockingForecast for BayForecast {
    fn controls(&mut self, _: f64) -> (f64, f64) {
        (1.0, 0.0)
    }

    fn reaches_bay(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        self.0
    }
}

#[test]
fn miner_flies_around_the_station_to_a_bay_on_the_far_side() {
    use crate::npc::shared::perception::closest_point_on_segment;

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
        || -> Option<BayForecast> { panic!("a bay on the far side needs no direct forecast") },
    );
    let closest = closest_point_on_segment(station.position, ship.position, movement.position);
    assert!(closest.length() > station.radius + ship.model_radius * 2.0);
    assert!(ship.position.cross(movement.position) < 0.0);
}

#[test]
fn only_routine_arrivals_pause_on_the_bay_centerline() {
    let catalog = Catalog::load().unwrap();
    let station = DockingStation {
        id: 1,
        position: Vector::ZERO,
        velocity: Vector::ZERO,
        rotation: 0.0,
        spin: 0.0,
        radius: 400.0,
        bays: &[0.0],
    };
    let step = catalog.simulation.simulation_step;
    let aligned = FlightContext {
        ship: ShipMotion {
            position: Vector::new(490.0, 0.0),
            rotation: std::f64::consts::PI,
            ..crate::npc::test_support::ship_motion(&catalog)
        },
        rules: catalog.npc_movement,
        tick: 0,
        simulation_step: step,
        launching: false,
        obstacles: &[],
        target: None,
    };
    let thrust = |guide: &mut DockingGuide, context| {
        guide
            .movement(context, station, None, || Some(BayForecast(true)))
            .controls
            .unwrap()
            .thrust
    };
    // Pirates and benchmark miners still take the first verified approach.
    assert_eq!(thrust(&mut DockingGuide::default(), aligned), 1.0);
    assert_eq!(thrust(&mut DockingGuide::miner(), aligned), 1.0);
    let mut guide = DockingGuide::miner();
    guide.careful = true;
    let half_second = (0.5 / step).round() as u64;
    for tick in 0..half_second {
        assert_eq!(thrust(&mut guide, FlightContext { tick, ..aligned }), 0.0);
    }
    assert_eq!(
        thrust(
            &mut guide,
            FlightContext {
                tick: half_second,
                ..aligned
            }
        ),
        1.0
    );
}
