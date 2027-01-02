//! Falling into open water, and standing on the shore again.
use firn_sim::{
    glam::DVec3,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn, TICK},
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{ContactProfile, SnowPreset, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain, Water},
    test_hill::Plane,
};

const LEVEL: f64 = -8.;

/// A slope of 11 degrees into a pool 60 m wide and 4 m deep, and a bank behind it.
struct Pool {
    snow: Plane,
    shore: Vec<Spawn>,
    deep: f64,
}

impl Pool {
    fn new(deep: f64) -> Self {
        let at = |x, z| Spawn {
            x,
            z,
            heading: DVec3::X,
            speed: 0.,
        };
        Self {
            snow: Plane::preset(11., SnowPreset::FirmGroomed),
            shore: vec![at(0., 30.), at(50., 30.), at(0., 112.)],
            deep,
        }
    }
}

impl Terrain for Pool {
    fn surface(&self, _: f64, z: f64) -> SurfacePoint {
        let bank = 10. * self.deep.min(1.);
        let (height, dhdz) = if z < 40. {
            (-0.2 * z, -0.2)
        } else if z < 40. + bank {
            let g = self.deep / bank;
            (LEVEL - g * (z - 40.), -g)
        } else if z < 100. - bank {
            (LEVEL - self.deep, 0.)
        } else if z < 100. {
            let g = self.deep / bank;
            (LEVEL - g * (100. - z), g)
        } else {
            (LEVEL + 0.1 * (z - 100.), 0.1)
        };
        SurfacePoint {
            height,
            dhdx: 0.,
            dhdz,
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.snow.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.snow.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.snow.bounds()
    }
    fn water(&self, x: f64, z: f64) -> Option<Water> {
        let depth = LEVEL - self.height(x, z);
        (depth > 0.).then_some(Water {
            level: LEVEL,
            depth,
            basin: 1,
        })
    }
    fn shore(&self, basin: u8) -> &[Spawn] {
        if basin == 1 { &self.shore } else { &[] }
    }
}

#[derive(Debug, Default)]
struct Dip {
    /// Speed of the body as it went in, and after a second, m/s.
    speed: [f64; 2],
    deepest: f64,
    /// Seconds from there to standing on the shore.
    time: f64,
    /// Speed and how far the head is out, m, just before that.
    end: [f64; 2],
    /// How far the middle of the trunk is out of the water then, m.
    seen: f64,
    /// The lowest the trunk as a whole lies once it has had time to come up
    /// from a deep dive, 1.25 s after the entry, m out of the water.
    low: f64,
    /// Where the body floated last, m along the pool.
    at: f64,
    last: Snapshot,
}

/// From `back` metres before the water, thrown up `lift` m, at a speed along and down.
fn dip(pool: &Pool, back: f64, lift: f64, v: [f64; 2], ask: bool) -> Dip {
    let spawn = Spawn {
        x: 0.,
        z: 40. - back,
        heading: DVec3::Z,
        speed: if lift > 0. { 0. } else { v[0] },
    };
    let mut sim = Sim::new(pool, spawn, Setup::default());
    if lift > 0. {
        let s = &mut sim.skier;
        let bodies = [&mut s.upper, &mut s.pelvis];
        for b in bodies.into_iter().chain(s.feet.iter_mut()) {
            b.pose.p.y += lift;
            b.velocity = DVec3::new(0., -v[1], v[0]);
        }
    }
    let mut out = Dip {
        low: f64::MAX,
        ..Dip::default()
    };
    let mut wet = None;
    for tick in 0..40_000 {
        let mut input = InputFrame::default();
        if ask && wet.is_some_and(|t| tick > t + 400) && tick % 2 == 0 {
            input.buttons = Buttons::POLE_PUSH;
        }
        sim.step(pool, &input);
        let s = sim.snapshot();
        for e in &s.events {
            if let SimEvent::WaterEntry { velocity, .. } = e {
                wet.get_or_insert(tick);
                out.speed[0] = velocity.length();
            }
        }
        let Some(since) = wet else { continue };
        let t = (tick - since) as f64 * TICK;
        if s.mode != SkierMode::Crashed {
            out.time = t;
            out.last = s.clone();
            return out;
        }
        out.at = s.com.z;
        out.deepest = out.deepest.max(LEVEL - s.pelvis.p.y);
        if tick == since + 1000 {
            out.speed[1] = s.velocity.length();
        }
        if t > 1.25 {
            let trunk = s.ragdoll[..4].iter().map(|b| b.p.y - LEVEL).sum::<f64>() / 4.;
            out.low = out.low.min(trunk);
        }
        let head = s.upper.p + s.upper.q * DVec3::Y * 0.36;
        out.end = [s.velocity.length(), head.y - LEVEL];
        out.seen = (s.ragdoll[..4].iter().map(|b| b.p.y - LEVEL)).fold(f64::MIN, f64::max);
    }
    let s = sim.snapshot();
    panic!(
        "never ashore: back {back}, lift {lift}, {v:?}, wet {wet:?}, {:?} at {} with {:.1} m/s, feet {:.2} under",
        s.mode,
        s.com,
        s.velocity.length(),
        LEVEL - sim.skier.feet[0].pose.p.y
    );
}

#[test]
fn whoever_falls_into_water_soon_stands_on_the_nearest_shore() {
    let mut hidden = vec![];
    for deep in [0.3, 1., 4.] {
        let pool = Pool::new(deep);
        for (back, lift, v) in [
            (6., 0., [2., 0.]),
            (10., 0., [8., 0.]),
            (30., 0., [25., 0.]),
            (-15., 3., [0., 1.]),
            (-15., 3., [20., 5.]),
            (-15., 3., [40., 20.]),
            (-25., 30., [5., 30.]),
            (-45., 3., [5., 5.]),
        ] {
            for ask in [false, true] {
                let d = dip(&pool, back, lift, v, ask);
                let case = format!("{deep} m deep, from {back}, {lift} up, {v:?}, asked {ask}");
                println!(
                    "{case}: in at {:.1}, after 1 s {:.1}, {:.2} deep, {:.2} s, end {:.2?}, {:.2} out",
                    d.speed[0], d.speed[1], d.deepest, d.time, d.end, d.seen
                );
                assert!(d.time < 3., "{case}: {:.2} s", d.time);
                assert!(d.time > 0.9, "{case}: {:.2} s", d.time);
                let at = d.last.com;
                assert!(pool.water(at.x, at.z).is_none(), "{case}: still at {at}");
                // Halfway between the two shores.
                let near = if d.at > 71. { 112. } else { 30. };
                assert!((at.z - near).abs() < 1. && at.x.abs() < 1., "{case}: {at}");
                assert!(d.deepest < 3., "{case}: {:.2} m", d.deepest);
                if !ask {
                    assert!(d.end[0] < 1.5, "{case}: {:?}", d.end);
                    // The water hides whoever lies in it and not on it.
                    if deep >= 1. && (d.seen < 0.08 || d.low < 0.) {
                        hidden.push(format!("{case}: {:.2} m out, least {:.2}", d.seen, d.low));
                    }
                }
                let again = dip(&pool, back, lift, v, ask);
                assert_eq!(again.last, d.last, "{case}");
            }
        }
    }
    assert!(hidden.is_empty(), "{}", hidden.join("\n"));
}

/// Without a place on the shore it is the last dry one the skier came by.
#[test]
fn without_a_known_shore_the_skier_goes_back_to_dry_ground() {
    let mut pool = Pool::new(4.);
    pool.shore.clear();
    let d = dip(&pool, 30., 0., [8., 2.], false);
    let at = d.last.com;
    assert!(pool.water(at.x, at.z).is_none(), "{at}");
}
