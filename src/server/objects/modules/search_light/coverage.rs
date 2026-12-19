//! A survey must illuminate the interior, including empty sections. Keep
//! coverage in rock coordinates so turning the rock never moves a scanned spot.

use serde::{Deserialize, Serialize};

use super::{Asteroid, Illumination, Vector, center_of};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SurveyCoverage(Vec<Sweep>);

pub(crate) enum Exposure {
    Unchanged,
    Partial,
    Complete,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Sweep {
    id: i64,
    lit: Vec<u64>,
    total: usize,
}

impl Sweep {
    fn covered(&self, index: usize) -> bool {
        self.lit
            .get(index / 64)
            .is_some_and(|bits| bits & (1 << (index % 64)) != 0)
    }

    fn count(&self) -> usize {
        self.lit.iter().map(|bits| bits.count_ones() as usize).sum()
    }
}

// Require the center (where buried items appear), each corner and the
// middle of each edge of every segment. Stay slightly inside the boundary
// to avoid rounding a sample outside the visible polygon.
fn samples(rock: &Asteroid) -> impl Iterator<Item = Vector> {
    rock.segments().into_iter().flatten().flat_map(|part| {
        let center = center_of(&part.outline);
        let vertices = &part.outline.points;
        std::iter::once(center).chain(vertices.iter().enumerate().flat_map(move |(i, &[x, y])| {
            let [u, v] = vertices[(i + 1) % vertices.len()];
            let corner = Vector::new(x, y);
            let middle = (corner + Vector::new(u, v)) * 0.5;
            [corner, middle].map(|p| center + (p - center) * 0.8)
        }))
    })
}

impl SurveyCoverage {
    pub(crate) fn percent(&self) -> Option<usize> {
        let sweep = self.0.last()?;
        (100 * sweep.count())
            .checked_div(sweep.total)
            .map(|p| p.clamp(1, 99))
    }

    pub(crate) fn current(&self) -> Option<i64> {
        self.0.last().map(|sweep| sweep.id)
    }

    pub(crate) fn forget(&mut self, id: i64) {
        self.0.retain(|sweep| sweep.id != id);
    }

    pub(crate) fn expose(&mut self, rock: &Asteroid, beam: &Illumination) -> Exposure {
        let id = rock.object.id;
        let project = beam.lamp_coordinates(rock);
        let index = self.0.iter().position(|sweep| sweep.id == id);
        let mut new = Sweep {
            id,
            ..Default::default()
        };
        let sweep = match index {
            Some(i) => &mut self.0[i],
            None => &mut new,
        };
        let mut changed = false;
        let mut total = 0;
        for (i, point) in samples(rock).enumerate() {
            total += 1;
            if !sweep.covered(i) && beam.contains(id, project(point)) {
                if sweep.lit.len() <= i / 64 {
                    sweep.lit.resize(i / 64 + 1, 0);
                }
                sweep.lit[i / 64] |= 1 << (i % 64);
                changed = true;
            }
        }
        if !changed {
            return Exposure::Unchanged;
        }
        sweep.total = total;
        if sweep.count() == total {
            self.forget(id);
            return Exposure::Complete;
        }
        // The most recently advanced target owns the HUD progress readout.
        if let Some(i) = index {
            self.0[i..].rotate_left(1);
        } else {
            self.0.push(new);
        }
        Exposure::Partial
    }
}
