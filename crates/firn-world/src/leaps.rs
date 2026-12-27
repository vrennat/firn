//! Every jump of a place, tried in the four ways a player who comes in straight does:
//! gliding and in a tuck, each without and with a pop. All four have to come down on
//! their feet with something to spare. `cargo run --release -p firn-world --example jumps`
//! prints them.

use crate::World;
use crate::park::line::{Planned, Sort};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{atan2, clamp, fmax};
use firn_sim::sim::{Setup, Sim, Spawn, TICK, touch_load};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::terrain::Terrain;
use glam::DVec3;

/// On a mountain nobody comes in from the last jump in a straight line. They start this
/// far above the lip, m, at the speed the player mostly has on Mount Firn, m/s.
const RUN_IN: f64 = 45.0;
const PACE: f64 = 18.0;

/// How somebody comes in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// In a tuck from the start of the lane on, wherever there is nothing to steer.
    pub tuck: bool,
    /// Crouches in time and flicks up at the lip.
    pub pop: bool,
}

impl Way {
    /// How far up or down the body moves this many seconds before a lip.
    pub(crate) fn body(self, before: f64) -> f64 {
        match before {
            _ if !self.pop => 0.0,
            0.08..0.5 => -1.0,
            -0.06..0.08 => 1.0,
            _ => 0.0,
        }
    }
}

/// All that have to work, on every jump.
pub const WAYS: [Way; 4] = [
    way(false, false),
    way(true, false),
    way(false, true),
    way(true, true),
];

const fn way(tuck: bool, pop: bool) -> Way {
    Way { tuck, pop }
}

/// A jump, and where to come in from.
#[derive(Clone, Debug)]
pub struct Leap {
    pub name: String,
    /// The lane or line it is on, from 0.
    pub line: usize,
    /// The middle of the lip, and the level direction it is taken in.
    pub lip: DVec3,
    pub ahead: DVec3,
    /// Right behind the part before it, and just before the takeoff: for one who has
    /// glided there and for one who has tucked.
    pub from: [Spawn; 2],
    pub near: [Spawn; 2],
    /// How a park built it.
    pub plan: Option<Planned>,
}

/// How it went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told {
    /// Speed at the lip and climbing there, m/s.
    pub speed: f64,
    pub climb: f64,
    /// Longest flight, s, how far from the lip it ended, m, and how high it was over the snow, m.
    pub air: f64,
    pub far: f64,
    pub high: f64,
    /// At its end: speed, and straight into the snow, m/s.
    pub fast: f64,
    pub into: f64,
    /// Turned to the right and forward by then, degrees.
    pub turned: [f64; 2],
    /// Load of the hardest touch over the most a skier stands.
    pub share: f64,
    pub fell: bool,
}

/// Every jump of a place, in the order of its lines.
pub fn leaps(world: &World) -> Vec<Leap> {
    let place = world.mountain();
    let mut all = Vec::new();
    for (line, track) in world.park().iter().flat_map(|p| p.tracks()).enumerate() {
        let features = track.features();
        for (i, f) in features.iter().enumerate() {
            let Sort::Jump(plan) = &f.sort else { continue };
            let from = (i.checked_sub(1)).map_or(track.start().z, |k| features[k].end);
            let spawn = |z: f64, speed: f64| Spawn {
                x: track.middle(z),
                z,
                heading: DVec3::Z,
                speed,
            };
            let near = |fast: f64| fmax(f.at - 0.8 * fast, from);
            let [glide, tuck] = [f.speed, track.fast(f.at)].map(near);
            all.push(Leap {
                name: f.name.clone(),
                line,
                lip: DVec3::new(track.middle(f.at), 0.0, f.at),
                ahead: DVec3::Z,
                from: [spawn(from, track.pace(from)), spawn(from, track.fast(from))],
                near: [
                    spawn(glide, track.pace(glide)),
                    spawn(tuck, track.fast(tuck)),
                ],
                plan: Some(*plan),
            });
        }
    }
    for jump in place.jumps() {
        let ((x, z), (dx, dz)) = place.lip(jump);
        let from = Spawn {
            x: x - dx * RUN_IN,
            z: z - dz * RUN_IN,
            heading: DVec3::new(dx, 0.0, dz),
            speed: PACE,
        };
        all.push(Leap {
            name: format!("{:?} at {}", jump.lip, jump.at),
            line: jump.line,
            lip: DVec3::new(x, 0.0, z),
            ahead: DVec3::new(dx, 0.0, dz),
            from: [from; 2],
            near: [from; 2],
            plan: None,
        });
    }
    all
}

/// Skis one from a place above it, until a little after the skier is down for good.
pub fn leap(world: &World, leap: &Leap, from: Spawn, way: Way, ski: SkiPreset) -> Told {
    let setup = Setup {
        ski,
        ..Setup::default()
    };
    let mut sim = Sim::with_tuning(world, from, setup, SkierTuning::default());
    let go = f64::from(u8::from(way.tuck));
    ride(world, leap, &mut sim, |sim, past| {
        let s = sim.snapshot();
        let speed = s.velocity.with_y(0.0).length();
        // Back to the straight line through the lip, as anybody would steer.
        let steer = if past < 0.0 {
            let on = leap.lip + leap.ahead * (past + clamp(0.75 * speed, 5.0, 14.0));
            let to = on - s.com;
            let turn = atan2(to.x, to.z) - atan2(s.velocity.x, s.velocity.z);
            clamp(-3.0 * turn, -1.0, 1.0)
        } else {
            0.0
        };
        let body = way.body(-past / fmax(speed, 1.0));
        InputFrame::from_axes(steer, 0.0, go, 0.0, Buttons::default()).with_body(body, 0.0)
    })
}

/// Lets somebody ski over a jump. `press` gives the input of every tick from the skier
/// and how far past the lip their feet are, m.
pub fn ride(
    world: &World,
    leap: &Leap,
    sim: &mut Sim,
    mut press: impl FnMut(&Sim, f64) -> InputFrame,
) -> Told {
    let mut told = Told::default();
    let (mut air, mut high, mut down) = (0.0, 0.0, 0.0);
    for _ in 0..(40.0 / TICK) as usize {
        let s = sim.snapshot();
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let (incoming, turned) = (s.velocity, s.trick.turned);
        let past = (feet.with_y(0.0) - leap.lip).dot(leap.ahead);
        let input = press(sim, past);
        sim.step(world, &input);

        let s = sim.snapshot();
        if told.speed == 0.0 && past >= 0.0 {
            (told.speed, told.climb) = (incoming.length(), incoming.y);
        }
        for event in &s.events {
            if let SimEvent::Landing { speed } = *event
                && past > 0.0
            {
                let load = touch_load(&sim.skier, incoming, speed);
                told.share = fmax(told.share, load / sim.falls.landing);
                if air > told.air {
                    (told.air, told.far, told.high) = (air, past, high);
                    (told.fast, told.into) = (incoming.length(), speed);
                    told.turned = turned.map(f64::to_degrees);
                }
            }
        }
        if s.mode == SkierMode::Crashed {
            told.fell = true;
            break;
        }
        if s.skis.iter().all(|k| k.load <= 0.0) {
            air += TICK;
            down = 0.0;
            high = fmax(high, feet.y - world.height(feet.x, feet.z));
        } else {
            down += TICK;
            if down > 0.05 {
                (air, high) = (0.0, 0.0);
            }
        }
        // Some lips only throw a skier further down, when the hill drops away.
        if down > 0.6 && (past > 60.0 || told.air > 0.4) {
            break;
        }
    }
    told
}
