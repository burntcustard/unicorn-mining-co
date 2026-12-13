//! Bound miner sight queries to nearby potential blockers in world order.

use hashbrown::HashMap;
use smallvec::SmallVec;

use crate::npc::shared::perception::clear_sight;
use crate::simulation::world::World;
use crate::utilities::vector::Vector;

const MIN_MINERS: usize = 4;
const MIN_WORLD_ENTITIES: usize = 256;
const CELL_SIZE: f64 = 512.0;
const MAX_QUERY_CELLS: i64 = 64;

type Slot = (usize, i64);
type Cell = (i32, i32);

#[derive(Default)]
pub(in crate::npc) struct MinerSight {
    frame: Option<(u64, u64)>,
    cells: HashMap<Cell, Vec<Slot>>,
    largest_radius: f64,
}

impl MinerSight {
    /// Build after dispatch and streaming, before miners change the roster.
    pub(in crate::npc) fn prepare(&mut self, world: &World, miners: usize) {
        self.frame = None;
        if miners < MIN_MINERS || world.entities.len() < MIN_WORLD_ENTITIES {
            return;
        }
        for slots in self.cells.values_mut() {
            slots.clear();
        }
        let mut largest_radius: f64 = 0.0;
        let mut blockers = 0;
        for (slot, entity) in world.entities.indexed_values() {
            let object = entity.model.object();
            if !matches!(object.kind.as_str(), "asteroid" | "station" | "jumpGate") {
                continue;
            }
            let Some(cell) = cell_at(object.position) else {
                return;
            };
            if !object.radius.is_finite() {
                return;
            }
            largest_radius = largest_radius.max(object.radius.abs());
            self.cells.entry(cell).or_default().push((slot, object.id));
            blockers += 1;
        }
        // Reuse hot buckets while periodically dropping cells left behind.
        if self.cells.len() > blockers * 2 + 32 {
            self.cells.retain(|_, slots| !slots.is_empty());
        }
        self.largest_radius = largest_radius;
        self.frame = Some((world.tick, world.entity_epoch()));
    }

    pub(in crate::npc) fn clear_view(
        &self,
        world: &World,
        from: Vector,
        to: Vector,
        id: i64,
    ) -> bool {
        let Some(slots) = self.candidates(world, from, to) else {
            return clear_sight(from, to, id, world.entities());
        };
        clear_sight(
            from,
            to,
            id,
            slots
                .into_iter()
                .filter_map(|(slot, id)| world.entities.get_at(slot, &id)),
        )
    }

    fn candidates(&self, world: &World, from: Vector, to: Vector) -> Option<SmallVec<[Slot; 64]>> {
        if self.frame != Some((world.tick, world.entity_epoch())) {
            return None;
        }
        // Reject out-of-range endpoints before min/max can hide a NaN.
        cell_at(from)?;
        cell_at(to)?;
        let end = from + (to - from);
        let scale = from
            .x
            .abs()
            .max(from.y.abs())
            .max(end.x.abs())
            .max(end.y.abs())
            .max(self.largest_radius)
            .max(1.0);
        // Cover rounding of the projection, squared distance, and cell bounds.
        let margin = self.largest_radius + scale * (16.0 * f64::EPSILON);
        let (left, top) = cell_at(Vector::new(
            from.x.min(end.x) - margin,
            from.y.min(end.y) - margin,
        ))?;
        let (right, bottom) = cell_at(Vector::new(
            from.x.max(end.x) + margin,
            from.y.max(end.y) + margin,
        ))?;
        let width = i64::from(right) - i64::from(left) + 1;
        let height = i64::from(bottom) - i64::from(top) + 1;
        if width > MAX_QUERY_CELLS || height > MAX_QUERY_CELLS || width * height > MAX_QUERY_CELLS {
            return None;
        }
        let mut slots = SmallVec::new();
        for x in left..=right {
            for y in top..=bottom {
                if let Some(cell) = self.cells.get(&(x, y)) {
                    slots.extend_from_slice(cell);
                }
            }
        }
        slots.sort_unstable();
        Some(slots)
    }
}

fn cell_at(position: Vector) -> Option<Cell> {
    let x = (position.x / CELL_SIZE).floor();
    let y = (position.y / CELL_SIZE).floor();
    let range = f64::from(i32::MIN)..=f64::from(i32::MAX);
    (range.contains(&x) && range.contains(&y)).then_some((x as i32, y as i32))
}

#[cfg(test)]
#[test]
fn keeps_blocker_order_and_falls_back_when_the_frame_changes() {
    use crate::simulation::game_object::GameObject;
    use crate::simulation::world::EntityKind;
    use crate::specs::Catalog;
    use std::sync::Arc;

    let mut world = World::new(25.0, Arc::new(Catalog::load().unwrap()));
    for id in 1..=MIN_WORLD_ENTITIES as i64 {
        // Tangent blockers in reverse cell order, plus a distant rock and nonblocking cargo.
        let (kind, x, y) = match id {
            1 => ("station", 520.0, 18.0),
            2 => ("asteroid", -10.0, -18.0),
            3 => ("asteroid", 3200.0, 0.0),
            _ => ("item", 0.0, 0.0),
        };
        let mut object = GameObject::new(id, Default::default(), &world.catalog.simulation);
        object.kind = kind.into();
        object.position = Vector::new(x, y);
        object.radius = 18.0;
        world.add_entity(EntityKind::Object(Box::new(object)), false);
    }
    let from = Vector::new(-100.0, 0.0);
    let to = Vector::new(580.0, 0.0);
    let mut sight = MinerSight::default();
    sight.prepare(&world, MIN_MINERS);
    let slots = sight.candidates(&world, from, to).unwrap();
    assert_eq!(
        slots.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(!sight.clear_view(&world, from, to, 0));
    assert!(sight.clear_view(&world, from, Vector::new(580.0, 120.0), 0));
    for x in [f64::NAN, 40_000.0] {
        assert!(
            sight
                .candidates(&world, from, Vector::new(x, 0.0))
                .is_none()
        );
    }
    world.tick += 1;
    assert!(sight.candidates(&world, from, to).is_none());
    sight.prepare(&world, MIN_MINERS);
    world.remove_entity(1).unwrap();
    assert!(sight.candidates(&world, from, to).is_none());
}
