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

use firn_world::{Mountain, World};

pub enum Hill {
    Fixture(TestHill),
    Mountain(Box<(World, Mountain)>),
}
impl std::ops::Deref for Hill {
    type Target = dyn Terrain;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Fixture(h) => h,
            Self::Mountain(w) => &w.0,
        }
    }
}
impl Hill {
    pub fn tangent(&self, z: f64) -> glam::DVec2 {
        match self {
            Self::Fixture(_) => glam::DVec2::Y,
            Self::Mountain(w) => {
                glam::DVec2::new(w.1.piste_x(z + 1.) - w.1.piste_x(z - 1.), 2.).normalize()
            }
        }
    }
}

enum Driver {
    Demo(DemoSim),
}
impl Driver {
    fn snapshot(&self) -> &Snapshot {
        match self {
            Self::Demo(d) => d.snapshot(),
        }
    }
    fn step(&mut self, hill: &dyn Terrain, _input: InputFrame) {
        match self {
            Self::Demo(d) => d.step(hill),
        }
    }
}

pub struct Ride {
    pub hill: Hill,
    pub backdrop: Vec<Obstacle>,
    sim: Driver,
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
            backdrop,
            hill: Hill::Fixture(hill),
            previous: sim.snapshot().clone(),
            sim: Driver::Demo(sim),
            remainder: 0.,
        }
    }
    pub fn mountain(drop: usize, start: Option<(f64, f64)>) -> Result<Self, String> {
        #[cfg(not(target_arch = "wasm32"))]
        let cached = std::fs::read("cache/world.bin")
            .ok()
            .and_then(|data| World::from_bytes(&data).ok());
        #[cfg(target_arch = "wasm32")]
        let cached = None::<World>;
        let mut world = match cached {
            Some(w) => w,
            None => World::generate(firn_world::DEFAULT_SEED)?,
        };
        world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        let p = world
            .drop_points()
            .get(drop)
            .ok_or("invalid drop")?
            .position;
        let (x, z) = start.unwrap_or((p.x, p.z));
        let mut sim = DemoSim::new(x, z, 14.);
        sim.step(&world);
        Ok(Self {
            hill: Hill::Mountain(Box::new((world, Mountain::parse(firn_world::MOUNTAIN)?))),
            backdrop: vec![],
            previous: sim.snapshot().clone(),
            sim: Driver::Demo(sim),
            remainder: 0.,
        })
    }
    pub fn marks(&mut self) -> Vec<firn_sim::snow::SkiMark> {
        match &mut self.sim {
            Driver::Demo(d) => d.marks.drain(),
        }
    }
    pub fn snow(&mut self) -> (&dyn Terrain, &mut SnowTiles, &mut Spray, &[Obstacle]) {
        let Driver::Demo(d) = &mut self.sim;
        (&*self.hill, &mut d.tiles, &mut d.spray, &self.backdrop)
    }
    fn step(&mut self, input: InputFrame) {
        self.previous.clone_from(self.sim.snapshot());
        self.sim.step(&*self.hill, input);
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

#[cfg(test)]
mod marks_tests {
    use super::*;
    use glam::Vec3Swizzles;

    #[test]
    fn demo_carve_has_no_half_metre_wobble() {
        let mut ride = Ride::new(Lane::Groomed);
        for _ in 0..64 {
            ride.advance(0.05, Default::default());
        }
        let marks = ride.marks();
        for ski in 0..2 {
            let points: Vec<_> = marks
                .iter()
                .filter(|m| m.ski == ski)
                .map(|m| m.position.xz())
                .collect();
            assert!(points.len() > 1800);
            // Each tail sample is about 2 cm apart. Over 25 samples,
            // check deviation from the chord against the turn's sagitta.
            let worst = points
                .windows(26)
                .map(|w| {
                    let chord = w[25] - w[0];
                    chord.perp_dot(w[12] - w[0]).abs() / chord.length()
                })
                .fold(0., f64::max);
            assert!(worst < 0.006, "peak departure {worst} m");
        }
    }
}
