//! Final clearance once we know where the knees, shoulders and cuffs
//! actually ended up. All distances in metres, all turns about the snow normal.
use firn_sim::{
    math::{closest, smoothstep},
    ski::SkiShape,
    skier::ANKLE,
    snapshot::{SkierMode, Snapshot},
    terrain::Obstacle,
};
use glam::{DQuat, DVec3};

use super::{BOOTS, Dimensions, Trunk, contacts::Contacts};
use crate::character::{
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    springs::{DampedSpring1, DampedSpring3},
};

type Span = [DVec3; 2];
const SKI_RADIUS: f64 = 0.06;
pub(super) const STOP_RADIUS: f64 = SKI_RADIUS + 0.011;
const MAX_TURN: f64 = 0.86;
/// Hardest the slide may speed up or turn while getting up, m/s².
const MAX_SHOVE: f64 = 135.;
/// How far a ski may turn away from the bark by itself in one frame.
const MAX_YIELD: f64 = 0.015;

pub(super) fn span(boot: RigidTransform, shape: &SkiShape) -> Span {
    [shape.tail(), shape.tip()].map(|z| boot.point(DVec3::Z * z - ANKLE))
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clearance {
    // The two skis, two thighs, two shins and both halves of the back.
    previous: [Option<Span>; 8],
    pressure: DampedSpring3,
    pub(super) impact: DVec3,
    velocity: DVec3,
    cuffs: [Cuff; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Cuff {
    pivot: DampedSpring1,
    last: Option<DQuat>,
    speed: f64,
}

impl Cuff {
    /// The foot and the clearance turn can change direction in the same
    /// frame. Limit the *combined* yaw during the tumble. Leave the cuff
    /// free to line up with the binding once the step begins.
    fn follow(&mut self, mut q: DQuat, up: DVec3, weight: f64, dt: f64) -> DQuat {
        if let Some(last) = self.last {
            let want = (q * last.conjugate()).to_scaled_axis().dot(up);
            let coast = self.speed * (-15. * dt).exp();
            let change = 710. * dt;
            let speed = (want / dt)
                .clamp(coast - change, coast + change)
                .clamp(-12.5, 12.5);
            let adjust = (speed * dt - want) * weight;
            q = DQuat::from_axis_angle(up, adjust) * q;
            self.speed = (want + adjust) / dt;
        }
        self.last = Some(q);
        q
    }
}

/// A tentative whole-body shift and the part of the turn each ankle takes.
struct Fit {
    shift: DVec3,
    turn: [f64; 2],
    up: DVec3,
}

impl Fit {
    /// The foot can sweep an end across the entire trunk during the
    /// response of the cuff spring. Take that turn around the end of
    /// the ski, before the nearest side of the trunk switches.
    fn sweep_end(
        &mut self,
        foot: RigidTransform,
        length: f64,
        tree: Obstacle,
        velocity: DVec3,
        weight: f64,
    ) {
        let v = velocity.with_y(0.);
        let speed = v.length();
        if speed <= 3. {
            return;
        }
        let ankle = (foot.point(-ANKLE) - tree.position).with_y(0.) + self.shift;
        let reach = (foot.q * DVec3::Z).with_y(0.) * length;
        let end = ankle + reach;
        let aiming = -ankle.normalize_or_zero().dot(reach.normalize_or_zero());
        let time = (-end.dot(v) / v.length_squared()).clamp(0., 0.085);
        let gap = (end + time * v).length() - tree.radius;
        let close = 1. - smoothstep(0.09, 0.32, gap);
        let pull = (tree.radius + reach.length() + 0.16 - ankle.length()).max(0.);
        let speed = smoothstep(3., 7., speed);
        let aligned =
            smoothstep(0.42, 0.72, aiming) * smoothstep(0.6, 0.83, ankle.length() / length.abs());
        self.shift += ankle.normalize_or_zero() * (pull * speed * close * weight * aligned);
    }

    fn foot(&self, mut boot: RigidTransform, side: usize) -> RigidTransform {
        boot.q = DQuat::from_axis_angle(self.up, self.turn[side]) * boot.q;
        boot
    }

    /// Closest point on a span to a vertical trunk. Reserve the next
    /// 30 ms of travel at that point, only while it is approaching.
    fn contact(&self, tree: Obstacle, [a, b]: Span, radius: f64, speed: Span) -> (DVec3, f64) {
        let line = (b - a).with_y(0.);
        let start = (a - tree.position).with_y(0.) + self.shift;
        let t = (-start.dot(line) / line.length_squared().max(1e-6)).clamp(0., 1.);
        let delta = start + line * t;
        let inward = -speed[0].lerp(speed[1], t).dot(delta.normalize_or_zero());
        let lead = (0.030 * inward).clamp(0., 0.13);
        let need = tree.radius + radius + 0.135 + lead - delta.length();
        (delta, need.max(0.))
    }

    /// A small swivel buys a lot of room at the tip. At the binding the
    /// lever vanishes and all of the movement has to come from the hips.
    fn deflect(
        &mut self,
        i: usize,
        boot: RigidTransform,
        shape: &SkiShape,
        tree: Obstacle,
        speed: Span,
    ) {
        let ski = span(self.foot(boot, i), shape);
        let (delta, need) = self.contact(tree, ski, SKI_RADIUS, speed);
        if need > 0. {
            let out = delta.normalize_or_zero();
            let ankle = (boot.p - tree.position).with_y(0.) + self.shift;
            // A tip pointing straight into the trunk will change sides
            // as it swings past. Take that contact back toward the boot
            // instead of reversing the whole turn at the crossing.
            let back = ankle.normalize_or_zero();
            let end = smoothstep(0.54, 0.74, (delta - ankle).length());
            let head_on = smoothstep(0.55, 0.95, out.dot(back));
            let out = out.lerp(back, 0.85 * end * head_on).normalize_or_zero();
            let lever = (delta - ankle).cross(out).dot(self.up);
            let yaw = 4. * need * lever / (1. + 4. * lever * lever);
            let goal = (self.turn[i] + yaw).clamp(-MAX_TURN, MAX_TURN);
            self.shift += out * (need - (goal - self.turn[i]) * lever);
            self.turn[i] = goal;
        }
    }

    /// When the skis point apart, one tip can need to sweep from one
    /// side of a tree to the other. Start drawing it back while the
    /// skier is still low, before the closest side of the bark changes.
    fn withdraw(
        &mut self,
        i: usize,
        feet: [RigidTransform; 2],
        shape: &SkiShape,
        tree: Obstacle,
        weight: f64,
    ) {
        let at = (feet[i].p - tree.position).with_y(0.) + self.shift;
        let foot = self.foot(feet[i], i);
        let way = foot.q * DVec3::Z;
        let other = feet[1 - i].q * DVec3::Z;
        let split = 1. - smoothstep(-0.4, 0.4, way.dot(other));
        if split == 0. || at.dot(way) >= 0. {
            return;
        }
        let near = super::closest(shape, at - foot.q * ANKLE, way);
        let end = smoothstep(0.48, 0.68, (near - at).length());
        let close = 1. - smoothstep(0.38, 0.82, near.length() - tree.radius);
        let room = (tree.radius + shape.tip() + 0.10 - at.length()).max(0.);
        self.shift += at.normalize_or_zero() * (room * split * end * close * weight);
    }

    fn pivot(&mut self, side: usize, correction: f64) {
        self.turn[side] =
            (self.turn[side] + correction.clamp(-0.18, 0.18)).clamp(-MAX_TURN, MAX_TURN);
    }

    /// Measure the gap at both ends of the length the skis share. This
    /// catches a crossed tail even with one boot well ahead of the other.
    fn separate(&mut self, feet: [RigidTransform; 2], shape: &SkiShape) {
        let [left, right] = [0, 1].map(|i| self.foot(feet[i], i));
        let [l, r] = [left, right].map(|boot| boot.q * DVec3::Z);
        let Some(side) = self.up.cross(l + r).try_normalize() else {
            return;
        };
        let along = side.cross(self.up);
        let delta = left.point(-ANKLE) - right.point(-ANKLE);
        let [a, b] = [l.dot(along), r.dot(along)];
        // Do not force a folded or lifted ski through the other one.
        if l.dot(r) < 0.50 || delta.dot(side) < -0.14 || a < 0.45 || b < 0.45 {
            return;
        }
        let lead = delta.dot(along);
        let tail = (a * shape.tail() + lead).max(b * shape.tail());
        let tip = (a * shape.tip() + lead).min(b * shape.tip());
        if tail >= tip {
            return;
        }
        for z in [tail, tip] {
            let (x, y) = ((z - lead) / a, z / b);
            let gap = delta + l * x - r * y;
            let height = gap.dot(self.up).abs();
            let need = 0.15 * (1. - smoothstep(0.04, 0.14, height)) - gap.dot(side);
            if need > 0. && height < 0.14 {
                let change = need / (x * x + y * y + 0.02);
                self.pivot(0, change * x);
                self.pivot(1, -change * y);
            }
        }
    }

    fn clear_shin(&mut self, i: usize, boot: RigidTransform, shape: &SkiShape, other: Span) {
        let ski = span(self.foot(boot, i), shape);
        let (t, u) = closest(ski, other);
        let p = ski[0].lerp(ski[1], t);
        let d = p - other[0].lerp(other[1], u);
        let need = 0.15 - d.length();
        if need > 0. {
            let away = (boot.p - other[1]).normalize_or_zero();
            let out = (d + away * 0.04).normalize_or_zero();
            let lever = (p - boot.p).cross(out).dot(self.up);
            self.pivot(i, need * lever / (lever * lever + 0.025));
        }
    }
}

impl Trunk {
    /// A skier standing on one ski can carry the other knee into the
    /// next trunk. When lying on the snow the whole leg rolls instead.
    fn high_step(&self, bound: [bool; 2], hip: DVec3) -> f64 {
        if self.gap.is_some() && bound[0] != bound[1] {
            smoothstep(0.38, 0.62, self.snow.height(hip))
        } else {
            0.
        }
    }

    pub(super) fn correct(
        &mut self,
        s: &Snapshot,
        world: &mut [RigidTransform; BONE_COUNT],
        shape: &SkiShape,
        size: Dimensions,
        push: DVec3,
        dt: f64,
    ) -> DVec3 {
        use Bone::{BootL, BootR, Head, Pelvis, ShankL, ShankR, Spine3, ThighL, ThighR};
        let trees = self.nearby();
        let bound = [0, 1].map(|i| s.skis[i].attached);
        let high_step = self.high_step(bound, s.pelvis.p);
        let state = &mut self.clearance;
        let feet = BOOTS.map(|b| {
            let mut foot = world[b.idx()];
            foot.p += push;
            foot
        });
        // The outside of a folded knee leads the joints around a trunk.
        let knee = if self.gap.is_some() { 0.05 } else { 0. };
        let body = [
            (ThighL, ShankL, 0.11 + knee),
            (ThighR, ShankR, 0.11 + knee),
            (ShankL, BootL, 0.12 + knee),
            (ShankR, BootR, 0.12 + knee),
            (Pelvis, Spine3, 0.25),
            (Spine3, Head, 0.25),
        ]
        .map(|(a, b, r)| ([world[a.idx()].p + push, world[b.idx()].p + push], r));
        let now = std::array::from_fn(|i| {
            if i < 2 {
                bound[i].then(|| span(feet[i], shape))
            } else {
                Some(body[i - 2].0)
            }
        });
        let old = std::mem::replace(&mut state.previous, now);
        let speed = |i: usize| match (old[i], now[i]) {
            (Some(a), Some(b)) => [(b[0] - a[0]) / dt, (b[1] - a[1]) / dt],
            _ => [DVec3::ZERO; 2],
        };

        // Start on the same side of the bark as last time. Leave some
        // slack so that the skier can straighten as soon as there is room.
        let mut fit = Fit {
            shift: state.pressure.pos * 0.8,
            turn: state.cuffs.map(|cuff| cuff.pivot.pos * 0.8),
            up: self.snow.up,
        };
        // With both skis guided along the gap there is no need to draw
        // an end back until the feet begin to turn out of the opening.
        let weight = if self.gap.is_some() && bound == [true, true] {
            smoothstep(0.20, 0.34, s.rise)
        } else {
            smoothstep(0.06, 0.16, s.rise)
        };
        let start = fit.shift;
        if weight > 0. {
            for tree in trees.into_iter().flatten() {
                for i in 0..2 {
                    if bound[i] {
                        let foot = fit.foot(feet[i], i);
                        let [tail, tip] = speed(i);
                        fit.sweep_end(foot, shape.tip(), tree, tip, weight);
                        fit.sweep_end(foot, shape.tail(), tree, tail, weight);
                    }
                }
            }
        }
        let sweep = smoothstep(0.02, 0.20, start.distance(fit.shift));
        for _ in 0..4 {
            for tree in trees.into_iter().flatten() {
                for i in 0..2 {
                    if bound[i] {
                        if bound[1 - i] && s.rise > 0. {
                            fit.withdraw(i, feet, shape, tree, smoothstep(0., 0.12, s.rise));
                        }
                        fit.deflect(i, feet[i], shape, tree, speed(i));
                    }
                }
                for (i, (line, radius)) in body.into_iter().enumerate() {
                    let (delta, need) = fit.contact(tree, line, radius, speed(i + 2));
                    fit.shift += delta.normalize_or_zero() * need;
                }
                // When footing is lost, the first recoil can carry the
                // shoulder or knee into the other tree. Allow a longer
                // stop only to undo that push.
                let brake = if bound != [true, true] && s.rise > 0. {
                    (-push.dot(fit.shift.normalize_or_zero())).clamp(0., 0.14)
                } else {
                    0.
                };
                fit.shift = fit.shift.clamp_length_max(0.56 + brake);
            }
            if bound == [true, true] {
                fit.separate(feet, shape);
            }
            for i in 0..2 {
                if bound[i] {
                    fit.clear_shin(i, feet[i], shape, body[2 + (1 - i)].0);
                }
            }
        }
        // Keep both tips in the opening as the cuffs follow the turn.
        // A single supporting ski still needs its full range to pivot.
        if bound != [false; 2]
            && let Some(gap) = self.gap
        {
            let one = bound[0] != bound[1];
            if !one {
                let limit = gap.cuff_limit(shape.tip(), MAX_TURN);
                fit.turn = fit.turn.map(|yaw| yaw.clamp(-limit, limit));
            }
            fit.shift = gap.slide(fit.shift, size.scale, s.rise, one);
        }
        let last = state.pressure.pos;
        let target = last + (fit.shift - last).clamp_length_max(0.12 + 0.10 * sweep);
        let rate = if self.gap.is_some() { 76. } else { 60. };
        state.pressure.step(target, rate + 14. * sweep, 1., dt);
        let tumble = if s.mode == SkierMode::Crashed {
            1. - smoothstep(0.25, 0.51, s.rise)
        } else {
            0.
        };
        let mut stop = DVec3::ZERO;
        for (i, bone) in BOOTS.into_iter().enumerate() {
            let cuff = &mut state.cuffs[i];
            if !bound[i] {
                *cuff = Cuff::default();
                continue;
            }
            let pivot = &mut cuff.pivot;
            let target = pivot.pos + (fit.turn[i] - pivot.pos).clamp(-0.17, 0.17);
            pivot.step(target, 96., 1., dt);

            // During a fast turn the tail can outrun the spring. Take the
            // last few degrees at the cuff without winding up the spring.
            let boot = &mut world[bone.idx()];
            let pos = feet[i].p + state.pressure.pos;
            let mut angle = pivot.pos;
            for tree in trees.into_iter().flatten() {
                let q = DQuat::from_axis_angle(self.snow.up, angle) * boot.q;
                let base = (pos - tree.position).with_y(0.);
                let delta = super::closest(shape, base - q * ANKLE, q * DVec3::Z);
                let need = tree.radius + SKI_RADIUS + 0.046 - delta.length();
                if need > 0. {
                    let lever = (delta - base)
                        .cross(delta.normalize_or_zero())
                        .dot(self.snow.up);
                    let change = need * lever / (lever * lever + 0.035);
                    angle += change.clamp(-6.5 * dt, 6.5 * dt);
                }
            }
            let q = DQuat::from_axis_angle(self.snow.up, angle) * boot.q;
            boot.q = cuff.follow(q, self.snow.up, tumble, dt);
            // If the ski can't turn quickly enough, arrest the remaining
            // inward travel at the bark. Both skis share the same stop.
            for tree in trees.into_iter().flatten() {
                let base = (pos - tree.position).with_y(0.) - boot.q * ANKLE;
                let delta = super::closest(shape, base, boot.q * DVec3::Z);
                let need = tree.radius + STOP_RADIUS - delta.length();
                if need > 0. {
                    let out = delta.normalize_or_zero();
                    stop += out * (need - stop.dot(out)).max(0.);
                }
            }
        }
        // While tumbling with a ski still on, a passing contact with
        // clothing must not wind up the spring that keeps that ski out
        // of the trunk. Give it a short recoil of its own.
        let contacts = Contacts {
            world,
            trees,
            shape,
            bound,
        };
        let down = s.mode == SkierMode::Crashed;
        let rolling = down && s.rise <= 0. && bound != [false, false];
        let mut recoil = DVec3::ZERO;
        if down {
            // A free shank can turn back sooner than a loaded one.
            // Look a little less far ahead to leave the far shoulder room.
            let lead = if bound == [true; 2] {
                1.
            } else {
                0.8 * high_step
            };
            let knees = (s.rise > 0. && self.gap.is_some() && lead > 0.)
                .then(|| [2, 3].map(|i| (speed(i)[1] + state.pressure.vel) * lead));
            let dressed = contacts.body(push + state.pressure.pos, stop, size, knees);
            if rolling {
                recoil = (dressed - stop).clamp_length_max(0.24);
            } else {
                stop = dressed;
            }
        }
        state.impact += (recoil - state.impact).clamp_length_max(dt * 5.);
        if let Some(out) = stop.try_normalize() {
            state.pressure.pos += stop.clamp_length_max(2.5 * dt);
            state.pressure.vel -= out * state.pressure.vel.dot(out).min(0.);
        }
        let shift = push + state.pressure.pos;
        if rolling {
            state.impact = contacts.edge(shift, state.impact, true);
        }
        shift + state.impact
    }

    /// The body may not get out of the way in time. Turn a ski the last
    /// of the way at the boot instead, which does not move the hips.
    pub(super) fn yield_skis(
        &self,
        s: &Snapshot,
        world: &mut [RigidTransform; BONE_COUNT],
        shape: &SkiShape,
        push: DVec3,
    ) {
        if s.mode != SkierMode::Crashed || s.rise <= 0. {
            return;
        }
        for (bone, ski) in BOOTS.into_iter().zip(&s.skis) {
            if !ski.attached {
                continue;
            }
            let boot = &mut world[bone.idx()];
            for tree in self.nearby().into_iter().flatten() {
                let base = (boot.p + push - tree.position).with_y(0.) - boot.q * ANKLE;
                let delta = super::closest(shape, base, boot.q * DVec3::Z);
                // The shovel is a little wider than the ski it stands for.
                let need = tree.radius + STOP_RADIUS + 0.004 - delta.length();
                if need > 0. {
                    let lever = (delta - base)
                        .cross(delta.normalize_or_zero())
                        .dot(self.snow.up);
                    let yaw = need * lever / (lever * lever + 0.005);
                    let yaw = yaw.clamp(-MAX_YIELD, MAX_YIELD);
                    boot.q = DQuat::from_axis_angle(self.snow.up, yaw) * boot.q;
                }
            }
        }
    }

    /// A tail can turn away from the bark while the body is still
    /// moving. Follow the last slide briefly, once both legs have room.
    pub(super) fn coast(
        &mut self,
        s: &Snapshot,
        world: &[RigidTransform; BONE_COUNT],
        shape: &SkiShape,
        push: DVec3,
        previous: DVec3,
        dt: f64,
    ) -> DVec3 {
        use Bone::{BootL, BootR, Pelvis, ShankL, ShankR};
        if s.mode != SkierMode::Crashed || s.rise <= 0. {
            self.clearance.velocity = (push - previous) / dt;
            return push;
        }
        let trees = self.nearby();
        let mut gap: f64 = 1.;
        for tree in trees.into_iter().flatten() {
            for bone in [ShankL, ShankR, BootL, BootR, Pelvis] {
                let delta = world[bone.idx()].p + push - tree.position;
                gap = gap.min(delta.with_y(0.).length() - tree.radius);
            }
        }
        let weight = smoothstep(0.17, 0.53, gap)
            * (-dt / 0.019).exp()
            * smoothstep(0., 0.08, s.rise)
            * (1. - smoothstep(0.72, 1., s.rise));
        let mut lag = ((previous - push) * weight).clamp_length_max(0.065);
        // Changing which side has the least space can reverse the
        // target in a single frame. Carry the slide through that change.
        let bound = [0, 1].map(|i| s.skis[i].attached);
        // With less support from the skis the hips can follow a wider
        // arc. Bleed off the carried velocity as the legs clear the bark
        // so the slide doesn't overshoot and snap back into the gap.
        let carry = if self.gap.is_some() && bound == [false; 2] {
            0.5
        } else {
            self.high_step(bound, s.pelvis.p)
        };
        let step = push + lag - previous;
        let change = step - self.clearance.velocity * (dt * (-6. * carry * dt).exp());
        let limit = (145. - 80. * carry) * dt * dt;
        let excess = change - change.clamp_length_max(limit);
        lag -=
            excess.clamp_length_max(0.070 + 0.11 * carry) * (1. - smoothstep(0.52, 0.76, s.rise));
        let contacts = Contacts {
            world,
            trees,
            shape,
            bound,
        };
        let lag = contacts.edge(push, lag, false);
        let lag = contacts.legs(push, lag);
        let lag = contacts.torso(push, lag, 0.04);
        // A ski that swings past the middle of a trunk turns this push
        // round in a single frame. Bring the body along at a pace it could
        // really move, even if the ski brushes the bark on the way. Only
        // the head and back stay out whatever it takes.
        let coasting = self.clearance.velocity * dt;
        let step = push + lag - previous - coasting;
        let lag = previous + coasting + step.clamp_length_max(MAX_SHOVE * dt * dt) - push;
        let lag = contacts.torso(push, lag, 0.005);
        self.clearance.velocity = (push + lag - previous) / dt;
        push + lag
    }
}
