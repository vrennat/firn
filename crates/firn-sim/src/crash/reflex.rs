//! What the two sides of the skier feel. Only contact can load a boot or a
//! glove. A reflex changes a muscle target, never the trajectory directly.
use super::*;
use crate::math::smoothstep;
use muscles::Whole;

/// A forearm can yield while the trunk keeps fighting for balance.
/// Keep the full speed for the contact event and recovery cost.
pub(super) fn shock(part: usize, speed: f64) -> f64 {
    speed
        * match part {
            5 | 6 | 8 | 9 => 0.35,
            4 | 7 | 10..=13 => 0.68,
            _ => 1.,
        }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Reflex {
    /// Fraction of a normal standing load at each base.
    base: [f64; 2],
    /// A stopped edge or a caught shovel folds this leg first.
    caught: [f64; 2],
    /// Forearm or palm taking the weight, even briefly.
    arm: [f64; 2],
    /// Which shoulder took the weight first. Unlike the instantaneous
    /// hand loads this persists while that elbow folds and lets go.
    shoulder: f64,
    /// Direction and strength of a recent blow to the upper body.
    blow: DVec3,
    /// How much of the original attempt to stay on the skis is left.
    control: f64,
}

impl Default for Reflex {
    fn default() -> Self {
        Self {
            base: [0.; 2],
            caught: [0.; 2],
            arm: [0.; 2],
            shoulder: 0.,
            blow: DVec3::ZERO,
            control: 1.,
        }
    }
}

impl Reflex {
    pub(super) fn standing(&self) -> bool {
        self.control > 0.45 && self.base.iter().all(|load| *load > 0.12)
    }
}

impl Ragdoll {
    /// Integrate impulses over a short period. Comparing peak force alone
    /// would make the skier's response depend on how the step was divided.
    pub(super) fn feel(&mut self, loads: &[DVec3; N], h: f64) {
        let n = self.mind.normal;
        let r = &mut self.mind.reflex;
        let half_weight = self.tune.masses.iter().sum::<f64>() * G * 0.5;
        for side in 0..2 {
            let arm = 4 + 3 * side;
            let palm = (loads[arm + 1] + loads[arm + 2]).length();
            r.arm[side] = (r.arm[side] * (1. - h / 0.12) + palm / 12.).min(1.);
            let ski = &self.bodies[SKI + side];
            let push = if self.attached[side] {
                loads[SKI + side]
            } else {
                DVec3::ZERO
            };
            let normal = push.dot(n);
            let under = normal.max(0.) * ski.pose.up().dot(n).max(0.);
            r.base[side] =
                (r.base[side] * (1. - h / 0.055) + under / (half_weight * 0.055)).min(2.);
            // A fast tangential impulse catches the boot. The steady load
            // supporting the skier on a traverse should not fold the knee.
            let brake = ((push - n * normal).length() - half_weight * 0.55 * h).max(0.);
            r.caught[side] = (r.caught[side] * (1. - h / 0.16) + brake / 34.).min(1.);
        }
        let chest = loads[1] + loads[2] + loads[3] + loads[14] + (loads[4] + loads[7]) * 0.5;
        r.blow = (r.blow * (1. - h / 0.18) + chest / 85.).clamp_length_max(1.);
        let low = -self.bodies[2].pose.left().dot(n);
        let carried = (r.arm[0] - r.arm[1] + 1.5 * low).clamp(-1., 1.);
        r.shoulder += (carried - r.shoulder) * h / 0.19;
    }

    /// A skier can bring the chest back over two bases. Once they are
    /// folded over or rotating fast, passing upright in a somersault is
    /// not a second chance to ski away.
    pub(super) fn balance(&mut self, up: DVec3, w: &Whole, h: f64) -> f64 {
        let n = self.mind.normal;
        let feet = (self.bodies[SKI].pose.p + self.bodies[SKI + 1].pose.p) * 0.5;
        let centre = w.com - feet;
        let topple = up + w.spin.cross(up) * 0.11;
        let over = smoothstep(0.32, 0.83, topple.dot(n))
            * smoothstep(0.32, 0.68, centre.dot(n))
            * (1. - smoothstep(0.24, 0.65, centre.reject_from(n).length()));
        let bases = if self.attached == [true; 2] {
            smoothstep(
                0.2,
                0.85,
                self.bodies[SKI]
                    .pose
                    .forward()
                    .dot(self.bodies[SKI + 1].pose.forward()),
            )
        } else {
            0.
        };
        let r = &mut self.mind.reflex;
        let upright = over * bases * (1. - smoothstep(2.5, 7., w.spin.length()));
        let can = upright * self.mind.tone * (1. - 0.8 * r.blow.length());
        r.control -= (r.control - can).max(0.) * (h / 0.063).min(1.);
        r.control
    }

    /// A loaded ski can take weight. A ski stopped across the direction
    /// of travel cannot: yield at that hip and knee, and shift towards the
    /// other boot. Do the work through the same limited motors as the roll.
    pub(super) fn absorb(&self, joints: &mut [DQuat; N], w: &Whole, attempt: f64) {
        let r = &self.mind.reflex;
        let mut support = [0.; 2];
        for (i, carried) in support.iter_mut().enumerate() {
            let leg = 10 + 2 * i;
            if self.attached[i] {
                *carried = r.base[i].min(1.) * (1. - r.caught[i]);
                let fold = r.caught[i].max(0.42 * (r.base[i] - 1.).max(0.));
                let give = fold * (0.35 + 0.65 * attempt);
                joints[leg] *= DQuat::from_rotation_x(-0.46 * give);
                joints[leg + 1] *= DQuat::from_rotation_x(0.72 * give);
            } else {
                // Draw a free boot clear of its mate while it still carries weight.
                let gather = attempt * r.base[1 - i].min(1.);
                joints[leg] = joints[leg].slerp(DQuat::from_rotation_x(-1.03), gather);
                joints[leg + 1] = joints[leg + 1].slerp(DQuat::from_rotation_x(1.5), gather);
            }
        }
        let feet = (self.bodies[SKI].pose.p + self.bodies[SKI + 1].pose.p) * 0.5;
        let ahead = self.bodies[0].pose.forward();
        let lean = (w.com - feet).reject_from(self.mind.normal).dot(ahead);
        let pitch = (lean * -0.65).clamp(-0.19, 0.19) * support[0].max(support[1]);
        let across = support[0] - support[1];
        let shift = DQuat::from_rotation_z(-0.13 * across * attempt)
            * DQuat::from_rotation_x(pitch * attempt);
        joints[1] *= shift;
        joints[2] *= shift;
    }

    /// Anticipate the low shoulder reaching snow. The arm on that side
    /// reaches first and yields on contact. The other can counterbalance
    /// or fold beside the head. Use the instantaneous shoulder velocity,
    /// including roll, so that a twisting landing changes the leading arm.
    pub(super) fn protect(
        &self,
        joints: &mut [DQuat; N],
        w: &Whole,
        up: DVec3,
        clearance: f64,
        brace: f64,
    ) {
        let r = &self.mind.reflex;
        let n = self.mind.normal;
        let torso = &self.bodies[2];
        let chest = torso.pose;
        let face = chest.forward();
        let left = chest.left();
        let tip = up + w.spin.cross(up) * 0.12;
        let lean = tip.reject_from(n) + w.velocity.reject_from(n) * 0.014;
        let side = (lean.dot(left) - left.dot(n) - 0.6 * left.dot(r.blow)).clamp(-1., 1.);
        let front = smoothstep(-0.1, 0.75, -face.dot(n));
        let hurt = r.blow.length();
        let diving = smoothstep(0.4, 4., -torso.velocity.dot(n));
        let guard = hurt.max(diving * front).max(self.mind.tumble);
        // The impact and the subsequent slide ask different things of
        // the arms. A glove thrown down into the snow gets dragged back.
        // After the roll, lay the forearms along it with the elbows out.
        let prone = smoothstep(0.035, 0.29, self.rested)
            * smoothstep(0.68, 0.29, clearance)
            * front
            * (1. - self.mind.tumble)
            * (1. - diving);
        let speed = w.velocity.length();
        let running = smoothstep(0.7, 8., speed);
        let head_first = smoothstep(-0.2, 0.8, up.dot(self.mind.way)) * running;
        // Wait for the roll onto a hip to hold. Keep the guard while
        // heading into the snow or sliding head first.
        let tilt = left.dot(n);
        let sliding = smoothstep(0.18, 0.85, self.mind.sliding)
            * smoothstep(0.63, 0.34, clearance)
            * smoothstep(-0.04, 0.30, face.dot(n))
            * smoothstep(0.16, 0.52, tilt.abs())
            * (1. - self.mind.tumble)
            * (1. - diving)
            * (1. - head_first);
        let chin = DQuat::from_rotation_x(0.49 - 0.75 * front * (1. - diving))
            * DQuat::from_rotation_y(-side * 0.63);
        joints[3] = joints[3].slerp(chin, guard.max(front * 0.7));
        for (i, sign) in [1., -1.].into_iter().enumerate() {
            let arm = 4 + 3 * i;
            let shoulder = chest.point(self.joints[arm - 1].a);
            let height = clearance + (shoulder - w.com).dot(n);
            let down = -torso.velocity_at(shoulder).dot(n);
            let soon = smoothstep(0.87, 0.29, height - down.max(0.) * 0.14);
            let near = smoothstep(-0.4, 0.55, side * sign);
            let load = r.arm[i];
            let catch = soon * (0.22 + 0.78 * near.max(front));
            let away = left * sign;
            let balance = away + n * (0.44 - near) + face * 0.42;
            let target = -n + away * 0.35 + face * 0.38 + self.mind.way * 0.24;
            let reach = balance.lerp(target, catch);
            let aim = chest.q.conjugate() * reach.normalize_or(-chest.up());
            let q = DQuat::from_rotation_arc(-DVec3::Y, aim);
            let cover = DQuat::from_rotation_x(-1.72) * DQuat::from_rotation_z(0.39 * sign);
            let fold = load.max(guard * (1. - near));
            let strength = brace.max(guard).max(load).max(catch * 0.85);
            joints[arm] = joints[arm].slerp(q.slerp(cover, fold), strength);
            let elbow = 0.67 - 0.29 * catch + 1.04 * fold;
            joints[arm + 1] = joints[arm + 1].slerp(DQuat::from_rotation_x(-elbow), strength);
            if sliding > 0. {
                let (shoulder, bend, weight) = if sign * tilt > 0. {
                    // Bring the free hand across the ribs as the need for
                    // counterbalance fades. Give it back to the brace on contact.
                    let pace = smoothstep(0.45, 15., speed);
                    let tuck = DQuat::from_rotation_x(-0.65 - 0.15 * pace)
                        * DQuat::from_rotation_z(sign * (-0.40 + 0.60 * pace))
                        * DQuat::from_rotation_y(-sign * 0.90);
                    (tuck, 1.1 + 0.4 * pace, sliding * (1. - load))
                } else {
                    // Keep braking on the low forearm. As the slide runs out,
                    // reach ahead of the other glove and turn the hinge axis
                    // normal to the slope. Both forearm and glove can lie flat.
                    let down = chest.q.conjugate() * -n;
                    let flat = DQuat::from_rotation_arc(sign * DVec3::X, down)
                        * DQuat::from_rotation_x(-1.4);
                    (flat, 0.7, sliding * smoothstep(6., 0.15, speed))
                };
                joints[arm] = joints[arm].slerp(shoulder, weight);
                joints[arm + 1] = joints[arm + 1].slerp(DQuat::from_rotation_x(-bend), weight);
            }
            if prone > 0. {
                // Tuck the loaded elbow back under the ribs. The high
                // arm stays farther forward, especially going head first.
                let bearing = 0.5 + 0.5 * sign * r.shoulder;
                let reach = (1. - bearing) * 0.44 + 0.52 * head_first;
                let shoulder = DQuat::from_rotation_x(-0.52 - reach)
                    * DQuat::from_rotation_z(sign * (0.54 + 0.30 * running + 0.35 * bearing))
                    * DQuat::from_rotation_y(sign * (0.67 + 0.23 * bearing));
                let elbow = DQuat::from_rotation_x(-1.59 - 0.24 * bearing + 0.32 * reach);
                joints[arm] = joints[arm].slerp(shoulder, prone);
                joints[arm + 1] = joints[arm + 1].slerp(elbow, prone);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skier() -> Ragdoll {
        Ragdoll::from_skier(&trial::cases()[0].start)
    }

    #[test]
    fn a_caught_tip_folds_its_own_knee_and_a_loose_ski_cannot_pull_it() {
        for i in 0..2 {
            let mut rag = skier();
            let mut loads = [DVec3::ZERO; N];
            loads[SKI + i] = DVec3::NEG_Z * 35.;
            let mut joint = [DQuat::IDENTITY; N];
            rag.feel(&loads, 0.001);
            rag.absorb(&mut joint, &rag.whole(), 1.);
            let fold = |q: DQuat| q.angle_between(DQuat::IDENTITY);
            assert!(fold(joint[SHANK[i]]) > 0.6);
            assert!(fold(joint[SHANK[1 - i]]) < 1e-6);
            let mut free = skier();
            free.attached[i] = false;
            free.feel(&loads, 0.001);
            assert_eq!(free.mind.reflex.caught, [0.; 2]);
        }
    }

    #[test]
    fn a_glove_absorbs_a_blow_before_the_other_arm_gives_way() {
        let mut rag = skier();
        // Remove the dive so neither arm is already shielding the head.
        rag.bodies[2].velocity = DVec3::ZERO;
        rag.bodies[2].spin = DVec3::ZERO;
        let w = rag.whole();
        let aim = |r: &Ragdoll| {
            let mut joint = [DQuat::IDENTITY; N];
            r.protect(&mut joint, &w, DVec3::Y, 0.2, 1.);
            joint
        };
        let before = aim(&rag);
        let mut loads = [DVec3::ZERO; N];
        loads[6] = DVec3::Y * 18.;
        rag.feel(&loads, 0.001);
        let after = aim(&rag);
        assert!(after[5].angle_between(before[5]) > 0.9);
        assert_eq!(before[8], after[8]);
        assert!(shock(6, 12.) < rag.tune.limp_speed);
        assert!(shock(3, 12.) > rag.tune.limp_speed);
    }

    #[test]
    fn a_slide_loads_the_forearm_instead_of_digging_both_hands_in() {
        let mut rag = skier();
        let chest = &mut rag.bodies[2];
        chest.pose.q = DQuat::from_rotation_x(crate::math::PI * 0.5);
        chest.velocity = -DVec3::Z * 10.;
        chest.spin = DVec3::ZERO;
        let mut w = rag.whole();
        w.velocity = -DVec3::Z * 10.;
        w.spin = DVec3::ZERO;
        rag.mind.way = -DVec3::Z;
        let aim = |rag: &Ragdoll| {
            let mut q = [DQuat::IDENTITY; N];
            rag.protect(&mut q, &w, DVec3::Z, 0.2, 0.);
            q
        };
        let reaching = aim(&rag);
        let mut loads = [DVec3::ZERO; N];
        loads[5] = DVec3::Y * 0.2;
        for _ in 0..350 {
            rag.feel(&loads, 0.001);
            rag.rested += 0.001;
        }
        let sliding = aim(&rag);
        let hinge = |q: DQuat| q.angle_between(DQuat::IDENTITY);
        assert!(hinge(sliding[5]) > hinge(reaching[5]) + 0.6);
        assert!(hinge(sliding[5]) > hinge(sliding[8]) + 0.16);
        let upper = sliding[4] * DVec3::NEG_Y;
        let lower = sliding[4] * sliding[5] * DVec3::NEG_Y;
        assert!(upper.x > 0.8 && lower.y > 0.8);
        assert!(lower.z.abs() < 0.2, "{lower:?}");
    }

    #[test]
    fn support_has_to_come_from_both_bases_and_survive_the_roll() {
        let mut rag = skier();
        for i in 0..2 {
            let mut loads = [DVec3::ZERO; N];
            rag.bodies[SKI + i].pose.q = DQuat::IDENTITY;
            loads[SKI + i] = DVec3::Y * 12.;
            rag.feel(&loads, 0.001);
            assert_eq!(rag.mind.reflex.standing(), i == 1);
        }
        let mut w = rag.whole();
        w.spin = DVec3::X * 8.;
        for _ in 0..100 {
            rag.balance(DVec3::Y, &w, 0.001);
        }
        w.spin = DVec3::ZERO;
        rag.balance(DVec3::Y, &w, 0.001);
        assert!(!rag.mind.reflex.standing());
    }
}
