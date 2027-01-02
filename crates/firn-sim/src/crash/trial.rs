//! Falls to try the ragdoll on, always the same ones, and what is wrong with a
//! fall as it is drawn. Used by the tests, `--example crash` and the pictures.
use super::CrashStart;
use crate::math::{PI, Pcg32, Pose, atan2, fmax, fmin, sqrt};
use crate::ski::Body;
use crate::snapshot::{RAGDOLL_BODIES, RagdollBone as Bone, SkierMode, Snapshot};
use crate::snow::{ContactProfile, SnowPreset, SnowTiles, SurfaceDesc};
use crate::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use crate::test_hill::Plane;
use alloc::{format, string::String, vec::Vec};
use glam::{DQuat, DVec3};

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Skis across the way bite, and the body goes over them.
    Edge,
    /// The tips dive.
    Tips,
    /// Leaned too far into a turn, the hip goes down.
    LowSide,
    /// On the tails and down on the seat.
    Backseat,
    /// Comes down hard and crooked from a jump.
    Landing,
    Tree,
    Rock,
    /// A binding opens.
    Release,
    /// Slow and clumsy.
    Slip,
}

impl Cause {
    pub const ALL: [Self; 9] = [
        Self::Edge,
        Self::Tips,
        Self::LowSide,
        Self::Backseat,
        Self::Landing,
        Self::Tree,
        Self::Rock,
        Self::Release,
        Self::Slip,
    ];
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub cause: Cause,
    pub start: CrashStart,
    pub speed: f64,
    pub slope: f64,
    pub snow: SnowPreset,
    pub solid: Vec<Obstacle>,
}

/// An even slope with trees and rocks on it.
pub struct Ground {
    pub plane: Plane,
    pub solid: Vec<Obstacle>,
}

impl Terrain for Ground {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.plane.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.plane.profile(x, z, out)
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.plane.appearance(x, z)
    }
    fn bounds(&self) -> Bounds {
        self.plane.bounds()
    }
    fn obstacles(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        for o in &self.solid {
            let d = DVec3::new(x - o.position.x, 0., z - o.position.z);
            if d.length() < o.radius + r {
                visit(o);
            }
        }
    }
}

/// A skier in the stance of the game, leaned about the skis.
fn skier(hill: DQuat, lean: DQuat, skis: DQuat, at: DVec3, v: DVec3, spin: DVec3) -> CrashStart {
    let q = lean * hill;
    let body = |x, y, z, mass, r2| {
        let d = q * DVec3::new(x, y, z);
        Body {
            pose: Pose::new(at + d, q),
            velocity: v + spin.cross(d),
            spin,
            mass,
            inertia: DVec3::splat(mass * r2),
            centre: DVec3::ZERO,
        }
    };
    let mut start = CrashStart {
        pelvis: body(0., 0.80, -0.16, 18., 0.024),
        upper: body(0., 1.18, 0.02, 40., 0.09),
        feet: [
            body(0.14, 0., 0., 14.5, 0.08),
            body(-0.14, 0., 0., 14.5, 0.08),
        ],
        attached: [true; 2],
        seed: 0,
    };
    for (foot, x) in start.feet.iter_mut().zip([0.14, -0.14]) {
        let q = skis * hill;
        foot.pose = Pose::new(at + q * DVec3::X * x, q);
        foot.velocity = v;
        foot.spin = DVec3::ZERO;
    }
    start
}

/// The same falls every time: each cause on powder, groomed snow and ice, on
/// gentle and steep slopes, slow and fast, to both sides.
pub fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    for cause in Cause::ALL {
        let pace: &[(f64, f64)] = match cause {
            Cause::Slip => &[(1.5, 6.), (3., 14.), (5., 22.), (4., 32.)],
            _ => &[(8., 12.), (14., 20.), (20., 28.), (27., 25.), (34., 36.)],
        };
        for snow in [
            SnowPreset::ColdPowder,
            SnowPreset::FirmGroomed,
            SnowPreset::Ice,
        ] {
            for &(speed, slope) in pace {
                for side in [1., -1.] {
                    all.push(case(cause, snow, speed, slope, side, all.len() as u64));
                }
            }
        }
    }
    all
}

fn case(cause: Cause, snow: SnowPreset, speed: f64, slope: f64, side: f64, id: u64) -> Case {
    let mut rng = Pcg32::new(id, 41);
    let speed = speed * rng.range(0.9, 1.1);
    let slope = slope + rng.range(-3., 3.);
    let plane = Plane::preset(slope, snow);
    let hill = DQuat::from_rotation_x(plane.slope);
    let [n, along, left] = [DVec3::Y, DVec3::Z, DVec3::X].map(|a| hill * a);
    let turn = |axis: DVec3, angle: f64| DQuat::from_axis_angle(axis, angle);
    // Tips the skier to their left by a positive angle, and forward.
    let over = |to_left: f64, forward: f64| turn(along, -to_left) * turn(left, forward);
    let mut v = along * speed;
    let mut up = 0.02;
    let mut solid = Vec::new();
    let lean;
    let (mut skis, mut spin) = (DQuat::IDENTITY, DVec3::ZERO);
    let mut attached = [true; 2];
    // What is left of the speed of the skis once they are caught.
    let mut caught = 1.;
    let wobble = rng.range(0.85, 1.15);
    match cause {
        Cause::Edge => {
            let yaw = turn(n, side * 1.2 * wobble);
            (lean, skis) = (over(0., 0.55 * wobble) * yaw, yaw);
            spin = left * fmin(1. + speed * 0.25, 6.);
            caught = 0.4;
        }
        Cause::Tips => {
            (lean, skis) = (over(side * 0.1, 0.7 * wobble), over(0., 0.3));
            spin = left * fmin(1.5 + speed * 0.2, 6.);
            caught = 0.5;
        }
        Cause::LowSide => {
            let yaw = turn(n, side * 0.5);
            (lean, skis) = (over(side * 1.25, 0.1) * yaw, over(side * 0.8, 0.) * yaw);
            spin = -along * side * 1.5;
        }
        Cause::Backseat => {
            (lean, skis) = (over(side * 0.12, -0.85 * wobble), over(0., -0.12));
            spin = -left * 1.2;
        }
        Cause::Landing => {
            up = 0.25;
            v -= n * rng.range(5., 10.);
            lean = over(side * 0.35, rng.range(-0.4, 0.5)) * turn(n, side * 0.4);
            skis = lean;
            spin = left * rng.range(-2., 2.) + n * side;
        }
        Cause::Tree | Cause::Rock => {
            let at = along * 1.4 + left * (side * rng.range(0., 0.45));
            lean = over(0., 0.1);
            solid.push(if cause == Cause::Tree {
                Obstacle {
                    kind: ObstacleKind::Tree,
                    position: at.with_y(plane.height(at.x, at.z)),
                    radius: rng.range(0.12, 0.3),
                    height: 9.,
                    variant: 0,
                }
            } else {
                let radius = rng.range(0.5, 1.4);
                let at = along * (radius + 0.7) + left * (side * rng.range(0., 0.8));
                Obstacle {
                    kind: ObstacleKind::Rock,
                    position: at + n * (0.2 * radius),
                    radius,
                    height: 0.,
                    variant: 0,
                }
            });
        }
        Cause::Release => {
            attached = if side > 0. {
                [false, true]
            } else {
                [true, false]
            };
            lean = over(side * 0.3, 0.2);
            spin = left - along * side;
        }
        Cause::Slip => {
            let yaw = turn(n, side * 0.9);
            (lean, skis) = (over(side * 1.05 * wobble, -0.1) * yaw, yaw);
            spin = -along * side * 1.8;
        }
    }
    let mut start = skier(hill, lean, skis, n * up, v, spin);
    (start.attached, start.seed) = (attached, id);
    start.feet.iter_mut().for_each(|f| f.velocity *= caught);
    Case {
        name: format!(
            "{cause:?}-{snow:?}-{speed:.0}-{slope:.0}-{}",
            if side > 0. { "l" } else { "r" }
        ),
        cause,
        start,
        speed,
        slope,
        snow,
        solid,
    }
}

impl Case {
    pub fn ground(&self) -> Ground {
        Ground {
            plane: Plane::preset(self.slope, self.snow),
            solid: self.solid.clone(),
        }
    }
}

/// How far each part reaches from its middle, m: half its length along the
/// limb, and its radius. A little less than the clothes.
const SIZE: [(f64, f64); RAGDOLL_BODIES] = [
    (0.03, 0.12),
    (0.03, 0.11),
    (0.08, 0.13),
    (0.02, 0.105),
    (0.12, 0.045),
    (0.10, 0.04),
    (0.02, 0.04),
    (0.12, 0.045),
    (0.10, 0.04),
    (0.02, 0.04),
    (0.15, 0.07),
    (0.17, 0.055),
    (0.15, 0.07),
    (0.17, 0.055),
    (0.10, 0.06),
];

/// Pairs that are joined, or always near each other.
fn joined(a: usize, b: usize) -> bool {
    const CHAIN: [(usize, usize); 24] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (0, 2),
        (2, 4),
        (4, 5),
        (5, 6),
        (4, 6),
        (2, 7),
        (7, 8),
        (8, 9),
        (7, 9),
        (0, 10),
        (10, 11),
        (0, 12),
        (12, 13),
        (2, 14),
        (1, 14),
        (3, 14),
        (4, 14),
        (7, 14),
        (1, 10),
        (1, 12),
        (10, 12),
    ];
    CHAIN.contains(&(a, b)) || CHAIN.contains(&(b, a))
}

/// Shortest distance between two segments.
pub fn between(a: [DVec3; 2], b: [DVec3; 2]) -> f64 {
    let (d, e, r) = (a[1] - a[0], b[1] - b[0], a[0] - b[0]);
    let (dd, ee, de) = (d.length_squared(), e.length_squared(), d.dot(e));
    let (dr, er) = (d.dot(r), e.dot(r));
    let det = dd * ee - de * de;
    let mut s = if det > 1e-9 {
        ((de * er - ee * dr) / det).clamp(0., 1.)
    } else {
        0.5
    };
    let t = ((de * s + er) / fmax(ee, 1e-12)).clamp(0., 1.);
    s = ((de * t - dr) / fmax(dd, 1e-12)).clamp(0., 1.);
    (a[0] + d * s - b[0] - e * t).length()
}

/// What a limb does against the part it hangs on, radians: bent forward (back
/// for a knee), out to its own side, and turned about itself.
pub fn bend(parent: &Pose, child: &Pose, side: f64) -> [f64; 3] {
    let q = parent.q.conjugate() * child.q;
    let q = if q.w < 0. { -q } else { q };
    let long = sqrt(q.w * q.w + q.y * q.y);
    let twist = DQuat::from_xyzw(0., q.y / fmax(long, 1e-9), 0., q.w / fmax(long, 1e-9));
    let swing = q * twist.conjugate();
    let size = swing.xyz().length();
    let v = swing.xyz() * (2. * atan2(size, swing.w) / fmax(size, 1e-9));
    [v.x, v.z * side, 2. * atan2(twist.y, twist.w) * side]
}

/// Degrees a fit person can reach, lowest and highest: bend, out, turn.
const HUMAN: [(Bone, Bone, f64, [(f64, f64); 3]); 14] = [
    (
        Bone::Pelvis,
        Bone::Abdomen,
        1.,
        [(-25., 45.), (-25., 25.), (-25., 25.)],
    ),
    (
        Bone::Abdomen,
        Bone::Chest,
        1.,
        [(-25., 45.), (-25., 25.), (-25., 25.)],
    ),
    (
        Bone::Chest,
        Bone::Head,
        1.,
        [(-65., 60.), (-45., 45.), (-80., 80.)],
    ),
    (
        Bone::Chest,
        Bone::UpperArmL,
        1.,
        [(-180., 60.), (-50., 180.), (-100., 100.)],
    ),
    (
        Bone::Chest,
        Bone::UpperArmR,
        -1.,
        [(-180., 60.), (-50., 180.), (-100., 100.)],
    ),
    (
        Bone::UpperArmL,
        Bone::ForearmL,
        1.,
        [(-150., 5.), (-12., 12.), (-90., 90.)],
    ),
    (
        Bone::UpperArmR,
        Bone::ForearmR,
        -1.,
        [(-150., 5.), (-12., 12.), (-90., 90.)],
    ),
    (
        Bone::Pelvis,
        Bone::ThighL,
        1.,
        [(-130., 25.), (-35., 55.), (-50., 50.)],
    ),
    (
        Bone::Pelvis,
        Bone::ThighR,
        -1.,
        [(-130., 25.), (-35., 55.), (-50., 50.)],
    ),
    (
        Bone::ThighL,
        Bone::ShankL,
        1.,
        [(-6., 150.), (-10., 10.), (-20., 20.)],
    ),
    (
        Bone::ThighR,
        Bone::ShankR,
        -1.,
        [(-6., 150.), (-10., 10.), (-20., 20.)],
    ),
    (
        Bone::ForearmL,
        Bone::HandL,
        1.,
        [(-80., 80.), (-40., 40.), (-90., 90.)],
    ),
    (
        Bone::ForearmR,
        Bone::HandR,
        -1.,
        [(-80., 80.), (-40., 40.), (-90., 90.)],
    ),
    (
        Bone::Pelvis,
        Bone::Pelvis,
        1.,
        [(0., 0.), (0., 0.), (0., 0.)],
    ),
];

/// What is wrong with a fall, and how it went, from what is drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Whether the skier wears a backpack.
    pub pack: bool,
    /// Seconds until the skier has the skis under them again, or until now.
    pub time: f64,
    pub up_again: bool,
    /// Seconds until slower than a walk, and the way until then, m.
    pub stopped: Option<f64>,
    pub slide: f64,
    pub entry: f64,
    /// Degrees past what a person can do, the worst of all joints, and which.
    pub bent: f64,
    /// Which joint that was, how it was bent, and when, as a share of the way up.
    pub worst: (Option<Bone>, [f64; 3], f64),
    /// Deepest one part was inside another, m, and the share of frames with
    /// more than 2 cm.
    pub inside: f64,
    pub inside_share: f64,
    /// The same for skis inside the body.
    pub pierced: f64,
    pub pierced_share: f64,
    /// Deepest under the snow it lies on, m, skis included, and the share of
    /// frames with more than 3 cm.
    pub buried: f64,
    /// Which part that was (skis are 15 and 16), and when, s.
    pub deepest: (usize, f64),
    pub buried_share: f64,
    /// Whole turns of the chest, and its fastest spin, rad/s.
    pub turns: f64,
    pub spin: f64,
    /// Highest the middle of the body came above the snow, m.
    pub height: f64,
    /// Fastest part against the middle of the body, m/s.
    pub whip: f64,
    /// Most speed won back, m/s.
    pub gain: f64,
    pub lost: usize,
    frames: f64,
    began: f64,
    slowest: f64,
    last: Option<(f64, DVec3, DQuat, [DVec3; RAGDOLL_BODIES])>,
}

impl Seen {
    /// Call for every drawn frame, or for every tick, from the first of the fall.
    pub fn note(&mut self, s: &Snapshot, ground: &dyn Terrain, tiles: &SnowTiles) {
        let speed = s.velocity.length();
        let at = s.ragdoll.map(|b| b.p - s.com);
        if self.last.is_none() {
            (self.began, self.entry, self.slowest) = (s.time, speed, speed);
        }
        if s.mode != SkierMode::Crashed {
            self.up_again = true;
            return;
        }
        self.time = s.time - self.began;
        self.frames += 1.;
        if let Some((then, com, chest, old)) = self.last {
            let dt = fmax(s.time - then, 1e-6);
            if self.stopped.is_none() {
                self.slide += (s.com - com).length();
            }
            let turn = chest.angle_between(s.upper.q);
            let turn = fmin(turn, 2. * PI - turn);
            self.turns += turn / (2. * PI);
            self.spin = fmax(self.spin, turn / dt);
            for (a, b) in at.iter().zip(old) {
                self.whip = fmax(self.whip, (*a - b).length() / dt);
            }
        }
        self.last = Some((s.time, s.com, s.upper.q, at));
        if speed < 1. && self.stopped.is_none() {
            self.stopped = Some(self.time);
        }
        self.slowest = fmin(self.slowest, speed);
        self.gain = fmax(self.gain, speed - self.slowest);
        self.height = fmax(self.height, s.com.y - ground.height(s.com.x, s.com.z));
        self.lost = self.lost.max(s.skis.iter().filter(|k| !k.attached).count());
        for (a, b, side, limits) in HUMAN {
            if a == b {
                continue;
            }
            let bend = bend(&s.ragdoll[a as usize], &s.ragdoll[b as usize], side);
            for (v, (low, high)) in bend.into_iter().zip(limits) {
                let v = v.to_degrees();
                let off = fmax(low - v, v - high);
                if off > self.bent {
                    self.bent = off;
                    self.worst = (Some(b), bend.map(f64::to_degrees), s.rise);
                }
            }
        }
        let pack = self.pack;
        let solid = |i: usize| i != super::PACK || pack;
        let limb = |i: usize| {
            let (long, r) = SIZE[i];
            let axis = if matches!(i, 0 | 2 | 14) {
                DVec3::X
            } else {
                DVec3::Y
            };
            let p = &s.ragdoll[i];
            ([p.point(axis * long), p.point(-axis * long)], r)
        };
        let ski = |k: usize| {
            let p = &s.skis[k].pose;
            [-0.8, 0.72].map(|z| p.point(DVec3::new(0., 0.02, z)))
        };
        let mut inside: f64 = 0.;
        let mut pierced: f64 = 0.;
        for a in (0..RAGDOLL_BODIES).filter(|&i| solid(i)) {
            let (one, r) = limb(a);
            for b in (0..a).filter(|&i| solid(i)) {
                if !joined(a, b) {
                    let (two, q) = limb(b);
                    inside = fmax(inside, r + q - between(one, two));
                }
            }
            for k in 0..2 {
                if s.skis[k].attached && a != 11 + 2 * k {
                    pierced = fmax(pierced, r - between(one, ski(k)));
                }
            }
        }
        // Under the snow means deeper than the pit it has pressed there.
        let mut buried = (0., 0);
        let mut under = |part: usize, p: DVec3, r: f64| {
            let snow = ground.surface(p.x, p.z);
            let deep = (snow.height - p.y) * snow.normal().y + r;
            let deep = deep - f64::from(tiles.cell(p.x, p.z).packed);
            if deep > buried.0 {
                buried = (deep, part);
            }
        };
        for a in (0..RAGDOLL_BODIES).filter(|&i| solid(i)) {
            let (ends, r) = limb(a);
            for p in ends {
                under(a, p, r);
            }
        }
        for k in 0..2 {
            for i in 0..9 {
                let z = f64::from(i) * 0.2 - 0.8;
                let rise = fmax(z.abs() - 0.6, 0.) * 0.3;
                let p = s.skis[k].pose.point(DVec3::new(0., rise + 0.01, z));
                under(RAGDOLL_BODIES + k, p, 0.);
            }
        }
        let share = |now: &mut f64, on: bool, frames: f64| {
            *now += (f64::from(u8::from(on)) - *now) / frames;
        };
        share(&mut self.inside_share, inside > 0.02, self.frames);
        share(&mut self.pierced_share, pierced > 0.02, self.frames);
        share(&mut self.buried_share, buried.0 > 0.03, self.frames);
        self.inside = fmax(self.inside, inside);
        self.pierced = fmax(self.pierced, pierced);
        if buried.0 > self.buried {
            self.buried = buried.0;
            self.deepest = (buried.1, self.time);
        }
    }
}
