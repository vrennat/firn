//! The poles of a course bend over when a skier hits them, and spring back. They
//! never push the skier: hitting one is part of racing.

use super::Style;
use crate::World;
use firn_sim::math::{clamp, cos, fmax, sin};
use firn_sim::snapshot::{RagdollBone, SkierMode, Snapshot};
use firn_sim::terrain::Terrain;
use glam::{DVec2, DVec3, Vec3Swizzles};

/// How the poles are made.
struct Make {
    height: f64,
    radius: f64,
    /// Half the width of a panel, m.
    panel: f64,
    /// How fast a pole swings by itself, 1/s, and what share of that is damped.
    swing: f64,
    damping: f64,
    /// Farthest it goes over, radians.
    flat: f64,
}

const MAKE: Make = Make {
    height: 1.8,
    radius: 0.02,
    panel: 0.375,
    swing: 17.0,
    damping: 0.24,
    flat: 1.5,
};

/// A pole, or the two poles of a panel, on a hinge in the snow.
#[derive(Clone, Copy, Debug)]
pub struct Pole {
    pub foot: DVec3,
    pub height: f64,
    /// From the middle to the pole on one side of a panel, level. Nothing for a
    /// single pole.
    pub half: DVec2,
    /// Whether skiers turn around it. The other pole of the gate is only there to
    /// be seen.
    pub inner: bool,
    pub red: bool,
    /// Which way it leans, level, as long as the angle in radians.
    pub lean: DVec2,
    speed: DVec2,
    /// Seconds since somebody touched it.
    free: f64,
}

/// Somebody hit a pole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knock {
    pub at: DVec3,
    /// A pair of poles stretches a fabric panel between them.
    pub panel: bool,
    /// How fast the part of the body went that hit it, m/s.
    pub speed: f64,
}

/// A round part of a skier, with its speed.
#[derive(Clone, Copy, Debug, Default)]
struct Part {
    p: DVec3,
    v: DVec3,
    r: f64,
}

impl Pole {
    /// Where the middle of it is, `up` metres from the snow along the pole.
    pub fn at(&self, up: f64) -> DVec3 {
        self.foot + self.along() * up
    }
    pub fn along(&self) -> DVec3 {
        let angle = self.lean.length();
        let to = self.lean.normalize_or_zero() * sin(angle);
        DVec3::new(to.x, cos(angle), to.y)
    }

    /// Pushes it out of the way of a part of the body. Tells whether they touch.
    fn push(&mut self, part: &Part) -> bool {
        let mut rel = part.p - self.foot;
        let half = self.half.length();
        if half > 0.0 {
            let to = self.half / half;
            let slide = clamp(rel.xz().dot(to), -half, half);
            rel -= DVec3::new(to.x, 0.0, to.y) * slide;
        }
        let up = clamp(rel.dot(self.along()), 0.05, self.height);
        let gap = self.along() * up - rel;
        let (near, reach) = (gap.length(), part.r + MAKE.radius);
        if near >= reach {
            return false;
        }
        let ahead = part.v.xz().normalize_or_zero();
        let to = (gap.xz() + ahead * 0.5 * part.r).normalize_or_zero();
        let arm = fmax(up, 0.25);
        self.lean += to * ((reach - near) / arm);
        let slower = part.v.xz().dot(to) / arm - self.speed.dot(to);
        self.speed += to * fmax(slower, 0.0);
        true
    }

    fn spring(&mut self, dt: f64) {
        let back = self.lean * (MAKE.swing * MAKE.swing);
        let drag = self.speed * (2.0 * MAKE.damping * MAKE.swing);
        self.speed -= (back + drag) * dt;
        self.lean += self.speed * dt;
        let angle = self.lean.length();
        if angle > MAKE.flat {
            self.lean *= MAKE.flat / angle;
            self.speed = DVec2::ZERO;
        }
    }

    fn still(&self) -> bool {
        self.lean.length_squared() + self.speed.length_squared() < 1.0e-6
    }
}

/// Everything that a skier can hit a pole with.
fn body(snap: &Snapshot) -> [(DVec3, f64); 9] {
    if snap.mode == SkierMode::Crashed {
        use RagdollBone::*;
        let bones = [
            Pelvis, Chest, Head, ShankL, ShankR, ThighL, ThighR, ForearmL, ForearmR,
        ];
        return bones.map(|b| (snap.ragdoll[b as usize].p, 0.13));
    }
    let shin = |i: usize, up: f64, on: f64| {
        let boot = &snap.boots[i];
        (boot.p + boot.up() * up + boot.forward() * on, 0.12)
    };
    let hand = |side: f64| {
        let chest = &snap.upper;
        let out = chest.left() * (0.34 * side) + chest.forward() * 0.4 - chest.up() * 0.2;
        (chest.p + out, 0.12)
    };
    [
        shin(0, 0.12, 0.0),
        shin(1, 0.12, 0.0),
        shin(0, 0.42, 0.16),
        shin(1, 0.42, 0.16),
        (snap.pelvis.p, 0.2),
        (snap.upper.p, 0.26),
        (snap.upper.p + snap.upper.up() * 0.3, 0.2),
        hand(1.0),
        hand(-1.0),
    ]
}

/// Every pole of a place.
#[derive(Clone, Debug, Default)]
pub struct Poles {
    pub all: Vec<Pole>,
}

/// Longest step of the springs, s.
const STEP: f64 = 0.004;
/// Later than this it is another hit, s.
const AGAIN: f64 = 0.25;
/// Farther from the hips than this nothing of a skier reaches, m.
const REACH: f64 = 3.0;

impl Poles {
    /// Stands them in the snow.
    pub fn new(world: &World) -> Self {
        let mut all = Vec::new();
        for course in &world.mountain().courses {
            all.extend(course.poles().map(|(gate, (x, z), inner)| {
                let across = DVec2::from(gate.poles[1]) - DVec2::from(gate.poles[0]);
                // A panel hangs on the near side of its gate's opening.
                let (mut foot, mut half) = (DVec2::new(x, z), DVec2::ZERO);
                if course.plan.style == Style::Giant {
                    half = across.normalize_or_zero() * MAKE.panel;
                    foot += if inner { -half } else { half };
                }
                Pole {
                    foot: DVec3::new(foot.x, world.height(foot.x, foot.y), foot.y),
                    height: MAKE.height,
                    half,
                    inner,
                    red: gate.red,
                    lean: DVec2::ZERO,
                    speed: DVec2::ZERO,
                    free: AGAIN,
                }
            }));
        }
        Self { all }
    }

    /// Moves on with a skier from one moment to the next. After a jump in time, as
    /// in a replay, all of them stand up straight.
    pub fn follow(&mut self, before: &Snapshot, now: &Snapshot, tell: &mut dyn FnMut(Knock)) {
        let time = now.time - before.time;
        if time == 0.0 {
            return;
        }
        if !(0.0..0.3).contains(&time) {
            for pole in &mut self.all {
                (pole.lean, pole.speed) = (DVec2::ZERO, DVec2::ZERO);
            }
            return;
        }
        let steps = (time / STEP).ceil();
        let dt = time / steps;
        let (from, to) = (body(before), body(now));
        let far = (now.com - before.com).length() + REACH;
        for pole in &mut self.all {
            let close = pole.foot.distance_squared(now.com) < far * far;
            if !close && pole.still() {
                continue;
            }
            for i in 1..=steps as usize {
                let t = i as f64 / steps;
                pole.free += dt;
                for (a, b) in from.iter().zip(&to).filter(|_| close) {
                    let part = Part {
                        p: a.0.lerp(b.0, t),
                        v: (b.0 - a.0) / time,
                        r: a.1,
                    };
                    if pole.push(&part) {
                        if pole.free > AGAIN {
                            let speed = part.v.length();
                            tell(Knock {
                                at: part.p,
                                speed,
                                panel: pole.half != DVec2::ZERO,
                            });
                        }
                        pole.free = 0.0;
                    }
                }
                pole.spring(dt);
            }
        }
    }
}
