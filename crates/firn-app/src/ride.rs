//! Only the session driver knows which simulation is running.
use firn_sim::{
    demo::{DemoSim, TICK},
    input::InputFrame,
    snapshot::Snapshot,
    snow::{SnowTiles, Spray},
    terrain::Terrain,
    test_hill::{Lane, TestHill},
};

pub struct Ride {
    pub hill: Box<dyn Terrain>,
    sim: DemoSim,
    previous: Snapshot,
    remainder: f64,
}

impl Ride {
    pub fn new(lane: Lane) -> Self {
        let hill = TestHill::default();
        let mut sim = DemoSim::new(lane.centre() - 5., 40., 14.);
        sim.step(&hill);
        Self {
            hill: Box::new(hill),
            previous: sim.snapshot().clone(),
            sim,
            remainder: 0.,
        }
    }
    pub fn snow(&mut self) -> (&dyn Terrain, &mut SnowTiles, &mut Spray) {
        (&*self.hill, &mut self.sim.tiles, &mut self.sim.spray)
    }
    fn step(&mut self, _input: InputFrame) {
        self.previous.clone_from(self.sim.snapshot());
        self.sim.step(&*self.hill);
    }
    pub fn advance(&mut self, dt: f64, input: InputFrame) -> Snapshot {
        self.remainder += dt.clamp(0., 0.05);
        let ticks = (self.remainder / TICK).floor() as usize;
        self.remainder -= ticks as f64 * TICK;
        let mut events = Vec::new();
        for _ in 0..ticks {
            self.step(input);
            events.extend_from_slice(&self.sim.snapshot().events);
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
