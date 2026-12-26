//! The other skier, as drawn here: a little late, so that there is always a pose
//! before and one after the moment shown.
//!
//! Poses carry the time of the simulation they come from. That time runs evenly,
//! while the network brings them early or late, so the moment to show follows
//! the quickest of the last second and never the latest.

use std::collections::VecDeque;

use firn_sim::{
    air::Air,
    math::Pose,
    ski::SkiPreset,
    skier::{Landed, Trick},
    snapshot::{RAGDOLL_BODIES, SKI_NODES, SimEvent, SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;

use super::wire::Moment;
use crate::character::{AnimView, Animator, Bone, Look, SKI_BONES, THICK, draw::Shown};

/// How late the skier is shown, s, and the most when the network is uneven.
pub const LATE: [f64; 2] = [0.1, 0.25];
/// On top of what the network varies by: the time between two poses and a frame
/// here, s.
const ROOM: f64 = 0.065;
/// How much faster or slower than life the skier may be shown to get back in time.
const HURRY: f64 = 0.05;
/// Farther off than this the time jumps, s.
const JUMP: f64 = 0.4;
/// A skier of whom nothing new comes glides on and fades after so long, s.
const LOST: f64 = 0.15;
/// How long fading out or in takes, s.
const FADE: f64 = 0.35;
/// How fast a skier who glided on comes back to where they really are, s.
const MEND: f64 = 0.12;
/// How long a trick is talked about, s.
const TOLD: f64 = 3.;
/// Poses kept, two seconds of them.
const KEPT: usize = 40;
/// Nothing is seen of a skier this near to the player or between them and the
/// camera, and all of one farther off, m.
const NEAR: [f64; 2] = [0.8, 2.0];
/// The same for every bone, with room for what is around it.
const LIMB: [f64; 2] = [THICK + 0.1, 1.];
/// Farther off, 3 cm of swinging cloth are hardly a pixel, m.
const CLOTH: f64 = 40.;
/// Where a lost ski goes that is so near, m. It cannot fade without its skier.
const UNDER: f32 = 200.;

struct Knot {
    stretch: u16,
    /// s
    time: f64,
    came: f64,
    moment: Moment,
}

pub struct Partner {
    knots: VecDeque<Knot>,
    /// The stretch being shown.
    stretch: u16,
    /// The moment shown, in the time of the other machine.
    head: Option<f64>,
    now: f64,
    /// Until where the knocks have been told.
    told: f64,
    /// In a run, as far as is known.
    there: bool,
    /// 0 is gone, 1 is there.
    presence: f64,
    /// How far beyond the last pose, s.
    beyond: f64,
    slip: DVec3,
    shown: Snapshot,
    /// The latest trick, and when it was landed in the picture.
    trick: Option<(Trick, Landed, f64)>,
    /// The next picture is the first of a stretch.
    fresh: bool,
    animator: Animator,
    pose: crate::mesh::SkinPose,
    look: Look,
}

impl Default for Partner {
    fn default() -> Self {
        Self {
            knots: VecDeque::with_capacity(KEPT),
            stretch: 0,
            head: None,
            now: 0.,
            told: 0.,
            there: false,
            presence: 0.,
            beyond: 0.,
            slip: DVec3::ZERO,
            shown: Snapshot::default(),
            trick: None,
            fresh: true,
            animator: Animator::new(&Default::default()),
            pose: Default::default(),
            look: Look::default(),
        }
    }
}

impl Partner {
    pub fn wear(&mut self, look: Look) {
        self.look = look;
        self.animator.wear(&look);
    }

    /// The wind of the run moves their clothes as well, as far as `eye` can see it.
    pub fn wind(&mut self, air: Air, eye: DVec3) {
        self.animator.air = air;
        (self.animator).stay_far(self.shown.com.distance_squared(eye) > CLOTH * CLOTH);
    }

    /// Whether the pose goes on from the last one. Others are left out.
    pub fn hear(&mut self, mut moment: Moment, skis: SkiPreset, now: f64) -> bool {
        moment.fit(skis);
        let time = f64::from(moment.time) * 1e-3;
        self.there = true;
        if let Some(last) = self.knots.back() {
            // Stretches count up and start from 0 again after the last one.
            let on = moment.stretch.wrapping_sub(last.stretch);
            if on > u16::MAX / 2 || on == 0 && time <= last.time {
                return false;
            }
        }
        if self.knots.len() >= KEPT {
            self.knots.pop_front();
        }
        self.knots.push_back(Knot {
            stretch: moment.stretch,
            time,
            came: now,
            moment,
        });
        true
    }

    /// Forgets the skier at once, as after a change of mountain.
    pub fn clear(&mut self) {
        self.knots.clear();
        self.trick = None;
        self.head = None;
        self.there = false;
        self.presence = 0.;
        self.fresh = true;
    }

    /// Not skiing any more. Fades out where they are.
    pub fn leave(&mut self) {
        self.there = false;
    }

    /// Where the skier is, while there is one.
    pub fn at(&self) -> Option<DVec3> {
        (self.presence > 0.).then_some(self.shown.com)
    }

    /// The skier, if there and not on the way in or out.
    pub fn whole(&self) -> Option<&Snapshot> {
        (self.presence >= 1. && self.beyond <= 0.).then_some(&self.shown)
    }

    /// The trick they have just landed.
    pub fn trick(&self) -> Option<(Trick, Landed)> {
        let (trick, landed, at) = self.trick?;
        (self.now - at < TOLD).then_some((trick, landed))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn mode(&self) -> SkierMode {
        self.shown.mode
    }

    /// No pose is newer than the picture, which only goes on as they went.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn gliding(&self) -> bool {
        self.beyond > 0. || !self.there
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn velocity(&self) -> DVec3 {
        self.shown.velocity
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> (f64, &Snapshot) {
        (self.presence, &self.shown)
    }

    pub fn step(&mut self, now: f64, hill: &dyn Terrain) {
        let gone = (now - self.now).max(0.);
        self.now = now;
        let dt = gone.min(0.1);
        let goal = self.follow(now, gone, dt, hill);
        let way = if goal { dt / FADE } else { -dt / FADE };
        self.presence = (self.presence + way).clamp(0., 1.);
        if self.presence > 0. {
            self.pose = self.animator.update(
                &self.shown,
                &AnimView {
                    ground: &|x, z| hill.height(x, z),
                    look_ahead: None,
                    dt: dt.min(0.05),
                },
            );
        }
    }

    /// Moves on to the pose of `now`. Tells whether the skier is to be seen.
    fn follow(&mut self, now: f64, gone: f64, dt: f64, hill: &dyn Terrain) -> bool {
        let Some(newest) = self.knots.back().map(|k| k.stretch) else {
            return false;
        };
        let first = self.knots.iter().position(|k| k.stretch == self.stretch);
        if let Some(first) = first
            && (newest == self.stretch || self.presence > 0.)
        {
            // What was before the stretch being shown is over.
            self.knots.drain(..first);
        } else {
            // Out of sight, so now is the time to go somewhere else.
            self.knots.retain(|k| k.stretch == newest);
            self.stretch = newest;
            self.fresh = true;
            self.head = None;
            self.presence = 0.;
        }
        // At least one from here on.
        let count = (self.knots.iter())
            .take_while(|k| k.stretch == self.stretch)
            .count();
        let knots = &self.knots;
        let last = &knots[count - 1];
        let recent = || (knots.iter().take(count)).filter(|k| k.came > last.came - 1.);
        let delays = || recent().map(|k| k.came - k.time);
        let quick = delays().fold(f64::INFINITY, f64::min);
        let slow = delays().fold(f64::NEG_INFINITY, f64::max);
        let late = (ROOM + slow - quick).clamp(LATE[0], LATE[1]);
        let wanted = now - quick - late;
        let head = match self.head {
            Some(head) if gone < JUMP => {
                let head = head + dt;
                let off = wanted - head;
                if off.abs() > JUMP {
                    wanted
                } else {
                    head + off.clamp(-HURRY * dt, HURRY * dt)
                }
            }
            _ => wanted,
        };
        self.head = Some(head);
        if head < knots[0].time {
            return false;
        }
        let i = (0..count).rfind(|&i| knots[i].time <= head).unwrap_or(0);
        let glided = self.beyond;
        self.beyond = (head - last.time).max(0.);
        let mut s = if i + 1 < count {
            let (a, b) = (&knots[i], &knots[i + 1]);
            let span = b.time - a.time;
            between(
                &a.moment.skier,
                &b.moment.skier,
                (head - a.time) / span,
                span,
            )
        } else {
            glide(&last.moment.skier, self.beyond, hill)
        };
        s.time = head;
        s.tick = (head * 1e3) as u64;
        if self.fresh {
            self.fresh = false;
            self.told = head;
            self.slip = DVec3::ZERO;
            s.events.push(SimEvent::Restart);
        } else {
            if glided > 0. && self.presence > 0. && self.beyond < glided {
                let expected = self.shown.com + s.velocity * dt;
                self.slip = (expected - s.com).clamp_length_max(3.);
            }
            self.slip *= (-dt / MEND).exp();
            shift(&mut s, self.slip);
            let new = (knots.iter().take(count)).filter(|k| k.time > self.told && k.time <= head);
            for knot in new {
                let knocks = &knot.moment.knocks;
                if knocks.landing > 0. {
                    let speed = knocks.landing;
                    s.events.push(SimEvent::Landing { speed });
                }
                if knocks.crash {
                    s.events.push(SimEvent::Crash { energy: 0. });
                }
                if knocks.body > 0. {
                    s.events.push(SimEvent::BodyImpact {
                        position: s.com,
                        speed: knocks.body,
                    });
                }
                if let Some((trick, landed)) = knocks.trick {
                    s.events.push(SimEvent::Trick { trick, landed });
                    self.trick = Some((trick, landed, now));
                }
                if knocks.up {
                    s.events.push(SimEvent::BackUp);
                }
            }
            self.told = head;
        }
        self.shown = s;
        self.there && newest == self.stretch && self.beyond < LOST
    }

    /// The skier for the picture from `eye`, with the player's own at `own`.
    pub fn shown(&self, eye: DVec3, own: DVec3) -> Option<Shown> {
        // Of the body as it is drawn. The animator does not take a pose as it is.
        let seen = |part| clear(part, eye, own, LIMB);
        let (mut limbs, mut lost) = (1_f64, [1_f64; 2]);
        for (bone, part) in self.animator.parts(&self.pose) {
            let ski = (0..2).find(|&i| (0..SKI_BONES).any(|j| Bone::ski_bone(i, j) == bone));
            match ski.filter(|&i| !self.shown.skis[i].attached) {
                Some(i) => lost[i] = lost[i].min(seen(part)),
                None => limbs = limbs.min(seen(part)),
            }
        }
        let fade = self.presence * limbs.min(clear([self.shown.com; 2], eye, own, NEAR));
        (fade > 0.).then(|| {
            let mut pose = self.pose.clone();
            for i in (0..2).filter(|&i| lost[i] < 1.) {
                for bone in (0..SKI_BONES).map(|j| Bone::ski_bone(i, j)) {
                    pose.bones[bone.idx()].w_axis.y -= UNDER;
                }
            }
            Shown {
                pose,
                look: self.look,
                skis: self.animator.skis(),
                fade: fade as f32,
                on_plinth: false,
            }
        })
    }
}

/// How much is seen of something that goes from `a` to `b`: nothing at `near[0]`
/// from the player or from the line between them and the camera, and all of it at
/// `near[1]`.
fn clear(part: [DVec3; 2], eye: DVec3, own: DVec3, near: [f64; 2]) -> f64 {
    let t = ((gap([eye, own], part) - near[0]) / (near[1] - near[0])).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Between two straight lines from end to end, m.
fn gap([a, b]: [DVec3; 2], [c, d]: [DVec3; 2]) -> f64 {
    let to = |p: DVec3, from: DVec3, way: DVec3| {
        let t = (p - from).dot(way) / way.length_squared().max(1e-9);
        p.distance(from + way * t.clamp(0., 1.))
    };
    let (u, v, w) = (b - a, d - c, a - c);
    let ends = [to(a, c, v), to(b, c, v), to(c, a, u), to(d, a, u)];
    let ends = ends.into_iter().fold(f64::INFINITY, f64::min);
    // Or they are nearest somewhere between their ends.
    let (uu, uv, vv) = (u.dot(u), u.dot(v), v.dot(v));
    let flat = uu * vv - uv * uv;
    if flat <= 1e-9 {
        return ends;
    }
    let s = (uv * v.dot(w) - vv * u.dot(w)) / flat;
    let t = (uu * v.dot(w) - uv * u.dot(w)) / flat;
    if (0. ..=1.).contains(&s) && (0. ..=1.).contains(&t) {
        ends.min((a + u * s).distance(c + v * t))
    } else {
        ends
    }
}

fn poses(s: &mut Snapshot) -> impl Iterator<Item = &mut Pose> {
    [&mut s.pelvis, &mut s.upper]
        .into_iter()
        .chain(&mut s.boots)
        .chain(s.skis.iter_mut().map(|k| &mut k.pose))
        .chain(&mut s.ragdoll)
}

fn shift(s: &mut Snapshot, by: DVec3) {
    s.com += by;
    poses(s).for_each(|p| p.p += by);
}

/// Goes on for `time` seconds from the last that is known, slower and slower.
fn glide(from: &Snapshot, time: f64, hill: &dyn Terrain) -> Snapshot {
    let mut s = from.clone();
    let slowing = 0.3;
    let time = slowing * (1. - (-time / slowing).exp());
    let mut way = s.velocity * time;
    if s.mode == SkierMode::Airborne {
        way.y -= 4.9 * time * time;
    } else {
        let (a, b) = (s.com, s.com + way);
        way.y = hill.height(b.x, b.z) - hill.height(a.x, a.z);
    }
    shift(&mut s, way);
    s
}

/// The skier `t` of the way from `a` to `b`, which are `span` seconds apart. The
/// centre of mass follows the curve that its speeds ask for, everything else goes
/// along with it.
fn between(a: &Snapshot, b: &Snapshot, t: f64, span: f64) -> Snapshot {
    let lerp = |a: f64, b: f64| a + (b - a) * t;
    let mut s = if t < 0.5 { a.clone() } else { b.clone() };
    let (t2, t3) = (t * t, t * t * t);
    s.com = a.com * (2. * t3 - 3. * t2 + 1.)
        + a.velocity * (span * (t3 - 2. * t2 + t))
        + b.com * (3. * t2 - 2. * t3)
        + b.velocity * (span * (t3 - t2));
    s.velocity = a.velocity.lerp(b.velocity, t);
    let com = s.com;
    let mix = |p: &Pose, q: &Pose| {
        let at = com + (p.p - a.com).lerp(q.p - b.com, t);
        Pose::new(at, p.q.slerp(q.q, t))
    };
    s.pelvis = mix(&a.pelvis, &b.pelvis);
    s.upper = mix(&a.upper, &b.upper);
    for i in 0..2 {
        s.boots[i] = mix(&a.boots[i], &b.boots[i]);
        let (k, p, q) = (&mut s.skis[i], &a.skis[i], &b.skis[i]);
        // A ski that has come off does not travel with the skier.
        k.pose = if p.attached && q.attached {
            mix(&p.pose, &q.pose)
        } else {
            p.pose.mix(&q.pose, t)
        };
        for j in 0..SKI_NODES {
            k.nodes[j].height = lerp(p.nodes[j].height, q.nodes[j].height);
            k.nodes[j].twist = lerp(p.nodes[j].twist, q.nodes[j].twist);
        }
        k.edge_angle = lerp(p.edge_angle, q.edge_angle);
        k.load = lerp(p.load, q.load);
        k.sinkage = lerp(p.sinkage, q.sinkage);
        k.spray_rate = lerp(p.spray_rate, q.spray_rate);
        k.hardness = lerp(p.hardness, q.hardness);
    }
    let fallen = |s: &Snapshot| s.mode == SkierMode::Crashed;
    match (fallen(a), fallen(b)) {
        (true, true) => {
            for i in 0..RAGDOLL_BODIES {
                s.ragdoll[i] = mix(&a.ragdoll[i], &b.ragdoll[i]);
            }
            s.rise = lerp(a.rise, b.rise);
        }
        // Only one of the two knows how the body lies.
        (true, false) | (false, true) => {
            let known = if fallen(a) { a } else { b };
            for i in 0..RAGDOLL_BODIES {
                let p = known.ragdoll[i];
                s.ragdoll[i] = Pose::new(com + (p.p - known.com), p.q);
            }
        }
        (false, false) => {}
    }
    let (c, p, q) = (&mut s.control, &a.control, &b.control);
    c.edge_target = lerp(p.edge_target, q.edge_target);
    c.stance = lerp(p.stance, q.stance);
    c.effort = lerp(p.effort, q.effort);
    c.tuck = lerp(p.tuck, q.tuck);
    c.pole = lerp(p.pole, q.pole);
    c.stick = lerp(p.stick, q.stick);
    c.draw = lerp(p.draw, q.draw);
    c.side = lerp(p.side, q.side);
    c.leg_extension = [0, 1].map(|i| lerp(p.leg_extension[i], q.leg_extension[i]));
    // It starts from nothing again after each push.
    if p.stroke <= q.stroke && q.stroke > 0. {
        c.stroke = lerp(p.stroke, q.stroke);
    }
    s.grind.stance = lerp(a.grind.stance, b.grind.stance);
    if a.grind.stance > 0. && b.grind.stance > 0. {
        s.grind.yaw = lerp(a.grind.yaw, b.grind.yaw);
        s.grind.sway = lerp(a.grind.sway, b.grind.sway);
    } else if a.grind.stance > 0. {
        s.grind.end = a.grind.end;
    } else {
        s.grind.end = b.grind.end;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::{
            Skeleton,
            draw::dual_quat,
            wear::{self, Detail},
        },
        mesh::SkinMesh,
        net::wire::{Knocks, Message},
    };
    use firn_sim::{math::Pcg32, ski::SkiShape, test_hill::TestHill};

    fn moment(stretch: u16, time: u32) -> Moment {
        Moment {
            stretch,
            time,
            knocks: Knocks::default(),
            skier: Snapshot::default(),
        }
    }

    /// Any stretches in any order, some between two pictures and some after.
    #[test]
    fn no_order_of_stretches_does_harm() {
        let hill = TestHill::default();
        let mut rng = Pcg32::new(5, 8);
        let numbers = [0, 1, 2, 0x7fff, 0x8000, u16::MAX];
        for run in 0..2000 {
            let mut partner = Partner::default();
            if run > 0 {
                partner.stretch = numbers[rng.next_u32() as usize % 6];
            }
            for i in 0..12 {
                let now = f64::from(i) * 0.1;
                let few = if run == 0 { 2 } else { rng.next_u32() % 4 };
                for j in 0..few {
                    let any = numbers[rng.next_u32() as usize % 6];
                    let stretch = if run == 0 { 1 - j as u16 } else { any };
                    let time = i * 100 + j * 10 + rng.next_u32() % 9;
                    partner.hear(moment(stretch, time), SkiPreset::Carver, now);
                }
                partner.step(now, &hill);
                assert!(partner.shown.com.is_finite());
            }
        }
    }

    /// Poses that pass every check on their own but that no body has, and lost skis
    /// that bend towards the camera.
    #[test]
    fn no_part_of_anybody_is_in_the_way() {
        let hill = TestHill::default();
        let mut rng = Pcg32::new(2, 6);
        let (mut some, mut none, mut hidden) = (0, 0, 0);
        let meshes = [Detail::Middle, Detail::Far].map(|d| mesh(&Look::default(), d));
        for round in 0..400 {
            let mut any = |far: f64| {
                let mut one = || rng.range(-1., 1.);
                DVec3::new(one(), one(), one()).clamp_length_max(1.) * far
            };
            let middle = any(3.) + DVec3::new(0., 2., 0.);
            let mut m = moment(1, 0);
            let s = &mut m.skier;
            s.com = middle;
            s.pelvis.p = middle + any(1.9);
            s.upper.p = middle + any(1.9);
            for i in 0..2 {
                s.boots[i].p = middle + any(1.9);
                let ski = &mut s.skis[i];
                ski.attached = i == 0 && round % 2 == 0;
                ski.pose.p = s.boots[i].p + any(if ski.attached { 0.5 } else { 3. });
                // As bent and twisted as is let in.
                let (mut height, mut twist) = (any(0.7).x, any(0.6).x);
                let way = any(0.19);
                for (j, n) in ski.nodes.iter_mut().enumerate() {
                    let back = if round % 3 == 0 && j / 4 % 2 == 1 {
                        -1.
                    } else {
                        1.
                    };
                    height = (height + way.x * back).clamp(-0.79, 0.79);
                    twist = (twist + way.y * back).clamp(-0.69, 0.69);
                    (n.height, n.twist) = (height, twist);
                }
            }
            let mut partner = Partner::default();
            for i in 0..20 {
                m.time = i * 50;
                let bytes = Message::Skier(Box::new(m.clone())).bytes();
                let Ok(Message::Skier(read)) = Message::read(&bytes) else {
                    panic!("refused");
                };
                let now = f64::from(i) * 0.05;
                partner.hear(*read, SkiPreset::Carver, now);
                partner.step(now, &hill);
            }
            assert!(partner.presence > 0.9);
            let (eye, own) = (DVec3::new(0., 2., -5.), DVec3::new(0., 1., 0.));
            let Some(shown) = partner.shown(eye, own) else {
                none += 1;
                continue;
            };
            some += 1;
            let mesh = &meshes[round % 2];
            let at = skinned(mesh, &shown.pose);
            for face in mesh.indices.chunks(3) {
                let p = [0, 1, 2].map(|i| at[face[i] as usize]);
                let edges = [[p[0], p[1]], [p[1], p[2]], [p[2], p[0]]];
                let near = edges.map(|e| gap([eye, own], e));
                let near = near.into_iter().fold(f64::INFINITY, f64::min);
                assert!(near > 0.12, "{near} m from the line");
            }
            let ski = |i| shown.pose.bones[Bone::ski_bone(i, 3).idx()].w_axis.y;
            hidden += usize::from(ski(0).min(ski(1)) < -100.);
        }
        assert!(
            some > 40 && none > 40 && hidden > 20,
            "{some} {none} {hidden}"
        );
    }

    fn mesh(look: &Look, detail: Detail) -> SkinMesh {
        let ski = SkiShape::preset(SkiPreset::Carver);
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        wear::build(look, &skeleton, &ski, detail, false).0
    }

    /// Every corner of a mesh, moved as in skier.wgsl.
    fn skinned(mesh: &SkinMesh, pose: &crate::mesh::SkinPose) -> Vec<DVec3> {
        use glam::{Quat, Vec3, Vec4Swizzles};
        let bones: Vec<_> = pose.bones.iter().map(|&m| dual_quat(m)).collect();
        let corner = |v: &crate::mesh::SkinVertex| {
            let first = bones[usize::from(v.joints[0])][0];
            let mut sum = [glam::Vec4::ZERO; 2];
            for (&j, w) in v.joints.iter().zip(v.weights) {
                let [q, d] = bones[usize::from(j)];
                let w = f32::from(w) / 255. * if q.dot(first) < 0. { -1. } else { 1. };
                sum = [sum[0] + q * w, sum[1] + d * w];
            }
            let [q, d] = sum.map(|v| v / sum[0].length());
            let by = 2. * (q.w * d.xyz() - d.w * q.xyz() + q.xyz().cross(d.xyz()));
            let at = Quat::from_vec4(q) * Vec3::from(v.position) + by;
            pose.origin + at.as_dvec3()
        };
        mesh.vertices.iter().map(corner).collect()
    }

    /// Up and down between two parts of a ski, with every bone a metre away.
    #[test]
    fn a_ski_bends_only_as_skis_do() {
        let read = |height: &dyn Fn(usize) -> f64| {
            let mut m = moment(1, 0);
            for (j, node) in m.skier.skis[1].nodes.iter_mut().enumerate() {
                node.height = height(j);
            }
            Message::read(&Message::Skier(Box::new(m)).bytes()).is_ok()
        };
        assert!(!read(&|j| if j < 9 { -1. } else { 1. }));
        assert!(!read(&|j| if j % 2 == 0 { -0.3 } else { 0.3 }));
        assert!(!read(&|j| j as f64 * 0.1));
        // Just as far as is let in, and a step more.
        assert!(read(&|j| if j < 9 { 0.6 } else { 0.8 }));
        assert!(!read(&|j| if j < 9 { 0.5999 } else { 0.8 }));
        assert!(!read(&|_| -0.8001));
        // The most in runs with falls through moguls.
        assert!(read(&|j| 0.6 - (j.min(4) as f64 * 0.15)));
    }

    /// Should bones ever be that far apart, what is stretched between them counts.
    #[test]
    fn what_is_between_two_bones_is_not_in_the_way_either() {
        let mut m = moment(1, 0);
        m.skier.skis[1].attached = false;
        let at = m.skier.com + DVec3::X * 4.;
        m.skier.skis[1].pose.p = at;
        let mut partner = Partner::default();
        for i in 0..20 {
            m.time = i * 50;
            partner.hear(m.clone(), SkiPreset::Carver, f64::from(i) * 0.05);
            partner.step(f64::from(i) * 0.05, &TestHill::default());
        }
        let line = [at - DVec3::X, at + DVec3::X].map(|p| p + DVec3::Z * 0.1);
        for j in 0..SKI_BONES {
            let up = if j < 3 { 1.5 } else { -1.5 };
            partner.pose.bones[Bone::ski_bone(1, j).idx()].w_axis.y += up;
        }
        for (bone, [_, p]) in partner.animator.parts(&partner.pose) {
            assert!(gap(line, [p; 2]) > LIMB[1], "{bone:?} itself is near");
        }
        let shown = partner.shown(line[0], line[1]).unwrap();
        assert!(shown.pose.bones[Bone::ski_bone(1, 3).idx()].w_axis.y < -100.);
    }

    #[test]
    fn the_gap_between_two_lines() {
        let v = DVec3::new;
        let line = [v(0., 0., 0.), v(4., 0., 0.)];
        for (other, far) in [
            ([v(1., 2., -1.), v(1., 2., 1.)], 2.),
            ([v(5., 0., 0.), v(9., 0., 0.)], 1.),
            ([v(2., 1., 0.), v(2., 7., 0.)], 1.),
            ([v(1., -1., 0.), v(3., 1., 0.)], 0.),
            ([v(1., 3., 0.); 2], 3.),
        ] {
            assert!((gap(line, other) - far).abs() < 1e-9);
            assert!((gap(other, line) - far).abs() < 1e-9);
        }
    }

    /// What [`clear`] leaves room for is the whole mesh, in any clothes.
    #[test]
    fn no_clothes_reach_farther_than_there_is_room_for() {
        let (mut n, mut worst) = (0_u64, (0., None));
        let mut animator = Animator::new(&Default::default());
        crate::net::tests::ski(8., true, |s| {
            n += 1;
            let ground = |_: f64, _: f64| s.boots[0].p.y - 0.2;
            let view = AnimView {
                ground: &ground,
                look_ahead: None,
                dt: 0.001,
            };
            let look = Look::random(n / 500);
            animator.fit(look.body);
            let pose = animator.update(s, &view);
            if n % 500 != 250 {
                return;
            }
            let ski = SkiShape::preset(animator.skis());
            let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
            let (mesh, _) = wear::build(&look, &skeleton, &ski, Detail::Middle, false);
            let parts: Vec<_> = animator.parts(&pose).map(|(_, part)| part).collect();
            for (v, at) in mesh.vertices.iter().zip(skinned(&mesh, &pose)) {
                let near = parts.iter().map(|part| gap([at; 2], *part));
                let near = near.fold(f64::INFINITY, f64::min);
                if near > worst.0 {
                    worst = (near, Bone::ALL.get(usize::from(v.joints[0])).copied());
                }
            }
        });
        println!("farthest {worst:?}");
        assert!(worst.0 > 0.05 && worst.0 < THICK, "{worst:?}");
    }

    #[test]
    fn a_skier_beside_the_player_is_seen() {
        let mut partner = Partner {
            presence: 1.,
            ..Default::default()
        };
        let at = DVec3::new(2.2, 0., 0.);
        crate::net::tests::ski(1., false, |s| partner.shown = s.clone());
        let by = at - partner.shown.com;
        shift(&mut partner.shown, by);
        let ground = |_: f64, _: f64| -1.;
        let view = AnimView {
            ground: &ground,
            look_ahead: None,
            dt: 0.01,
        };
        partner.pose = partner.animator.update(&partner.shown, &view);
        let seen = partner.shown(DVec3::new(0., 1., -5.), DVec3::ZERO);
        assert!(seen.unwrap().fade > 0.9);
    }

    #[test]
    fn nobody_stands_in_the_picture_of_the_player() {
        let (eye, own) = (DVec3::new(0., 2., -5.), DVec3::new(0., 1., 0.));
        let seen = |x, y, z| clear([DVec3::new(x, y, z); 2], eye, own, NEAR);
        // In the player, in the camera and between them.
        assert_eq!(seen(0.3, 1., 0.2), 0.);
        assert_eq!(seen(0.2, 1.9, -5.), 0.);
        assert_eq!(seen(0., 1.5, -2.5), 0.);
        // Beside, ahead and behind the camera.
        assert_eq!(seen(2.5, 1., 0.), 1.);
        assert_eq!(seen(0., 0., 3.), 1.);
        assert_eq!(seen(0., 3., -8.), 1.);
        assert!((0.2..0.8).contains(&seen(1.4, 1., 0.)));
    }
}
