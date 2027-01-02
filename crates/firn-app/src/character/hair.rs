//! Hair that hangs is a handful of locks. Each is a chain of points with weight that the
//! head carries along, that air and gravity pull at, and that lies on what is under it.
//!
//! Points are kept from the centre of mass, in world axes, like clothes (`cloth.rs`): only
//! a change of speed swings them, wherever the skier is put down. Every link of a lock is
//! a place of its own for the mesh, after the bones of the body.

use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use crate::mesh::MAX_BONES;
use firn_sim::math::smoothstep;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use std::f64::consts::TAU;

/// Links of all locks together.
pub const LINKS: usize = 36;
/// The first of their places.
pub const FIRST: usize = BONE_COUNT;
/// What comes after them.
pub const END: usize = FIRST + LINKS;

const _: () = assert!(END < MAX_BONES);

/// The longest step of the motion, s.
const STEP: f64 = 1. / 240.;
/// A longer gap between two pictures is a cut, s.
const CUT: f64 = 0.25;
/// Steps in which hair finds its place after a cut.
const SETTLE: usize = 240;
const G: f64 = 9.81;
/// A lock is not whipped faster than this past the skier, m/s.
const FASTEST: f64 = 25.;

/// How one kind of hair moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Feel {
    /// How strongly the root and the end keep the way they are cut, 1/s².
    pub stiff: [f64; 2],
    /// How strongly a link stays in line with the one above it, 1/s².
    pub bend: f64,
    /// The most it folds there beyond how it is cut, rad.
    pub fold: f64,
    /// How soon it comes to rest, 1/s.
    pub calm: f64,
    /// How much the air takes hold of it.
    pub air: f64,
    /// How far neighbours part, as a multiple of how they lie.
    pub apart: f64,
    /// It lies on the back and follows that, not the turn of the head.
    pub back: bool,
    /// It only lies as it is cut, on what is under it, and is straight by itself.
    pub limp: bool,
}

/// The locks of a haircut on the body that wears it: where each turns, from its root on
/// the head to its end, in the standing pose, m.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    pub locks: Vec<Vec<Vec3>>,
    pub feel: Feel,
    pub pack: bool,
    /// The middle and the half widths of a hood that is down behind the neck, with room for
    /// half a lock.
    pub hood: Option<[Vec3; 2]>,
}

/// A round part of the body, held by a bone. Ends in the standing pose, m.
#[derive(Clone, Copy, Debug)]
struct Limb {
    bone: Bone,
    ends: [DVec3; 2],
    thick: f64,
}

/// Share of its weight that hair carries by the way it is cut, at the root and the end.
const BORNE: [f64; 2] = [0.90, 0.40];
/// How soon it stops where it rubs on something, 1/s.
const RUB: f64 = 40.;

/// Limbs that hair lies on.
const LIMBS: usize = 7;

#[derive(Clone, Debug)]
struct Point {
    /// In the standing pose.
    rest: DVec3,
    /// How near its middle comes to each limb. No farther than it is made.
    room: [f64; LIMBS],
    at: DVec3,
    speed: DVec3,
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    head: RigidTransform,
    chest: DQuat,
    /// The way the hips face.
    ahead: DVec3,
    limbs: [[DVec3; 2]; LIMBS],
    hood: RigidTransform,
}

#[derive(Clone, Debug)]
struct Worn {
    locks: Vec<Vec<Point>>,
    limbs: [Limb; LIMBS],
    hood: Option<[DVec3; 2]>,
    feel: Feel,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Hair {
    worn: Option<Worn>,
    /// Only skiers arriving on the timetable share a settling budget.
    pub(super) budget: Option<usize>,
    remaining: usize,
    last: Option<(Pose, DVec3)>,
    /// How many eddies have passed over the head.
    eddies: f64,
}

fn limbs(skel: &Skeleton, pack: bool) -> [Limb; LIMBS] {
    // On the 1.80 m skier.
    let on = |x: f64, y: f64, z: f64| {
        let foot = DVec3::Y * 0.14;
        (DVec3::new(x, y, z) - foot) * skel.scale + foot
    };
    let limb = |bone, from, to, thick: f64| Limb {
        bone,
        ends: [from, to],
        thick: thick * skel.scale,
    };
    let joint = |b: Bone| skel.bind[b.idx()].p;
    let load = joint(Bone::Pack);
    let load = [-0.11, 0.09].map(|y| load + DVec3::Y * y);
    let head = joint(Bone::Head) + DVec3::new(0., 0.085, -0.002) * skel.scale;
    [
        limb(Bone::Head, head, head, 0.108),
        limb(Bone::Neck, on(0., 1.50, -0.01), joint(Bone::Head), 0.066),
        limb(
            Bone::Spine3,
            on(0., 1.20, -0.02),
            on(0., 1.42, -0.02),
            0.200,
        ),
        limb(
            Bone::Spine3,
            on(-0.14, 1.44, -0.02),
            on(0.14, 1.44, -0.02),
            0.105,
        ),
        limb(
            Bone::UpperArmL,
            joint(Bone::UpperArmL),
            joint(Bone::ForearmL),
            0.085,
        ),
        limb(
            Bone::UpperArmR,
            joint(Bone::UpperArmR),
            joint(Bone::ForearmR),
            0.085,
        ),
        limb(Bone::Pack, load[0], load[1], if pack { 0.17 } else { 0. }),
    ]
}

fn on_segment(p: DVec3, [from, to]: [DVec3; 2]) -> DVec3 {
    let line = to - from;
    let t = (p - from).dot(line) / line.length_squared().max(1e-8);
    from + line * t.clamp(0., 1.)
}

/// Link `i` of a lock, bent against the one above it only as it is cut, or not at all if it
/// is `limp`. `root` turns the first.
fn in_line(lock: &[Point], i: usize, root: DQuat, limp: bool) -> DVec3 {
    let made = lock[i].rest - lock[i - 1].rest;
    if i == 1 {
        return root * made;
    }
    let cut = lock[i - 1].rest - lock[i - 2].rest;
    let lies = (lock[i - 1].at - lock[i - 2].at).normalize_or(DVec3::NEG_Y);
    if limp {
        return lies * made.length();
    }
    let cut = (root * cut).normalize_or(DVec3::NEG_Y);
    DQuat::from_rotation_arc(cut, lies) * root * made
}

/// `p`, or the nearest place `room` from the middle of a limb, and whether it touches.
fn outside(p: DVec3, limb: [DVec3; 2], room: f64) -> (DVec3, bool) {
    let middle = on_segment(p, limb);
    let off = p - middle;
    let far = off.length();
    if far < room && far > 1e-5 {
        (middle + off * (room / far), true)
    } else {
        (p, false)
    }
}

/// `p`, or the place over the hood on the way up and back out of it, and whether it touches.
/// The straight way out can lead between the hood and the neck.
fn over_hood(p: DVec3, at: &RigidTransform, hood: Option<[DVec3; 2]>) -> (DVec3, bool) {
    let Some([middle, half]) = hood else {
        return (p, false);
    };
    // It leans back, as in `people/coat.rs`.
    let round = |v: DVec3| DVec3::new(v.x, v.y + v.z * 0.45, v.z - v.y * 0.18) / half;
    // It reaches forward to the neck, so that no lock slips down between them.
    let placed = at.q.conjugate() * (p - at.p);
    let middle = middle + DVec3::Z * (placed.z - middle.z).clamp(0., 0.07);
    let off = placed - middle;
    let from = round(off);
    if from.length_squared() >= 1. {
        return (p, false);
    }
    let way = (off.normalize_or_zero() + DVec3::new(0., 1., -1.)).normalize_or(DVec3::Y);
    let along = round(way);
    let (a, b) = (along.length_squared(), from.dot(along));
    let far = ((b * b + a * (1. - from.length_squared())).sqrt() - b) / a;
    (at.point(middle + off + way * far), true)
}

/// From `from` toward `to`, but by `most` rad at most.
fn toward(from: DVec3, to: DVec3, most: f64) -> DVec3 {
    let angle = from.angle_between(to);
    if angle <= most {
        return to;
    }
    let across = (to - from * from.dot(to)).normalize_or(from.any_orthonormal_vector());
    from * most.cos() + across * most.sin()
}

impl Pose {
    fn new(
        skel: &Skeleton,
        limbs: &[Limb; LIMBS],
        world: &[RigidTransform; BONE_COUNT],
        com: DVec3,
    ) -> Self {
        let skin = |b: Bone| {
            let m = world[b.idx()].compose(skel.inv_bind_rigid[b.idx()]);
            RigidTransform::new(m.p - com, m.q)
        };
        Self {
            head: skin(Bone::Head),
            chest: skin(Bone::Spine3).q,
            ahead: world[Bone::Pelvis.idx()].q * DVec3::Z,
            hood: skin(Bone::Hood),
            limbs: limbs.map(|l| l.ends.map(|p| skin(l.bone).point(p))),
        }
    }

    fn between(&self, to: &Self, t: f64) -> Self {
        Self {
            head: RigidTransform::new(
                self.head.p.lerp(to.head.p, t),
                self.head.q.slerp(to.head.q, t),
            ),
            chest: self.chest.slerp(to.chest, t),
            ahead: self.ahead.lerp(to.ahead, t),
            hood: RigidTransform::new(
                self.hood.p.lerp(to.hood.p, t),
                self.hood.q.slerp(to.hood.q, t),
            ),
            limbs: std::array::from_fn(|i| {
                std::array::from_fn(|k| self.limbs[i][k].lerp(to.limbs[i][k], t))
            }),
        }
    }

    /// The frame of a place `t` of the way down a lock.
    fn frame(&self, feel: &Feel, t: f64) -> DQuat {
        if feel.back {
            self.head.q.slerp(self.chest, smoothstep(0., 0.7, t))
        } else {
            self.head.q
        }
    }
}

/// What moves the hair for the length of a picture.
struct Air<'a> {
    /// Past the head, m/s.
    flow: DVec3,
    /// Gravity less the change of speed of the skier, m/s².
    pull: DVec3,
    eddies: f64,
    /// Height of the snow under a place, if it can be that low.
    floor: Option<&'a dyn Fn(DVec3) -> f64>,
}

impl Worn {
    fn lay(&mut self, pose: &Pose) {
        for lock in &mut self.locks {
            let last = (lock.len() - 1) as f64;
            let mut at = pose.head.point(lock[0].rest);
            let mut above = lock[0].rest;
            for (i, p) in lock.iter_mut().enumerate() {
                at += pose.frame(&self.feel, i as f64 / last) * (p.rest - above);
                above = p.rest;
                (p.at, p.speed) = (at, DVec3::ZERO);
            }
        }
    }

    fn step(&mut self, pose: &Pose, air: &Air, h: f64) {
        let places = |locks: &[Vec<Point>]| -> Vec<Vec<DVec3>> {
            (locks.iter())
                .map(|lock| lock.iter().map(|p| p.at).collect())
                .collect()
        };
        let before = places(&self.locks);
        self.gather();
        let old = places(&self.locks);
        let feel = self.feel;
        let speed = air.flow.length();
        // A bend dies down by itself, or the links would keep each other going.
        let supple = 0.8 * feel.bend.sqrt();
        let lively = speed * speed / (speed * speed + 160.);
        // From behind, the back and the collar keep the wind off what lies on them.
        let ahead = air.flow.dot(pose.ahead) / speed.max(1.);
        let lee = if feel.back {
            1. - 0.92 * ahead.clamp(0., 1.)
        } else {
            1.
        };
        for (j, lock) in self.locks.iter_mut().enumerate() {
            let mut root = pose.head.point(lock[0].rest);
            if feel.back {
                // The head tips it into the hood, which lifts it.
                root = over_hood(root, &pose.hood, self.hood).0;
            }
            // Not faster than a head can turn, or a jump of the pose would crack the whip.
            let carried = ((root - lock[0].at) / h).clamp_length_max(12.);
            (lock[0].at, lock[0].speed) = (root, carried);
            let last = (lock.len() - 1) as f64;
            for i in 1..lock.len() {
                let t = i as f64 / last;
                let frame = pose.frame(&feel, t);
                let made = frame * (lock[i].rest - lock[i - 1].rest);
                // As it is cut it already carries its weight.
                let borne = if feel.limp {
                    0.
                } else {
                    (BORNE[0] + (BORNE[1] - BORNE[0]) * t) * G
                };
                let pull = air.pull + frame * DVec3::Y * borne;
                let home = lock[i - 1].at + made;
                let straight = lock[i - 1].at + in_line(lock, i, pose.frame(&feel, 0.), feel.limp);
                let above = lock[i - 1].speed;
                let p = &mut lock[i];
                // Eddies run down a lock, and no two locks are in the same one.
                let k = (air.eddies * (1. + 0.07 * (j % 4) as f64) - 0.16 * i as f64) * TAU
                    + j as f64 * 2.4;
                let shake = DVec3::new(
                    0.7 * k.sin() + (k * 0.37).sin(),
                    0.7 * (k * 1.31 + 1.).sin(),
                    (k * 0.83 + 2.).sin(),
                ) * (0.13 * speed * lively);
                let wind = air.flow + shake + carried - p.speed;
                // The head shelters what is close behind it.
                let open = (0.30 + 0.70 * t) * feel.air * lee;
                let drag = wind * (0.048 * wind.length()).min(1.05) * open;
                let stiff = feel.stiff[0] + (feel.stiff[1] - feel.stiff[0]) * t;
                let shape = (home - p.at) * stiff + (straight - p.at) * feel.bend;
                let force = pull + drag + shape
                    - (p.speed - carried) * feel.calm
                    - (p.speed - above) * supple;
                p.speed += force * h;
                p.at += p.speed * h;
            }
        }
        for ((lock, old), before) in self.locks.iter_mut().zip(&old).zip(&before) {
            let carried = lock[0].speed;
            for i in 1..lock.len() {
                let above = lock[i - 1].at;
                let made = lock[i].rest - lock[i - 1].rest;
                let long = made.length();
                let straight = in_line(lock, i, pose.frame(&feel, 0.), feel.limp);
                let mut at = lock[i].at;
                let mut rubs = false;
                let free = (lock[i].speed - carried).length();
                let way = (at - above).normalize_or(straight / long);
                at = above + toward(straight / long, way, feel.fold) * long;
                for _ in 0..4 {
                    let mut touches;
                    for (limb, room) in pose.limbs.iter().zip(lock[i].room) {
                        (at, touches) = outside(at, *limb, room);
                        rubs |= touches;
                    }
                    (at, touches) = over_hood(at, &pose.hood, self.hood);
                    rubs |= touches;
                    // Nor may it dip into the hood between its ends.
                    let middle = above.midpoint(at);
                    let (clear, touches) = over_hood(middle, &pose.hood, self.hood);
                    at += (clear - middle) * 2.;
                    rubs |= touches;
                    if let Some(floor) = air.floor {
                        at.y = at.y.max(floor(at));
                    }
                    at = above + (at - above).normalize_or(straight / long) * long;
                }
                let p = &mut lock[i];
                p.at = at;
                // A push from a neighbour is no speed, least of all where it leads nowhere.
                let moved = [at - old[i], at - before[i]];
                let least = moved[usize::from(moved[1].length() < moved[0].length())];
                p.speed = (least / h).clamp_length_max(FASTEST);
                if rubs {
                    // What it lies on stops it, and never drives it.
                    let slip = p.speed - carried;
                    p.speed = carried + slip.clamp_length_max(free) * (-RUB * h).exp();
                }
            }
        }
    }

    /// Neighbours hold on to each other, and do not lie in the same place.
    fn gather(&mut self) {
        for j in 1..self.locks.len() {
            let (before, after) = self.locks.split_at_mut(j);
            let (a, b) = (&mut before[j - 1], &mut after[0]);
            for (a, b) in a.iter_mut().zip(b).skip(1) {
                let made = a.rest.distance(b.rest);
                let off = b.at - a.at;
                let far = off.length();
                let want = far.clamp(made * 0.6, made * self.feel.apart + 0.006);
                let by = off * ((far - want) / far.max(1e-5) * 0.25);
                a.at += by;
                b.at -= by;
                let slip = (b.speed - a.speed) * 0.04;
                a.speed += slip;
                b.speed -= slip;
            }
        }
    }
}

impl Hair {
    /// Puts another cut on, at rest.
    pub fn fit(&mut self, skel: &Skeleton, cut: Option<&Cut>) {
        self.last = None;
        self.worn = cut.map(|cut| {
            let limbs = limbs(skel, cut.pack);
            let point = |p: &Vec3| {
                let rest = p.as_dvec3();
                Point {
                    rest,
                    room: limbs.map(|l| {
                        let made = rest.distance(on_segment(rest, l.ends));
                        made.min(l.thick)
                    }),
                    at: rest,
                    speed: DVec3::ZERO,
                }
            };
            let lock = |line: &Vec<Vec3>| line.iter().map(point).collect();
            debug_assert!(cut.locks.iter().map(|l| l.len() - 1).sum::<usize>() <= LINKS);
            Worn {
                locks: cut.locks.iter().map(lock).collect(),
                limbs,
                hood: cut.hood.map(|h| h.map(|v| v.as_dvec3())),
                feel: cut.feel,
            }
        });
    }

    /// Lets it hang anew from where the head is next.
    pub fn cut(&mut self) {
        self.last = None;
    }

    /// Moves the hair on by `dt` to the pose in `world`. `flow` is the air past the head.
    pub fn step(
        &mut self,
        skel: &Skeleton,
        world: &[RigidTransform; BONE_COUNT],
        s: &Snapshot,
        flow: DVec3,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let Some(worn) = &mut self.worn else {
            return;
        };
        let now = Pose::new(skel, &worn.limbs, world, s.com);
        let last = self.last.replace((now, s.velocity)).filter(|(last, _)| {
            (0. ..CUT).contains(&dt)
                && last.head.p.distance(now.head.p) < 0.6
                && !s.events.contains(&SimEvent::Restart)
        });
        self.eddies = (self.eddies + dt.min(CUT) * (0.5 + 0.11 * flow.length())) % 1000.;
        let floor = |p: DVec3| ground(s.com.x + p.x, s.com.z + p.z) - s.com.y + 0.010;
        let low = s.mode == SkierMode::Crashed || s.rise > 0.;
        let mut air = Air {
            flow,
            pull: DVec3::NEG_Y * G,
            eddies: self.eddies,
            floor: low.then_some(&floor),
        };
        if last.is_none() {
            self.remaining = SETTLE;
        }
        if self.remaining == SETTLE {
            worn.lay(&now);
        }
        if self.remaining > 0 {
            let steps = self.remaining.min(self.budget.unwrap_or(SETTLE));
            for _ in 0..steps {
                worn.step(&now, &air, STEP);
            }
            self.remaining -= steps;
            if let Some(left) = &mut self.budget {
                *left -= steps;
            }
            return;
        }
        let (last, velocity) = last.unwrap();
        if dt <= 0. {
            return;
        }
        air.pull -= ((s.velocity - velocity) / dt).clamp_length_max(120.);
        let steps = (dt / STEP).ceil().max(1.);
        for k in 1..=steps as usize {
            let pose = last.between(&now, k as f64 / steps);
            worn.step(&pose, &air, dt / steps);
        }
    }

    /// Every link for the mesh, as it stands from `origin`.
    pub fn places(&self, com: DVec3, origin: DVec3) -> [Mat4; LINKS] {
        let mut all = [Mat4::IDENTITY; LINKS];
        let (Some(worn), Some((pose, _))) = (&self.worn, &self.last) else {
            return all;
        };
        let mut out = all.iter_mut();
        for lock in &worn.locks {
            let last = (lock.len() - 1) as f64;
            for (i, ab) in lock.windows(2).enumerate() {
                let frame = pose.frame(&worn.feel, (i as f64 + 0.5) / last);
                let made = frame * (ab[1].rest - ab[0].rest).normalize_or(DVec3::NEG_Y);
                let lies = (ab[1].at - ab[0].at).normalize_or(made);
                let q = DQuat::from_rotation_arc(made, lies) * frame;
                let at = com + ab[0].at - origin;
                let m = DMat4::from_rotation_translation(q.normalize(), at - q * ab[0].rest);
                if let Some(to) = out.next() {
                    *to = m.as_mat4();
                }
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::super::look::{Look, Part};
    use super::super::people;
    use super::*;

    /// Bob, long, ponytail, braids, curls and locs, as in `people/hair.rs`.
    const HANGING: [u8; 6] = [2, 3, 4, 5, 6, 7];

    fn worn(style: u8, pack: u8) -> (Skeleton, Hair) {
        let mut look = Look::default();
        for (part, style) in [
            (Part::Hair, style),
            (Part::Headwear, 6),
            (Part::Face, 0),
            (Part::Jacket, 0),
            (Part::Pack, pack),
        ] {
            look.part_mut(part).style = style;
        }
        let skel = Skeleton::fitted([-0.88, 0.88], look.body);
        let mut hair = Hair::default();
        hair.fit(&skel, people::locks(&look).as_ref());
        (skel, hair)
    }

    fn still() -> Snapshot {
        Snapshot::default()
    }

    /// The standing skier, turned about the line through the feet.
    fn turned(skel: &Skeleton, by: DQuat) -> [RigidTransform; BONE_COUNT] {
        skel.bind.map(|b| RigidTransform::new(by * b.p, by * b.q))
    }

    fn deep(_: f64, _: f64) -> f64 {
        -100.
    }

    fn points(hair: &Hair) -> impl Iterator<Item = &Vec<Point>> {
        hair.worn.iter().flat_map(|w| &w.locks)
    }

    #[test]
    fn passing_skiers_settle_the_same_hair_over_ten_frames_even_after_a_restart() {
        for style in HANGING {
            let (skel, mut player) = worn(style, 1);
            let world = turned(&skel, DQuat::IDENTITY);
            let mut other = player.clone();

            let mut s = still();
            let advance = |hair: &mut Hair, s: &Snapshot| {
                hair.step(&skel, &world, s, DVec3::ZERO, &deep, 1. / 120.);
            };
            advance(&mut player, &s);
            assert_eq!(player.remaining, 0);
            for frame in 1..=4 {
                other.budget = Some(24);
                advance(&mut other, &s);
                assert_eq!(other.remaining, SETTLE - frame * 24);
            }
            s.events.push(SimEvent::Restart);
            for frame in 1..=10 {
                other.budget = Some(24);
                advance(&mut other, &s);
                assert_eq!(other.remaining, SETTLE - frame * 24);
                s.events.clear();
            }
            for (a, b) in points(&player).flatten().zip(points(&other).flatten()) {
                assert!(a.at.distance(b.at) < 0.003);
            }
        }
    }

    #[test]
    fn hair_at_rest_lies_as_it_is_cut() {
        for style in HANGING {
            for pack in [0, 1] {
                let (skel, mut hair) = worn(style, pack);
                let world = turned(&skel, DQuat::IDENTITY);
                for _ in 0..300 {
                    hair.step(&skel, &world, &still(), DVec3::ZERO, &deep, 1. / 60.);
                }
                assert!(points(&hair).count() > 0);
                for p in points(&hair).flatten() {
                    let off = p.at.distance(p.rest);
                    // Braids are limp, and hang straight down from where they are tied.
                    let most = if style == 5 { 0.12 } else { 0.06 };
                    assert!(off < most, "style {style} pack {pack}: {off} at {}", p.rest);
                    assert!(p.speed.length() < 0.05, "style {style}: {}", p.speed);
                }
            }
        }
    }

    #[test]
    fn locks_stay_whole_and_outside_the_body_in_a_fast_spin() {
        for style in HANGING {
            for fps in [30, 60, 240] {
                let (skel, mut hair) = worn(style, 0);
                for frame in 0..fps * 2 {
                    let t = f64::from(frame) / f64::from(fps);
                    let turn = DQuat::from_rotation_y(t * 6.) * DQuat::from_rotation_x(0.6);
                    let world = turned(&skel, turn);
                    let flow = DVec3::new(3., 0., -20.);
                    hair.step(&skel, &world, &still(), flow, &deep, 1. / f64::from(fps));
                    let (pose, _) = hair.last.unwrap();
                    for lock in points(&hair) {
                        let root = pose.head.point(lock[0].rest);
                        assert!(lock[0].at.distance(root) < 0.03);
                        for ab in lock.windows(2) {
                            let long = ab[0].rest.distance(ab[1].rest);
                            assert!((ab[0].at.distance(ab[1].at) - long).abs() < 1e-6);
                        }
                        for p in &lock[1..] {
                            for (limb, room) in pose.limbs.iter().zip(p.room) {
                                let into = room - p.at.distance(on_segment(p.at, *limb));
                                assert!(into < 0.03, "style {style} {fps} Hz: {into} m");
                            }
                        }
                    }
                }
            }
        }
    }

    /// Where the ends are, on average.
    fn ends(hair: &Hair) -> DVec3 {
        let all: Vec<_> = points(hair).map(|l| l[l.len() - 1].at).collect();
        all.iter().sum::<DVec3>() / all.len() as f64
    }

    #[test]
    fn hair_has_weight() {
        for style in [3, 4] {
            let (skel, mut hair) = worn(style, 0);
            let world = turned(&skel, DQuat::IDENTITY);
            let mut s = still();
            for _ in 0..300 {
                hair.step(&skel, &world, &s, DVec3::ZERO, &deep, 1. / 60.);
            }
            let rest = ends(&hair);
            // Pushed to the left, the ends stay behind, then swing past and come to rest.
            let mut most = [0_f64; 2];
            for frame in 0..480 {
                if frame < 12 {
                    s.velocity.x += 0.25;
                }
                hair.step(&skel, &world, &s, DVec3::ZERO, &deep, 1. / 60.);
                let x = (ends(&hair) - rest).x;
                most = [most[0].min(x), most[1].max(x)];
            }
            assert!(most[0] < -0.03, "style {style} {most:?}");
            assert!(most[1] > 0.004, "style {style} {most:?}");
            let off = ends(&hair).distance(rest);
            assert!(off < 0.015, "style {style}: {off}");
        }
    }

    #[test]
    fn a_headwind_takes_what_hangs_back() {
        for style in HANGING {
            let (skel, mut hair) = worn(style, 0);
            let world = turned(&skel, DQuat::IDENTITY);
            let mut mean = DVec3::ZERO;
            for frame in 0..300 {
                let flow = DVec3::NEG_Z * 22.;
                hair.step(&skel, &world, &still(), flow, &deep, 1. / 60.);
                if frame >= 120 {
                    mean += ends(&hair) / 180.;
                }
            }
            let rest: Vec<_> = points(&hair).map(|l| l[l.len() - 1].rest).collect();
            let rest = rest.iter().sum::<DVec3>() / rest.len() as f64;
            assert!(mean.z < rest.z - 0.01, "style {style}: {rest} -> {mean}");
            let roots = points(&hair).map(|l| l[0].at.z).fold(f64::MAX, f64::min);
            assert!(style != 5 || mean.z < roots, "braids {roots} -> {mean}");
        }
    }

    #[test]
    fn hair_moves_the_same_at_any_frame_rate() {
        let tip = |fps: i32| {
            let (skel, mut hair) = worn(3, 0);
            for frame in 0..=fps {
                let t = f64::from(frame) / f64::from(fps);
                let world = turned(&skel, DQuat::from_rotation_y(2. * t));
                let flow = DVec3::NEG_Z * 6.;
                hair.step(&skel, &world, &still(), flow, &deep, 1. / f64::from(fps));
            }
            ends(&hair)
        };
        let fine = tip(240);
        for fps in [30, 60, 120] {
            let off = tip(fps).distance(fine);
            assert!(off < 0.03, "{fps} Hz: {off} m");
        }
    }

    #[test]
    fn a_hood_on_the_head_holds_the_hair() {
        for (part, style) in [(Part::Headwear, 5), (Part::Hair, 0)] {
            let mut look = Look::default();
            look.part_mut(Part::Hair).style = 3;
            look.part_mut(part).style = style;
            assert!(people::locks(&look).is_none(), "{part:?} {style}");
        }
    }
}
