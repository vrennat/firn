//! Only the session driver knows which simulation is running.
use firn_sim::{
    demo::{DemoSim, TICK},
    input::InputFrame,
    math::Pcg32,
    snapshot::Snapshot,
    snow::{SnowTiles, Spray},
    terrain::Terrain,
    terrain::{Obstacle, ObstacleKind},
    test_hill::{Lane, TestHill},
};

pub struct Ride {
    pub hill: Box<dyn Terrain>,
    /// Map node tangent (XZ). Test Hill's lanes run along the fall line.
    pub groomer_direction: fn(f64, f64) -> glam::DVec2,
    pub backdrop: Vec<Obstacle>,
    sim: DemoSim,
    previous: Snapshot,
    remainder: f64,
}

impl Ride {
    pub fn new(lane: Lane) -> Self {
        let hill = TestHill::default();
        let mut sim = DemoSim::new(
            if lane == Lane::Groomed {
                1.8
            } else {
                lane.centre() - 5.
            },
            40.,
            14.,
        );
        sim.step(&hill);
        // Decorative treeline beyond the fixture's skiable lanes.
        let mut rng = Pcg32::new(397, 73);
        let mut backdrop = vec![];
        for _ in 0..1840 {
            let z = rng.range(0., 560.);
            let x = rng.range(-158., -21.) + 7. * (z * 0.11).sin();
            if (x * 0.06).cos() + (z * 0.12).sin() < -0.47 {
                continue;
            }
            let rock = rng.unit() < 0.09;
            backdrop.push(Obstacle {
                kind: if rock {
                    ObstacleKind::Rock
                } else {
                    ObstacleKind::Tree
                },
                position: glam::DVec3::new(x, hill.height(x, z), z),
                height: rng.range(4., 16.),
                variant: rng.next_u32(),
                radius: rng.range(0.9, 2.5),
            });
        }
        Self {
            groomer_direction: |_, _| glam::DVec2::Y,
            backdrop,
            hill: Box::new(hill),
            previous: sim.snapshot().clone(),
            sim,
            remainder: 0.,
        }
    }
    pub fn marks(&mut self) -> Vec<firn_sim::snow::SkiMark> {
        self.sim.marks.drain()
    }
    pub fn snow(&mut self) -> (&dyn Terrain, &mut SnowTiles, &mut Spray, &[Obstacle]) {
        (
            &*self.hill,
            &mut self.sim.tiles,
            &mut self.sim.spray,
            &self.backdrop,
        )
    }
    fn step(&mut self, _input: InputFrame) {
        self.previous.clone_from(self.sim.snapshot());
        self.sim.step(&*self.hill);
    }
    pub fn advance(&mut self, dt: f64, input: InputFrame) -> Snapshot {
        self.advance_observed(dt, input, || {})
    }
    // A no-op observer optimizes away in the interactive loop. The
    // release benchmark times each tick including its event collection.
    pub fn advance_observed(
        &mut self,
        dt: f64,
        input: InputFrame,
        mut after_tick: impl FnMut(),
    ) -> Snapshot {
        self.remainder += dt.clamp(0., 0.05);
        let ticks = (self.remainder / TICK).floor() as usize;
        self.remainder -= ticks as f64 * TICK;
        let mut events = Vec::new();
        for _ in 0..ticks {
            self.step(input);
            events.extend_from_slice(&self.sim.snapshot().events);
            after_tick();
        }
        let mut s = self
            .previous
            .mix(self.sim.snapshot(), self.remainder / TICK);
        s.events = events;
        s
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capped_and_interpolated() {
        let mut r = Ride::new(Lane::Powder);
        let s = r.advance(10., InputFrame::default());
        assert_eq!(s.tick, 51);
        assert!((r.advance(0.0005, InputFrame::default()).time - 0.0505).abs() < 1e-8);
    }
}
