//! Active ragdoll. The caller owns snow and spray across falls and restarts.
//! Body indices 0..15 match RagdollBone, followed by the left and right ski.
use crate::math::{G, Pcg32, Pose};
use crate::ski::Body;
use crate::snapshot::{RAGDOLL_BODIES, SimEvent, SkierMode, Snapshot};
use crate::snow::ContactProfile;
use alloc::boxed::Box;
use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

mod apart;
mod binding;
mod blocks;
mod board;
mod joints;
mod marks;
mod muscles;
mod obstacles;
mod reflex;
mod rig;
mod rise;
mod snow;
mod transfer;
pub mod trial;
mod water;
pub use marks::press;
use muscles::Mind;
use rig::Joint;
use rise::Rise;
pub use rise::RiseTuning;
pub(crate) use water::WADE;
pub use water::WaterTuning;

const SKI: usize = RAGDOLL_BODIES;
const N: usize = SKI + 2;
const SHANK: [usize; 2] = [11, 13];
/// The load on the back. Its weight is there for everybody, its shape only with a backpack.
const PACK: usize = 14;
/// Angular speed of a limb relative to the whole body, rad/s.
const LIMB_SPIN: f64 = 14.;
use crate::skier::ANKLE;

/// Foot pose origins are on the ski base, including for an open binding.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CrashStart {
    pub upper: Body,
    pub pelvis: Body,
    pub feet: [Body; 2],
    pub attached: [bool; 2],
    pub seed: u64,
}

/// How the skier acts in a fall. Speeds in m/s, spins in rad/s, times in s.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MindTuning {
    /// Holds the last stance until the first time, and has let go at the second.
    pub brace: [f64; 2],
    /// Whole-body spin from which the skier makes themselves small.
    pub rolling: [f64; 2],
    /// Time to notice that, and to find the strength again after a blow.
    pub notice: f64,
    pub recover: f64,
    /// Turning the feet ahead while sliding: N m for a radian, N m for a
    /// rad/s against it, and the most of it, N m.
    pub turn: [f64; 3],
}

impl Default for MindTuning {
    fn default() -> Self {
        Self {
            brace: [0.12, 0.45],
            rolling: [2.5, 5.],
            notice: 0.10,
            recover: 0.45,
            turn: [120., 50., 150.],
        }
    }
}

/// How hard snow of one kind drags on a body, m/s²: at a standstill, and more
/// for every m/s. Gravity pulls against it down the slope.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Slide {
    pub least: f64,
    pub rise: f64,
}

/// Takes the place of the fields of the same names in [`CrashTuning`] as a body
/// goes faster through soft snow: from the first of these speeds on, m/s, and
/// fully at the second.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Tumble {
    pub speeds: [f64; 2],
    pub trip: f64,
    pub lying: f64,
    pub roll_damping: f64,
    /// The snow drags harder on a fast roll: above this many rad/s, by this much
    /// more damping for each. Keeps a long tumble off the limit of `roll_speed`.
    pub fast_roll: [f64; 2],
}

/// Angles in radians, about the axes of the part nearer to the pelvis.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CrashTuning {
    pub compliance: f64,
    pub iterations: usize,
    pub masses: [f64; N],
    pub radii: [f64; SKI],
    /// Room each limb takes against the other limbs, m.
    pub widths: [f64; N],
    /// Each limit: pitch of the middle, how far back and forward from there, in
    /// and out, and how far it turns to each side.
    pub spine: [f64; 6],
    pub neck: [f64; 6],
    pub shoulder: [f64; 6],
    pub wrist: [f64; 6],
    pub hip: [f64; 6],
    pub boot: [f64; 6],
    pub knee: [f64; 2],
    pub elbow: [f64; 2],
    /// Pull of the muscles, N m for a radian, damping, N m s, and the most
    /// torque: spine, neck, shoulder, elbow, wrist, hip, knee, boot, and none.
    pub muscles: [[f64; 3]; 9],
    /// The most work of all muscles together, W.
    pub motor_power: f64,
    pub mind: MindTuning,
    pub rise: RiseTuning,
    pub water: WaterTuning,
    /// A blow this hard, m/s, takes the strength away for a moment.
    pub limp_speed: f64,
    pub twist_release: f64,
    pub lean_release: f64,
    pub release_seconds: f64,
    /// How much harder the bindings hold at walking speed.
    pub slow_hold: f64,
    /// How fast the spring of a binding throws the ski off, m/s, and its spin.
    pub pop: [f64; 2],
    pub friction: f64,
    pub ice_friction: f64,
    pub static_gain: f64,
    pub grip_speed: f64,
    /// Groomed snow, powder and ice.
    pub slides: [Slide; 3],
    /// After this many seconds every slide slows down more and more, m/s³. Time
    /// over a wall does not count.
    pub patience: [f64; 2],
    /// Damping of limbs against the body, and of the whole body rolling, 1/s:
    /// on the snow and in the air.
    pub limb_damping: [f64; 2],
    pub roll_damping: [f64; 2],
    /// Fastest limb against the body, m/s, and fastest roll, rad/s.
    pub limb_speed: f64,
    pub roll_speed: f64,
    /// A trunk throws the body round faster than it would roll on snow. Nothing
    /// up to the first speed of the blow, m/s, all of it from the second.
    pub trunk_blow: [f64; 2],
    /// The limit on the roll after such a blow, rad/s, and how fast it goes back
    /// to `roll_speed`, rad/s².
    pub trunk_roll: [f64; 2],
    /// Share of the torques that open a binding while that limit is raised.
    pub trunk_release: f64,
    /// How much the snow that slows the body also throws it over. At 1 all of
    /// that push acts at the snow.
    pub trip: f64,
    /// Half as wide as a body lies on the snow, m. Less torque does not roll it.
    pub lying: f64,
    /// Rolling in deep soft snow at speed, where a shoulder or a hip digs in.
    pub tumble: Tumble,
    /// Upward part of the slope's normal where nothing holds a body, and from
    /// where on everything does. 0.6 is 53 degrees steep.
    pub walls: [f64; 2],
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

impl CrashTuning {
    fn width(&self, i: usize) -> f64 {
        self.widths[i]
    }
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
            widths: [
                0.13, 0.12, 0.14, 0.115, 0.055, 0.05, 0.05, 0.055, 0.05, 0.05, 0.08, 0.075, 0.08,
                0.075, 0.09, 0.03, 0.03,
            ],
            spine: [0., -0.26, 0.45, 0.28, 0.28, 0.24],
            neck: [0., -0.78, 0.68, 0.45, 0.45, 1.05],
            shoulder: [-0.85, -1.55, 1.40, 0.50, 1.55, 0.95],
            wrist: [0., -0.5, 0.5, 0.3, 0.3, 0.4],
            hip: [-0.87, -1.12, 1.08, 0.30, 0.72, 0.60],
            boot: [-0.26, -0.24, 0.24, 0.12, 0.12, 0.10],
            knee: [0.05, 2.40],
            elbow: [-2.40, -0.08],
            muscles: [
                [260., 22., 170.],
                [60., 4., 40.],
                [70., 7., 55.],
                [45., 2.6, 40.],
                [6., 0.25, 6.],
                [240., 28., 170.],
                [160., 12., 130.],
                [500., 14., 260.],
                [0.; 3],
            ],
            motor_power: 700.,
            mind: MindTuning::default(),
            rise: RiseTuning::default(),
            water: WaterTuning::default(),
            limp_speed: 6.,
            twist_release: 70.,
            lean_release: 280.,
            release_seconds: 0.015,
            slow_hold: 3.,
            pop: [2.2, 3.5],
            friction: 0.36,
            ice_friction: 0.095,
            static_gain: 0.65,
            grip_speed: 1.8,
            slides: [
                Slide {
                    least: 8.2,
                    rise: 0.05,
                },
                Slide {
                    least: 8.4,
                    rise: 0.03,
                },
                Slide {
                    least: 7.0,
                    rise: 0.02,
                },
            ],
            patience: [3., 1.5],
            limb_damping: [3.5, 1.5],
            roll_damping: [0.7, 0.15],
            limb_speed: 6.,
            roll_speed: 9.,
            trunk_blow: [19., 26.],
            trunk_roll: [30., 30.],
            trunk_release: 0.7,
            trip: 0.8,
            lying: 0.08,
            tumble: Tumble {
                speeds: [6., 14.],
                trip: 2.,
                lying: 0.02,
                roll_damping: 0.1,
                fast_roll: [7., 1.5],
            },
            walls: [0.55, 0.68],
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
            soft_sink: 0.28,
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
    transfer: Option<Box<transfer::Transfer>>,
    board: Box<board::Board>,
    attached: [bool; 2],
    pack: bool,
    cuffs: [Option<binding::Cuff>; 2],
    joints: [Joint; N - 1],
    order: [usize; N],
    tune: CrashTuning,
    rng: Pcg32,
    profile: ContactProfile,
    elapsed: f64,
    /// Time of this fall spent on or above ground too steep to hold anybody, s.
    walled: f64,
    /// When the body came into the water, and the basin.
    wet: Option<(f64, u8)>,
    /// Loose snow in the way.
    pub(crate) heap: Option<crate::heap::Heap>,
    quiet: f64,
    last_contact: Option<f64>,
    /// End of the upward part of a rebound, s since the fall began.
    separating_until: f64,
    /// How fast a hard blow from a trunk still lets the whole body turn, rad/s.
    trunk_roll: f64,
    /// Speed of the whole body, m/s, before the last step.
    speed: f64,
    /// Motion of the pelvis after resolving the last contact, m/s.
    hip_velocity: DVec3,
    /// How firmly the body lies on the snow, 0 to 1.
    grip: f64,
    mind: Mind,
    /// The hardest blow so far, m/s, and how many trees and rocks were hit.
    worst: f64,
    hits: usize,
    /// How long the body has been lying or sliding quietly.
    rested: f64,
    /// Time spent lying on top of a rock, which is no snow to rest on, s.
    perched: f64,
    /// The player asked to go on.
    asked: bool,
    rise: Option<Rise>,
    /// Against the ground, against trees and rocks, and those that throw up snow.
    blows: [Blows; 3],
    overload: [f64; 2],
    work: f64,
    displaced: f64,
    trace: marks::Trace,
}

impl Ragdoll {
    /// Left shoulder of the rig, from the middle of the chest, m.
    pub const SHOULDER: DVec3 = DVec3::new(0.205, 0.095, 0.);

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
    /// Angular speed of the linked body about its centre of mass, rad/s.
    pub fn roll_rate(&self) -> f64 {
        self.whole().spin.length()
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
            .map(|b| b.kinetic() + G * b.mass * b.com().y)
            .sum()
    }

    /// The ski and boot that press the snow and appear in the snapshot.
    /// During a step the boot can be above the end of the collision leg.
    fn stance(&self, side: usize) -> (Pose, Pose) {
        let mut ski = self.bodies[SKI + side].pose;
        let mut boot = self.boot(side);
        if let Some(rise) = &self.rise {
            rise.stance(side, self.rising(), &mut ski, &mut boot);
        }
        (ski, boot)
    }

    /// Fill only crash-owned fields. Time, tick and event collection belong to the caller.
    pub fn write_snapshot(&self, out: &mut Snapshot) {
        out.mode = SkierMode::Crashed;
        out.rise = self.rising();
        out.ragdoll = core::array::from_fn(|i| self.bodies[i].pose);
        out.pelvis = out.ragdoll[0];
        out.upper = out.ragdoll[2];
        let mut mass = 0.;
        out.com = DVec3::ZERO;
        out.velocity = DVec3::ZERO;
        for i in self.order {
            if !self.linked(i) {
                continue;
            }
            let b = &self.bodies[i];
            mass += b.mass;
            out.com += b.com() * b.mass;
            out.velocity += b.velocity * b.mass;
        }
        out.com /= mass;
        out.velocity /= mass;
        for side in 0..2 {
            let ski = &mut out.skis[side];
            (ski.pose, out.boots[side]) = self.stance(side);
            ski.attached = self.attached[side];
            ski.nodes = self.board.nodes(side, self.elapsed);
        }
    }
}

impl Ragdoll {
    pub fn at_rest(&self) -> bool {
        self.quiet >= self.tune.sleep_seconds
    }
    pub fn finished(&self) -> bool {
        // A body in the water floats on until it is ashore.
        if self.wet.is_some() {
            return false;
        }
        // Two attached skis can still be coming down as the torso sinks
        // into powder. Give that tuck up to half a timeout more to unfold.
        // Get-up requests still use the original deadline in ready().
        let unfolding = self.mind.raised > 0.
            && self.attached == [true; 2]
            && self.elapsed < 1.5 * self.tune.timeout;
        // Let an in-progress sleep check finish before forcing a stop.
        self.at_rest() || (self.quiet == 0. && !unfolding && self.late(0.8))
    }

    /// Long enough down, on the snow and slower than `speed`. Somebody who still
    /// flies or slides down a face is not done, however long it takes.
    fn late(&self, speed: f64) -> bool {
        self.elapsed >= self.tune.timeout
            && self.grip > 0.5
            && self.whole().velocity.length() < speed
    }

    /// Hurls the whole body away at `velocity`, limp and tumbling. It counts as
    /// a new crash, with time enough to come down again.
    pub fn blast(&mut self, velocity: DVec3) {
        self.board.release();
        self.cuffs = [None; 2];
        let over = DVec3::Y.cross(velocity).normalize_or(DVec3::X);
        for b in &mut self.bodies {
            // Clear of the snow, which would hold on to them.
            b.pose.p.y += 1.2;
            b.velocity = velocity;
            b.spin = over * 6.0;
        }
        self.elapsed = 0.;
        self.walled = 0.;
        self.wet = None;
        self.quiet = 0.;
        self.last_contact = None;
        self.separating_until = 0.;
        self.trunk_roll = 0.;
        self.rise = None;
        self.asked = false;
        self.rested = 0.;
        self.perched = 0.;
        self.hits += 1;
        self.mind.tone = 0.;
        self.tune.mind.recover = 2.;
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
        event: impl FnMut(SimEvent),
    ) {
        self.step_at(terrain, tiles, spray, dt, self.elapsed + dt, event);
    }

    /// In a run, moving obstacles follow the run clock even after a fall.
    pub(crate) fn step_at(
        &mut self,
        terrain: &dyn crate::terrain::Terrain,
        tiles: &mut crate::snow::SnowTiles,
        spray: &mut crate::snow::Spray,
        dt: f64,
        time: f64,
        mut event: impl FnMut(SimEvent),
    ) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        if tiles.sluff.mass() > 0. {
            // A skier pressing up out of the snow can still block a slide.
            let braced = self.rise.is_some() || self.finished();
            tiles.sluff.brush(&mut self.bodies[..SKI], dt, braced);
        }
        if self.rise.is_some() {
            self.elapsed += dt;
            self.climb(terrain, dt, event);
            self.press_rise(terrain, tiles, dt);
            return;
        }
        if self.finished() {
            for b in &mut self.bodies {
                b.velocity = DVec3::ZERO;
                b.spin = DVec3::ZERO;
            }
            self.elapsed += dt;
            self.rested += dt;
            self.mind.tone += (1. - self.mind.tone) * (dt / self.tune.mind.recover).min(1.);
            return;
        }
        if self.elapsed == 0. {
            event(SimEvent::Crash {
                energy: self.bodies.iter().map(Body::kinetic).sum(),
            });
        }
        let steps = crate::math::ceil(dt / 0.002) as usize;
        let h = dt / steps as f64;
        for step in 0..steps {
            if self.finished() {
                break;
            }
            let old = self.bodies;
            let work = self.work;
            self.elapsed += h;
            self.unload();
            for b in &mut self.blows {
                b.fade(h);
            }
            for b in &mut self.bodies {
                b.velocity.y -= G * h;
                b.velocity /= 1. + h * self.tune.air_drag * b.velocity.length();
            }
            self.float(terrain, h, &mut event);
            if let Some(heap) = self.heap {
                for (i, b) in self.bodies.iter_mut().enumerate() {
                    let at = b.com();
                    let r = self.tune.radii.get(i).copied().unwrap_or(0.05);
                    heap.plough(b, r, terrain.height(at.x, at.z), h);
                }
            }
            self.act(terrain, h);
            let mut contacts = self.contacts(terrain, tiles, h);
            self.worst = self.worst.max(contacts.peak);
            if contacts.peak > self.tune.impact_speed {
                if self.blows[0].new_blow(contacts.peak) {
                    event(SimEvent::BodyImpact {
                        position: contacts.point,
                        speed: contacts.peak,
                    });
                }
                if contacts.shock > self.tune.limp_speed {
                    self.stun(contacts.shock);
                }
            }
            if let Some(t) = &self.transfer {
                t.centres(&mut self.bodies);
            }
            let joint = self.solve(h);
            if let Some(t) = &mut self.transfer
                && !t.surfaces(&mut self.bodies, &self.joints, self.elapsed)
            {
                self.transfer = None;
            }
            contacts.damp(self, terrain, &old, h);
            let now = time - (steps - 1 - step) as f64 * h;
            self.obstacles(terrain, &old, &mut contacts, &mut event, h, now);
            contacts.commit(self, terrain, tiles, spray, h);
            self.feel(&contacts.loads, h);
            self.limit_energy(&old, self.work - work);
            self.hip_velocity = (self.bodies[0].pose.p - old[0].pose.p) / h;
            for k in SKI..N {
                let i = self.order[k] - SKI;
                let q = self.bodies[SKI + i].pose.q.conjugate();
                let external = q * contacts.torque[i];
                let constraint = q * joint[i];
                if self.binding(i, external, constraint, h) {
                    self.throw_ski(i);
                    event(SimEvent::BindingRelease { ski: i });
                }
            }
            let speed = self.bodies.iter().map(|b| b.kinetic()).sum::<f64>() * 2.
                / self.tune.masses.iter().sum::<f64>();
            // A light glove or a loose ski can still be swinging when
            // its contribution to the whole body's energy is negligible.
            let still = self.tune.sleep_speed * self.tune.sleep_speed;
            if speed < still
                && self
                    .bodies
                    .iter()
                    .all(|b| b.velocity.length_squared() < 2.25 * still)
                && !self.lowering_limb()
                && !self.toppling()
            {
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

    // A raised glove or shin can descend slowly enough to pass the
    // whole-body sleep test for the entire quiet interval. Give it time
    // to come down. A knee propped up by a ski can still rest in place.
    fn lowering_limb(&self) -> bool {
        let n = self.mind.normal;
        let dropping = |part: usize, root: usize| {
            let b = &self.bodies[part];
            (b.pose.p - self.bodies[root].pose.p).dot(n) > self.tune.radii[root]
                && b.velocity.dot(n) < -0.5 * self.tune.sleep_speed
        };
        dropping(6, 2) || dropping(9, 2) || SHANK.into_iter().any(|leg| dropping(leg, 0))
    }

    /// Standing on the shoulders is no place to rest. Going over from there starts
    /// slowly, so it gets the time of a whole fall.
    fn toppling(&self) -> bool {
        self.trunk_up().dot(self.mind.normal) < -0.5 && self.elapsed < self.tune.timeout
    }

    /// A blow knocks the strength out for a moment.
    fn stun(&mut self, speed: f64) {
        let left = (self.tune.limp_speed / speed - 0.5).clamp(0., 1.);
        self.mind.tone = self.mind.tone.min(left);
    }

    // Split corrections and finite XPBD iteration can do spurious work.
    // Budget by connected component so a loose ski cannot power the skier.
    fn limit_energy(&mut self, old: &[Body; N], work: f64) {
        let mut available = [work, 0., 0.];
        let mut rise = [0.; 3];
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
            let up = b.mass * G * (b.com().y - old[i].com().y);
            available[g] += old[i].kinetic() - up;
            rise[g] += up;
            kinetic[g] += b.kinetic();
        }
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let g = group(i);
            if kinetic[g] > available[g] {
                if available[g] < 0. {
                    // Rise only as far as the energy goes. With no step at all, a
                    // head driven into ice would hold the whole body there for good.
                    let part = ((available[g] + rise[g]) / rise[g]).clamp(0., 1.);
                    b.pose.p = old[i].pose.p.lerp(b.pose.p, part);
                    b.pose.q = old[i].pose.q.slerp(b.pose.q, part);
                    b.centre = old[i].centre.lerp(b.centre, part);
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
            rag.speed = 10.;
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
