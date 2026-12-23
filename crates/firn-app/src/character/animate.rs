//! Per-frame character animator turning `firn_sim::snapshot::Snapshot` into
//! `SkinPose` bone matrices.
//!
//! Order of evaluation (SPEC section 10.3):
//! 1. Legs by analytic two-bone IK with boot bones locked to physics boots and
//!    minimum pelvis drop near/past full extension.
//! 2. Spine rotation spread across 3 spine bones with visible angulation & separation.
//! 3. Head look-ahead within neck limits, levelled toward the horizon.
//! 4. Arms by IK to dynamic athletic/tuck/powder/carve/effort/air hand targets.
//! 5. Predictive pole plants (before `SimEvent::EdgeChange`) pinned to snow,
//!    plus natural trailing pole swing.
//! 6. Breathing & contact-force micro-shake layers.
//! 7. Frame-rate-independent spring chains for scarf, hood, and jacket hem.
//! 8. Flexing skis (attached or detached) + 0.15 s ragdoll blend + snow cling.

use core::f64::consts::PI;

use firn_sim::math::{Pose, look_rotation, smoothstep};
use firn_sim::snapshot::{
    RAGDOLL_BODIES, RagdollBone, SKI_NODES, SimEvent, SkiSnap, SkierMode, Snapshot,
};
use firn_sim::snow::SurfaceKind;
use glam::{DQuat, DVec3, Mat4};

use crate::mesh::SkinPose;

use super::CharacterTuning;
use super::ik::{pelvis_soft_drop, solve_two_bone};
use super::skeleton::{
    BONE_COUNT, Bone, RigidTransform, SKI_BONE_U, SKI_BONES, Skeleton, limb_frame,
};

/// External frame context passed into [`Animator::update`].
pub struct AnimView<'a> {
    /// Optional explicit world-space look target; when `None`, the head looks
    /// about one second ahead along velocity.
    pub look_ahead: Option<DVec3>,
    /// Ground snow height query `(x, z) -> y` for pole plants and hand clearance.
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// Frame delta time in seconds.
    pub dt: f64,
}

/// Exact closed-form 3D damped harmonic oscillator:
/// `x'' + 2 * zeta * omega * x' + omega^2 * (x - target) = 0`.
///
/// Unconditionally stable and frame-rate independent for any `dt > 0`.
#[derive(Clone, Copy, Debug)]
struct DampedSpring3 {
    pos: DVec3,
    vel: DVec3,
}

impl DampedSpring3 {
    fn new(pos: DVec3) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
        }
    }

    fn step(&mut self, target: DVec3, omega: f64, zeta: f64, dt: f64) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let w = omega.max(0.1);
        let z = zeta.max(0.05);
        let dx = self.pos - target;
        let v = self.vel;

        if (z - 1.0).abs() < 1e-4 {
            // Critically damped.
            let e = (-w * dt).exp();
            let c1 = dx;
            let c2 = v + dx * w;
            let disp = (c1 + c2 * dt) * e;
            let vel = (c2 - (c1 + c2 * dt) * w) * e;
            self.pos = target + disp;
            self.vel = vel;
        } else if z < 1.0 {
            // Underdamped.
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let c1 = dx;
            let c2 = (v + dx * (z * w)) / wd;
            let disp = (c1 * c + c2 * s) * e;
            let vel = ((c2 * wd - c1 * (z * w)) * c - (c1 * wd + c2 * (z * w)) * s) * e;
            self.pos = target + disp;
            self.vel = vel;
        } else {
            // Overdamped.
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let denom = r1 - r2;
            let c1 = (v - dx * r2) / denom;
            let c2 = dx - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            self.pos = target + c1 * e1 + c2 * e2;
            self.vel = c1 * (r1 * e1) + c2 * (r2 * e2);
        }

        if !self.pos.is_finite() || !self.vel.is_finite() {
            self.pos = target;
            self.vel = DVec3::ZERO;
        }
    }
}

/// Active pole plant state for one pole (left = 0, right = 1).
#[derive(Clone, Copy, Debug)]
struct PolePlantState {
    active: bool,
    elapsed: f64,
    /// World-space snow contact point pinned while planted.
    tip_world: DVec3,
}

impl Default for PolePlantState {
    fn default() -> Self {
        Self {
            active: false,
            elapsed: 0.0,
            tip_world: DVec3::ZERO,
        }
    }
}

/// Diagnostic readout from the most recent `Animator::update` call.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimDiagnostics {
    pub ragdoll_weight: f64,
    pub pole_planted: [bool; 2],
    pub pole_tip_world: [DVec3; 2],
    pub snow_cling: f32,
}

/// Stateful per-frame character animator.
#[derive(Clone, Debug)]
pub struct Animator {
    tuning: CharacterTuning,
    skeleton: Skeleton,
    initialized: bool,
    prev_tick: u64,
    prev_vel: DVec3,
    filtered_accel: DVec3,
    prev_edge_target: f64,
    edge_rate: f64,
    plant_cooldown: f64,
    head_local_q: DQuat,
    hand_springs: [DampedSpring3; 2],
    pole_springs: [DampedSpring3; 2],
    pole_plants: [PolePlantState; 2],
    scarf_springs: [DampedSpring3; 4],
    hood_springs: [DampedSpring3; 2],
    hem_springs: [DampedSpring3; 4],
    ragdoll_blend: f64,
    last_ragdoll: [Pose; RAGDOLL_BODIES],
    snow_cling: f64,
    last_diag: AnimDiagnostics,
}

impl Animator {
    pub fn new(tuning: &CharacterTuning) -> Self {
        let skeleton = Skeleton::new(tuning.ski_half_length);
        let default_hand_l = DVec3::new(0.31, -0.22, 0.36);
        let default_hand_r = DVec3::new(-0.31, -0.22, 0.36);
        let default_pole = DVec3::new(0.0, -0.82, -0.57).normalize();
        Self {
            tuning: tuning.clone(),
            skeleton,
            initialized: false,
            prev_tick: 0,
            prev_vel: DVec3::ZERO,
            filtered_accel: DVec3::ZERO,
            prev_edge_target: 0.0,
            edge_rate: 0.0,
            plant_cooldown: 0.0,
            head_local_q: DQuat::IDENTITY,
            hand_springs: [
                DampedSpring3::new(default_hand_l),
                DampedSpring3::new(default_hand_r),
            ],
            pole_springs: [
                DampedSpring3::new(default_pole),
                DampedSpring3::new(default_pole),
            ],
            pole_plants: [PolePlantState::default(); 2],
            scarf_springs: [DampedSpring3::new(DVec3::new(0.15, -0.65, -0.74).normalize()); 4],
            hood_springs: [DampedSpring3::new(DVec3::new(0.0, -0.62, -0.78).normalize()); 2],
            hem_springs: [
                DampedSpring3::new(DVec3::new(0.0, -0.95, 0.30).normalize()),
                DampedSpring3::new(DVec3::new(0.0, -0.95, -0.30).normalize()),
                DampedSpring3::new(DVec3::new(0.30, -0.95, 0.0).normalize()),
                DampedSpring3::new(DVec3::new(-0.30, -0.95, 0.0).normalize()),
            ],
            ragdoll_blend: 0.0,
            last_ragdoll: [Pose::IDENTITY; RAGDOLL_BODIES],
            snow_cling: 0.0,
            last_diag: AnimDiagnostics::default(),
        }
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn diagnostics(&self) -> AnimDiagnostics {
        self.last_diag
    }

    pub fn update(&mut self, snapshot: &Snapshot, view: &AnimView<'_>) -> SkinPose {
        let dt = view.dt.clamp(1e-4, 0.1);
        let restarted = snapshot
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Restart))
            || (self.initialized && snapshot.tick < self.prev_tick);

        if !self.initialized {
            self.initialized = true;
            self.prev_vel = snapshot.velocity;
            self.prev_edge_target = snapshot.control.edge_target;
            self.prev_tick = snapshot.tick;
            self.last_ragdoll = snapshot.ragdoll;
        } else if restarted {
            self.prev_vel = snapshot.velocity;
            self.filtered_accel = DVec3::ZERO;
            self.edge_rate = 0.0;
            self.prev_edge_target = snapshot.control.edge_target;
            self.pole_plants = [PolePlantState::default(); 2];
            self.plant_cooldown = 0.0;
        }

        // Smooth acceleration estimate and edge rate.
        let raw_accel = (snapshot.velocity - self.prev_vel) / dt;
        let clamped_accel = if raw_accel.length() > 40.0 {
            raw_accel.normalize() * 40.0
        } else {
            raw_accel
        };
        let accel_alpha = 1.0 - (-dt / 0.06).exp();
        self.filtered_accel = self.filtered_accel.lerp(clamped_accel, accel_alpha);
        self.prev_vel = snapshot.velocity;

        let raw_edge_rate = (snapshot.control.edge_target - self.prev_edge_target) / dt;
        let edge_alpha = 1.0 - (-dt / 0.05).exp();
        self.edge_rate += (raw_edge_rate - self.edge_rate) * edge_alpha;
        self.prev_edge_target = snapshot.control.edge_target;
        self.prev_tick = snapshot.tick;

        // 1. Update ragdoll blend weight (0.15 s smooth blend in and out) and snow cling.
        let blend_secs = self.tuning.ragdoll_blend_secs.max(0.01);
        if snapshot.mode == SkierMode::Crashed {
            self.ragdoll_blend = (self.ragdoll_blend + dt / blend_secs).min(1.0);
            self.last_ragdoll = snapshot.ragdoll;
        } else {
            self.ragdoll_blend = (self.ragdoll_blend - dt / blend_secs).max(0.0);
        }
        self.update_snow_cling(snapshot, dt);

        // 2. Build procedural skiing skeleton poses.
        let mut world = [RigidTransform::IDENTITY; BONE_COUNT];
        self.solve_skiing_pose(snapshot, view, dt, &mut world);

        // 3. Always drive skis from snapshot.skis (supports flexing & detached skis).
        self.solve_skis(snapshot, &mut world);

        // 4. Blend into ragdoll when crashed (or blending back out after restart).
        let ragdoll_w = smoothstep(0.0, 1.0, self.ragdoll_blend);
        if ragdoll_w > 1e-6 {
            let mut ragdoll_world = world;
            self.build_ragdoll_pose(snapshot, &self.last_ragdoll, &mut ragdoll_world);
            for b in Bone::ALL {
                // Skis always follow snapshot.skis directly (attached or released).
                let idx = b.idx();
                if (Bone::SkiL0.idx()..=Bone::SkiR6.idx()).contains(&idx) {
                    continue;
                }
                world[idx] = blend_rigid(world[idx], ragdoll_world[idx], ragdoll_w);
            }
        }

        // 5. Emit SkinPose relative to origin (f64 origin keeps f32 matrices jitter-free).
        let origin = if snapshot.pelvis.p.is_finite() {
            snapshot.pelvis.p
        } else {
            DVec3::ZERO
        };

        let mut bones = Vec::with_capacity(BONE_COUNT);
        for b in Bone::ALL {
            let m: Mat4 = self.skeleton.skin_matrix(b, world[b.idx()], origin);
            bones.push(m);
        }

        self.last_diag = AnimDiagnostics {
            ragdoll_weight: ragdoll_w,
            pole_planted: [self.pole_plants[0].active, self.pole_plants[1].active],
            pole_tip_world: [self.pole_plants[0].tip_world, self.pole_plants[1].tip_world],
            snow_cling: self.snow_cling as f32,
        };

        SkinPose {
            origin,
            bones,
            snow_cling: self.snow_cling as f32,
        }
    }

    fn update_snow_cling(&mut self, snapshot: &Snapshot, dt: f64) {
        let mut impact_boost = 0.0;
        for ev in &snapshot.events {
            match ev {
                SimEvent::Crash { .. } => impact_boost += 0.35,
                SimEvent::BodyImpact { speed, .. } => {
                    impact_boost += (speed / 12.0).clamp(0.05, 0.25);
                }
                _ => {}
            }
        }
        if impact_boost > 0.0 {
            self.snow_cling = (self.snow_cling + impact_boost).min(1.0);
        }

        let avg_sink = 0.5 * (snapshot.skis[0].sinkage + snapshot.skis[1].sinkage);
        let avg_spray = 0.5 * (snapshot.skis[0].spray_rate + snapshot.skis[1].spray_rate);
        let on_powder = snapshot.skis[0].surface == SurfaceKind::Powder
            || snapshot.skis[1].surface == SurfaceKind::Powder;

        if snapshot.mode == SkierMode::Crashed {
            self.snow_cling = (self.snow_cling + 1.4 * dt).min(1.0);
        } else if on_powder && (avg_sink > 0.08 || avg_spray > 1.2) {
            let intensity =
                ((avg_sink - 0.06) / 0.16).clamp(0.0, 1.0) + (avg_spray / 10.0).clamp(0.0, 0.6);
            let target = (0.30 + 0.55 * intensity.min(1.0)).min(0.85);
            if self.snow_cling < target {
                self.snow_cling = (self.snow_cling + 0.22 * intensity * dt).min(target);
            } else {
                let fade_secs = self.tuning.snow_cling_fade_secs.max(1.0);
                self.snow_cling = (self.snow_cling - dt / fade_secs).max(target);
            }
        } else {
            let fade_secs = self.tuning.snow_cling_fade_secs.max(1.0);
            self.snow_cling = (self.snow_cling - dt / fade_secs).max(0.0);
        }
    }

    fn solve_skiing_pose(
        &mut self,
        snapshot: &Snapshot,
        view: &AnimView<'_>,
        dt: f64,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        let skel = &self.skeleton;
        let t = snapshot.time;
        let speed = snapshot.velocity.length();
        let tuck = snapshot.control.tuck.clamp(0.0, 1.0);
        let effort = snapshot.control.effort.clamp(0.0, 1.0);

        let total_load = (snapshot.skis[0].load + snapshot.skis[1].load).max(0.0);
        let avg_hardness = 0.5 * (snapshot.skis[0].hardness + snapshot.skis[1].hardness);
        let avg_sink = 0.5 * (snapshot.skis[0].sinkage + snapshot.skis[1].sinkage);
        let avg_edge = 0.5 * (snapshot.skis[0].edge_angle + snapshot.skis[1].edge_angle);
        let powder_factor = ((0.45 - avg_hardness) / 0.35)
            .clamp(0.0, 1.0)
            .max(((avg_sink - 0.06) / 0.14).clamp(0.0, 1.0));

        // Micro-shake from snow contact force & speed (never applied to boots!).
        let shake_amp = if snapshot.mode == SkierMode::Skiing {
            self.tuning.micro_shake_scale
                * (total_load / 900.0).clamp(0.0, 1.6)
                * (speed / 18.0).clamp(0.0, 1.3)
                * (1.0 - 0.65 * powder_factor)
        } else {
            0.0
        };
        let shake_y = shake_amp * ((t * 47.0).sin() * 0.55 + (t * 79.0).sin() * 0.45);
        let shake_x = shake_amp * 0.6 * (t * 61.0).cos();

        // Breathing cycle (slightly quicker under high effort).
        let breath_phase =
            t * core::f64::consts::TAU * (self.tuning.breathing_hz * (1.0 + 0.5 * effort));
        let breath = breath_phase.sin();

        // --- 1. PELVIS & LEGS IK ---
        let pelvis_q = snapshot.pelvis.q.normalize();
        let mut pelvis_p = snapshot.pelvis.p + pelvis_q * DVec3::new(shake_x, shake_y, 0.0);

        let hip_local = [
            skel.local_offset(Bone::Pelvis, Bone::ThighL),
            skel.local_offset(Bone::Pelvis, Bone::ThighR),
        ];
        let boot_poses = [
            RigidTransform::new(snapshot.boots[0].p, snapshot.boots[0].q),
            RigidTransform::new(snapshot.boots[1].p, snapshot.boots[1].q),
        ];

        // Minimum pelvis drop with C2 soft extension so knees never pop and boots
        // lock exactly to snapshot.boots.
        let drop_offset = pelvis_soft_drop(
            pelvis_p,
            pelvis_q,
            hip_local,
            [boot_poses[0].p, boot_poses[1].p],
            skel.thigh_len + skel.shank_len,
            self.tuning.leg_soft_ratio,
        );
        pelvis_p += drop_offset;

        let pelvis_tf = RigidTransform::new(pelvis_p, pelvis_q);
        world[Bone::Pelvis.idx()] = pelvis_tf;

        let pelvis_fwd = pelvis_q * DVec3::Z;
        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let (b_thigh, b_shank, b_boot) = if side_idx == 0 {
                (Bone::ThighL, Bone::ShankL, Bone::BootL)
            } else {
                (Bone::ThighR, Bone::ShankR, Bone::BootR)
            };
            let hip_p = pelvis_tf.point(hip_local[side_idx]);
            let boot_tf = boot_poses[side_idx];

            // Knees track cleanly over boots and drive into the turn (+edge = right = -X).
            let boot_fwd = boot_tf.q * DVec3::Z;
            let boot_left = boot_tf.q * DVec3::X;
            let edge = snapshot.skis[side_idx].edge_angle;
            let turn_drive = (-edge * self.tuning.knee_turn_drive).clamp(-0.38, 0.38);
            let natural_out = sign * 0.05;
            let knee_pole =
                (boot_fwd * 0.72 + pelvis_fwd * 0.28 + boot_left * (turn_drive + natural_out))
                    .normalize_or_zero();

            let sol = solve_two_bone(
                hip_p,
                boot_tf.p,
                knee_pole,
                skel.thigh_len,
                skel.shank_len,
                1.0,
                true,
            );

            world[b_thigh.idx()] = RigidTransform::new(hip_p, sol.upper_q);
            world[b_shank.idx()] = RigidTransform::new(sol.mid, sol.lower_q);
            // Exact lock to physics boot frame!
            world[b_boot.idx()] = boot_tf;
        }

        // --- 2. SPINE (Pelvis -> Spine1 -> Spine2 -> Spine3) ---
        let upper_q = snapshot.upper.q.normalize();
        let mut delta_q = pelvis_q.conjugate() * upper_q;
        if delta_q.w < 0.0 {
            delta_q = -delta_q;
        }
        let (mut pitch, mut yaw, mut roll) = quat_to_yxz_pitch_yaw_roll(delta_q);
        // Add tuck forward bend & breathing layer.
        pitch += tuck * 0.42 + breath * 0.012;

        let lim = &skel.limits;
        let max_p_lo = lim.spine_pitch.0 * 3.0;
        let max_p_hi = lim.spine_pitch.1 * 3.0;
        pitch = pitch.clamp(max_p_lo, max_p_hi);
        yaw = yaw.clamp(-lim.spine_yaw * 3.0, lim.spine_yaw * 3.0);
        roll = roll.clamp(-lim.spine_roll * 3.0, lim.spine_roll * 3.0);

        // Lumbar carries slightly more lateral angulation & twist; thoracic carries more forward pitch.
        let spine_weights: [(Bone, Bone, f64, f64, f64); 3] = [
            (Bone::Pelvis, Bone::Spine1, 0.26, 0.34, 0.36),
            (Bone::Spine1, Bone::Spine2, 0.36, 0.34, 0.34),
            (Bone::Spine2, Bone::Spine3, 0.38, 0.32, 0.30),
        ];
        for (parent_b, child_b, wp, wy, wr) in spine_weights {
            let seg_p = (pitch * wp).clamp(lim.spine_pitch.0, lim.spine_pitch.1);
            let seg_y = (yaw * wy).clamp(-lim.spine_yaw, lim.spine_yaw);
            let seg_r = (roll * wr).clamp(-lim.spine_roll, lim.spine_roll);
            let local_q = yxz_to_quat(seg_p, seg_y, seg_r);
            let parent_tf = world[parent_b.idx()];
            let child_p = parent_tf.point(skel.local_offset(parent_b, child_b));
            world[child_b.idx()] = RigidTransform::new(child_p, parent_tf.q * local_q);
        }

        let spine3_tf = world[Bone::Spine3.idx()];
        // Backpack follows upper chest.
        world[Bone::Pack.idx()] = spine3_tf.compose(skel.local_bind(Bone::Spine3, Bone::Pack));

        // --- 3. HEAD & NECK (look ahead ~1 s, horizon-levelled, neck-limited) ---
        let neck_p = spine3_tf.point(skel.local_offset(Bone::Spine3, Bone::Neck));
        let approx_head_p = neck_p + spine3_tf.q * skel.local_offset(Bone::Neck, Bone::Head);

        let look_target = if let Some(target) = view.look_ahead {
            target
        } else if speed > 1.2 {
            // Look ~1 s ahead along velocity, slightly anticipating the turn.
            let vel_dir = snapshot.velocity / speed;
            let side_anticipation = -(spine3_tf.q * DVec3::X)
                * (snapshot.control.edge_target * 0.25).clamp(-0.35, 0.35);
            approx_head_p
                + (vel_dir + side_anticipation).normalize()
                    * (speed * self.tuning.look_ahead_secs).max(6.0)
        } else {
            approx_head_p + (spine3_tf.q * DVec3::Z) * 10.0
        };

        let look_dir = (look_target - approx_head_p).normalize_or_zero();
        let look_dir = if look_dir.length_squared() < 1e-6 {
            spine3_tf.q * DVec3::Z
        } else {
            look_dir
        };
        let spine3_up = spine3_tf.q * DVec3::Y;
        // Keep eyes mostly level with the world horizon while respecting body lean.
        let horizon_up = (DVec3::Y * 0.80 + spine3_up * 0.20).normalize_or_zero();
        let horizon_up = if horizon_up.cross(look_dir).length_squared() < 1e-4 {
            spine3_up
        } else {
            horizon_up
        };
        let desired_head_world_q = look_rotation(look_dir, horizon_up);
        let mut desired_head_local = spine3_tf.q.conjugate() * desired_head_world_q;
        if desired_head_local.w < 0.0 {
            desired_head_local = -desired_head_local;
        }
        let (hp, hy, hr) = quat_to_yxz_pitch_yaw_roll(desired_head_local);
        let clamped_head_local = yxz_to_quat(
            hp.clamp(lim.head_pitch.0, lim.head_pitch.1),
            hy.clamp(-lim.head_yaw, lim.head_yaw),
            hr.clamp(-lim.head_roll, lim.head_roll),
        );

        let head_alpha = 1.0 - (-dt / self.tuning.head_smooth_tau.max(0.01)).exp();
        if self.head_local_q.dot(clamped_head_local) < 0.0 {
            self.head_local_q = -self.head_local_q;
        }
        self.head_local_q = self
            .head_local_q
            .slerp(clamped_head_local, head_alpha)
            .normalize();

        let neck_local_q = DQuat::IDENTITY.slerp(self.head_local_q, 0.40).normalize();
        let head_rel_q = neck_local_q.conjugate() * self.head_local_q;
        let neck_tf = RigidTransform::new(neck_p, spine3_tf.q * neck_local_q);
        let head_p = neck_tf.point(skel.local_offset(Bone::Neck, Bone::Head));
        let head_tf = RigidTransform::new(head_p, neck_tf.q * head_rel_q);
        world[Bone::Neck.idx()] = neck_tf;
        world[Bone::Head.idx()] = head_tf;

        // --- 4. POLE PLANT PREDICTION & STATE MACHINE ---
        let _ = skel;
        self.update_pole_plant_triggers(snapshot, view, dt, spine3_tf, speed, tuck);

        // --- 5. ARMS IK & POLES ---
        let carve_depth = ((avg_edge.abs() - 0.55) / 0.50).clamp(0.0, 1.0) * (1.0 - tuck);
        let inside_side: Option<usize> = if carve_depth > 0.05 {
            Some(if avg_edge > 0.0 { 1 } else { 0 })
        } else {
            None
        };
        let airborne = snapshot.mode == SkierMode::Airborne;

        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let (b_clav, b_upper, b_fore, b_hand, b_pole) = if side_idx == 0 {
                (
                    Bone::ClavicleL,
                    Bone::UpperArmL,
                    Bone::ForearmL,
                    Bone::HandL,
                    Bone::PoleL,
                )
            } else {
                (
                    Bone::ClavicleR,
                    Bone::UpperArmR,
                    Bone::ForearmR,
                    Bone::HandR,
                    Bone::PoleR,
                )
            };

            // Compute desired hand target in Spine3 local coordinates.
            let mut local_target = DVec3::new(sign * 0.32, -0.22, 0.36);

            // Powder: hands wider and higher for balance in deep snow.
            local_target += DVec3::new(sign * 0.12, 0.11, -0.04) * powder_factor;

            // Deep carve: inside hand drops outward & toward snow; outside stays forward.
            if inside_side == Some(side_idx) {
                local_target += DVec3::new(sign * 0.16, -0.18, -0.06) * carve_depth;
            } else if carve_depth > 0.05 {
                local_target += DVec3::new(-sign * 0.03, 0.03, 0.05) * carve_depth;
            }

            // Effort & airborne flailing (smooth bounded balance motion).
            let flail = if airborne {
                (0.65 + 0.35 * effort).min(1.0)
            } else {
                ((effort - 0.25) / 0.75).clamp(0.0, 1.0)
            };
            if flail > 0.01 {
                let phase = t * 5.2 + if side_idx == 0 { 0.0 } else { 1.8 };
                let air_lift = if airborne { 0.20 } else { 0.0 };
                let air_spread = if airborne { 0.14 } else { 0.0 };
                local_target += DVec3::new(
                    sign * (0.14 * flail + air_spread + 0.05 * flail * phase.sin()),
                    0.16 * flail + air_lift + 0.07 * flail * (phase * 1.15).cos(),
                    -0.06 * flail + 0.05 * flail * phase.cos(),
                );
            }

            // Tuck overrides toward tight aerodynamic hands in front of chest/chin.
            if tuck > 0.01 {
                let tuck_target = DVec3::new(sign * 0.13, -0.02, 0.34);
                local_target = local_target.lerp(tuck_target, tuck);
            }

            // Subtle pole-plant wrist/hand flick forward during Reach phase.
            let plant = self.pole_plants[side_idx];
            if plant.active {
                let reach_t = (plant.elapsed / 0.12).clamp(0.0, 1.0);
                let hold_end = 0.12 + self.tuning.pole_plant_hold_secs;
                let flick = if plant.elapsed < 0.12 {
                    smoothstep(0.0, 1.0, reach_t)
                } else {
                    1.0 - smoothstep(0.12, hold_end, plant.elapsed)
                };
                local_target += DVec3::new(sign * 0.04, -0.05, 0.10) * flick;
            }

            // Breathing & subtle shake on hands.
            local_target.y += breath * 0.008 + shake_y * 0.8;

            // Clamp hand target above snow surface when leaning low into a carve.
            let raw_world = spine3_tf.point(local_target);
            let snow_y = (view.ground)(raw_world.x, raw_world.z);
            let clamped_local = if raw_world.y < snow_y + 0.14 {
                let lifted = DVec3::new(raw_world.x, snow_y + 0.14, raw_world.z);
                spine3_tf.inverse().point(lifted)
            } else {
                local_target
            };

            // Critically damped spring smoothing in Spine3 local frame (zero body lag,
            // smooth bounded elbow angular acceleration).
            self.hand_springs[side_idx].step(clamped_local, self.tuning.hand_spring_omega, 1.0, dt);
            let hand_target_world = spine3_tf.point(self.hand_springs[side_idx].pos);

            // Clavicle subtle shrug/protraction following arm target.
            let clav_p = spine3_tf.point(self.skeleton.local_offset(Bone::Spine3, b_clav));
            let target_rel = self.hand_springs[side_idx].pos;
            let clav_raise = ((target_rel.y + 0.22) * 0.25).clamp(-0.14, 0.20);
            let clav_protract = ((target_rel.z - 0.30) * 0.22).clamp(-0.12, 0.18);
            let clav_local_q = DQuat::from_rotation_z(sign * clav_raise)
                * DQuat::from_rotation_y(-sign * clav_protract);
            let clav_tf = RigidTransform::new(clav_p, spine3_tf.q * clav_local_q);
            world[b_clav.idx()] = clav_tf;

            let shoulder_p = clav_tf.point(self.skeleton.local_offset(b_clav, b_upper));

            // Elbow pole: points backward & outward in athletic stance, pulls in & down in tuck.
            let elbow_local_pole = DVec3::new(
                sign * (0.58 * (1.0 - 0.65 * tuck)),
                -0.25 - 0.35 * tuck,
                -0.78,
            )
            .normalize();
            let elbow_pole_world = spine3_tf.q * elbow_local_pole;

            let arm_sol = solve_two_bone(
                shoulder_p,
                hand_target_world,
                elbow_pole_world,
                self.skeleton.upper_arm_len,
                self.skeleton.forearm_len,
                self.tuning.arm_soft_ratio,
                false,
            );

            world[b_upper.idx()] = RigidTransform::new(shoulder_p, arm_sol.upper_q);
            world[b_fore.idx()] = RigidTransform::new(arm_sol.mid, arm_sol.lower_q);
            // Hand sits at wrist with natural neutral grip orientation.
            let hand_tf = RigidTransform::new(arm_sol.end, arm_sol.lower_q);
            world[b_hand.idx()] = hand_tf;

            // Pole grip point inside the glove.
            let grip_offset = self.skeleton.local_offset(b_hand, b_pole);
            let grip_p = hand_tf.point(grip_offset);

            // Natural trailing pole direction in world space (points along pole shaft -Y).
            // Use travel/ski horizontal backward direction rather than -spine3.forward so
            // pitching forward in a tuck keeps poles tucked horizontally backward instead of
            // pointing up into the sky!
            let ski_fwd = (snapshot.boots[side_idx].q * DVec3::Z).normalize_or_zero();
            let travel_fwd = if speed > 1.5 {
                snapshot.velocity / speed
            } else if ski_fwd.length_squared() > 0.5 {
                ski_fwd
            } else {
                DVec3::Z
            };
            let trail_back = -travel_fwd;
            let trail_out = (spine3_tf.q * DVec3::X) * sign;
            let speed_sweep = (speed / 22.0).clamp(0.0, 1.0);
            let desired_trail_dir = if tuck > 0.15 {
                let natural = (DVec3::NEG_Y * (0.85 - 0.35 * speed_sweep)
                    + trail_back * (0.45 + 0.45 * speed_sweep)
                    + trail_out * 0.22)
                    .normalize();
                // Tucked poles sweep nearly horizontally straight back beside the ribs/hips.
                let tucked =
                    (trail_back * 0.96 + DVec3::NEG_Y * 0.14 + trail_out * 0.14).normalize();
                natural.lerp(tucked, tuck).normalize()
            } else if airborne {
                (DVec3::NEG_Y * 0.55 + trail_back * 0.52 + trail_out * 0.65).normalize()
            } else {
                let inertia = -self.filtered_accel * 0.015;
                (DVec3::NEG_Y * (0.86 - 0.30 * speed_sweep)
                    + trail_back * (0.42 + 0.42 * speed_sweep)
                    + trail_out * 0.24
                    + inertia)
                    .normalize_or_zero()
            };
            let desired_trail_local = spine3_tf.q.conjugate() * desired_trail_dir;
            substep_spring(
                &mut self.pole_springs[side_idx],
                desired_trail_local,
                self.tuning.pole_swing_omega,
                self.tuning.pole_swing_zeta,
                dt,
            );
            let trail_world_dir =
                (spine3_tf.q * self.pole_springs[side_idx].pos).normalize_or_zero();
            let trail_world_dir = if trail_world_dir.length_squared() < 1e-6 {
                DVec3::NEG_Y
            } else {
                trail_world_dir
            };

            // Blend with active pole plant (tip pinned to snow!).
            let pole_dir = if self.pole_plants[side_idx].active {
                let pl = self.pole_plants[side_idx];
                let reach_secs = 0.12;
                let hold_end = reach_secs + self.tuning.pole_plant_hold_secs;
                let total_secs = hold_end + self.tuning.pole_plant_release_secs;

                let to_tip = pl.tip_world - grip_p;
                let dist = to_tip.length();
                let planted_dir = if dist > 1e-4 {
                    to_tip / dist
                } else {
                    DVec3::NEG_Y
                };

                let pin_w = if pl.elapsed < reach_secs {
                    smoothstep(0.0, reach_secs, pl.elapsed)
                } else if pl.elapsed < hold_end && dist <= self.skeleton.pole_len * 1.15 {
                    1.0
                } else {
                    1.0 - smoothstep(hold_end, total_secs, pl.elapsed)
                };

                trail_world_dir.lerp(planted_dir, pin_w).normalize_or_zero()
            } else {
                trail_world_dir
            };

            let pole_q = limb_frame(pole_dir, spine3_tf.q * DVec3::Z);
            world[b_pole.idx()] = RigidTransform::new(grip_p, pole_q);
        }

        // --- 6. SPRING BONES: SCARF, HOOD, JACKET HEM ---
        self.solve_spring_chains(snapshot, dt, world);
    }

    fn update_pole_plant_triggers(
        &mut self,
        snapshot: &Snapshot,
        view: &AnimView<'_>,
        dt: f64,
        spine3_tf: RigidTransform,
        speed: f64,
        tuck: f64,
    ) {
        self.plant_cooldown = (self.plant_cooldown - dt).max(0.0);

        let total_secs =
            0.12 + self.tuning.pole_plant_hold_secs + self.tuning.pole_plant_release_secs;
        for pl in &mut self.pole_plants {
            if pl.active {
                pl.elapsed += dt;
                if pl.elapsed >= total_secs {
                    pl.active = false;
                    pl.elapsed = 0.0;
                }
            }
        }

        if snapshot.mode != SkierMode::Skiing || tuck > 0.45 || speed < 2.0 {
            return;
        }

        let mut trigger_side: Option<usize> = None;

        // 1. Predict upcoming EdgeChange from control.edge_target crossing toward zero.
        let edge_t = snapshot.control.edge_target;
        if self.plant_cooldown <= 0.0 && edge_t * self.edge_rate < -0.02 {
            let t_to_zero = -edge_t / self.edge_rate;
            if t_to_zero > 0.03 && t_to_zero <= self.tuning.pole_plant_lead_secs + 0.08 {
                // Right turn (edge > 0) ending -> next turn is left -> plant left pole (0).
                trigger_side = Some(if edge_t > 0.0 { 0 } else { 1 });
            }
        }

        // 2. Fallback: explicit SimEvent::EdgeChange if prediction didn't already fire.
        if trigger_side.is_none() && self.plant_cooldown <= 0.0 {
            for ev in &snapshot.events {
                if let SimEvent::EdgeChange { right } = ev {
                    trigger_side = Some(if *right { 1 } else { 0 });
                }
            }
        }

        if let Some(side) = trigger_side {
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let boot_p = snapshot.boots[side].p;
            let fwd = if speed > 1.5 {
                snapshot.velocity / speed
            } else {
                (snapshot.boots[side].q * DVec3::Z).normalize_or_zero()
            };
            let left = (DVec3::Y.cross(fwd)).normalize_or_zero();
            let left = if left.length_squared() < 0.5 {
                spine3_tf.q * DVec3::X
            } else {
                left
            };
            // Lead by reach duration (0.12 s) so the tip touches snow slightly ahead of the
            // inside ski boot right when reach finishes, then stays pinned as the skier passes!
            let reach_secs = 0.12;
            let target_xz =
                boot_p + snapshot.velocity * reach_secs + fwd * 0.42 + left * (sign * 0.48);
            let ground_y = (view.ground)(target_xz.x, target_xz.z);
            self.pole_plants[side] = PolePlantState {
                active: true,
                elapsed: 0.0,
                tip_world: DVec3::new(target_xz.x, ground_y, target_xz.z),
            };
            self.plant_cooldown = 0.55;
        }
    }

    fn solve_spring_chains(
        &mut self,
        snapshot: &Snapshot,
        dt: f64,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        let skel = &self.skeleton;
        let t = snapshot.time;
        let speed = snapshot.velocity.length();
        let wind_world = -snapshot.velocity;
        let inertia_world = -self.filtered_accel;

        // --- Scarf chain (Scarf0..Scarf3) ---
        let scarf_bones = [Bone::Scarf0, Bone::Scarf1, Bone::Scarf2, Bone::Scarf3];
        let mut parent_b = Bone::Spine3;
        for (i, &bone) in scarf_bones.iter().enumerate() {
            let parent_tf = world[parent_b.idx()];
            let anchor_p = parent_tf.point(skel.local_offset(parent_b, bone));

            // Rest direction curves gently downward along the scarf tail (soft draped cloth).
            let sag = -0.35 - 0.18 * i as f64;
            let rest_local = DVec3::new(0.18 - 0.02 * i as f64, sag, -0.78).normalize();
            let wind_local = parent_tf.q.conjugate() * wind_world;
            let accel_local = parent_tf.q.conjugate() * inertia_world;
            let grav_local = parent_tf.q.conjugate() * DVec3::NEG_Y;

            // Wind flutter wave increases along the tail and with airspeed.
            let flutter_amp = (speed / (speed + 6.0)) * (0.14 + 0.10 * i as f64);
            let wave = (t * (8.5 + speed * 0.45) - i as f64 * 1.25).sin();
            let lift = (speed / (speed + 12.0)) * 0.12 * i as f64;
            let flutter = DVec3::new(
                wave * flutter_amp,
                wave.abs() * flutter_amp * 0.35 + lift,
                0.0,
            );

            let desired_dir = (rest_local * 0.78
                + grav_local * (0.62 - 0.10 * (speed / (speed + 10.0)))
                + wind_local * (0.055 * (1.0 + 0.30 * i as f64))
                + accel_local * 0.025
                + flutter)
                .normalize_or_zero();
            let clamped_dir = clamp_dir_cone(desired_dir, rest_local, skel.limits.scarf_max_angle);

            substep_spring(
                &mut self.scarf_springs[i],
                clamped_dir,
                self.tuning.scarf_omega,
                self.tuning.scarf_zeta,
                dt,
            );
            let cur_dir = clamp_dir_cone(
                self.scarf_springs[i].pos.normalize_or_zero(),
                rest_local,
                skel.limits.scarf_max_angle,
            );
            let rot_delta = DQuat::from_rotation_arc(rest_local, cur_dir);
            world[bone.idx()] = RigidTransform::new(anchor_p, parent_tf.q * rot_delta);
            parent_b = bone;
        }

        // --- Hood chain (Hood0..Hood1) ---
        let hood_bones = [Bone::Hood0, Bone::Hood1];
        let mut hood_parent = Bone::Spine3;
        for (i, &bone) in hood_bones.iter().enumerate() {
            let parent_tf = world[hood_parent.idx()];
            let anchor_p = parent_tf.point(skel.local_offset(hood_parent, bone));

            let rest_local = DVec3::new(0.0, -0.60, -0.80).normalize();
            let wind_local = parent_tf.q.conjugate() * wind_world;
            let accel_local = parent_tf.q.conjugate() * inertia_world;
            let grav_local = parent_tf.q.conjugate() * DVec3::NEG_Y;

            let desired =
                (rest_local * 1.1 + grav_local * 0.35 + wind_local * 0.025 + accel_local * 0.018)
                    .normalize_or_zero();
            let clamped = clamp_dir_cone(desired, rest_local, skel.limits.hood_max_angle);

            substep_spring(
                &mut self.hood_springs[i],
                clamped,
                self.tuning.hood_omega,
                self.tuning.hood_zeta,
                dt,
            );
            let cur = clamp_dir_cone(
                self.hood_springs[i].pos.normalize_or_zero(),
                rest_local,
                skel.limits.hood_max_angle,
            );
            let rot_delta = DQuat::from_rotation_arc(rest_local, cur);
            world[bone.idx()] = RigidTransform::new(anchor_p, parent_tf.q * rot_delta);
            hood_parent = bone;
        }

        // --- Jacket Hem (HemFront, HemBack, HemLeft, HemRight) ---
        // Anchor jacket hem to a 70/30 Pelvis/Spine1 blend so the skirt drapes cleanly
        // around the hips in deep forward tucks and carves instead of sticking out behind.
        let hem_specs: [(Bone, DVec3); 4] = [
            (Bone::HemFront, DVec3::new(0.0, -0.95, 0.30).normalize()),
            (Bone::HemBack, DVec3::new(0.0, -0.95, -0.30).normalize()),
            (Bone::HemLeft, DVec3::new(0.30, -0.95, 0.0).normalize()),
            (Bone::HemRight, DVec3::new(-0.30, -0.95, 0.0).normalize()),
        ];
        let hem_base_tf = blend_rigid(world[Bone::Pelvis.idx()], world[Bone::Spine1.idx()], 0.30);
        let wind_s1 = hem_base_tf.q.conjugate() * wind_world;
        let accel_s1 = hem_base_tf.q.conjugate() * inertia_world;
        let grav_s1 = hem_base_tf.q.conjugate() * DVec3::NEG_Y;

        for (i, &(bone, rest_local)) in hem_specs.iter().enumerate() {
            let anchor_p = hem_base_tf.point(skel.local_offset(Bone::Pelvis, bone));
            let desired = (rest_local * 1.5 + grav_s1 * 0.20 + wind_s1 * 0.010 + accel_s1 * 0.008)
                .normalize_or_zero();
            let clamped = clamp_dir_cone(desired, rest_local, skel.limits.hem_max_angle.min(0.20));

            substep_spring(
                &mut self.hem_springs[i],
                clamped,
                self.tuning.hem_omega,
                self.tuning.hem_zeta,
                dt,
            );
            let cur = clamp_dir_cone(
                self.hem_springs[i].pos.normalize_or_zero(),
                rest_local,
                skel.limits.hem_max_angle.min(0.20),
            );
            let rot_delta = DQuat::from_rotation_arc(rest_local, cur);
            world[bone.idx()] = RigidTransform::new(anchor_p, hem_base_tf.q * rot_delta);
        }
    }

    fn solve_skis(&self, snapshot: &Snapshot, world: &mut [RigidTransform; BONE_COUNT]) {
        let half_len = self.skeleton.ski_half_len;
        for side_idx in 0..2 {
            let ski = &snapshot.skis[side_idx];
            let ski_tf = RigidTransform::new(ski.pose.p, ski.pose.q);
            for seg in 0..SKI_BONES {
                let s = SKI_BONE_U[seg] * half_len;
                let (h, dh_ds, twist) = sample_ski_curve(ski, s);
                // Positive dh/ds means height increases toward +Z (tip rises), which is
                // negative pitch rotation around +X.
                let pitch = -dh_ds.atan();
                let local_q = DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(twist);
                let local_tf = RigidTransform::new(DVec3::new(0.0, h, s), local_q);
                let bone = Bone::ski_bone(side_idx, seg);
                world[bone.idx()] = ski_tf.compose(local_tf);
            }
        }
    }

    /// Maps the 15 `RagdollBone` body-centre poses onto the skeleton bones.
    fn build_ragdoll_pose(
        &self,
        snapshot: &Snapshot,
        ragdoll: &[Pose; RAGDOLL_BODIES],
        out: &mut [RigidTransform; BONE_COUNT],
    ) {
        let skel = &self.skeleton;
        let rb = |b: RagdollBone| {
            let p = ragdoll[b as usize];
            RigidTransform::new(p.p, p.q)
        };

        let pelvis = rb(RagdollBone::Pelvis);
        let abd = rb(RagdollBone::Abdomen);
        let chest = rb(RagdollBone::Chest);
        let head_c = rb(RagdollBone::Head);

        out[Bone::Pelvis.idx()] = pelvis;
        out[Bone::Spine1.idx()] = abd;
        out[Bone::Spine2.idx()] = blend_rigid(abd, chest, 0.5);
        out[Bone::Spine3.idx()] = chest;
        out[Bone::Neck.idx()] = blend_rigid(chest, head_c, 0.55);
        // Head pivot sits ~0.09 m below head centre.
        out[Bone::Head.idx()] =
            RigidTransform::new(head_c.point(DVec3::new(0.0, -0.09, 0.0)), head_c.q);

        // Arms: ragdoll poses are at segment centres; shift +half_len along local +Y to joint pivot.
        let arm_pairs = [
            (
                Bone::ClavicleL,
                Bone::UpperArmL,
                Bone::ForearmL,
                Bone::HandL,
                Bone::PoleL,
                RagdollBone::UpperArmL,
                RagdollBone::ForearmL,
                RagdollBone::HandL,
            ),
            (
                Bone::ClavicleR,
                Bone::UpperArmR,
                Bone::ForearmR,
                Bone::HandR,
                Bone::PoleR,
                RagdollBone::UpperArmR,
                RagdollBone::ForearmR,
                RagdollBone::HandR,
            ),
        ];
        for (b_clav, b_up, b_fore, b_hand, b_pole, r_up, r_fore, r_hand) in arm_pairs {
            let up_c = rb(r_up);
            let fore_c = rb(r_fore);
            let hand_c = rb(r_hand);

            out[b_clav.idx()] = chest.compose(skel.local_bind(Bone::Spine3, b_clav));
            out[b_up.idx()] = RigidTransform::new(
                up_c.point(DVec3::new(0.0, skel.upper_arm_len * 0.5, 0.0)),
                up_c.q,
            );
            out[b_fore.idx()] = RigidTransform::new(
                fore_c.point(DVec3::new(0.0, skel.forearm_len * 0.5, 0.0)),
                fore_c.q,
            );
            out[b_hand.idx()] =
                RigidTransform::new(hand_c.point(DVec3::new(0.0, 0.07, 0.0)), hand_c.q);
            out[b_pole.idx()] = out[b_hand.idx()].compose(skel.local_bind(b_hand, b_pole));
        }

        // Legs: thigh/shank centres shifted to hip/knee pivots; boot attached to distal shank.
        let leg_pairs = [
            (
                0usize,
                Bone::ThighL,
                Bone::ShankL,
                Bone::BootL,
                RagdollBone::ThighL,
                RagdollBone::ShankL,
            ),
            (
                1usize,
                Bone::ThighR,
                Bone::ShankR,
                Bone::BootR,
                RagdollBone::ThighR,
                RagdollBone::ShankR,
            ),
        ];
        for (side_idx, b_thigh, b_shank, b_boot, r_thigh, r_shank) in leg_pairs {
            let th_c = rb(r_thigh);
            let sh_c = rb(r_shank);

            out[b_thigh.idx()] = RigidTransform::new(
                th_c.point(DVec3::new(0.0, skel.thigh_len * 0.5, 0.0)),
                th_c.q,
            );
            let shank_tf = RigidTransform::new(
                sh_c.point(DVec3::new(0.0, skel.shank_len * 0.5, 0.0)),
                sh_c.q,
            );
            out[b_shank.idx()] = shank_tf;
            out[b_boot.idx()] = if snapshot.skis[side_idx].attached {
                RigidTransform::new(snapshot.boots[side_idx].p, snapshot.boots[side_idx].q)
            } else {
                RigidTransform::new(
                    shank_tf.point(DVec3::new(0.0, -skel.shank_len, 0.0)),
                    shank_tf.q,
                )
            };
        }

        // Pack & spring chains attach to ragdoll torso.
        out[Bone::Pack.idx()] = rb(RagdollBone::Pack);
        for (parent_b, child_b) in [
            (Bone::Spine3, Bone::Scarf0),
            (Bone::Scarf0, Bone::Scarf1),
            (Bone::Scarf1, Bone::Scarf2),
            (Bone::Scarf2, Bone::Scarf3),
            (Bone::Spine3, Bone::Hood0),
            (Bone::Hood0, Bone::Hood1),
            (Bone::Spine1, Bone::HemFront),
            (Bone::Spine1, Bone::HemBack),
            (Bone::Spine1, Bone::HemLeft),
            (Bone::Spine1, Bone::HemRight),
        ] {
            out[child_b.idx()] = out[parent_b.idx()].compose(skel.local_bind(parent_b, child_b));
        }
    }
}

/// Sub-steps an exact damped spring at `max_sub_dt = 1/240 s` so clamped /
/// moving-parent spring chains remain frame-rate independent from 1/240 to 1/15 s.
fn substep_spring(spring: &mut DampedSpring3, target: DVec3, omega: f64, zeta: f64, dt: f64) {
    const MAX_SUB_DT: f64 = 1.0 / 240.0;
    let steps = (dt / MAX_SUB_DT).ceil().clamp(1.0, 32.0) as usize;
    let h = dt / steps as f64;
    for _ in 0..steps {
        spring.step(target, omega, zeta, h);
    }
}

/// Samples `(height, dh/ds, twist)` along the 17-node bent ski curve.
fn sample_ski_curve(ski: &SkiSnap, s: f64) -> (f64, f64, f64) {
    let nodes = &ski.nodes;
    // Check if nodes have monotonically increasing s (if uninitialized/all-zero, return flat).
    if nodes[SKI_NODES - 1].s <= nodes[0].s + 1e-6 {
        return (0.0, 0.0, 0.0);
    }

    let sample_at = |q: f64| -> (f64, f64) {
        if q <= nodes[0].s {
            return (nodes[0].height, nodes[0].twist);
        }
        if q >= nodes[SKI_NODES - 1].s {
            return (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist);
        }
        for i in 0..(SKI_NODES - 1) {
            let a = nodes[i];
            let b = nodes[i + 1];
            if q <= b.s {
                let t = ((q - a.s) / (b.s - a.s).max(1e-6)).clamp(0.0, 1.0);
                return (
                    a.height + (b.height - a.height) * t,
                    a.twist + (b.twist - a.twist) * t,
                );
            }
        }
        (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist)
    };

    let (h, tw) = sample_at(s);
    let eps = 0.04;
    let s_lo = (s - eps).max(nodes[0].s);
    let s_hi = (s + eps).min(nodes[SKI_NODES - 1].s);
    let ds = (s_hi - s_lo).max(1e-4);
    let dh_ds = (sample_at(s_hi).0 - sample_at(s_lo).0) / ds;
    (h, dh_ds, tw)
}

/// Shortest-arc blend of two rigid transforms.
#[inline]
fn blend_rigid(a: RigidTransform, b: RigidTransform, t: f64) -> RigidTransform {
    let qa = a.q;
    let qb = if qa.dot(b.q) < 0.0 { -b.q } else { b.q };
    RigidTransform::new(a.p.lerp(b.p, t), qa.slerp(qb, t))
}

/// Clamps unit direction `dir` within `max_angle` radians of unit direction `rest`.
fn clamp_dir_cone(dir: DVec3, rest: DVec3, max_angle: f64) -> DVec3 {
    let r = rest.normalize_or_zero();
    if r.length_squared() < 1e-9 {
        return DVec3::NEG_Y;
    }
    let d = dir.normalize_or_zero();
    if d.length_squared() < 1e-9 {
        return r;
    }
    let cos_a = d.dot(r).clamp(-1.0, 1.0);
    let angle = cos_a.acos();
    if angle <= max_angle {
        return d;
    }
    let axis = r.cross(d);
    if axis.length_squared() < 1e-12 {
        return r;
    }
    DQuat::from_axis_angle(axis.normalize(), max_angle) * r
}

/// Decomposes a small-to-moderate rotation into intrinsic Y-X-Z Euler angles
/// `(pitch_x, yaw_y, roll_z)` matching `DQuat::from_rotation_y(yaw) * from_rotation_x(pitch) * from_rotation_z(roll)`.
fn quat_to_yxz_pitch_yaw_roll(q: DQuat) -> (f64, f64, f64) {
    let m = glam::DMat3::from_quat(q.normalize());
    // For R = Ry(y) * Rx(x) * Rz(z):
    // m.z_axis.y = -sin(x)
    // m.z_axis.x =  sin(y)*cos(x), m.z_axis.z = cos(y)*cos(x)
    // m.x_axis.y =  cos(x)*sin(z), m.y_axis.y = cos(x)*cos(z)
    let sin_x = (-m.z_axis.y).clamp(-1.0, 1.0);
    let pitch = sin_x.asin();
    let (yaw, roll) = if m.z_axis.y.abs() < 0.9999 {
        (m.z_axis.x.atan2(m.z_axis.z), m.x_axis.y.atan2(m.y_axis.y))
    } else {
        ((-m.x_axis.z).atan2(m.x_axis.x), 0.0)
    };
    (
        pitch.clamp(-PI, PI),
        yaw.clamp(-PI, PI),
        roll.clamp(-PI, PI),
    )
}

#[inline]
fn yxz_to_quat(pitch: f64, yaw: f64, roll: f64) -> DQuat {
    (DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(roll))
        .normalize()
}

/// Computes the relative flexion angle (0 = straight) of a hinge joint like knee or elbow
/// from parent and child bone world orientations.
pub fn hinge_bend_angle(parent_q: DQuat, child_q: DQuat) -> f64 {
    let d1 = (parent_q * DVec3::NEG_Y).normalize();
    let d2 = (child_q * DVec3::NEG_Y).normalize();
    d1.dot(d2).clamp(-1.0, 1.0).acos()
}
