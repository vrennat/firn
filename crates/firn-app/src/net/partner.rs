//! The other skier, as drawn here: a little late, so that there is always a pose
//! before and one after the moment shown.
//!
//! Poses carry the time of the simulation they come from. That time runs evenly,
//! while the network brings them early or late, so the moment to show follows
//! the quickest of the last second and never the latest.

use std::collections::VecDeque;

use firn_sim::{
    math::Pose,
    ski::SkiPreset,
    skier::{Landed, Trick},
    snapshot::{RAGDOLL_BODIES, SKI_NODES, SimEvent, SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::{DVec2, DVec3, Vec3Swizzles};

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
/// Farthest that new cuts are from the skier who made them, m.
const REACH: f64 = 6.;
/// Poses kept, two seconds of them.
const KEPT: usize = 40;
/// Nothing is seen of a skier this near to the player or between them and the
/// camera, and all of one farther off, m.
const NEAR: [f64; 2] = [0.8, 2.0];
/// The same for every bone, with room for what is around it.
const LIMB: [f64; 2] = [THICK + 0.1, 1.];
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
        self.animator.fit(look.body);
    }

    pub fn hear(&mut self, mut moment: Moment, skis: SkiPreset, now: f64) {
        moment.fit(skis);
        let time = f64::from(moment.time) * 1e-3;
        self.there = true;
        if let Some(last) = self.knots.back() {
            // Stretches count up and start from 0 again after the last one.
            let on = moment.stretch.wrapping_sub(last.stretch);
            if on > u16::MAX / 2 || on == 0 && time <= last.time {
                return;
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
    }

    /// Forgets the skier at once, as after a change of mountain.
    pub fn clear(&mut self) {
        self.knots.clear();
        self.head = None;
        self.there = false;
        self.presence = 0.;
        self.fresh = true;
    }

    /// Not skiing any more. Fades out where they are.
    pub fn leave(&mut self) {
        self.there = false;
    }

    /// Whether the skier was within [`REACH`] of a place in the last two seconds.
    pub fn near(&self, at: DVec2) -> bool {
        let far = |k: &Knot| k.moment.skier.com.xz().distance(at);
        self.knots.iter().any(|k| far(k) < REACH)
    }

    /// Where the skier is, while there is one.
    pub fn at(&self) -> Option<DVec3> {
        (self.presence > 0.).then_some(self.shown.com)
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
                if knocks.sketchy {
                    s.events.push(SimEvent::Trick {
                        trick: Trick::default(),
                        landed: Landed::Sketchy,
                    });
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
        let seen = |p: DVec3| clear(p, eye, own, LIMB);
        let (mut limbs, mut lost) = (1_f64, [1_f64; 2]);
        for (bone, p) in self.animator.points(&self.pose) {
            let ski = (0..2).find(|&i| (0..SKI_BONES).any(|j| Bone::ski_bone(i, j) == bone));
            match ski.filter(|&i| !self.shown.skis[i].attached) {
                Some(i) => lost[i] = lost[i].min(seen(p)),
                None => limbs = limbs.min(seen(p)),
            }
        }
        let fade = self.presence * limbs.min(clear(self.shown.com, eye, own, NEAR));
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

/// How much is seen of something at `at`: nothing at `near[0]` from the player or
/// from the line between them and the camera, and all of it at `near[1]`.
fn clear(at: DVec3, eye: DVec3, own: DVec3, near: [f64; 2]) -> f64 {
    let arm = own - eye;
    let along = (at - eye).dot(arm) / arm.length_squared().max(1e-6);
    let gap = at.distance(eye + arm * along.clamp(0., 1.));
    let t = ((gap - near[0]) / (near[1] - near[0])).clamp(0., 1.);
    t * t * (3. - 2. * t)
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
    s.trick.rate = [0, 1].map(|i| lerp(a.trick.rate[i], b.trick.rate[i]));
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
    use crate::net::wire::{Knocks, Message};
    use firn_sim::{math::Pcg32, test_hill::TestHill};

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
                let bend = any(0.9).x;
                let end = |j| (j as f64 / (SKI_NODES - 1) as f64 - 0.5) * 2.;
                (ski.nodes.iter_mut().enumerate()).for_each(|(j, n)| n.height = bend * end(j));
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
            for (bone, p) in partner.animator.points(&shown.pose) {
                let arm = own - eye;
                let t = ((p - eye).dot(arm) / arm.length_squared()).clamp(0., 1.);
                let gap = p.distance(eye + arm * t);
                assert!(gap > THICK, "{bone:?} {gap} m from the line");
                hidden += usize::from(p.y < -100.);
            }
        }
        assert!(
            some > 40 && none > 40 && hidden > 40,
            "{some} {none} {hidden}"
        );
    }

    /// What [`clear`] leaves room for is the whole mesh, in any clothes.
    #[test]
    fn no_clothes_reach_farther_than_there_is_room_for() {
        use crate::character::{Skeleton, wear};
        use firn_sim::ski::SkiShape;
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
            let skis = animator.skis();
            let ski = SkiShape::preset(skis);
            let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
            let (mesh, _) = wear::build(&look, &skeleton, &ski, wear::Detail::Middle, false);
            let points: Vec<_> = animator.points(&pose).collect();
            for v in &mesh.vertices {
                let at = glam::Vec3::from(v.position);
                let parts = v.joints.iter().zip(v.weights);
                let at: glam::Vec3 = parts
                    .map(|(&j, w)| {
                        pose.bones[usize::from(j)].transform_point3(at) * (f32::from(w) / 255.)
                    })
                    .sum();
                let at = pose.origin + at.as_dvec3();
                let far = |(_, p): &(Bone, DVec3)| p.distance(at);
                let near = points.iter().map(far).fold(f64::INFINITY, f64::min);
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
        let seen = |x, y, z| clear(DVec3::new(x, y, z), eye, own, NEAR);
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
