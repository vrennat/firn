//! The other skier, as drawn here: a little late, so that there is always a pose
//! before and one after the moment shown.
//!
//! Poses carry the time of the simulation they come from. That time runs evenly,
//! while the network brings them early or late, so the moment to show follows
//! the quickest of the last second and never the latest.

use std::collections::VecDeque;

use firn_sim::{
    air::Air,
    math::{Pose, wrap_angle},
    ski::SkiPreset,
    skier::{Landed, Trick},
    snapshot::{RAGDOLL_BODIES, SKI_NODES, SimEvent, SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;

use super::wire::Moment;
use crate::character::{Animator, Bone, Look, SKI_BONES, THICK, draw::Shown};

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
/// Clearance for an unattached ski crossing the lens, m.
const SKI_ROOM: f64 = THICK + 0.65;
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
    /// Let the picture catch up to a close pass without skipping animation.
    approach: DVec3,
    brush: Option<(u16, f64)>,
    /// Estimated one-way travel on a link that acknowledges tracks.
    pub(super) transit: Option<f64>,
    shown: Snapshot,
    /// The latest trick, and when it was landed in the picture.
    trick: Option<(Trick, Landed, f64)>,
    /// The next picture is the first of a stretch.
    fresh: bool,
    pub(super) animator: Animator,
    pose: crate::mesh::SkinPose,
}

impl Default for Partner {
    fn default() -> Self {
        Self::with_animator(Animator::new(&Default::default()))
    }
}

impl Partner {
    pub(super) fn with_animator(animator: Animator) -> Self {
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
            approach: DVec3::ZERO,
            brush: None,
            transit: None,
            shown: Snapshot::default(),
            trick: None,
            fresh: true,
            animator,
            pose: Default::default(),
        }
    }
}

impl Partner {
    pub fn wear(&mut self, look: Look) {
        self.animator.requested = look;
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
        if let Some(last) = self.knots.back() {
            // Stretches count up and start from 0 again after the last one.
            let on = moment.stretch.wrapping_sub(last.stretch);
            if on > u16::MAX / 2 || on == 0 && time <= last.time {
                return false;
            }
        }
        self.there = true;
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
        self.brush = None;
        self.trick = None;
        self.head = None;
        self.approach = DVec3::ZERO;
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

    /// Where the original interpolation was at its timestamp, before
    /// catching the picture up with an approaching skier.
    pub(super) fn at_playhead(&self) -> DVec3 {
        self.shown.com - self.approach
    }

    /// The skier, if there and not on the way in or out.
    pub fn whole(&self) -> Option<&Snapshot> {
        (self.presence >= 1. && self.beyond <= 0.).then_some(&self.shown)
    }

    /// A late pose needn't end a pass. Hold the offset for the gap, but
    /// never carry it over to a new run or a skier who has left.
    pub(super) fn tracking(&self) -> bool {
        self.there
            && self
                .knots
                .back()
                .is_some_and(|k| k.stretch == self.stretch && self.now - k.came <= 0.18)
    }

    /// Drawing runs a few poses behind. Use the newest measured trajectory
    /// for a meeting so that both riders compare the same part of a turn.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn body(&self, stamp: u32) -> Option<super::contact::Body> {
        // The two starts may be only a few metres apart. Track a real
        // approach during the fade, before the jackets are already touching.
        if self.presence <= 0. || self.beyond > 0. {
            return None;
        }
        let (s, lead) = self.recent(stamp)?;
        Some(super::contact::Body::at(s, lead))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn brushed(&mut self) {
        self.brush = Some((self.stretch, self.now));
    }

    fn recent(&self, stamp: u32) -> Option<(&Snapshot, f64)> {
        let last = self.knots.back()?;
        if !self.there || last.stretch != self.stretch || self.now - last.came > 0.10 {
            return None;
        }
        let delays = self
            .knots
            .iter()
            .rev()
            .take_while(|k| k.stretch == self.stretch && k.came > last.came - 1.)
            .map(|k| k.came - k.time);
        let quick = delays.clone().fold(f64::INFINITY, f64::min);
        let mean = delays.clone().sum::<f64>() / delays.count() as f64;
        let age = (self.now - quick - last.time).max(0.);
        if age > 0.10 {
            return None;
        }
        // Simulation ticks give a good age across machines only if
        // the clocks agree. Compare their offset with recent travel.
        // The local age already includes delay above the quickest pose.
        let jitter = (mean - quick).clamp(0., 0.06);
        let remote = i64::from(last.moment.time);
        let gap = (i64::from(stamp) - remote + 30_000).rem_euclid(60_000) - 30_000;
        let gap = gap as f64 * 0.001;
        let clock = gap - age;
        // On a fast link, the variation can be from when a machine
        // wakes to read a pose. Keep up to half a 60 Hz frame of
        // measured travel even when that variation is greater.
        let transit = self.transit.map(|t| t - jitter.min((t - 0.008).max(0.)));
        let lead = if (-0.010..=0.110).contains(&clock)
            && transit.is_none_or(|trip| (trip - clock).abs() < 0.03)
        {
            gap.clamp(0., 0.16)
        } else {
            (age + transit.unwrap_or_default()).min(0.16)
        };
        Some((&last.moment.skier, lead))
    }

    fn approach(&self, own: DVec3, stamp: u32, s: &Snapshot, hill: &dyn Terrain) -> Option<DVec3> {
        if s.com.distance_squared(own) > 36. * 36. {
            return None;
        }
        let Some((latest, lead)) = self.recent(stamp) else {
            return self.tracking().then_some(self.approach);
        };
        let at = latest.com + latest.velocity * lead;
        // The same lead as the collision test up close. Take it off
        // gradually so that a pass does not look like an acceleration.
        let w = ((28. - own.distance(at)) / 24.).clamp(0., 1.);
        if w <= 0. {
            return None;
        }
        let mut by = (at - s.com).clamp_length_max(8.) * (w * w * (3. - 2. * w));
        if s.mode == SkierMode::Skiing && latest.mode == SkierMode::Skiing {
            let to = s.com + by;
            let rise = hill.height(to.x, to.z) - hill.height(s.com.x, s.com.z);
            // The terrain under a bridge, box or rail isn't the support.
            by.y += (rise - by.y).clamp(-0.15, 0.15);
        }
        Some(by)
    }

    /// The trick they have just landed.
    pub fn trick(&self) -> Option<super::Landing> {
        let (trick, landed, at) = self.trick?;
        let age = self.now - at;
        (0.0..TOLD).contains(&age).then_some(super::Landing {
            trick,
            landed,
            phase: (age / TOLD) as f32,
        })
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

    /// Presence and the current interpolated pose, also used for sound.
    pub fn snapshot(&self) -> (f64, &Snapshot) {
        (self.presence, &self.shown)
    }

    /// An offline pilot already has the final ski geometry in metres,
    /// including all the events between this frame and the last. There is
    /// no packet interpolation, packet loss or arrival fade to wait for.
    pub(super) fn local(
        &mut self,
        s: &Snapshot,
        events: &mut Vec<SimEvent>,
        now: f64,
        hill: &dyn Terrain,
    ) {
        let dt = (now - self.now).clamp(0., 0.05);
        self.now = now;
        self.presence = 1.;
        self.shown.clone_from(s);
        self.shown.events.clear();
        self.shown.events.append(events);
        if self.fresh {
            self.fresh = false;
            self.shown.events.push(SimEvent::Restart);
        }
        self.pose = self.animator.on_hill(&self.shown, hill, dt);
    }

    pub fn step(&mut self, now: f64, hill: &dyn Terrain, near: Option<(DVec3, u32)>) {
        let gone = (now - self.now).max(0.);
        self.now = now;
        let dt = gone.min(0.1);
        let goal = self.follow(now, gone, dt, hill, near);
        // Leave the old line sooner when a new one is waiting. The
        // incoming skier still has to fade in and approach from clear.
        let moved = self.there && self.knots.back().is_some_and(|k| k.stretch != self.stretch);
        let way = if goal {
            dt / FADE
        } else if moved {
            -2. * dt / FADE
        } else {
            -dt / FADE
        };
        self.presence = (self.presence + way).clamp(0., 1.);
        if self.presence > 0. {
            self.pose = self.animator.on_hill(&self.shown, hill, dt.min(0.05));
        }
    }

    /// Moves on to the pose of `now`. Tells whether the skier is to be seen.
    fn follow(
        &mut self,
        now: f64,
        gone: f64,
        dt: f64,
        hill: &dyn Terrain,
        near: Option<(DVec3, u32)>,
    ) -> bool {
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
            self.approach = DVec3::ZERO;
            s.events.push(SimEvent::Restart);
        } else {
            if glided > 0. && self.presence > 0. && self.beyond < glided {
                let expected = self.at_playhead() + s.velocity * dt;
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
        let target = near
            .and_then(|(own, stamp)| self.approach(own, stamp, &s, hill))
            .unwrap_or_default();
        // Smooth the *offset*, not the skier, so speed is preserved.
        let weight = if self.presence <= 0. {
            1.
        } else {
            1. - (-dt / 0.045).exp()
        };
        self.approach += ((target - self.approach) * weight).clamp_length_max(12. * dt);
        // A real shoulder brush can arrive before the picture of the
        // rebound. Keep the jackets apart while that picture catches up.
        if let Some((own, _)) = near
            && let Some((stretch, at)) = self.brush
            && self.stretch == stretch
            && s.mode == SkierMode::Skiing
            && self.now - at < 0.8
        {
            let gap = s.com + self.approach - own;
            let room = (0.45 - gap.length()).clamp(0., 0.16);
            self.approach += gap.normalize_or_zero() * room.min(5. * dt);
        }
        if self.approach.length_squared() > 1e-10 {
            shift(&mut s, self.approach);
        } else {
            self.approach = DVec3::ZERO;
        }
        self.shown = s;
        self.there && newest == self.stretch && self.beyond < LOST
    }

    /// The skier for the picture from `eye`, with the player's own at `own`.
    pub fn shown(&self, eye: DVec3, own: DVec3) -> Option<Shown> {
        if self.presence <= 0. {
            return None;
        }
        // Keep the jacket and all attached gear solid through a collision.
        // Only a loose ski can be hidden independently in front of the lens.
        let mut pose = self.pose.clone();
        for i in (0..2).filter(|&i| !self.shown.skis[i].attached) {
            if self.animator.parts(&self.pose).any(|(bone, part)| {
                (0..SKI_BONES).any(|j| Bone::ski_bone(i, j) == bone)
                    && gap([eye, own], part) < SKI_ROOM
            }) {
                for j in 0..SKI_BONES {
                    pose.bones[Bone::ski_bone(i, j).idx()].w_axis.y -= UNDER;
                }
            }
        }
        Some(self.animator.shown(pose, self.presence as f32, false))
    }

    pub(super) fn hidden(&self) -> Shown {
        self.animator.shown(self.pose.clone(), 0., false)
    }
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
        // The short way round, past half a turn too.
        let by = wrap_angle(b.grind.yaw - a.grind.yaw);
        s.grind.yaw = a.grind.yaw + by * t;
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
        for run in 0..200 {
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
                partner.step(now, &hill, None);
                assert!(partner.shown.com.is_finite());
            }
        }
    }

    /// Poses that pass every check on their own but that no body has, and lost skis
    /// that bend towards the camera.
    #[test]
    fn only_detached_skis_can_be_hidden_between_the_camera_and_player() {
        let hill = TestHill::default();
        let mut rng = Pcg32::new(2, 6);
        let mut hidden = 0;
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
                partner.step(now, &hill, None);
            }
            assert!(partner.presence > 0.9);
            let (eye, own) = (DVec3::new(0., 2., -5.), DVec3::new(0., 1., 0.));
            let shown = partner.shown(eye, own).unwrap();
            assert_eq!(shown.fade, 1.);
            for (bone, part) in partner.animator.parts(&partner.pose) {
                let moved = shown.pose.bones[bone.idx()] != partner.pose.bones[bone.idx()];
                if moved {
                    assert!((0..2).any(|i| !partner.shown.skis[i].attached
                        && (0..SKI_BONES).any(|j| Bone::ski_bone(i, j) == bone)));
                    hidden += 1;
                } else if (0..2).any(|i| {
                    !partner.shown.skis[i].attached
                        && (0..SKI_BONES).any(|j| Bone::ski_bone(i, j) == bone)
                }) {
                    assert!(gap([eye, own], part) >= SKI_ROOM);
                }
            }
        }
        assert!(hidden > 20);
    }
}
