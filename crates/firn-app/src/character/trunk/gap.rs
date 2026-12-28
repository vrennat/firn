//! Turn through a narrow opening before the head and ski tails reach it.
use firn_sim::{math::smoothstep, ski::SkiShape, snapshot::Snapshot, terrain::Obstacle};
use glam::{DQuat, DVec3};

use super::{CORE, Trunk};
use crate::character::skeleton::{BONE_COUNT, Bone, RigidTransform};

#[derive(Clone, Copy, Debug)]
pub(super) struct Gap {
    across: DVec3,
    half: f64,
    weight: f64,
    pivot: f64,
}

/// A long shovel can reach the bark before the skier's knees do.
pub(super) fn tip_lead(shape: &SkiShape) -> f64 {
    smoothstep(0.45, 0.82, shape.tip())
}

impl Gap {
    /// When the folded skier spans the whole opening, braking along
    /// it can wedge the bottom of the pack against the far trunk. Keep
    /// the sideways correction and let the shoulders slide through.
    pub(super) fn slide(self, shift: DVec3, scale: f64, rise: f64, one: bool) -> DVec3 {
        let along = if one {
            // Keep moving on the planted ski while the free leg swings in.
            self.pivot * smoothstep(0., 0.10, rise) * 0.9
        } else {
            let tight = smoothstep(0.78, 0.99, scale * 0.5 / self.half.max(0.01));
            tight * smoothstep(0.08, 0.24, rise) * 0.55
        };
        let weight = self.weight * (1. - smoothstep(0.36, 0.53, rise));
        shift - shift.reject_from(self.across) * (weight * along)
    }

    /// The feet already point along the gap. Reserve 10 cm on each
    /// side for the stance and ski edge, then allow only as much extra
    /// yaw as the tip can sweep. Keep a little play in a dead end.
    pub(super) fn cuff_limit(self, tip: f64, free: f64) -> f64 {
        let reach = ((self.half - 0.10) / tip).clamp(0.14, free.sin());
        free - (free - reach.asin()) * self.weight
    }
}

impl Trunk {
    /// Share the turn between the ski tips and the skier. Only centre
    /// the hips when their path actually takes them between both trunks.
    pub(super) fn through(
        &mut self,
        s: &Snapshot,
        trees: [Obstacle; 2],
        at: DVec3,
        recoil: DVec3,
        shape: &SkiShape,
    ) -> DVec3 {
        let [left, right] = trees;
        let line = (right.position - left.position).with_y(0.);
        let Some(across) = line.try_normalize() else {
            return recoil;
        };
        let half = (line.length() - left.radius - right.radius) * 0.5;
        let middle = left.position + across * (left.radius + half);
        let offset = (at - middle).with_y(0.);
        // During the tumble use the uncorrected path. Feeding the recoil
        // back into this test can steer a skier into a gap already passed.
        // As they stand on one ski, follow its slide across the gap so a
        // swinging free leg doesn't end the turn early.
        let one = s.skis[0].attached != s.skis[1].attached;
        let slid = self.slide - self.clearance.impact;
        let feet = if one {
            offset + slid * smoothstep(0., 0.14, s.rise)
        } else {
            offset
        };
        let width = feet.dot(across).abs();
        let depth = offset.cross(across).y.abs();
        // The first trunk is the nearer one. Once the hips are a half
        // body width past its centre, pulling back towards the opening
        // can swing the boots through the far side of a thin trunk.
        let leave = (left.radius + 0.22).min(0.50);
        let weight = (1. - smoothstep(0.92, 1.24, half))
            * (1. - smoothstep(0.02, leave, width - half))
            * (1. - smoothstep(0.84, 1.26, depth))
            * (1. - smoothstep(0.47, 0.69, s.rise));
        if weight <= 0. {
            return recoil;
        }

        // The hips can be spilling back uphill or slipping downhill.
        // Allow a little more lead on the approach from uphill.
        let hip = s.pelvis.p;
        let distance = |p: DVec3| (p - middle).cross(across).y;
        let from = distance(hip + slid);
        let to = distance(hip + recoil + s.velocity.with_y(0.) * 0.085);
        let near = if from * to < 0. {
            0.
        } else {
            from.abs().min(to.abs())
        };
        let downhill = across.cross(DVec3::Y).dot(self.snow.up).signum();
        let lead = if from * downhill < 0. { 0.19 } else { 0. };
        let weight = weight * (1. - smoothstep(0.77 + lead, 1.25 + lead, near));
        if weight <= 0. {
            return recoil;
        }
        // When a single ski is short enough to pivot under the knees
        // and there is no room to fold the free leg beside it, lead
        // with the shoulders. A long ski still needs to brake first.
        let pivot = if one {
            (1. - tip_lead(shape)) * (1. - smoothstep(0.46, 0.54, half))
        } else {
            0.
        };
        self.gap = Some(Gap {
            across,
            half,
            weight,
            pivot,
        });
        // While the shoulders are turning, pushing straight through the
        // opening can trap a trailing boot. Keep the lateral correction.
        let turning =
            smoothstep(0.64, 1.26, self.swivel.pos.abs()) * (1. - smoothstep(0.12, 0.36, s.rise));
        let centre = across * (middle - hip).dot(across)
            + recoil.reject_from(across) * (0.5 * (1. - turning));
        recoil.lerp(centre, weight * 0.5)
    }

    /// Start the cuff turn before fitting the knee. Keep the end already
    /// leading through the gap in front, even if the foot is sliding tail first.
    pub fn steer(&self, s: &Snapshot, boots: &mut [RigidTransform; 2], last: [Option<DQuat>; 2]) {
        let Some(gap) = self.gap else { return };
        let along = gap.across.cross(DVec3::Y);
        let facing = |q: DQuat| (q * DVec3::Z).with_y(0.).normalize_or_zero();
        for (i, boot) in boots.iter_mut().enumerate() {
            if s.skis[i].attached {
                let old = facing(last[i].unwrap_or(boot.q));
                let goal = along * old.dot(along).signum();
                let way = facing(boot.q);
                let angle = way.cross(goal).y.atan2(way.dot(goal));
                let yaw = angle.clamp(-1.3, 1.3) * gap.weight;
                boot.q = DQuat::from_axis_angle(self.snow.up, yaw) * boot.q;
            }
        }
    }

    /// A free boot can swing wide of the hips.
    /// Project the ankle through the turn already underway. Fold only if
    /// bending this knee draws the boot towards the middle of the gap.
    pub fn draw_in(&self, leg: DVec3, lower: DQuat, rise: f64, supported: bool) -> f64 {
        let Some(gap) = self.gap else {
            return 0.;
        };
        let across = DQuat::from_axis_angle(self.snow.up, -self.swivel.pos) * gap.across;
        let reach = leg.dot(across);
        // Leave room for the sole and the shift of weight onto one hip.
        let excess = (reach.abs() - gap.half + 0.34).max(0.);
        let inward = (lower * DVec3::Z).dot(across) * reach.signum();
        // On one ski the hips pivot over the planted boot. Take more
        // of the swing at the free knee so the toe clears with the ankle.
        let bend = if supported { 4.6 } else { 3.5 };
        let fold = (bend * excess * inward).clamp(0., 1.44);
        // A long swing can reach the trunk before the skier starts to
        // get up. Begin to bend during the tumble, then release the knee
        // before the toe has to find the binding.
        let lift = if supported {
            smoothstep(0., 0.11, rise).max(0.88 * smoothstep(0.15, 0.44, excess))
        } else {
            // Start gathering a trailing leg before the skier stands.
            // In a narrow gap folding one leg can swing the other into
            // the bark, so leave the turn to the shoulders there.
            let gather = smoothstep(0.10, 0.38, excess);
            smoothstep(0.46, 0.54, gap.half) * smoothstep(0., 0.08, rise).max(gather)
        };
        let weight = lift * (1. - smoothstep(0.20, 0.40, rise));
        gap.weight * fold * weight
    }

    /// Lead with the shoulders. Turning about the slope normal keeps the
    /// hips and both boots at the same height above the local snow plane.
    pub(super) fn tuck(
        &mut self,
        s: &Snapshot,
        world: &mut [RigidTransform; BONE_COUNT],
        scale: f64,
        dt: f64,
    ) {
        use Bone::{BootL, BootR, Head, Pelvis};
        let at = |b: Bone| world[b.idx()].p;
        let hip = at(Pelvis);
        let both = s.skis.iter().all(|ski| ski.attached);
        let tall = (scale - 1.).max(0.);
        let turn = self.gap.map_or(0., |gap| {
            let along = gap.across.cross(DVec3::Y);
            let downhill = along.dot(self.snow.up).signum();
            let feet = (at(BootL) + at(BootR)) * 0.5;
            // Across a wider opening the ankles can already be through
            // while the knees are still folded across the skier's path.
            let knees = (at(Bone::ShankL) + at(Bone::ShankR)) * 0.5;
            let room = smoothstep(0.55, 0.72, gap.half);
            let flex = if both {
                smoothstep(0.14, 0.34, (knees - feet).dot(gap.across).abs()) * room
            } else {
                0.
            };
            // As one boot swings back under the body, line up the
            // helmet with the boots before the hips close the gap.
            let one = s.skis[0].attached != s.skis[1].attached;
            let reach = if one { 0.55 + 0.20 * (1. - room) } else { 0.55 };
            let upper = at(Head) - hip.lerp(feet.lerp(knees, flex), reach);
            // Prefer the fall line, unless we are already well on the way
            // through head first uphill. Remember part of the last turn
            // so a small change in lean can't reverse it.
            let facing = DQuat::from_axis_angle(self.snow.up, self.swivel.pos * 0.5) * upper;
            let direction = if facing.dot(along) * downhill < -0.32 {
                -downhill
            } else {
                downhill
            };
            // When both skis have to follow the slot, aim along the
            // slope itself. A horizontal heading cuts the turn short
            // and catches the downhill corner of the pack.
            let guided = if both { 1. - room } else { 0. };
            let axis = DVec3::Y.lerp(self.snow.up, guided).normalize();
            let goal = gap.across.cross(axis) * direction;
            let aim = upper.cross(goal).dot(axis).atan2(upper.dot(goal));
            let width = upper.dot(gap.across).abs();
            let side_on = smoothstep(0.12, 0.58, width);
            // A single free leg swings wider as it comes back under the hip.
            let narrow =
                1. - smoothstep(0.57, if one { 0.93 } else { 0.81 + tall * 0.28 }, gap.half);
            // With both boots fastened the upper body can lie across
            // the entire opening. Start turning a shoulder's width
            // before the helmet reaches the far trunk. Let the shoulders
            // straighten again where there is space to pass facing forward.
            let broad = if both {
                smoothstep(-0.25, -0.09, width - gap.half) * smoothstep(0., 0.18, narrow)
            } else {
                0.
            };
            let limit = 1.34 + 0.52 * broad.max(gap.pivot);
            // Hold that turn until the back clears the far trunk.
            let carry = 0.6 * tall * narrow + 0.08 * guided;
            let ease = 1. - smoothstep(0.26, 0.45, s.rise - carry);
            let mut yaw = aim.clamp(-limit, limit) * narrow.max(broad) * side_on;
            if both {
                // With the head above the hips the shoulders give little
                // warning. Turn the outer knee in before it leads the turn.
                let upright = 1. - smoothstep(0.33, 0.54, (at(Head) - hip).with_y(0.).length());
                for knee in [Bone::ShankL, Bone::ShankR] {
                    let reach = at(knee) - hip;
                    let wide = reach.dot(gap.across);
                    let turn = reach.cross(gap.across).dot(self.snow.up);
                    let excess = smoothstep(-0.12, 0.04, wide.abs() - gap.half);
                    yaw -= (turn * wide.signum() * 3.5).clamp(-0.34, 0.34) * excess * upright;
                }
            }
            yaw * ease * gap.weight
        });
        let last = self.swivel.pos;
        self.swivel.step(
            last + (turn - last).clamp(-0.48, 0.48),
            22. * scale.max(1.),
            1.,
            dt,
        );
        if self.swivel.pos.abs() < 0.001 {
            return;
        }

        // Finish the turn before a loose boot starts lining up with a ski.
        let weight = if both {
            1.
        } else {
            1. - smoothstep(0.25, 0.42, s.rise)
        };
        let yaw = DQuat::from_axis_angle(self.snow.up, self.swivel.pos * weight);
        for bone in CORE {
            let joint = &mut world[bone.idx()];
            joint.p = hip + yaw * (joint.p - hip);
            // Attached boots have already picked their own heading in steer.
            if !(bone == BootL && s.skis[0].attached || bone == BootR && s.skis[1].attached) {
                joint.q = yaw * joint.q;
            }
        }
    }
}
