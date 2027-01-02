//! Robot skiers (SPEC section 8.7). A pilot looks at the skier and the slope
//! and holds the same stick and triggers a player would.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::input::{Buttons, InputFrame};
use crate::math::{G, asin, clamp, cos, fabs, fmax, sin};
use crate::sim::{Sim, TICK};
use crate::snapshot::SimEvent;
use crate::terrain::Terrain;

/// What a pilot is trying to do.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Plan {
    /// Hands off.
    Glide,
    /// Tuck and point it.
    Schuss,
    /// Hold the stick after a second of gliding.
    Hold(f64),
    /// Link turns: hold the stick until the skis point `across` radians away
    /// from the fall line, then turn the other way.
    Links { stick: f64, across: f64 },
    /// Glide, then turn both skis sideways and brake.
    Stop,
    /// Stand across the slope, slip sideways from 1 s to 2 s, then hold.
    Slip,
    /// A new stick and trigger position every fraction of a second.
    Random,
    /// Ski to a point, speed-checking to stay near `speed`.
    Reach { x: f64, z: f64, speed: f64 },
}

#[derive(Clone, Debug)]
pub struct Pilot {
    pub plan: Plan,
    side: f64,
    time: f64,
    random: u64,
    held: [f64; 5],
    until: f64,
    /// The skis have been turned sideways to stop.
    swung: bool,
    /// Turns finished so far.
    pub turns: u32,
}

impl Pilot {
    pub fn new(plan: Plan, seed: u64) -> Self {
        Self {
            plan,
            side: if seed & 1 == 0 { 1.0 } else { -1.0 },
            time: 0.0,
            random: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            held: [0.0; 5],
            until: 0.0,
            swung: false,
            turns: 0,
        }
    }

    fn roll(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Links turns about the direction `line`, which is level.
    fn link(&mut self, heading: DVec3, line: DVec3, across: f64) -> f64 {
        let right = DVec3::new(-line.z, 0.0, line.x);
        let away = asin(clamp(heading.dot(right), -1.0, 1.0));
        let away = if heading.dot(line) < 0.0 {
            away.signum() * core::f64::consts::FRAC_PI_2
        } else {
            away
        };
        if away * self.side > across {
            self.side = -self.side;
            self.turns += 1;
        }
        self.side
    }

    /// The input for the next tick.
    pub fn drive(&mut self, sim: &Sim, terrain: &dyn Terrain) -> InputFrame {
        let t = self.time;
        self.time += TICK;
        let s = sim.snapshot();
        let foot = (s.boots[0].p + s.boots[1].p) * 0.5;
        let f = s.boots[0].forward() + s.boots[1].forward();
        let heading = DVec3::new(f.x, 0.0, f.z).normalize_or(DVec3::Z);
        let n = terrain.surface(foot.x, foot.z).normal();
        let down = DVec3::new(n.x, 0.0, n.z).normalize_or(heading);
        let speed = s.velocity.length();
        // Stick sideways and forward, go, slow, body.
        let [steer, stance, go, slow, body] = match self.plan {
            Plan::Glide => [0.0; 5],
            Plan::Schuss => [0.0, 0.0, 1.0, 0.0, 0.0],
            Plan::Hold(stick) => [if t > 1.0 { stick } else { 0.0 }, 0.0, 0.0, 0.0, 0.0],
            Plan::Links { stick, across } => {
                [stick * self.link(heading, down, across), 0.0, 0.0, 0.0, 0.0]
            }
            Plan::Stop => match t {
                t if t < 0.5 => [0.0; 5],
                // Pivot until the skis are sideways, then set the edges.
                _ if !self.swung && t < 1.7 => {
                    let v = DVec3::new(s.velocity.x, 0.0, s.velocity.z).normalize_or(heading);
                    self.swung = heading.dot(v) < 0.6;
                    [self.side, 0.0, 0.0, 1.0, 0.0]
                }
                _ => [self.side, 0.0, 0.0, 0.0, 1.0],
            },
            Plan::Slip => [0.0, 0.0, 0.0, f64::from((1.0..2.0).contains(&t)), 0.0],
            Plan::Random => {
                if t >= self.until {
                    self.until = t + 0.15 + 1.2 * self.roll();
                    let push = |v: f64| if v > 0.6 { (v - 0.6) / 0.4 } else { 0.0 };
                    let [a, b, c, d] = [self.roll(), self.roll(), self.roll(), self.roll()];
                    // Any of the three may be down, and the body goes both ways.
                    let e = self.roll();
                    let body = push(e) - push(1.0 - e);
                    self.held = [2.0 * a - 1.0, 1.4 * b - 0.7, push(c), push(d), body];
                }
                self.held
            }
            Plan::Reach { x, z, speed: want } => {
                let to = DVec3::new(x - foot.x, 0.0, z - foot.z);
                let line = to.normalize_or(down);
                // Finish a turn when the skier travels across the line. The
                // tips can swing across long before a skid changes the path.
                let path = DVec3::new(s.velocity.x, 0.0, s.velocity.z).normalize_or(heading);
                let over = speed - want;
                let across = clamp(0.33 + 0.03 * over, 0.18, 1.1);
                let side = self.link(path, line, across);
                // Allow time to roll over and pivot before gravity takes
                // the skier past the target. Ease out of the skid when slow.
                let gravity = G * n.dot(path);
                let check = clamp((over + 0.45 * gravity + 0.25) / 1.8, 0.0, 1.0);
                let stick = 0.45 + 0.55 * check;
                let flex = check * clamp(0.63 + 0.05 * over, 0.0, 0.78);
                if speed < 2.0 && heading.dot(down) < 0.3 {
                    [heading.cross(down).y.signum() * -0.6, 0.2, 0.0, 0.5, 0.0]
                } else {
                    [stick * side, 0.0, 0.0, flex, 0.0]
                }
            }
        };
        InputFrame::from_axes(steer, stance, go, slow, Buttons::default()).with_body(body, 0.0)
    }
}

/// How a run went, summed over its ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    /// Time skied before falling, s, and time asked for.
    pub stood: f64,
    pub asked: f64,
    /// Distance along the path and metres descended.
    pub path: f64,
    pub drop: f64,
    pub speed: f64,
    pub top_speed: f64,
    pub turns: u32,
    /// The fall began with a binding opening.
    pub released: bool,
    /// Averages over the run: lean behind the plan, rad; share of the time with
    /// both skis off the snow; unwanted skid beyond 3 degrees, rad; change of
    /// load from tick to tick over body weight; share of time a joint is at its
    /// limit; tilt of the pelvis out of its posture, rad.
    pub lag: f64,
    pub light: f64,
    pub skid: f64,
    pub rough: f64,
    pub strain: f64,
    pub slouch: f64,
    /// Metres travelled from the moment the plan began to brake.
    pub braked: f64,
    /// Seconds from a held stick to the first half degree of edge the right way,
    /// and to 90% of the edge it settles at.
    pub answer: [f64; 2],
}

/// Skis a plan for `seconds`, or until the skier falls.
pub fn ski(sim: &mut Sim, terrain: &dyn Terrain, pilot: &mut Pilot, seconds: f64) -> Report {
    let ticks = libm::ceil(seconds / TICK) as usize;
    let start = sim.snapshot().com;
    let weight = sim.skier.mass() * crate::math::G;
    let mut r = Report {
        asked: seconds,
        ..Report::default()
    };
    let mut want = sim.skier.control.sense.lean;
    let mut last = weight;
    let mut n = 0.0;
    let mut edges = alloc::vec::Vec::new();
    for i in 0..ticks {
        let input = pilot.drive(sim, terrain);
        let before = sim.snapshot().com;
        sim.step(terrain, &input);
        if sim.fall().is_some() {
            r.released = sim
                .snapshot()
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::BindingRelease { .. }));
            break;
        }
        r.stood = (i + 1) as f64 * TICK;
        let s = &sim.skier;
        let c = &s.control;
        let after = sim.snapshot().com;
        r.path += (after - before).length();
        let t = r.stood;
        match pilot.plan {
            Plan::Stop if t > 0.5 => {
                r.braked += (after - before).length();
                if s.velocity().length() < 1.0 {
                    r.stood = seconds;
                    break;
                }
            }
            Plan::Slip if t > 2.0 => r.braked += (after - before).length(),
            Plan::Hold(stick) if t > 1.0 => {
                edges.push(0.5 * (c.sense.edge[0] + c.sense.edge[1]) * stick.signum());
            }
            _ => {}
        }
        r.top_speed = fmax(r.top_speed, s.velocity().length());
        // Settling after being placed does not count.
        want += (c.lean() - want) * TICK / 0.3;
        if i < 200 {
            continue;
        }
        n += 1.0;
        let load = s.skis[0].report.load + s.skis[1].report.load;
        r.lag += fabs(c.sense.lean - want);
        r.light += f64::from(load < 0.1 * weight);
        r.rough += fabs(load - last) / weight;
        last = load;
        r.skid += fmax(fabs(c.sense.skid - c.skid()) - 0.05, 0.0);
        r.strain += f64::from(c.effort > 0.99);
        let pitch = asin(clamp(s.pelvis.pose.up().dot(c.sense.heading), -1.0, 1.0));
        r.slouch += fmax(fabs(pitch - s.tune.bend[1]) - 0.15, 0.0);
    }
    let end = sim.snapshot().com;
    for x in [
        &mut r.lag,
        &mut r.light,
        &mut r.rough,
        &mut r.skid,
        &mut r.strain,
        &mut r.slouch,
    ] {
        *x /= fmax(n, 1.0);
    }
    if edges.len() > 1000 {
        let half = edges.len() / 2;
        let settled = edges[half..].iter().sum::<f64>() / (edges.len() - half) as f64;
        r.answer = [0.0087, 0.9 * settled].map(|e| {
            let at = edges.iter().position(|x| *x > e).unwrap_or(edges.len());
            at as f64 * TICK
        });
    }
    r.drop = start.y - end.y;
    r.speed = sim.skier.velocity().length();
    r.turns = pilot.turns;
    r
}

/// Heading `angle` radians right of straight down a slope that falls toward +Z.
pub fn aim(angle: f64) -> DVec3 {
    DVec3::new(-sin(angle), 0.0, cos(angle))
}
