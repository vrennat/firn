//! What the skier squares up to in the air.
//!
//! On the snow, "up" is square to the slope. In the air the slope below says
//! nothing: over a cliff band it swings from one moment to the next. A skier
//! stands up straight in a long flight and turns to the slope they will really
//! come down on shortly before they get there.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::{G, acos, clamp, exp, fmax, fmin, lerp, smoothstep, sqrt};
use crate::snow::ContactProfile;
use crate::terrain::Terrain;

/// Ticks between two looks at the landing.
const LOOK: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlightTuning {
    /// Height of both boots over the ground at which the skier is flying, m.
    pub clear: f64,
    /// Time in the air over which the skier stands up straight, s.
    pub upright: [f64; 2],
    /// Time left at which they start to turn to the landing, and are square to
    /// it, s.
    pub square: [f64; 2],
    /// Fastest they turn over, rad/s.
    pub tip: f64,
    /// Forward bend of the upper body in a long flight, rad.
    pub bend: f64,
    /// Leg length to reach for the landing with, m.
    pub reach: f64,
    /// How far off the path the stick points the skis just before landing and in
    /// a long flight, rad.
    pub style: [f64; 2],
    /// How quickly the skis swing there, 1/s, and at most how fast, rad/s.
    pub swing: [f64; 2],
    /// Speed straight into the snow that the legs take by themselves, m/s.
    pub soft: f64,
    /// How much more than that the hidden hand takes out of a fall, m/s, on the
    /// flat and on a steep slope, and the slopes that count as such, rad.
    pub spare: [f64; 2],
    pub steep: [f64; 2],
    /// The hand lets go of a landing that is still harder than this, m/s.
    pub worst: [f64; 2],
    /// Deep snow takes part of a landing before the legs do. Pressure under the skis
    /// while they go down into it, Pa, and what that brakes a skier by, m/s².
    pub sink: [f64; 2],
    /// What the legs and waist take where the ground bends up under the skier
    /// before the hand helps, in g.
    pub legs: f64,
    /// The same on soft snow. It pushes back in bursts and folds a leaning skier
    /// long before the legs are at their limit.
    pub soft_legs: f64,
    /// Hardest it brakes the fall just before the touch, and the body alone
    /// once the skis are down and the legs cannot do it, in g. The skier should be
    /// seen to fold.
    pub cushion: [f64; 2],
    /// The same where the ground bends up under a skier who is already on it, in g.
    pub valley: f64,
    /// Time in the air over which the left trigger turns from a brake into a
    /// grab, s.
    pub held: [f64; 2],
    /// How long after the touch it stays one, and how long it then takes to brake
    /// in full, s.
    pub again: [f64; 2],
    /// How much a light pull on it counts against its travel, the time a whole pull
    /// takes to brake in full, and the time to let go, s.
    pub squeeze: [f64; 3],
    /// Speeds from which it is that gentle, none of it and all of it, m/s. A slow
    /// skier needs no such care.
    pub squeeze_from: [f64; 2],
}

impl Default for FlightTuning {
    fn default() -> Self {
        Self {
            clear: 0.15,
            upright: [0.1, 0.9],
            square: [0.7, 0.25],
            tip: 1.8,
            bend: 0.25,
            reach: 0.86,
            style: [0.06, 0.22],
            swing: [6.0, 1.4],
            soft: 5.5,
            spare: [0.0, 4.0],
            steep: [0.1, 0.4],
            worst: [8.0, 9.5],
            sink: [20.0e3, 90.0],
            legs: 1.5,
            soft_legs: 0.8,
            cushion: [9.0, 2.0],
            valley: 12.0,
            held: [0.2, 0.4],
            again: [0.3, 0.5],
            squeeze: [0.5, 0.3, 0.12],
            squeeze_from: [3.0, 7.0],
        }
    }
}

/// One stretch of time off the snow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Flight {
    /// Time in the air so far, s.
    pub air: f64,
    /// Time left until the skis touch, s, with the drag as it is now. The legs and the
    /// balance get ready by it.
    pub left: f64,
    /// How much later than that it will really be, s, because the drag gets less as it
    /// turns with the fall. On the biggest jumps that is a sixth, which a turn has to know.
    pub later: f64,
    /// Which way was up at takeoff.
    from: DVec3,
    /// Slope of the ground around the landing.
    pub(super) landing: DVec3,
    /// How far the skis will go down into the snow there, m.
    soft: f64,
    look: u32,
    /// Speed the hand has taken out of this fall, m/s.
    taken: f64,
    /// Speed straight into the snow of the landing now going on, m/s.
    hit: f64,
}

impl Flight {
    /// Back on the snow, or not off it yet.
    pub fn end(&mut self, dt: f64) {
        *self = Self {
            hit: self.hit * exp(-dt / 1.5),
            ..Self::default()
        };
    }

    /// Speed straight into the snow of the landing now going on, m/s, with the
    /// help already taken off.
    pub fn hit(&self) -> f64 {
        self.hit
    }

    /// What the legs still have to take of a speed straight into the snow, m/s, when the
    /// skis are through the soft part of it.
    pub fn through(&self, t: &FlightTuning, into: f64) -> f64 {
        sqrt(fmax(into * into - 2.0 * t.sink[1] * self.soft, 0.0))
    }

    /// How much the hand still helps with a landing, 0 to 1. One that is too hard
    /// even so is a crash.
    pub fn bearable(&self, t: &FlightTuning) -> f64 {
        1.0 - smoothstep(t.worst[0], t.worst[1], self.hit)
    }

    /// Which way the skier should take for up now. `up` is what they took for it
    /// last tick, `at` and `v` are the place and speed of the feet and `pull` is
    /// gravity and air drag, m/s².
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        t: &FlightTuning,
        terrain: &dyn Terrain,
        up: DVec3,
        at: DVec3,
        v: DVec3,
        pull: DVec3,
        dt: f64,
    ) -> DVec3 {
        if self.air == 0.0 {
            self.from = up;
        }
        self.air += dt;
        self.left = fmax(self.left - dt, 0.0);
        self.later = fmin(self.later, self.left);
        if self.look == 0 {
            self.look = LOOK;
            self.left = time_to_ground(terrain, at, v, pull);
            let down = at + v * self.left + pull * (0.5 * self.left * self.left);
            self.landing = slope_around(terrain, down, v);
            let fades = (pull + DVec3::Y * G).length() / fmax(v.length(), 1.0);
            let cubed = self.left * self.left * self.left;
            let above = -pull.dot(self.landing) * fades * cubed / 6.0;
            let closing = -(v + pull * self.left).dot(self.landing);
            self.later = clamp(above / fmax(closing, 1.0), 0.0, 0.25 * self.left);
            // Only just before the touch, as it takes a while to work out.
            if self.left < 0.1 {
                let mut snow = ContactProfile::default();
                terrain.profile(down.x, down.z, &mut snow);
                self.soft = fmin(snow.depth_at(t.sink[0]), snow.depth);
            }
        }
        self.look -= 1;
        let straight = smoothstep(t.upright[0], t.upright[1], self.air);
        let square = self.square(t);
        let to = self
            .from
            .lerp(DVec3::Y, straight)
            .lerp(self.landing, square);
        turned(up, to.normalize_or(up), t.tip * dt, dt / 0.05)
    }

    /// How far the skier has turned to the landing, 0 to 1.
    fn square(&self, t: &FlightTuning) -> f64 {
        1.0 - smoothstep(t.square[1], t.square[0], self.left)
    }

    /// How much this is a long flight with nothing to do yet, 0 to 1.
    pub fn calm(&self, t: &FlightTuning) -> f64 {
        smoothstep(t.upright[0], t.upright[1], self.air) * (1.0 - self.square(t))
    }

    /// Brakes a fall onto the snow, m/s², over the last metre or two, so that the
    /// legs can take the rest. It acts square to the slope they land on, as the
    /// snow will, and so never along it. `gap` is the height of the boots over the
    /// snow and `ready` how well the skier is set to land, 0 to 1.
    pub fn cushion(&mut self, t: &FlightTuning, gap: f64, v: DVec3, ready: f64, dt: f64) -> DVec3 {
        let into = -v.dot(self.landing);
        // The skis bounce off a hard landing for a moment. That is still the same one.
        if self.air > t.upright[0] {
            self.hit = self.through(t, fmax(into, 0.0));
        }
        let steep = smoothstep(t.steep[0], t.steep[1], acos(self.landing.y));
        let spare = lerp(t.spare[0], t.spare[1], steep) * ready;
        let to = fmax(t.soft, into + self.taken - spare);
        if self.air == 0.0 || into <= to {
            return DVec3::ZERO;
        }
        let needs = (into * into - to * to) / (2.0 * fmax(gap, 0.05));
        let most = t.cushion[0] * G;
        let brake = fmin(needs, most) * smoothstep(0.4, 0.7, needs / most);
        self.taken += brake * dt;
        self.landing * brake
    }

    /// How fast to swing the skis round, rad/s to the right. Nothing turns the
    /// path in the air, so skis that turned with the stick would land across it
    /// and throw the skier over them. Point them along it, a little into the
    /// turn to come.
    pub fn swing(&self, t: &FlightTuning, stick: f64, skid: f64) -> f64 {
        let [quick, most] = t.swing;
        let aside = stick * lerp(t.style[0], t.style[1], self.calm(t));
        clamp(quick * (aside - skid), -most, most)
    }
}

/// `from` turned toward `to`, both of length 1, by at most `most`, and by no more
/// than a share of what is left, so that it does not stop with a jolt.
fn turned(from: DVec3, to: DVec3, most: f64, share: f64) -> DVec3 {
    let angle = acos(clamp(from.dot(to), -1.0, 1.0));
    let step = fmin(most, share * angle);
    if angle < 1e-6 {
        return to;
    }
    from.lerp(to, fmin(step / angle, 1.0)).normalize()
}

/// In the air the left trigger is a grab. Still down at the touch, it would throw
/// the skis into a hard stop in the middle of the landing, so it only becomes a
/// brake again once that is over, or when it has been let go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    aloft: f64,
    /// Time until it brakes in full, s.
    wait: f64,
    /// How much it brakes now. A finger is all the way down within 0.05 s, which
    /// would throw the skis sideways at a mere tap.
    #[serde(default)]
    now: f64,
}

impl Held {
    /// How much of a trigger pulled by `pull` is meant as a brake.
    /// `speed` is None in the air.
    pub fn step(&mut self, t: &FlightTuning, pull: f64, speed: Option<f64>, dt: f64) -> f64 {
        let [settle, fade] = t.again;
        self.aloft = speed.map_or(self.aloft + dt, |_| 0.0);
        let jump = smoothstep(t.held[0], t.held[1], self.aloft);
        self.wait = fmax(self.wait - dt, (settle + fade) * jump);
        if pull < 0.02 {
            self.wait = 0.0;
        }
        let gentle = smoothstep(t.squeeze_from[0], t.squeeze_from[1], speed.unwrap_or(0.0));
        let [light, on, off] = t.squeeze;
        let light = lerp(1.0, light, gentle);
        let meant = pull * (light + (1.0 - light) * pull);
        let meant = meant * (1.0 - clamp(self.wait / fade, 0.0, 1.0));
        let most = |time| dt / fmax(time * gentle, dt);
        self.now = clamp(meant, self.now - most(off), self.now + most(on));
        self.now
    }
}

/// How long until something at `at` with speed `v` falls onto the ground, s.
fn time_to_ground(terrain: &dyn Terrain, at: DVec3, v: DVec3, pull: DVec3) -> f64 {
    let mut t = 0.0;
    for _ in 0..60 {
        let p = at + v * t + pull * (0.5 * t * t);
        let gap = p.y - terrain.surface(p.x, p.z).height;
        if gap < 0.05 || t > 12.0 {
            break;
        }
        // No ground rises faster than about 60 degrees for long.
        let speed = (v + pull * t).length();
        let soon = gap / (1.5 * speed + 2.0);
        // Falling from a standstill takes longer than that looks.
        t += fmax(fmin(soon, sqrt(2.0 * gap / G)), 0.004);
    }
    t
}

/// Average slope of the few metres of ground a landing takes.
fn slope_around(terrain: &dyn Terrain, at: DVec3, v: DVec3) -> DVec3 {
    let along = v.with_y(0.0).normalize_or(DVec3::Z);
    let across = DVec3::Y.cross(along);
    let mut sum = DVec3::ZERO;
    for (ahead, aside) in [(0.0, 0.0), (3.0, 0.0), (7.0, 0.0), (3.0, 2.0), (3.0, -2.0)] {
        let p = at + along * ahead + across * aside;
        sum += terrain.surface(p.x, p.z).normal();
    }
    sum.normalize_or(DVec3::Y)
}
