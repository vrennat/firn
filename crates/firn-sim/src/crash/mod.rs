//! Active ragdoll. The caller owns snow and spray across falls and restarts.
//! Body indices 0..15 match RagdollBone, followed by the left and right ski.
use crate::math::{G, Pcg32, Pose};
use crate::ski::Body;
use crate::snapshot::{RAGDOLL_BODIES, SimEvent, SkierMode, Snapshot};
use crate::snow::ContactProfile;
use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

mod joints;
mod marks;
mod obstacles;
mod rig;
mod snow;
pub use marks::press;
use rig::Joint;

const SKI: usize = RAGDOLL_BODIES;
const N: usize = SKI + 2;
const SHANK: [usize; 2] = [11, 13];
const ANKLE: DVec3 = DVec3::new(0., 0.14, -0.03);

/// Foot pose origins are on the ski base, including for an open binding.
#[derive(Clone, Copy, Debug)]
pub struct CrashStart {
    pub upper: Body,
    pub pelvis: Body,
    pub feet: [Body; 2],
    pub attached: [bool; 2],
    pub seed: u64,
}

/// Angles in radians. Ball limits are [swing half angle, twist half angle].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CrashTuning {
    pub compliance: f64,
    pub iterations: usize,
    pub masses: [f64; N],
    pub radii: [f64; SKI],
    pub spine: [f64; 2],
    pub neck: [f64; 2],
    pub shoulder: [f64; 2],
    pub wrist: [f64; 2],
    pub hip: [f64; 2],
    pub ankle: [f64; 2],
    pub knee: f64,
    pub elbow: f64,
    /// Lower and upper spine, neck, shoulder, elbow, wrist, hip, knee, ankle.
    pub tuck_pitch: [f64; 9],
    /// Relative spring, damping and torque scales in tuck_pitch order.
    pub motor_gain: [f64; 9],
    pub shoulder_turn: f64,
    pub hip_splay: f64,
    /// Neutral pitch for spine, shoulder, hip, boot.
    pub neutral_pitch: [f64; 4],
    pub motor_stiffness: f64,
    pub motor_damping: f64,
    pub motor_torque: f64,
    pub motor_power: f64,
    pub limp_speed: f64,
    pub limp_seconds: f64,
    pub twist_release: f64,
    pub lean_release: f64,
    pub release_seconds: f64,
    pub friction: f64,
    pub ice_friction: f64,
    pub static_gain: f64,
    pub grip_speed: f64,
    pub brake: f64,
    pub brake_arm: f64,
    pub edge_grip: f64,
    pub plough: f64,
    pub rate: f64,
    pub inertia: f64,
    pub unloading: f64,
    pub debris_k: f64,
    pub debris_density: f64,
    pub displace_min: f64,
    pub displace_max: f64,
    pub firm_stiffness: f64,
    pub firm_sink: f64,
    pub soft_sink: f64,
    pub spray_lift: f64,
    pub spray_carry: f64,
    pub spray_max_speed: f64,
    pub spray_min: f64,
    pub air_drag: f64,
    pub impact_speed: f64,
    pub sleep_speed: f64,
    pub sleep_seconds: f64,
    pub timeout: f64,
}

impl Default for CrashTuning {
    fn default() -> Self {
        Self {
            compliance: 2e-9,
            iterations: 3,
            masses: [
                13., 9., 14., 5., 2.5, 1.5, 0.5, 2.5, 1.5, 0.5, 9., 6., 9., 6., 3., 2., 2.,
            ],
            radii: [
                0.145, 0.135, 0.16, 0.12, 0.07, 0.06, 0.055, 0.07, 0.06, 0.055, 0.095, 0.085,
                0.095, 0.085, 0.10,
            ],
            spine: [0.46, 0.40],
            neck: [0.78, 1.15],
            shoulder: [1.85, 1.15],
            wrist: [0.54, 0.45],
            hip: [1.37, 0.72],
            ankle: [0.46, 0.26],
            knee: 2.45,
            elbow: 2.52,
            tuck_pitch: [0.42, 0.36, 0.43, -0.83, -1.95, -0.1, -1.28, 1.68, -0.25],
            motor_gain: [2., 2., 0.65, 0.65, 0.42, 0.08, 1.4, 1.3, 1.],
            shoulder_turn: 0.32,
            hip_splay: 0.16,
            neutral_pitch: [0.12, -0.76, -0.68, -0.26],
            motor_stiffness: 20.,
            motor_damping: 2.1,
            motor_torque: 16.,
            motor_power: 90.,
            limp_speed: 7.,
            limp_seconds: 0.32,
            twist_release: 70.,
            lean_release: 280.,
            release_seconds: 0.015,
            friction: 0.36,
            ice_friction: 0.095,
            static_gain: 0.65,
            grip_speed: 1.8,
            brake: 0.55,
            brake_arm: 0.12,
            edge_grip: 0.72,
            plough: 0.75,
            rate: 3.,
            inertia: 1.,
            unloading: 15.,
            debris_k: 6e4,
            debris_density: 220.,
            displace_min: 0.15,
            displace_max: 0.6,
            firm_stiffness: 1e6,
            firm_sink: 0.003,
            soft_sink: 0.48,
            spray_lift: 0.75,
            spray_carry: 0.32,
            spray_max_speed: 8.,
            spray_min: 0.0005,
            air_drag: 0.005,
            impact_speed: 2.5,
            sleep_speed: 0.18,
            sleep_seconds: 0.28,
            timeout: 8.,
        }
    }
}

/// Tells a blow from the scrape that follows it. The solver sees a contact in
/// every step it lasts; sound, rumble and the camera need each blow once.
#[derive(Clone, Copy, Debug, Default)]
struct Blows {
    /// The last blow, m/s, fading so that later, softer ones count again.
    level: f64,
}

impl Blows {
    fn fade(&mut self, h: f64) {
        self.level /= 1. + h / 0.15;
    }

    fn new_blow(&mut self, speed: f64) -> bool {
        let new = speed > 1.5 * self.level;
        self.level = self.level.max(speed);
        new
    }
}

#[derive(Clone, Debug)]
pub struct Ragdoll {
    bodies: [Body; N],
    attached: [bool; 2],
    joints: [Joint; N - 1],
    order: [usize; N],
    tune: CrashTuning,
    rng: Pcg32,
    profile: ContactProfile,
    elapsed: f64,
    quiet: f64,
    last_contact: Option<f64>,
    limp: f64,
    /// Against the ground, and against trees and rocks.
    blows: [Blows; 2],
    overload: [f64; 2],
    work: f64,
    displaced: f64,
    trace: marks::Trace,
}

impl Ragdoll {
    pub fn from_skier(start: &CrashStart) -> Self {
        Self::with_tuning(start, CrashTuning::default())
    }

    pub fn bodies(&self) -> &[Body; N] {
        &self.bodies
    }
    pub fn attached(&self) -> [bool; 2] {
        self.attached
    }
    pub fn time(&self) -> f64 {
        self.elapsed
    }
    pub fn motor_work(&self) -> f64 {
        self.work
    }
    /// Marks on the snow since the last call, oldest first.
    pub fn marks(&mut self) -> alloc::vec::Vec<crate::snow::SkiMark> {
        self.trace.marks.drain()
    }
    pub fn displaced_mass(&self) -> f64 {
        self.displaced
    }
    pub fn mechanical_energy(&self) -> f64 {
        self.bodies
            .iter()
            .map(|b| b.kinetic() + G * b.mass * b.pose.p.y)
            .sum()
    }

    pub fn boot(&self, side: usize) -> Pose {
        let shank = self.bodies[SHANK[side]].pose;
        let q = if self.attached[side] {
            self.bodies[SKI + side].pose.q
        } else {
            shank.q
        };
        Pose::new(shank.point(-DVec3::Y * 0.215), q)
    }

    /// Fill only crash-owned fields. Time, tick and event collection belong to the caller.
    pub fn write_snapshot(&self, out: &mut Snapshot) {
        out.mode = SkierMode::Crashed;
        out.ragdoll = core::array::from_fn(|i| self.bodies[i].pose);
        out.pelvis = out.ragdoll[0];
        out.upper = out.ragdoll[2];
        let mut mass = 0.;
        out.com = DVec3::ZERO;
        out.velocity = DVec3::ZERO;
        for b in &self.bodies[..SKI] {
            mass += b.mass;
            out.com += b.pose.p * b.mass;
            out.velocity += b.velocity * b.mass;
        }
        out.com /= mass;
        out.velocity /= mass;
        for side in 0..2 {
            out.boots[side] = self.boot(side);
            let ski = &mut out.skis[side];
            ski.pose = self.bodies[SKI + side].pose;
            ski.attached = self.attached[side];
            for (k, node) in ski.nodes.iter_mut().enumerate() {
                node.s = (k as f64 - 8.) * 0.11;
                node.height = rocker(node.s);
                node.twist = 0.;
            }
        }
    }
}
fn rocker(s: f64) -> f64 {
    (s.abs() - 0.68).max(0.) * if s > 0. { 0.42 } else { 0.14 }
}

impl Ragdoll {
    pub fn at_rest(&self) -> bool {
        self.quiet >= self.tune.sleep_seconds
    }
    pub fn finished(&self) -> bool {
        // Let an in-progress sleep check finish instead of timing out
        // a stationary rig a few ticks before it would settle.
        self.at_rest() || (self.elapsed >= self.tune.timeout && self.quiet == 0.)
    }

    /// Hurls the whole body away at `velocity`, limp and tumbling. It counts as
    /// a new crash, with time enough to come down again.
    pub fn blast(&mut self, velocity: DVec3) {
        let over = DVec3::Y.cross(velocity).normalize_or(DVec3::X);
        for b in &mut self.bodies {
            // Clear of the snow, which would hold on to them.
            b.pose.p.y += 1.2;
            b.velocity = velocity;
            b.spin = over * 6.0;
        }
        self.elapsed = 0.;
        self.quiet = 0.;
        self.last_contact = None;
        self.limp = 2.;
        self.tune.timeout = 25.;
        self.tune.air_drag = 0.0006;
    }

    /// Step in seconds. The caller advances Spray once per world tick.
    /// Drop this value on restart. No snow state is owned by the rig.
    pub fn step(
        &mut self,
        terrain: &dyn crate::terrain::Terrain,
        tiles: &mut crate::snow::SnowTiles,
        spray: &mut crate::snow::Spray,
        dt: f64,
        mut event: impl FnMut(SimEvent),
    ) {
        if !dt.is_finite() || dt <= 0. || self.finished() {
            return;
        }
        if self.elapsed == 0. {
            event(SimEvent::Crash {
                energy: self.bodies.iter().map(Body::kinetic).sum(),
            });
        }
        let steps = crate::math::ceil(dt / 0.002) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            if self.finished() {
                break;
            }
            let old = self.bodies;
            let work = self.work;
            self.elapsed += h;
            self.limp = (self.limp - h).max(0.);
            for b in &mut self.blows {
                b.fade(h);
            }
            for b in &mut self.bodies {
                b.velocity.y -= G * h;
                b.velocity /= 1. + h * self.tune.air_drag * b.velocity.length();
            }
            self.motors(h);
            let contacts = self.contacts(terrain, tiles, h);
            if contacts.peak > self.tune.impact_speed {
                if self.blows[0].new_blow(contacts.peak) {
                    event(SimEvent::BodyImpact {
                        position: contacts.point,
                        speed: contacts.peak,
                    });
                }
                if contacts.peak > self.tune.limp_speed {
                    self.limp = self.tune.limp_seconds;
                }
            }
            self.separate(h);
            let joint = self.solve(h);
            contacts.damp(self, &old, h);
            let hit = self.obstacles(terrain, &old, &mut event, h);
            contacts.commit(self, terrain, tiles, spray, h);
            self.limit_energy(&old, self.work - work);
            for i in 0..2 {
                let q = self.bodies[SKI + i].pose.q.conjugate();
                let external = q * (contacts.torque[i] + hit[i]);
                let constraint = q * joint[i];
                if self.binding(i, external, constraint, h) {
                    event(SimEvent::BindingRelease { ski: i });
                }
            }
            let speed = self.bodies.iter().map(|b| b.kinetic()).sum::<f64>() * 2.
                / self.tune.masses.iter().sum::<f64>();
            if speed < self.tune.sleep_speed * self.tune.sleep_speed {
                self.quiet += h;
                if self.at_rest() {
                    for b in &mut self.bodies {
                        b.velocity = DVec3::ZERO;
                        b.spin = DVec3::ZERO;
                    }
                }
            } else {
                self.quiet = 0.;
            }
        }
    }

    fn binding(&mut self, i: usize, external: DVec3, constraint: DVec3, h: f64) -> bool {
        if !self.attached[i] {
            return false;
        }
        let over =
            |v: DVec3| v.y.abs() > self.tune.twist_release || v.x.abs() > self.tune.lean_release;
        if over(external) || over(constraint) {
            self.overload[i] += h;
        } else {
            self.overload[i] = 0.;
        }
        if self.overload[i] + 1e-12 >= self.tune.release_seconds {
            self.attached[i] = false;
            return true;
        }
        false
    }

    // Split corrections and finite XPBD iteration can do spurious work.
    // Budget by connected component so a loose ski cannot power the skier.
    fn limit_energy(&mut self, old: &[Body; N], work: f64) {
        let mut available = [work, 0., 0.];
        let mut kinetic = [0.; 3];
        let group = |i| {
            if i < SKI || self.attached[i - SKI] {
                0
            } else {
                i - SKI + 1
            }
        };
        for i in self.order {
            let b = self.bodies[i];
            let g = group(i);
            available[g] += old[i].kinetic() + b.mass * G * (old[i].pose.p.y - b.pose.p.y);
            kinetic[g] += b.kinetic();
        }
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let g = group(i);
            if kinetic[g] > available[g] {
                if available[g] < 0. {
                    b.pose = old[i].pose;
                    b.velocity = DVec3::ZERO;
                    b.spin = DVec3::ZERO;
                } else {
                    let factor = crate::math::sqrt(available[g] / kinetic[g]);
                    b.velocity *= factor;
                    b.spin *= factor;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overload_clock_resets_and_only_trips_once() {
        let body = Body {
            pose: Pose::IDENTITY,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            mass: 1.,
            inertia: DVec3::ONE,
            centre: DVec3::ZERO,
        };
        let start = CrashStart {
            pelvis: body,
            upper: body,
            feet: [body; 2],
            attached: [true; 2],
            seed: 0,
        };
        for (axis, threshold) in [(DVec3::Y, 70.), (-DVec3::X, 280.)] {
            let mut rag = Ragdoll::from_skier(&start);
            let mut trip = |load| rag.binding(0, axis * load, DVec3::ZERO, 0.001);
            for _ in 0..14 {
                assert!(!trip(threshold + 1.));
            }
            assert!(!trip(threshold));
            for _ in 0..14 {
                assert!(!trip(threshold + 1.));
            }
            assert!(trip(threshold + 1.));
            assert!(!trip(threshold + 1.));
            assert_eq!(rag.attached(), [false, true]);
        }
    }
}
