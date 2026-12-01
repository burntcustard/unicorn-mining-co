//! Collector activity, pickup attempts, and on-site inspections.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::npc::roles::collector::PickupItem;
use crate::npc::shared::approach_pickup::eligible;
use crate::npc::shared::docking::DockingGuide;
use crate::npc::shared::forecast_motion::ShipMotion;
use crate::npc::shared::pilot::{Movement, Pilot};
use crate::npc::shared::ship_status::ShipStatus;
use crate::npc::shared::work_environment::WorkEnvironment;
use crate::protocol::{Input, SimulationEvent, StationDescription};
use crate::specs::Catalog;
use crate::utilities::vector::Vector;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Activity {
    #[default]
    Collecting,
    Inspecting,
    Returning,
    Stranded,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Inspection {
    pub item: PickupItem,
    pub arrived_at: f64,
    pub started_at: f64,
    pub announced: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct State {
    pub home: StationDescription,
    pub home_id: i64,
    pub credits: f64,
    pub activity: Activity,
    pub items: Vec<PickupItem>,
    pub target_id: Option<i64>,
    pub attempt_started_at: f64,
    pub think_after: f64,
    pub attempts: HashMap<i64, f64>,
    pub missing: usize,
    pub inspect: Option<Inspection>,
    pub inspected: HashSet<i64>,
    pub hull_segments: usize,
    pub modules: usize,
}

pub trait CollectorEnvironment: WorkEnvironment {
    fn set_state(&mut self, ship: i64, activity: Activity);
    fn say(&mut self, ship: i64, lines: &[String], item_name: Option<&str>);
}

pub struct Controller {
    pub ship_id: i64,
    pub observer_id: i64,
    pub state: State,
    pilot: Pilot,
    docking: DockingGuide,
    input: Input,
}

impl Controller {
    pub fn restore(ship_id: i64, observer_id: i64, mut state: State) -> Self {
        state.think_after = 0.0;
        Self {
            ship_id,
            observer_id,
            state,
            pilot: Pilot::default(),
            docking: DockingGuide::default(),
            input: Input::default(),
        }
    }

    /// Return true while the role is still active.
    pub fn update(
        &mut self,
        now: f64,
        catalog: &Catalog,
        environment: &mut impl CollectorEnvironment,
    ) -> bool {
        let Some(ship) = environment.ship(self.ship_id) else {
            environment.remove(self.ship_id, self.observer_id);
            return false;
        };
        if ship.craft.object.dead || ship.craft.docked_to.is_some() {
            if !ship.craft.object.dead {
                environment.sell_cargo(self.ship_id, &mut self.state.credits);
            }
            environment.remove(self.ship_id, self.observer_id);
            return false;
        }
        let pickup_phase_due = self.state.target_id.is_some_and(|item| {
            let step = catalog.simulation.simulation_step;
            self.input.cargo_hatch
                && self
                    .pilot
                    .pickup_phase_due(item, (now / step).round() as u64, step)
        });
        if pickup_phase_due || now + 1e-9 >= self.state.think_after {
            self.state.think_after = now + catalog.npc_movement.decision_interval;
            let ship = ShipStatus::observe(ship, catalog);
            self.input = self.input_for(now, catalog, &ship, environment);
            environment.set_state(self.ship_id, self.state.activity);
        }
        environment.set_input(self.observer_id, self.input);
        true
    }

    pub fn items_collected(&mut self, events: &[SimulationEvent]) {
        for event in events {
            if let SimulationEvent::ItemCollected { item_id, .. } = event {
                for item in self
                    .state
                    .items
                    .iter_mut()
                    .filter(|item| item.id == *item_id)
                {
                    item.taken = true;
                }
            }
        }
    }

    fn input_for(
        &mut self,
        now: f64,
        catalog: &Catalog,
        ship: &ShipStatus,
        environment: &mut impl CollectorEnvironment,
    ) -> Input {
        let rules = &catalog.collector_spec;
        let dialog = &catalog.collector_dialog;
        if ship.stranded {
            if self.state.activity != Activity::Stranded {
                self.state.activity = Activity::Stranded;
                environment.say(self.ship_id, &dialog.stranded, None);
            }
            return Input::default();
        }
        if self.state.activity == Activity::Stranded {
            self.state.activity = Activity::Returning;
        }
        if self.state.activity != Activity::Returning {
            let reason = if ship.cargo_contents.len() >= ship.cargo_space {
                Some(&dialog.cargo_full)
            } else if ship.hull_segments < self.state.hull_segments
                || ship.modules < self.state.modules
            {
                Some(&dialog.damaged)
            } else if ship
                .motion
                .position
                .distance_squared(self.state.home.position)
                > rules.operating_radius * rules.operating_radius
            {
                Some(&dialog.outside_radius)
            } else {
                None
            };
            if let Some(reason) = reason {
                self.return_home(reason, environment);
            }
        }
        if self.state.activity == Activity::Returning {
            return self.return_controls(rules.operating_radius, environment);
        }
        for &id in &ship.cargo_contents {
            self.finish(id);
        }
        if self.state.items.is_empty() {
            self.return_home(&dialog.finished, environment);
            return self.return_controls(rules.operating_radius, environment);
        }
        if ship.launching {
            return Input {
                thrust: 1.0,
                ..Input::default()
            };
        }
        if self.state.inspect.is_some() {
            return self.inspect_item(now, catalog, ship.motion, environment);
        }
        let (item, target) = self.pickup_target(now, ship.motion, environment);
        if now - self.state.attempt_started_at + 1e-9 >= rules.pickup_timeout {
            environment.say(self.ship_id, &dialog.unreachable, Some(&item.name));
            self.finish(item.id);
            return Input::default();
        }
        let distance_squared = ship.motion.position.distance_squared(item.position);
        self.notice(
            now,
            ship.motion.position,
            distance_squared.min(rules.inspection_range * rules.inspection_range),
            environment,
        );
        if self.state.inspect.is_some() {
            return self.inspect_item(now, catalog, ship.motion, environment);
        }
        let Some(velocity) = target else {
            if distance_squared > rules.arrival_distance * rules.arrival_distance {
                return self.steer(
                    Movement {
                        position: item.position,
                        ..Movement::default()
                    },
                    rules.operating_radius,
                    environment,
                );
            }
            self.state.missing += 1;
            let lines = [
                &dialog.missing_first,
                &dialog.missing_second,
                &dialog.missing_third,
                &dialog.missing_fourth,
                &dialog.missing_fifth,
                &dialog.missing_sixth,
            ];
            environment.say(
                self.ship_id,
                lines[self.state.missing.min(lines.len()) - 1],
                None,
            );
            self.finish(item.id);
            if self.state.items.is_empty() {
                self.state.activity = Activity::Returning;
            }
            return Input::default();
        };
        let next_positions: Vec<_> = self
            .state
            .items
            .iter()
            .filter(|position| position.id != item.id && !position.taken)
            .filter_map(|position| environment.item(position.id).filter(|item| eligible(item)))
            .map(|item| item.position)
            .collect();
        let movement = environment.pickup_approach(
            ship.motion,
            self.state.home.position,
            Movement::pickup(item.id, item.position, velocity),
            next_positions,
        );
        environment.collect(
            self.ship_id,
            &mut self.pilot,
            movement,
            Some((self.state.home.position, rules.operating_radius)),
        )
    }

    fn finish(&mut self, id: i64) {
        self.state.inspected.insert(id);
        self.state.attempts.remove(&id);
        self.state.items.retain(|item| item.id != id);
        if self.state.target_id == Some(id) {
            self.state.target_id = None;
            self.state.attempt_started_at = 0.0;
        }
    }

    fn inspect_item(
        &mut self,
        now: f64,
        catalog: &Catalog,
        ship: ShipMotion,
        environment: &mut impl CollectorEnvironment,
    ) -> Input {
        let rules = &catalog.collector_spec;
        let inspection = self.state.inspect.as_mut().expect("inspection is active");
        let mut distance = ship.model_radius + rules.inspection_distance;
        let mut velocity = Vector::ZERO;
        if inspection.arrived_at == 0.0
            && now - inspection.started_at + 1e-9 >= rules.pickup_timeout
        {
            environment.say(
                self.ship_id,
                &catalog.collector_dialog.unreachable,
                Some(&inspection.item.name),
            );
            self.state.attempt_started_at += now - inspection.started_at;
            self.state.inspect = None;
            self.state.activity = Activity::Collecting;
            return Input::default();
        }
        if let Some(object) = environment
            .item(inspection.item.id)
            .filter(|object| eligible(object))
        {
            inspection.item.position = object.position;
            distance += object.radius;
            velocity = object.velocity;
        }
        if inspection.arrived_at == 0.0
            && ship.position.distance(inspection.item.position) <= distance + 5.0
            && (ship.velocity - velocity).length() < 10.0
        {
            inspection.arrived_at = now;
        }
        if inspection.arrived_at > 0.0 {
            let elapsed = now - inspection.arrived_at + 1e-9;
            if !inspection.announced && elapsed >= rules.inspection_delay {
                inspection.announced = true;
                environment.say(self.ship_id, &catalog.collector_dialog.unlisted, None);
            }
            if elapsed >= rules.inspection_duration {
                if self.state.target_id.is_some() {
                    self.state.attempt_started_at += now - inspection.started_at;
                }
                self.state.inspect = None;
                self.state.activity = Activity::Collecting;
                return Input::default();
            }
        }
        let movement = Movement {
            position: inspection.item.position,
            velocity,
            follow_distance: distance,
            target_id: inspection.item.id,
            waiting: inspection.arrived_at > 0.0,
            ..Movement::default()
        };
        self.steer(movement, rules.operating_radius, environment)
    }

    fn return_home(&mut self, reason: &[String], environment: &mut impl CollectorEnvironment) {
        self.state.activity = Activity::Returning;
        self.state.inspect = None;
        environment.say(self.ship_id, reason, None);
    }

    fn return_controls(
        &mut self,
        radius: f64,
        environment: &mut impl CollectorEnvironment,
    ) -> Input {
        let movement = environment.return_movement(
            self.ship_id,
            &self.state.home,
            self.state.home_id,
            &mut self.docking,
        );
        self.steer(movement, radius, environment)
    }

    fn steer(
        &mut self,
        movement: Movement,
        radius: f64,
        environment: &mut impl CollectorEnvironment,
    ) -> Input {
        let area = (self.state.activity != Activity::Returning)
            .then_some((self.state.home.position, radius));
        environment.steer(self.ship_id, &mut self.pilot, movement, area)
    }
}
