//! What a rail does to a ski that touches it.
//!
//! Points of the base are held against the top of the rail by springs. Farther
//! from the boot the spring is softer, because the ski itself gives. The foot's
//! solver takes the springs implicitly, so a hard landing stays stable at 1 kHz.

use glam::DVec3;

use super::{Grind, Mode, Rail};
use crate::math::{Pose, clamp, fabs, fmax, fmin, tanh};
use crate::ski::{Body, ExternalLoad, Ski};
use crate::terrain::Terrain;

/// Most points along a ski that can touch.
const POINTS: usize = 5;
/// Deeper than this a ski is not on the rail but beside or under it, m.
const THICK: f64 = 0.06;

/// What a rail puts on a foot and its ski.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Touch {
    pub load: ExternalLoad,
    /// Where the ski is pushed, m from the boot, and how hard, N.
    pub bends: [(f64, f64); POINTS],
}

/// Adds a spring at `arm` from the centre of mass, along `n`, in body axes.
fn brace(load: &mut ExternalLoad, arm: DVec3, n: DVec3, stiff: f64) {
    let turn = arm.cross(n);
    let j = [n.x, n.y, n.z, turn.x, turn.y, turn.z];
    for a in 0..6 {
        for b in 0..6 {
            load.stiffness[a][b] += stiff * j[a] * j[b];
        }
    }
}

impl Grind {
    /// Push of the rail in reach on foot `i` over the next tick.
    /// None if it does not touch one.
    pub(crate) fn press(
        &mut self,
        i: usize,
        foot: &Body,
        ski: &Ski,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> Option<Touch> {
        if self.mode == Mode::Free && self.weight == 0.0 {
            return None;
        }
        let rail = terrain.rails().get(self.rail)?;
        let touch = self.touch(i, foot, ski, rail, dt);
        // A ski that only snow bends is left alone.
        (self.load[i] > 0.0).then_some(touch)
    }

    fn touch(&mut self, i: usize, foot: &Body, ski: &Ski, rail: &Rail, dt: f64) -> Touch {
        let t = &self.tune;
        let mut out = Touch::default();
        let held = self.load[i];
        self.load[i] = 0.0;
        self.pressure[i] = 0.;
        self.beside[i] = true;
        // Where the foot will be if nothing changes, as the solver assumes.
        let com = foot.com() + foot.velocity * dt;
        let q = (glam::DQuat::from_scaled_axis(foot.spin * dt) * foot.pose.q).normalize();
        let pose = Pose::new(com - q * foot.centre, q);
        let to_body = foot.pose.q.conjugate();
        let near = if self.spot[i] == 0.0 {
            None
        } else {
            Some(self.spot[i])
        };
        let at = rail.nearest(pose.p, near);
        self.spot[i] = at;
        let frame = rail.at(at);
        let off = pose.p - frame.p;
        let (high, side) = (off.dot(frame.up), off.dot(frame.left));
        if fabs(high) > 0.8 || fabs(side) > rail.half() + 1.0 {
            return out;
        }

        // The stretch of the ski that lies over the top.
        let (ahead, aside) = (
            pose.forward().dot(frame.along),
            pose.forward().dot(frame.left),
        );
        let across = pose.left().dot(frame.left);
        let waist = 0.5 * ski.shape.waist;
        let reach = rail.bearing() + 0.9 * waist * fabs(across);
        let (mut from, mut to) = (-0.96 * ski.shape.rise_from_tail, ski.shape.rise_from_tip);
        if fabs(aside) > 1.0e-6 {
            let (a, b) = ((-reach - side) / aside, (reach - side) / aside);
            from = fmax(from, fmin(a, b));
            to = fmin(to, fmax(a, b));
        } else if fabs(side) > reach {
            return out;
        }
        if fabs(ahead) > 1.0e-6 {
            let (a, b) = (-at / ahead, (rail.length() - at) / ahead);
            from = fmax(from, fmin(a, b));
            to = fmin(to, fmax(a, b));
        }
        if to <= from {
            return out;
        }
        self.beside[i] = false;

        let [stiff, damp] = t.contact;
        let mut total = 0.0;
        let mut middle = DVec3::ZERO;
        for k in 0..POINTS {
            let s = from + (to - from) * (k as f64 + 0.5) / POINTS as f64;
            let spot = rail.at(at + s * ahead);
            let base = pose.point(DVec3::new(0.0, 0.0, s));
            let y = (base - spot.p).dot(spot.left);
            // The part of the base's width that is over the top here.
            let half = 0.9 * ski.shape.half_width(s);
            let (mut left, mut right) = (half, -half);
            if fabs(across) > 0.05 {
                let bearing = rail.bearing();
                let (a, b) = ((-bearing - y) / across, (bearing - y) / across);
                left = fmin(left, fmax(a, b));
                right = fmax(right, fmin(a, b));
            }
            if right > left {
                continue;
            }
            // The ski's own give, as a bar held at the boot.
            let give = fabs(s * s * s) / (3.0 * ski.shape.bend(0.5 * s));
            let share = 0.5 / POINTS as f64;
            let k_rail = stiff * share;
            let k_here = k_rail / (1.0 + k_rail * give);
            let c_here = damp * share * k_here / k_rail;
            for o in [left, right] {
                let point = pose.point(DVec3::new(o, 0.0, s));
                let gap = point - spot.p;
                let across = gap.dot(spot.left);
                let Some(drop) =
                    rail.drop(at + s * ahead, clamp(across, -rail.half(), rail.half()))
                else {
                    continue;
                };
                let deep = -gap.dot(spot.up) - drop;
                if deep <= 0.0 || deep > THICK {
                    continue;
                }
                let speed = (foot.velocity + foot.spin.cross(point - com)).dot(spot.up);
                let force = k_here * deep - c_here * speed;
                if force <= 0.0 {
                    continue;
                }
                let n = spot.up;
                total += force;
                middle += point * force;
                out.load.force += n * force;
                out.load.torque += (point - com).cross(n * force);
                out.bends[k] = (s, out.bends[k].1 + force);
                brace(
                    &mut out.load,
                    to_body * (point - com),
                    to_body * n,
                    k_here + c_here / dt,
                );
            }
        }
        if total <= 0.0 {
            return out;
        }
        // Landings push hard for a moment. Friction and hold follow the load
        // over a few milliseconds.
        let load = held + (total - held) * super::ease(dt, 0.004);
        self.load[i] = fmax(load, 1.0e-3);
        middle /= total;
        self.at = middle;
        self.pressure[i] = (middle - pose.point(crate::skier::ANKLE)).dot(pose.forward());

        // Friction, against the way the base slides.
        let slide = foot.velocity.reject_from(frame.up);
        let speed = slide.length();
        let rough = t.friction[rail.matter() as usize] * (1.0 + (t.scrub - 1.0) * self.scrub);
        let drag = -slide.normalize_or_zero() * (rough * load * tanh(speed / 0.1));
        // The hold across the rail that keeps the skis on it. A skier who steps
        // off lets go of it.
        let [pull, slow, most] = t.groove;
        let free = self.hop.is_some_and(|h| h.side != 0.0)
            || self.mode == Mode::Away && self.exit == super::Exit::Side;
        let mut hold = 0.0;
        if !free {
            let place = self.slot + [1.0, -1.0][i] * self.half * self.ski_axes()[1].dot(frame.left);
            let aside = foot.velocity.dot(frame.left);
            let inward = if rail.narrow() { 0.64 } else { 0.13 };
            let drift = clamp((place - side) * pull / slow, -inward, inward);
            let want = self.corner[i] + slow * (drift - aside);
            let most = most * load * (1. - self.release);
            hold = clamp(want, -most, most);
            if want == hold {
                let n = to_body * frame.left;
                let arm = to_body * (pose.p - com);
                brace(&mut out.load, arm, n, pull + slow / dt);
            }
        }
        let grip = drag + frame.left * hold;
        out.load.force += grip;
        out.load.torque += (pose.p - com).cross(grip);
        out
    }
}
