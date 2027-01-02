//! What the simulation publishes for drawing, sound and tests.

use alloc::vec::Vec;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::grind::{Exit, GrindSnap, Matter};
use crate::math::Pose;
use crate::ski::SkiPreset;
use crate::skier::{Landed, Trick, TrickSnap};
use crate::snow::SurfaceKind;

/// Points along each ski at which its bent shape is published, tail to tip.
pub const SKI_NODES: usize = 17;
/// Bodies in the ragdoll. See [`RagdollBone`].
pub const RAGDOLL_BODIES: usize = 15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkierMode {
    #[default]
    Skiing,
    Airborne,
    Crashed,
}

/// Order of [`Snapshot::ragdoll`]. Each pose is at the body's centre, with
/// body axes (+Z forward, +Y up, +X left) in the standing pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum RagdollBone {
    Pelvis,
    Abdomen,
    Chest,
    Head,
    UpperArmL,
    ForearmL,
    HandL,
    UpperArmR,
    ForearmR,
    HandR,
    ThighL,
    ShankL,
    ThighR,
    ShankR,
}

/// One ski and the snow under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkiSnap {
    /// Which unloaded shape these nodes bend. The kinematic demo has none.
    pub preset: Option<SkiPreset>,
    /// Ski frame at the boot centre, on the ski base.
    pub pose: Pose,
    /// Distance along the ski (m, + toward the tip), height of the base above
    /// the frame's XZ plane (m) and twist about the long axis (rad), tail to
    /// tip. Includes camber and rocker.
    pub nodes: [SkiNode; SKI_NODES],
    /// False once the binding has released.
    pub attached: bool,
    /// Signed angle between the ski base and the snow surface, rad. Positive
    /// when tilted to turn right.
    pub edge_angle: f64,
    /// Total snow force along the surface normal, N.
    pub load: f64,
    /// Sideways snow force, N.
    pub side_force: f64,
    /// Sideways speed of the ski over the snow, m/s, signed to the left.
    pub slip_speed: f64,
    /// Angle between travel and the ski, rad.
    pub slip_angle: f64,
    /// Deepest penetration under the boot below the undisturbed surface, m.
    pub sinkage: f64,
    /// Share of the sideways capacity in use, 0 to 1. At 1 the edge lets go.
    pub grip_used: f64,
    /// Snow thrown per second, kg/s.
    pub spray_rate: f64,
    pub surface: SurfaceKind,
    /// 0 is bottomless powder, 1 is boilerplate.
    pub hardness: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkiNode {
    pub s: f64,
    pub height: f64,
    pub twist: f64,
}

/// What the balance controller is doing. Animation reads this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlSnap {
    /// Wanted edge angle, rad. Positive turns right.
    pub edge_target: f64,
    /// Fore-aft stance, -1 (back) to 1 (forward).
    pub stance: f64,
    /// Leg length as a share of its range, 0 (deep flex) to 1 (straight).
    pub leg_extension: [f64; 2],
    /// How close the controller is to its limits, 0 to 1.
    pub effort: f64,
    /// 0 upright, 1 full tuck.
    pub tuck: f64,
    /// Push of the snow on the dragged pole, N. Positive on the right hand's.
    pub pole: f64,
    /// Pushing off: 0 to 1 while both poles push, 1 to 2 while they swing
    /// forward again, 0 when not pushing.
    pub stroke: f64,
    /// Stick to the right, -1 to 1, as fast as a skier follows it. In the air
    /// `edge_target` goes back to flat, so this says where they want to turn.
    pub stick: f64,
    /// The right stick: 1 draws the knees up, -1 stretches out.
    pub draw: f64,
    /// The right stick to the right, -1 to 1.
    pub side: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SimEvent {
    /// Speed into the snow at touchdown, m/s.
    Landing {
        speed: f64,
    },
    Takeoff,
    PolePush,
    /// The turn direction is about to change. `right` is the new direction.
    EdgeChange {
        right: bool,
    },
    BindingRelease {
        ski: usize,
    },
    Crash {
        energy: f64,
    },
    ObstacleHit {
        position: DVec3,
        speed: f64,
        rock: bool,
    },
    /// Skier brushed through tree branches without hitting the solid trunk.
    /// `intensity` is 0..1; `side` is -1 (left) to +1 (right).
    BranchBrush {
        position: DVec3,
        intensity: f64,
        side: f64,
    },
    /// Start of a contiguous series of crust fractures under one ski.
    CrustBreak {
        ski: usize,
    },
    /// A ragdoll body hit the snow.
    BodyImpact {
        position: DVec3,
        speed: f64,
    },
    /// The skis came down on a rail. Speed into it, m/s.
    RailOn {
        matter: Matter,
        speed: f64,
    },
    RailOff {
        matter: Matter,
        exit: Exit,
    },
    /// A trick is over, right after its landing.
    Trick {
        trick: Trick,
        landed: Landed,
    },
    Restart,
    /// On the skis again after a fall, without a restart.
    BackUp,
    /// A released ski locks onto its boot as the heel steps down.
    BindingLatch {
        ski: usize,
    },
    /// The loaded ski climbed out of an older groove. Strength is 0 to 1.
    TrackCatch {
        ski: usize,
        strength: f64,
    },
    /// A fallen skier goes into the water, at a point of its surface.
    WaterEntry {
        position: DVec3,
        velocity: DVec3,
        /// Depth of the water there, m.
        depth: f64,
        /// How flat the trunk meets the surface: 0 upright or head first, 1 lying.
        flat: f64,
    },
}

/// State at the end of a tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub tick: u64,
    /// Seconds since the run began.
    pub time: f64,
    pub mode: SkierMode,
    /// Hip centre.
    pub pelvis: Pose,
    /// Centre of the chest. Carries head and arms.
    pub upper: Pose,
    /// Ankle joint inside each boot, boot axes.
    pub boots: [Pose; 2],
    pub skis: [SkiSnap; 2],
    /// Valid when `mode` is `Crashed`. Order is [`RagdollBone`].
    pub ragdoll: [Pose; RAGDOLL_BODIES],
    pub com: DVec3,
    pub velocity: DVec3,
    pub control: ControlSnap,
    pub grind: GrindSnap,
    pub trick: TrickSnap,
    /// How far a fallen skier is on the way up, 0 to 1.
    pub rise: f64,
    /// Events since the last tick.
    pub events: Vec<SimEvent>,
}

impl Snapshot {
    /// Interpolates poses for drawing. Discrete fields come from `other`.
    pub fn mix(&self, other: &Self, t: f64) -> Self {
        let mut out = other.clone();
        if self.mode != other.mode {
            return out;
        }
        out.time = self.time + (other.time - self.time) * t;
        out.pelvis = self.pelvis.mix(&other.pelvis, t);
        out.upper = self.upper.mix(&other.upper, t);
        out.com = self.com.lerp(other.com, t);
        out.velocity = self.velocity.lerp(other.velocity, t);
        for i in 0..2 {
            out.boots[i] = self.boots[i].mix(&other.boots[i], t);
            out.skis[i].pose = self.skis[i].pose.mix(&other.skis[i].pose, t);
        }
        for i in 0..RAGDOLL_BODIES {
            out.ragdoll[i] = self.ragdoll[i].mix(&other.ragdoll[i], t);
        }
        out
    }
}
