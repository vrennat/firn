//! The boot holds through short shocks. When it opens the spring can
//! redistribute momentum between the ski and the skier, but cannot create it.
use super::*;

/// The boot stays on the leg. Carry the compressed cuff in shin space
/// while it unloads, independent of the path of the loose ski.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cuff {
    opened: f64,
    local: Pose,
}

pub(super) const ANKLE_ON_SHIN: DVec3 = DVec3::new(0., -0.215, 0.);

/// Centre of the rounded heel in boot space. Its rubber sole sits
/// four centimetres above the base when clipped into the binding.
pub(super) fn heel_centre(radius: f64) -> DVec3 {
    DVec3::Y * (0.04 + radius) - ANKLE
}

impl Ragdoll {
    fn cuff(&self, side: usize) -> Pose {
        let relaxed = Pose::new(ANKLE_ON_SHIN, DQuat::IDENTITY);
        let Some(cuff) = self.cuffs[side] else {
            return relaxed;
        };
        let t = crate::math::smoothstep(0., 0.12, self.elapsed - cuff.opened);
        cuff.local.mix(&relaxed, t)
    }

    /// An attached sole always follows its binding, including while the
    /// snow and the joints resolve a split contact correction.
    pub fn boot(&self, side: usize) -> Pose {
        if self.attached[side] {
            let ski = self.bodies[SKI + side].pose;
            return Pose::new(ski.point(ANKLE), ski.q);
        }
        let shin = self.bodies[SHANK[side]].pose;
        let cuff = self.cuff(side);
        let q = self.boot_rotation(side, shin.q * cuff.q);
        Pose::new(shin.point(cuff.p), q)
    }

    /// The lower contact on a free leg is the shell of the boot.
    pub(super) fn heel(&self, part: usize) -> Option<DVec3> {
        let side = SHANK.iter().position(|&shin| shin == part)?;
        if self.attached[side] {
            return None;
        }
        Some(self.cuff(side).point(heel_centre(self.tune.radii[part])))
    }

    pub(super) fn binding(&mut self, i: usize, external: DVec3, constraint: DVec3, h: f64) -> bool {
        if !self.attached[i] {
            return false;
        }
        // Nobody walks out of a binding in a slow slip.
        let slow = 1. - crate::math::smoothstep(2., 7., self.speed);
        let mut hold = 1. + self.tune.slow_hold * slow;
        // A trunk that throws the body round tears at the skis as well.
        if self.trunk_roll > self.tune.roll_speed {
            hold *= self.tune.trunk_release;
        }
        let over = |v: DVec3| {
            v.y.abs() > self.tune.twist_release * hold || v.x.abs() > self.tune.lean_release * hold
        };
        if over(external) || over(constraint) {
            self.overload[i] += h;
        } else {
            self.overload[i] = 0.;
        }
        if self.overload[i] + 1e-12 >= self.tune.release_seconds {
            let shin = self.bodies[SHANK[i]].pose;
            let boot = self.boot(i);
            self.cuffs[i] = Some(Cuff {
                opened: self.elapsed,
                local: Pose::new(shin.inv_point(boot.p), shin.q.conjugate() * boot.q),
            });
            self.attached[i] = false;
            return true;
        }
        false
    }

    /// A twist in the boot biases the direction of release. Recoil acts
    /// on the full linked chain, including the moment of the offset kick.
    pub(super) fn throw_ski(&mut self, i: usize) {
        debug_assert!(!self.attached[i]);
        let [speed, spin] = self.tune.pop;
        let ski = self.bodies[SKI + i];
        let w = self.whole();
        let left = ski.pose.left();
        let up = ski.pose.up();
        let side = if i == 0 { 1. } else { -1. };
        let twist = (ski.spin - self.bodies[SHANK[i]].spin).dot(up);
        let yaw = crate::math::lerp(
            side,
            twist.signum(),
            crate::math::smoothstep(1., 5., twist.abs()),
        );
        let way = (left * (0.74 * side) - up * 0.34).normalize_or(left);
        let impulse = way * (speed * ski.mass);
        let turn = (up * yaw - left * 0.8).normalize_or(-left) * (spin * ski.inertia.x);
        let reaction = -impulse / w.mass;
        let recoil = -(w.inertia.inverse() * (turn + (ski.com() - w.com).cross(impulse)));

        // At speed, a fixed pop in the direction of swing can do much
        // more work than the spring stores. Limit both sides together.
        let stored =
            0.5 * (impulse.length_squared() / ski.mass + turn.length_squared() / ski.inertia.x);
        let linear = impulse.dot(ski.velocity - w.velocity)
            + turn.dot(ski.spin)
            + recoil.dot(w.inertia * w.spin);
        let quadratic =
            stored + 0.5 * (w.mass * reaction.length_squared() + recoil.dot(w.inertia * recoil));
        let cost = linear + quadratic;
        let share = if cost > stored { stored / cost } else { 1. };
        self.work += (share * (linear + share * quadratic)).max(0.);
        for part in self.order {
            if self.linked(part) {
                let b = &mut self.bodies[part];
                b.velocity += (reaction + recoil.cross(b.com() - w.com)) * share;
                b.spin += recoil * share;
            }
        }
        let loose = &mut self.bodies[SKI + i];
        loose.velocity += impulse * (share / loose.mass);
        loose.spin += turn * (share / loose.inertia.x);
    }
}
