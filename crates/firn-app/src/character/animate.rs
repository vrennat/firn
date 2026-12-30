//! Per-frame character animator turning `firn_sim::snapshot::Snapshot` into
//! `SkinPose` bone matrices.
//!
//! Order of evaluation (SPEC section 10.3):
//! 1. Tall, relaxed athletic cruising stance (~25..40 deg knee bend), bump
//!    suspension with independent legs & hip travel, and overdamped single-
//!    follow-through landing compression (zero bounce).
//! 2. Legs by analytic two-bone IK with boot bones locked to physics boots and
//!    minimum pelvis drop near/past full extension.
//! 3. Spine rotation spread across 3 spine bones with visible angulation,
//!    separation, and natural vertical/pitch lag behind pelvis bumps.
//! 4. Head look-ahead within neck limits, levelled toward the horizon, glancing
//!    into the next turn, with a small shake-off after big landings.
//! 5. Arms by IK to dynamic athletic/tuck/powder/carve/effort hand targets
//!    with bump absorption lag and big-landing shake-off. A flight has
//!    stances of its own for legs, trunk, hands, poles and eyes (`flight.rs`).
//! 6. Predictive pole plants (before `SimEvent::EdgeChange`) pinned to snow,
//!    plus natural trailing pole swing.
//! 7. Breathing & contact-force micro-shake layers.
//! 8. Clothes and hair in the wind (`cloth.rs`, `hair.rs`).
//! 9. Flexing skis (attached or detached) + 0.15 s ragdoll blend + snow cling.

use core::f64::consts::PI;

use firn_sim::air::Air;
use firn_sim::math::{Pose, look_rotation, smoothstep};
use firn_sim::ski::{SkiPreset, SkiShape};
use firn_sim::snapshot::{RAGDOLL_BODIES, RagdollBone, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use glam::{DQuat, DVec3, Mat4, Vec4};

use crate::fall::normal;
use crate::mesh::SkinPose;

use super::CharacterTuning;
use super::clear::{self, Thick};
use super::cloth::Cloth;
use super::contact::{Gather, Guard};
use super::draw::{Fitting, Shown};
use super::fall::Strap;
use super::flight::Flight;
use super::hair::{Drape, Hair};
use super::ik::{pelvis_soft_drop, solve_two_bone};
use super::joints::{Spine, socket};
use super::look::{Look, Part};
use super::people;
use super::plant::{Hold, Plant};
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, SKI_BONES, Skeleton, limb_frame};
use super::ski::{self, Flex};
use super::slide;
use super::springs::{DampedSpring1, DampedSpring3, substep_spring};
use super::trunk::{Dimensions, FreeArm, Pole, Trunk};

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

/// Diagnostic readout from the most recent `Animator::update` call.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimDiagnostics {
    pub ragdoll_weight: f64,
    pub pole_planted: [bool; 2],
    pub pole_tip_world: [DVec3; 2],
    pub snow_cling: f32,
    pub glance_yaw: f64,
    pub shakeoff_active: bool,
}

/// Stateful per-frame character animator.
#[derive(Clone, Debug)]
pub struct Animator {
    tuning: CharacterTuning,
    skeleton: Skeleton,
    look: Look,
    pub(crate) requested: Look,
    pub(crate) fitting: Fitting,
    requested_skis: SkiPreset,
    /// The wind of the run.
    pub air: Air,
    /// How far the view is from a camera on the skier, 0 to 1. The hands are then
    /// carried where it sees them.
    pub worn: f64,
    skis: SkiPreset,
    initialized: bool,
    prev_tick: u64,
    prev_mode: SkierMode,
    prev_vel: DVec3,
    filtered_accel: DVec3,
    prev_edge_target: f64,
    /// Edge angle of each ski, as fast as a knee follows it, rad.
    edges: [f64; 2],
    /// How the back was bent in the last frame.
    spine: Option<Spine>,
    /// The skis as bent as they are drawn.
    bends: [[Flex; SKI_BONES]; 2],
    edge_rate: f64,
    plant_cooldown: f64,
    /// Seconds until the skis give a reliable lead on the next turn.
    edge_settle: f64,
    breath_phase: f64,
    guard: Guard,
    gather: Gather,
    trunk: Trunk,

    // Tall cruising baseline & bump suspension / upper-body lag state.
    cruise_base_leg_d: f64,
    hips_forward: DampedSpring1,
    switch_flex: DampedSpring1,
    push_dip: DampedSpring1,
    prev_boot_mean_y: f64,
    hip_hike_roll: DampedSpring1,
    torso_y_lag: DampedSpring1,
    torso_pitch_lag: DampedSpring1,
    head_y_lag: DampedSpring1,

    // Overdamped single-follow-through landing absorber (zero bounce/oscillation).
    landing_comp: DampedSpring1,
    /// The hips on their way down to it: nobody drops at once.
    landing_dip: DampedSpring1,
    landing_torso_follow: DampedSpring1,

    // Personality: turn-anticipation glance and post-big-landing shake-off.
    glance_yaw: DampedSpring1,
    shakeoff_delay: f64,
    shakeoff_elapsed: f64,
    shakeoff_active: bool,
    shakeoff_amp: f64,

    // When the tips point uphill the fall line crosses the -π/π seam.
    // Carry the shoulder chosen as the skier turned, through that seam.
    shoulder: f64,
    other_side_secs: f64,
    shoulder_turn: f64,
    head_local_q: Option<DQuat>,
    elbow_flare: DampedSpring1,
    hand_springs: [DampedSpring3; 2],
    pole_springs: [DampedSpring3; 2],
    pole_plants: [Plant; 2],
    pole_axes: [Option<DVec3>; 2],
    /// Angular velocity of each basket about the slope normal during a rise.
    brace_rate: [f64; 2],
    cloth: Cloth,
    hair: Hair,
    /// How the hair was made to lie on the jacket.
    drape: Option<Drape>,
    flight: Flight,
    /// How each hand is turned against its forearm.
    wrists: [DQuat; 2],
    /// Direction of the poles in the last frame, in the frame of the forearm.
    held: [DVec3; 2],
    straps: [Strap; 2],
    ragdoll_blend: f64,
    /// Seconds in which the stance of a skier comes back after a fall.
    settle: f64,
    ski_offset: RigidTransform,
    binding: [Option<DQuat>; 2],
    heels: [ski::Heel; 2],
    at_pin: bool,
    last_ragdoll: [Pose; RAGDOLL_BODIES],
    snow_cling: f64,
    packed_snow: f64,
    contact_snow: [Vec4; 2],
}

impl Animator {
    pub fn new(tuning: &CharacterTuning) -> Self {
        let skeleton = Self::fitted(&Look::default(), SkiPreset::AllMountain);
        let default_hand_l = DVec3::new(0.35, -0.289, 0.365);
        let default_hand_r = DVec3::new(-0.35, -0.289, 0.365);
        let default_pole = DVec3::new(0.0, -0.82, -0.57).normalize();
        let default_leg_d = (skeleton.thigh_len + skeleton.shank_len) * tuning.cruise_leg_ratio;
        Self {
            tuning: tuning.clone(),
            cloth: Cloth::new(&Look::default().drawn()),
            skeleton,
            look: Look::default(),
            requested: Look::default(),
            fitting: Fitting::default(),
            requested_skis: SkiPreset::AllMountain,
            air: Air::default(),
            worn: 0.,
            skis: SkiPreset::AllMountain,
            initialized: false,
            prev_tick: 0,
            prev_mode: SkierMode::Skiing,
            prev_vel: DVec3::ZERO,
            filtered_accel: DVec3::ZERO,
            prev_edge_target: 0.0,
            edge_rate: 0.0,
            plant_cooldown: 0.0,
            edge_settle: 0.,
            breath_phase: 0.,
            guard: Guard::default(),
            gather: Gather::default(),
            trunk: Trunk::default(),
            cruise_base_leg_d: default_leg_d,
            hips_forward: DampedSpring1::default(),
            switch_flex: DampedSpring1::default(),
            push_dip: DampedSpring1::default(),
            prev_boot_mean_y: 0.0,
            hip_hike_roll: DampedSpring1::new(0.0),
            torso_y_lag: DampedSpring1::new(0.0),
            torso_pitch_lag: DampedSpring1::new(0.0),
            head_y_lag: DampedSpring1::new(0.0),
            landing_comp: DampedSpring1::new(0.0),
            landing_dip: DampedSpring1::new(0.0),
            edges: [0.0; 2],
            spine: None,
            bends: Default::default(),
            landing_torso_follow: DampedSpring1::new(0.0),
            glance_yaw: DampedSpring1::new(0.0),
            shakeoff_delay: 0.0,
            shakeoff_elapsed: 0.0,
            shakeoff_active: false,
            shakeoff_amp: 0.0,
            shoulder: 0.,
            other_side_secs: 0.,
            shoulder_turn: 0.,
            head_local_q: None,
            elbow_flare: DampedSpring1::default(),
            hand_springs: [
                DampedSpring3::new(default_hand_l),
                DampedSpring3::new(default_hand_r),
            ],
            pole_springs: [
                DampedSpring3::new(default_pole),
                DampedSpring3::new(default_pole),
            ],
            pole_plants: [Plant::default(); 2],
            pole_axes: [None; 2],
            brace_rate: [0.; 2],
            hair: Hair::default(),
            drape: people::draped(&Look::default()),
            flight: Flight::default(),
            wrists: [DQuat::from_rotation_x(WRIST_REST); 2],
            held: [DQuat::from_rotation_x(WRIST_REST) * DVec3::NEG_Z; 2],
            straps: Default::default(),
            ragdoll_blend: 0.0,
            settle: tuning.ragdoll_blend_secs,
            ski_offset: RigidTransform::IDENTITY,
            binding: [None; 2],
            heels: Default::default(),
            at_pin: false,
            last_ragdoll: [Pose::IDENTITY; RAGDOLL_BODIES],
            snow_cling: 0.0,
            packed_snow: 0.0,
            contact_snow: [Vec4::ZERO; 2],
        }
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    /// The look fitted to the pose can trail a pending wardrobe preview.
    pub fn has_poles(&self) -> bool {
        self.look.has_poles()
    }

    /// The trees the skier is working free of, through the turn away.
    pub(crate) fn nearby_trees(&self) -> [Option<firn_sim::terrain::Obstacle>; 2] {
        self.trunk.nearby()
    }

    /// Skis that the last snapshot stood on.
    pub fn skis(&self) -> SkiPreset {
        self.skis
    }

    pub(crate) fn shown(&self, pose: SkinPose, fade: f32, on_plinth: bool) -> Shown {
        Shown {
            pose,
            look: self.requested,
            skis: self.requested_skis,
            posed: super::people::Shape::new(&self.look, self.skis),
            fade,
            on_plinth,
        }
    }

    fn wear(&mut self, look: Look, skis: SkiPreset) {
        let before = std::mem::replace(&mut self.look, look);
        let resized = before.body != look.body;
        let changed_poles = before.part(Part::Poles).style != look.part(Part::Poles).style;
        if changed_poles {
            self.pole_plants = [Plant::Free; 2];
            self.pole_axes = [None; 2];
            self.straps = Default::default();
            self.held = [DQuat::from_rotation_x(WRIST_REST) * DVec3::NEG_Z; 2];
            self.brace_rate = [0.; 2];
        }
        if resized {
            self.initialized = false;
            self.hair = Hair::default();
        }
        let before_skis = self.skis;
        if resized || before_skis != skis {
            self.skis = skis;
            self.bends = Default::default();
        }
        if resized || changed_poles || before_skis != skis {
            self.skeleton = Self::fitted(&look, skis);
        }
        let another = |&p: &Part| before.part(p).style != look.part(p).style;
        // Fit the skirt once, even if both body and jacket changed. A new
        // pair of gloves changes the sleeves but not what hangs in the wind.
        let cut = [Part::Jacket, Part::Trousers, Part::Pack];
        if resized || cut.iter().any(another) {
            self.cloth.fit(&look.sanitized().drawn());
        } else if another(&Part::Scarf) {
            self.cloth.tie(&look.sanitized().drawn());
        }
        if resized || people::DRAPED.iter().any(another) {
            self.drape = people::draped(&look);
        }
    }

    /// Leaves out what of the clothes is not seen from afar.
    pub fn stay_far(&mut self, far: bool) {
        self.cloth.stay_far(far);
    }

    /// Gives the skier another body.
    #[cfg(test)]
    pub fn fit(&mut self, body: super::look::Body) {
        self.requested.body = body;
        self.wear(self.requested, self.skis);
    }

    /// The bones that the mesh is made on.
    fn fitted(look: &Look, skis: SkiPreset) -> Skeleton {
        let ski = SkiShape::preset(skis);
        let mut bones = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        bones.pole_len = people::pole_length(look.part(Part::Poles).style, bones.pole_len);
        bones
    }

    fn notice_skis(&mut self, snapshot: &Snapshot) {
        if let Some(preset) = ski::preset(&snapshot.skis[0]) {
            self.requested_skis = preset;
        }
        let (look, skis) = self.fitting.choose(self.requested, self.requested_skis);
        self.wear(look, skis);
    }

    #[cfg(test)]
    pub fn diagnostics(&self) -> AnimDiagnostics {
        AnimDiagnostics {
            ragdoll_weight: smoothstep(0.0, 1.0, self.ragdoll_blend),
            pole_planted: self.pole_plants.map(|p| p.tip().is_some()),
            pole_tip_world: self.pole_plants.map(|p| p.tip().unwrap_or_default()),
            snow_cling: self.snow_cling as f32,
            glance_yaw: self.glance_yaw.pos,
            shakeoff_active: self.shakeoff_active,
        }
    }

    /// The skier on a run, including the terrain beside the boots.
    pub fn on_hill(
        &mut self,
        s: &Snapshot,
        hill: &dyn firn_sim::terrain::Terrain,
        dt: f64,
    ) -> SkinPose {
        if s.tick < self.prev_tick || s.events.contains(&SimEvent::Restart) {
            self.trunk = Trunk::default();
        }
        self.notice_skis(s);
        self.trunk.prepare(s, hill, self.skis, dt.clamp(1e-4, 0.1));
        self.fitted_pose(
            s,
            &AnimView {
                ground: &|x, z| hill.height(x, z),
                look_ahead: None,
                dt,
            },
        )
    }

    pub fn update(&mut self, snapshot: &Snapshot, view: &AnimView<'_>) -> SkinPose {
        self.trunk = Trunk::default();
        self.notice_skis(snapshot);
        self.fitted_pose(snapshot, view)
    }

    fn fitted_pose(&mut self, snapshot: &Snapshot, view: &AnimView<'_>) -> SkinPose {
        let scale = self.skeleton.scale;
        if scale == 1. {
            return self.animate(snapshot, view);
        }
        // Another size of body keeps the angles of its joints: the hips move
        // up or down over the boots, which stay where the simulation has them.
        let mut own = snapshot.clone();
        let boots = (own.boots[0].p + own.boots[1].p) * 0.5;
        // When lying down, scale about the snow under the body. Scaling
        // about raised boots instead would bury a tall skier's shoulders.
        let mut support = boots;
        if own.mode == SkierMode::Crashed && own.rise < 0.72 {
            let n = normal(view.ground, own.pelvis.p);
            let low = [
                RagdollBone::Pelvis,
                RagdollBone::Chest,
                RagdollBone::HandL,
                RagdollBone::HandR,
            ]
            .map(|b| (own.ragdoll[b as usize].p - boots).dot(n))
            .into_iter()
            .fold(0., f64::min);
            support += n * low * (1. - smoothstep(0.49, 0.72, own.rise));
        }
        let up = (own.pelvis.p - support) * (scale - 1.);
        own.pelvis.p += up;
        own.upper.p += up + (own.upper.p - snapshot.pelvis.p) * (scale - 1.);
        self.animate(&own, view)
    }

    fn animate(&mut self, snapshot: &Snapshot, view: &AnimView<'_>) -> SkinPose {
        let dt = view.dt.clamp(1e-4, 0.1);
        let restarted = snapshot
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Restart))
            || snapshot.tick < self.prev_tick;

        if self.prev_mode == SkierMode::Crashed && snapshot.mode != SkierMode::Crashed {
            // A pin restart teleports the boots. Start a fresh crouch there.
            self.at_pin = restarted || (self.last_ragdoll[0].p - snapshot.pelvis.p).length() > 1.4;
        }
        let raw_boot_d = self.raw_mean_leg_distance(snapshot);
        let raw_boot_y = self.raw_boot_mean_local_y(snapshot);

        if !self.initialized || restarted {
            self.hips_forward = DampedSpring1::default();
            self.switch_flex = DampedSpring1::default();
            self.push_dip = DampedSpring1::default();
            self.bends = Default::default();
            self.breath_phase = (snapshot.time * self.tuning.breathing_hz).fract();
            self.guard = Guard::default();
            self.gather = Gather::default();
        } else {
            // A change of effort speeds up the next breath. Multiplying
            // the whole run by the new rate would skip part of a breath.
            let effort = snapshot.control.effort.clamp(0., 1.);
            self.breath_phase =
                (self.breath_phase + dt * self.tuning.breathing_hz * (1. + 0.5 * effort)).fract();
        }
        self.guard.step(snapshot, dt);
        if restarted || snapshot.rise == 0. {
            self.brace_rate = [0.; 2];
        }
        if !self.initialized {
            self.initialized = true;
            self.prev_vel = snapshot.velocity;
            self.prev_edge_target = snapshot.control.edge_target;
            self.edges = snapshot.skis.each_ref().map(|ski| ski.edge_angle);
            self.spine = None;
            self.prev_tick = snapshot.tick;
            self.prev_mode = snapshot.mode;
            self.last_ragdoll = snapshot.ragdoll;
            self.cruise_base_leg_d = raw_boot_d;
            self.prev_boot_mean_y = raw_boot_y;
        }
        // Another body may come with it.
        if restarted {
            self.snow_cling = 0.;
            self.packed_snow = 0.;
            self.contact_snow = [Vec4::ZERO; 2];
            self.prev_vel = snapshot.velocity;
            self.filtered_accel = DVec3::ZERO;
            self.edge_rate = 0.0;
            self.prev_edge_target = snapshot.control.edge_target;
            self.prev_mode = snapshot.mode;
            self.pole_plants = [Plant::default(); 2];
            self.pole_axes = [None; 2];
            self.binding = [None; 2];
            self.heels = Default::default();
            self.plant_cooldown = 0.0;
            self.edge_settle = 0.;
            self.cruise_base_leg_d = raw_boot_d;
            self.prev_boot_mean_y = raw_boot_y;
            self.landing_comp = DampedSpring1::new(0.0);
            self.landing_dip = DampedSpring1::new(0.0);
            self.edges = snapshot.skis.each_ref().map(|ski| ski.edge_angle);
            self.spine = None;
            self.landing_torso_follow = DampedSpring1::new(0.0);
            self.shakeoff_active = false;
            self.shakeoff_delay = 0.0;
            self.flight = Flight::default();
            self.hair = Hair::default();
            self.shoulder = 0.;
            self.other_side_secs = 0.;
            self.shoulder_turn = 0.;
            self.head_local_q = None;
            self.elbow_flare = DampedSpring1::default();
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

        let raw_edge_rate = (snapshot.control.edge_target - self.prev_edge_target) / dt;
        let edge_alpha = 1.0 - (-dt / 0.05).exp();
        self.edge_rate += (raw_edge_rate - self.edge_rate) * edge_alpha;
        self.prev_edge_target = snapshot.control.edge_target;
        // Over a lip a ski is on its other edge from one tick to the next. Knees are not.
        for (edge, ski) in self.edges.iter_mut().zip(&snapshot.skis) {
            *edge += (ski.edge_angle - *edge) * edge_alpha;
        }

        // Detect landings (explicit SimEvent::Landing or Airborne -> Skiing transition).
        self.update_landing_and_shakeoff(snapshot, view.ground, dt);

        self.prev_vel = snapshot.velocity;
        self.prev_mode = snapshot.mode;
        self.prev_tick = snapshot.tick;

        // 1. Update ragdoll blend weight (0.15 s smooth blend in and out) and snow cling.
        let blend_secs = self.tuning.ragdoll_blend_secs.max(0.01);
        if snapshot.mode == SkierMode::Crashed {
            self.at_pin = false;
            self.settle = blend_secs;
            self.ragdoll_blend = (self.ragdoll_blend + dt / blend_secs).min(1.0);
            self.last_ragdoll = snapshot.ragdoll;
        } else {
            if snapshot.events.contains(&SimEvent::BackUp) {
                // On the skis by themselves: no cut to hide.
                self.settle = self.tuning.rise_blend_secs;
                (self.shakeoff_delay, self.shakeoff_amp) = (0.25, 1.0);
            }
            self.ragdoll_blend = (self.ragdoll_blend - dt / self.settle.max(0.01)).max(0.0);
        }
        self.update_snow_cling(snapshot, dt, view.ground);
        // Gravity and the wind bend the path. Right after the lip its push is
        // still in the smoothed acceleration.
        let free = smoothstep(0.15, 0.40, self.flight.time);
        let pull = (DVec3::NEG_Y * 9.81).lerp(self.filtered_accel, free);
        self.flight
            .step(&self.tuning.flight, snapshot, pull, view.ground, dt);
        // From here on the legs may hang a little beside where they are.
        let carried = (self.flight).carry(&self.tuning.flight, &self.skeleton, snapshot);
        let snapshot = carried.as_ref().unwrap_or(snapshot);

        // 2. Build procedural skiing skeleton poses.
        let mut world = [RigidTransform::IDENTITY; BONE_COUNT];
        self.solve_skiing_pose(snapshot, view, dt, raw_boot_d, raw_boot_y, &mut world);
        let skel = &self.skeleton;
        let cloth = (self.cloth).step(skel, &mut world, snapshot, &self.air, view.ground);
        let wind = self.cloth.over_head();
        if people::plaited(&self.look) {
            let pack = self.look.part(Part::Pack).style != 0;
            self.hair.plait(skel, &mut world, wind, dt, pack);
        } else {
            (self.hair).solve(
                skel,
                self.drape.as_ref(),
                &mut world,
                wind,
                -self.filtered_accel,
                dt,
            );
        }

        // 3. Always drive skis from snapshot.skis (supports flexing & detached skis).
        self.solve_skis(snapshot, &mut world, dt);

        // 4. Emit SkinPose relative to origin (f64 origin keeps f32 matrices jitter-free).
        let origin = if snapshot.pelvis.p.is_finite() {
            snapshot.pelvis.p + self.trunk.slide
        } else {
            DVec3::ZERO
        };

        let mut bones = Vec::with_capacity(BONE_COUNT);
        for b in Bone::ALL {
            let m: Mat4 = self.skeleton.skin_matrix(b, world[b.idx()], origin);
            bones.push(m);
        }

        let [away, here] = firn_sim::crash::Ragdoll::SKI_RETURN;
        let fetching = smoothstep(0., away, snapshot.rise)
            * (1. - smoothstep(here, here + 0.07, snapshot.rise));
        SkinPose {
            origin,
            bones,
            retrieving: snapshot
                .skis
                .each_ref()
                .map(|ski| if ski.attached { 0. } else { fetching as f32 }),
            packed_snow: self.packed_snow as f32,
            contact_snow: self.contact_snow,
            snow_cling: self.snow_cling as f32,
            cloth,
        }
    }

    /// Where every part of a skier in `pose` is: lines along the body and the skis,
    /// from bone to bone. In poses that skiers take, no part of the mesh is farther
    /// than [`THICK`] from one of them.
    pub fn parts(&self, pose: &SkinPose) -> impl Iterator<Item = (Bone, [DVec3; 2])> {
        let at = move |bone: Bone, up: f64| {
            let p = self.skeleton.bind[bone.idx()].p + DVec3::Y * up;
            let m = pose.bones.get(bone.idx()).copied().unwrap_or_default();
            pose.origin + m.transform_point3(p.as_vec3()).as_dvec3()
        };
        let along = move |bone: Bone| {
            let from = match bone.parent() {
                Some(parent) => parent,
                // The skis hang on nothing, but their pieces on each other.
                None => (0..2)
                    .flat_map(|side| (1..SKI_BONES).map(move |j| (side, j)))
                    .find(|&(side, j)| Bone::ski_bone(side, j) == bone)
                    .map_or(bone, |(side, j)| Bone::ski_bone(side, j - 1)),
            };
            (bone, [at(from, 0.), at(bone, 0.)])
        };
        let end = move |(bone, up)| (bone, [at(bone, 0.), at(bone, up)]);
        let ends = [(Bone::Head, 0.2), (Bone::PoleL, -1.2), (Bone::PoleR, -1.2)];
        (Bone::ALL.into_iter().map(along)).chain(ends.into_iter().map(end))
    }

    fn raw_mean_leg_distance(&self, snapshot: &Snapshot) -> f64 {
        let pq = snapshot.pelvis.q.normalize();
        let hl = snapshot.pelvis.p + pq * self.skeleton.local_offset(Bone::Pelvis, Bone::ThighL);
        let hr = snapshot.pelvis.p + pq * self.skeleton.local_offset(Bone::Pelvis, Bone::ThighR);
        let dl = (hl - snapshot.boots[0].p).length();
        let dr = (hr - snapshot.boots[1].p).length();
        0.5 * (dl + dr)
    }

    fn raw_boot_mean_local_y(&self, snapshot: &Snapshot) -> f64 {
        let pq = snapshot.pelvis.q.normalize();
        let up = pq * DVec3::Y;
        let dl = (snapshot.boots[0].p - snapshot.pelvis.p).dot(up);
        let dr = (snapshot.boots[1].p - snapshot.pelvis.p).dot(up);
        0.5 * (dl + dr)
    }

    /// Triggers overdamped single-follow-through landing compression (zero bounce)
    /// and schedules a subtle head+hands shake-off after big landings.
    fn update_landing_and_shakeoff(
        &mut self,
        snapshot: &Snapshot,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let landed = (snapshot.events.iter())
            .filter_map(|e| match e {
                SimEvent::Landing { speed } => Some(*speed),
                _ => None,
            })
            .reduce(f64::max);
        let impact_speed = landed.unwrap_or_else(|| {
            if self.prev_mode == SkierMode::Airborne && snapshot.mode == SkierMode::Skiing {
                // Only what goes into the snow. Down along a steep wall is no impact.
                -self.prev_vel.dot(normal(ground, snapshot.com))
            } else {
                0.0
            }
        });

        if impact_speed > 0.4 && snapshot.mode != SkierMode::Crashed {
            let least = 0.32 * smoothstep(0.4, 1.5, impact_speed);
            let severity = ((impact_speed - 0.8) / 6.5).clamp(least, 1.0);
            let target_peak = self.tuning.landing_compress_depth * severity;
            // Exact initial velocity for overdamped/critically damped impulse response
            // reaching `target_peak` once and recovering strictly monotonically with zero bounce.
            let w = self.tuning.landing_omega.max(1.0);
            let z = self.tuning.landing_zeta.max(1.02);
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let t_peak = (r2 / r1).ln() / (r1 - r2);
            let unit_peak = ((r1 * t_peak).exp() - (r2 * t_peak).exp()) / (r1 - r2);
            let needed_vel = if unit_peak > 1e-6 {
                target_peak / unit_peak
            } else {
                target_peak * w * core::f64::consts::E
            };
            self.landing_comp.vel = self.landing_comp.vel.max(needed_vel);

            // Big landings (>= 5.5 m/s) schedule a crisp, small shake-off once recovered.
            if impact_speed >= 5.5 {
                self.shakeoff_delay = 0.52;
                self.shakeoff_elapsed = 0.0;
                self.shakeoff_active = false;
                self.shakeoff_amp = ((impact_speed - 4.5) / 5.0).clamp(0.45, 1.0);
            }
        }

        // Step overdamped landing absorber (zeta >= 1.02 => guaranteed single peak, zero oscillation).
        let w = self.tuning.landing_omega.max(1.0);
        let z = self.tuning.landing_zeta.max(1.02);
        self.landing_comp.step(0.0, w, z, dt);
        self.landing_comp.pos = self.landing_comp.pos.max(0.0);
        self.landing_dip
            .step(self.landing_comp.pos, LANDING_DIP, 1.0, dt);

        // Torso/arms follow-through lags slightly behind pelvis compression, also overdamped.
        self.landing_torso_follow
            .step(self.landing_comp.pos, w * 0.85, 1.08, dt);
        self.landing_torso_follow.pos = self.landing_torso_follow.pos.max(0.0);

        // Update post-big-landing shake-off personality timer.
        if self.shakeoff_delay > 0.0 {
            self.shakeoff_delay = (self.shakeoff_delay - dt).max(0.0);
            if self.shakeoff_delay <= 0.0 && snapshot.mode == SkierMode::Skiing {
                self.shakeoff_active = true;
                self.shakeoff_elapsed = 0.0;
            }
        } else if self.shakeoff_active {
            self.shakeoff_elapsed += dt;
            if self.shakeoff_elapsed >= 0.62 || snapshot.mode != SkierMode::Skiing {
                self.shakeoff_active = false;
                self.shakeoff_elapsed = 0.0;
            }
        }
    }

    fn update_snow_cling(
        &mut self,
        snapshot: &Snapshot,
        dt: f64,
        ground: &dyn Fn(f64, f64) -> f64,
    ) {
        let speed = snapshot.velocity.length();
        let previous = self.packed_snow;
        // Spray hits the cuffs first. Only a tumble can renew the packed
        // layer on the jacket. Measure each in simulation time, even offscreen.
        let mut picked_up = 0.;
        let mut pressed = [Vec4::ZERO; 2];
        let zones = [RagdollBone::Pelvis, RagdollBone::Chest].map(|b| snapshot.ragdoll[b as usize]);
        // A roll can load opposite faces in succession. Keep them separate
        // in body space so the first patch stays put during recovery.
        let faces = |v: DVec3| {
            let v = v.as_vec3();
            Vec4::new(v.x, -v.x, v.z, -v.z).max(Vec4::ZERO)
        };
        for ev in &snapshot.events {
            match ev {
                SimEvent::Crash { .. } => picked_up += 0.35,
                SimEvent::BodyImpact { speed, position } => {
                    let amount = (speed / 12.0).clamp(0.05, 0.25);
                    picked_up += amount;
                    for (coat, pose) in pressed.iter_mut().zip(zones) {
                        let hit = pose.q.conjugate() * (*position - pose.p);
                        let near = 1. - smoothstep(0.4, 0.8, hit.length());
                        *coat += faces(hit.normalize_or_zero()) * (amount * near) as f32;
                    }
                }
                _ => {}
            }
        }
        if snapshot.mode == SkierMode::Crashed {
            if snapshot.rise < 0.3 {
                let slide = 0.12 * speed.min(12.) * dt;
                picked_up += slide;
                if slide > 0. {
                    for (coat, pose) in pressed.iter_mut().zip(zones) {
                        // A ski can strike long before the torso. Only rub
                        // snow onto a region within reach of the slope.
                        let p = pose.p;
                        let n = normal(ground, p);
                        let gap = (p.y - ground(p.x, p.z)) * n.y;
                        let touch = 1. - smoothstep(0.18, 0.30, gap);
                        *coat += faces(pose.q.conjugate() * -n) * (slide * touch) as f32;
                    }
                }
                // At rest the same slow thaw continues as when standing still.
                let thaw = dt * 0.35 / self.tuning.snow_cling_fade_secs.max(1.);
                self.packed_snow = (self.packed_snow - thaw).max(0.);
                self.snow_cling = (self.snow_cling - thaw).max(0.);
            } else {
                // Shifting weight dislodges a little of the loose top layer.
                // Standing up never clears the clothes.
                let keep = (-0.10 * dt).exp();
                self.snow_cling *= keep;
                self.packed_snow *= keep;
            }
        } else {
            // Packed patches survive the push-off. Air and motion work them
            // loose more quickly on a fast descent than at a standstill.
            let wear = 0.35 + 0.65 * (speed / 18.).min(1.65);
            let fade = dt * wear / self.tuning.snow_cling_fade_secs.max(1.);
            self.packed_snow = (self.packed_snow - fade).max(0.);
            let [l, r] = &snapshot.skis;
            let sink = 0.5 * (l.sinkage + r.sinkage);
            let spray = 0.5 * (l.spray_rate + r.spray_rate);
            let powder = snapshot.mode == SkierMode::Skiing
                && (l.surface == SurfaceKind::Powder || r.surface == SurfaceKind::Powder)
                && (sink > 0.08 || spray > 1.2);
            let intensity = ((sink - 0.06) / 0.16).clamp(0., 1.) + (spray / 10.).clamp(0., 0.6);
            let target = if powder {
                0.30 + 0.55 * intensity.min(1.)
            } else {
                0.
            };
            self.snow_cling += (target - self.snow_cling).clamp(-fade, 0.22 * intensity * dt);
        }
        if previous > self.packed_snow {
            let wear = (previous - self.packed_snow) as f32;
            for coat in &mut self.contact_snow {
                *coat = (*coat - Vec4::splat(wear)).max(Vec4::ZERO);
            }
        }
        if picked_up > 0. {
            // The skis retain the snow at the start of the fall. Limit both
            // pickup and supply so repeated impacts cannot pack a full coat
            // on ice. A harder patch must not strip a previous powder coat.
            let supply = |surface| match surface {
                SurfaceKind::Powder | SurfaceKind::Hoar => 1.,
                SurfaceKind::Wet => 0.75,
                SurfaceKind::Groomed | SurfaceKind::WindPack => 0.48,
                SurfaceKind::Crust => 0.32,
                SurfaceKind::Ice => 0.14,
                SurfaceKind::Rock => 0.,
            };
            let [l, r] = &snapshot.skis;
            let available = 0.5 * (supply(l.surface) + supply(r.surface));
            let added = (picked_up * available).min((available - self.packed_snow).max(0.));
            self.packed_snow += added;
            self.snow_cling = (self.snow_cling + added).min(1.);
            for (coat, amount) in self.contact_snow.iter_mut().zip(pressed) {
                let limit = Vec4::splat(available as f32);
                *coat += (amount * limit).min((limit - *coat).max(Vec4::ZERO));
            }
        }
        self.snow_cling = self.snow_cling.max(self.packed_snow);
    }

    fn solve_skiing_pose(
        &mut self,
        snapshot: &Snapshot,
        view: &AnimView<'_>,
        dt: f64,
        raw_boot_d: f64,
        raw_boot_y: f64,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        let t = snapshot.time;
        let speed = snapshot.velocity.length();
        let blend = smoothstep(0., 1., self.ragdoll_blend);
        let rise = if self.at_pin { blend } else { 0. };
        let fall = blend - rise;
        if self.has_poles() {
            self.update_pole_plant_triggers(snapshot, dt, speed, snapshot.control.tuck);
        }
        let rag = &self.last_ragdoll;
        let relative =
            |a: RagdollBone, b: RagdollBone| rag[a as usize].q.conjugate() * rag[b as usize].q;
        let lim = self.skeleton.limits;
        // Holding on to go fast tucks a skier on the snow. A trick in the air has its
        // own way to be small.
        let tuck = snapshot.control.tuck.clamp(0.0, 1.0) * (1. - self.flight.turning());
        let effort = snapshot.control.effort.clamp(0.0, 1.0);

        let total_load = (snapshot.skis[0].load + snapshot.skis[1].load).max(0.0);
        let avg_hardness = 0.5 * (snapshot.skis[0].hardness + snapshot.skis[1].hardness);
        let avg_sink = 0.5 * (snapshot.skis[0].sinkage + snapshot.skis[1].sinkage);
        let avg_edge = 0.5 * (self.edges[0] + self.edges[1]);
        // Undo ski roll to measure inclination relative to the slope, even
        // when traversing. The render contract only publishes wanted edge,
        // so reserve the last part of that angle for knee angulation.
        // A loose ski can be anywhere, including on its back. With both
        // boots free, take the slope directly from the snow under the body.
        let snow_up = snapshot
            .skis
            .iter()
            .filter(|ski| ski.attached)
            .map(|ski| ski.pose.q * DQuat::from_rotation_z(-ski.edge_angle) * DVec3::Y)
            .sum::<DVec3>()
            .try_normalize()
            .unwrap_or_else(|| normal(view.ground, snapshot.pelvis.p));
        let across = snow_up
            .cross(snapshot.pelvis.forward())
            .normalize_or(snapshot.pelvis.left());
        let stance = snapshot.pelvis.p - (snapshot.boots[0].p + snapshot.boots[1].p) * 0.5;
        let lean = (-stance.dot(across)).atan2(stance.dot(snow_up));
        let balance = ((lean - 0.75 * snapshot.control.edge_target) / 0.5).clamp(-1., 1.);
        let turn = (0.55 * avg_edge + 0.45 * lean).clamp(-1., 1.);
        // Edges and lean over the snow say nothing in the air. There a skier
        // falls to the side that is lower.
        let flight = self.flight;
        let tip = -snapshot.pelvis.left().y.clamp(-1., 1.) * flight.fight;
        let balance = balance + (tip - balance) * flight.aloft;
        let turn = turn * (1. - flight.aloft);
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

        let breath = (self.breath_phase * core::f64::consts::TAU).sin();

        // --- 1. TALL CRUISING STANCE, BUMP SUSPENSION & LANDING COMPRESSION ---
        let [hips_down, hips_back, hips_turn] = flight.hips();
        let folded = flight.chest();
        let max_leg_len = self.skeleton.thigh_len + self.skeleton.shank_len;
        // A held extension should still straighten the knees after the
        // cruise baseline catches up. Only use the remaining soft reach.
        let [left, right] = snapshot.control.leg_extension;
        let tall = smoothstep(0.62, 0.93, (left + right) * 0.5);
        let cruise = self.tuning.cruise_leg_ratio;
        let spare = (self.tuning.leg_soft_ratio - cruise).max(0.);
        let cruise_target_d = max_leg_len * (cruise + tall * spare);

        // Slowly adapt the cruising baseline (tau = 0.75 s) so fast +/-8 cm bumps pass
        // straight through into knee/hip flexion rather than getting cancelled out!
        let base_alpha = 1.0 - (-dt / 0.75).exp();
        self.cruise_base_leg_d += (raw_boot_d - self.cruise_base_leg_d) * base_alpha;

        // Tall, relaxed cruising lift keeps knees softly bent (~25..40 deg) instead of a squat,
        // and fades cleanly out when tucking or leaning deep into a carve.
        let carve_crouch = smoothstep(0., 0.65, turn.abs());
        let upright_factor =
            (1.0 - tuck) * (1.0 - 0.85 * carve_crouch) * slide::upright(&snapshot.grind);
        let cruise_lift = if snapshot.mode == SkierMode::Crashed {
            0.0
        } else {
            (cruise_target_d - self.cruise_base_leg_d).clamp(0.0, 0.14)
                * upright_factor
                * flight.tall()
        };

        // Detect bump motion of boots relative to pelvis for hip hike & upper-body lag.
        let base_pelvis_q = snapshot.pelvis.q.normalize();
        let pelvis_up = base_pelvis_q * DVec3::Y;
        let boot_diff_y = (snapshot.boots[0].p - snapshot.boots[1].p).dot(pelvis_up);
        let boot_bump_vel = ((raw_boot_y - self.prev_boot_mean_y) / dt).clamp(-4.0, 4.0);
        self.prev_boot_mean_y = raw_boot_y;

        // Asymmetric uneven snow hikes the pelvis toward the higher ski (+Z roll raises +X left hip).
        let target_hip_hike = (boot_diff_y * self.tuning.bump_hip_roll_gain
            + 0.42 * turn * (1. - tuck))
            .clamp(-0.22, 0.22);
        self.hip_hike_roll.step(target_hip_hike, 18.0, 1.0, dt);

        // The shoulders load the poles first. The knees give under the
        // push, then open through the recovery even if the stroke stops.
        let equipped = self.has_poles();
        let stroke = if equipped {
            snapshot.control.stroke
        } else {
            0.
        };
        let press = smoothstep(0., 0.48, stroke) * (1. - smoothstep(0.55, 1.18, stroke));
        self.push_dip
            .step(press * 0.035 * self.skeleton.scale, 28., 1., dt);

        // Pelvis absorbs landing compression monotonically (single follow-through, zero bounce)
        // plus subtle upward bump lift when both boots rise over a bump.
        let bump_pelvis_follow = ((raw_boot_d - self.cruise_base_leg_d) * -0.18).clamp(-0.04, 0.04);
        let pelvis_y_offset = cruise_lift + bump_pelvis_follow - self.landing_dip.pos + shake_y
            - self.push_dip.pos
            - 0.045 * tuck
            - 0.055 * carve_crouch * (1. - tuck)
            - hips_down;

        // Subtle torso & head natural vertical/pitch lag behind rapid boot bumps and landings.
        let lag_target_y = (pelvis_y_offset - boot_bump_vel * 0.018).clamp(-0.38, 0.16);
        let lag_w = self.tuning.torso_lag_omega.max(2.0);
        if self.spine.is_none() && speed == 0. {
            // A skier already at rest has no bump to absorb.
            self.torso_y_lag = DampedSpring1::new(lag_target_y);
            self.head_y_lag = self.torso_y_lag;
        }
        self.torso_y_lag.step(lag_target_y, lag_w, 1.04, dt);
        self.head_y_lag
            .step(self.torso_y_lag.pos, lag_w * 0.85, 1.05, dt);

        // When legs compress over a bump or landing, upper torso folds forward slightly with lag.
        let bump_compress = (self.cruise_base_leg_d - raw_boot_d).max(0.0);
        let desired_torso_pitch_lag =
            (bump_compress * 1.15 + self.landing_torso_follow.pos * 0.95).clamp(0.0, 0.45);
        self.torso_pitch_lag
            .step(desired_torso_pitch_lag, lag_w * 0.85, 1.05, dt);

        let pelvis_q = (base_pelvis_q
            * DQuat::from_rotation_y(hips_turn)
            * DQuat::from_rotation_z(self.hip_hike_roll.pos))
        .normalize();
        let mut pelvis_p = snapshot.pelvis.p
            + base_pelvis_q
                * DVec3::new(shake_x, pelvis_y_offset, -0.045 * carve_crouch - hips_back);

        // On a steep descent the cruise lift can leave both knees behind
        // the cuffs. Bring the hips back over the boots along the snow,
        // leaving room for a deliberate shift onto the tails.
        let scale = self.skeleton.scale;
        let forward = across.cross(snow_up);
        let speed_along = snapshot.velocity.dot(forward);
        let on_snow = if snapshot.mode == SkierMode::Skiing {
            (1. - flight.aloft) * slide::upright(&snapshot.grind)
        } else {
            0.
        };
        // Use the pitch of the face, even when traversing across it.
        let steep = smoothstep(0.91, 0.66, snow_up.y) * smoothstep(1.5, 4., speed_along);
        let path = base_pelvis_q.conjugate() * snapshot.velocity.normalize_or_zero();
        let backing = smoothstep(0.5, 0.85, -path.z) * smoothstep(2., 6., -speed_along);
        // In switch allow the hips farther down the hill, but don't let
        // both boots get so far uphill that dropping the hips can't help.
        let back = -stance.dot(forward) / scale + 0.08 * snapshot.control.stance;
        let shift = (back - 0.20).clamp(0., 0.15) * steep + (back - 0.40).clamp(0., 0.12) * backing;
        self.hips_forward.step(shift * on_snow, 18., 1., dt);
        pelvis_p += forward * (scale * self.hips_forward.pos);

        // Riding switch often loads one straight leg for a whole arc.
        // Keep about 25 degrees of flex unless asked to stand tall. A
        // change of shoulder alone shouldn't make the knees straighten.
        let extend = smoothstep(0.1, 0.85, -snapshot.control.draw);
        self.switch_flex
            .step(backing * on_snow * (1. - extend), 18., 1., dt);

        let hip_local = [
            self.skeleton.local_offset(Bone::Pelvis, Bone::ThighL),
            self.skeleton.local_offset(Bone::Pelvis, Bone::ThighR),
        ];
        let mut boot_poses = [
            RigidTransform::new(snapshot.boots[0].p, snapshot.boots[0].q),
            RigidTransform::new(snapshot.boots[1].p, snapshot.boots[1].q),
        ];
        self.gather.ankles(snapshot, &mut boot_poses);
        self.trunk.steer(snapshot, &mut boot_poses, self.binding);

        // A tail-first landing can roll the skis onto the opposite edges
        // while the crash solver is fitting the ankles. Limit that turn
        // at the binding target, before aiming either knee. The whole
        // attached ski follows the cuff, with no change to its pivot.
        let rate = if let Some(turn) = self.trunk.turn_rate(snapshot.rise) {
            Some(turn)
        } else if flight.aloft > 0.1 && snapshot.mode != SkierMode::Airborne {
            Some(15.)
        } else {
            None
        };
        for (i, boot) in boot_poses.iter_mut().enumerate() {
            if snapshot.skis[i].attached
                && let Some(rate) = rate
                && let Some(last) = self.binding[i]
            {
                let angle = last.angle_between(boot.q);
                let turn = rate * dt;
                if angle > turn {
                    boot.q = last.slerp(boot.q, turn / angle);
                }
            }
        }

        self.trunk.snow.feet(snapshot, &mut boot_poses, self.skis);

        // Minimum pelvis drop with C2 soft extension so knees never pop and boots
        // lock exactly to snapshot.boots.
        let drop_offset = pelvis_soft_drop(
            pelvis_p,
            pelvis_q,
            hip_local,
            [boot_poses[0].p, boot_poses[1].p],
            max_leg_len * (1. - 0.024 * self.switch_flex.pos),
            self.tuning.leg_soft_ratio,
        );
        pelvis_p += drop_offset;

        // Landing compression, the tuck and a grab can all ask for the
        // same last few centimetres of travel. Leave space for the folded
        // shank. A shin below the shoulders needs a little more room to
        // clear the visor. Out in front the boot can come up for a grab.
        let up = pelvis_q * DVec3::Y;
        let space = [0, 1].map(|i| {
            let ankle =
                (pelvis_q.conjugate() * (boot_poses[i].p - pelvis_p) - hip_local[i]) / scale;
            let depth = 0.30
                - 0.04 * smoothstep(0.08, 0.37, ankle.z)
                - 0.16 * smoothstep(0.40, 0.68, ankle.z);
            (ankle.y + depth).max(0.) * scale * (1. - fall)
        });
        // On snow, ease off the crouch. In flight trim only the offending
        // leg's lift, leaving the other leg and the flight path alone.
        let lift = space[0].max(space[1]) * (1. - flight.hanging());
        pelvis_p += up * lift;
        for i in 0..2 {
            boot_poses[i].p -= up * (space[i] - lift).max(0.);
        }

        let physical = RigidTransform::new(snapshot.pelvis.p, base_pelvis_q);
        let mut skiing = RigidTransform::new(pelvis_p, pelvis_q);
        if snapshot.mode == SkierMode::Crashed {
            // Keep following the moving pelvis during impact. Fade out
            // the last skiing correction rather than dropping it in one frame.
            skiing = physical.compose(self.ski_offset);
        } else {
            let ankle = (boot_poses[0].p + boot_poses[1].p) * 0.5;
            let crouch = ankle + pelvis_q * DVec3::new(0., 0.55, -0.17);
            skiing.p = skiing.p.lerp(crouch, rise);
            self.ski_offset = physical.inverse().compose(skiing);
        }
        let fallen = rag[RagdollBone::Pelvis as usize];
        // Follow the fitted hips throughout the fall. Ease into a soft
        // knee as the bindings seat, before the downhill leg runs out of
        // reach. Let the skiing stance take over as the weight settles.
        let mut pelvis_tf = blend_rigid(skiing, RigidTransform::new(physical.p, fallen.q), fall);
        let loaded = if snapshot.mode == SkierMode::Crashed {
            firn_sim::crash::Ragdoll::seating(snapshot.rise)
        } else {
            smoothstep(0.5, 1., fall)
        };
        if loaded > 0. {
            pelvis_tf.p += loaded
                * pelvis_soft_drop(
                    pelvis_tf.p,
                    pelvis_tf.q,
                    hip_local,
                    boot_poses.map(|boot| boot.p),
                    max_leg_len * 0.95,
                    self.tuning.leg_soft_ratio,
                );
        }
        self.trunk.snow.back(
            &mut pelvis_tf,
            rag[RagdollBone::Chest as usize].q,
            self.cloth.pack,
        );
        let pelvis_q = pelvis_tf.q;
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
            let edge = self.edges[side_idx];
            let turn_drive = (-edge * self.tuning.knee_turn_drive).clamp(-0.38, 0.38);
            let turn_drive = turn_drive * (1. - flight.aloft);
            let natural_out = sign * 0.05;
            // In the air the whole leg turns with the ski.
            let square = 0.28 * (1. - flight.aloft);
            let knee_pole = (boot_fwd * (1. - square)
                + pelvis_fwd * square
                + boot_left * (turn_drive + natural_out))
                .normalize_or_zero();
            // A tipped ski can point straight along (or back through)
            // the leg. Keep a forward knee plane as its projection fades.
            let across = pelvis_q * DVec3::X;
            let leg = (boot_tf.p - hip_p).normalize_or(-up);
            let hinge = leg.cross(across).normalize_or(pelvis_fwd);
            let steer = smoothstep(0.12, 0.65, hinge.dot(knee_pole));
            let knee_pole = (hinge + across * natural_out).lerp(knee_pole, steer);

            let (thigh, shank) = if side_idx == 0 {
                (RagdollBone::ThighL, RagdollBone::ShankL)
            } else {
                (RagdollBone::ThighR, RagdollBone::ShankR)
            };
            // In a fall the knee points where the fall has bent it.
            let bent = rag[thigh as usize].q * DVec3::Z;
            let knee_pole = knee_pole.lerp(bent, fall).normalize_or(boot_fwd);

            let sol = solve_two_bone(
                hip_p,
                boot_tf.p,
                knee_pole,
                self.skeleton.thigh_len,
                self.skeleton.shank_len,
                1.0,
                true,
            );

            let loose = if snapshot.skis[side_idx].attached {
                0.
            } else {
                fall * (1. - firn_sim::crash::Ragdoll::lining_up(snapshot.rise))
            };
            let hip = (pelvis_q.conjugate() * sol.upper_q)
                .slerp(relative(RagdollBone::Pelvis, thigh), loose);
            let upper = pelvis_q * socket(hip, true, lim);
            let folded = hinge_bend_angle(rag[thigh as usize].q, rag[shank as usize].q);
            let knee = (sol.bend_angle + loose * (folded - sol.bend_angle))
                .clamp(lim.knee_flex.0, lim.knee_flex.1);
            let mut lower = upper * DQuat::from_rotation_x(knee);
            let mid = hip_p - upper * DVec3::Y * self.skeleton.thigh_len;
            if snapshot.mode == SkierMode::Crashed {
                let pull = if snapshot.skis[side_idx].attached {
                    self.trunk.fold(side_idx, lower, snapshot.rise)
                } else if loose > 0. {
                    let foot = mid - lower * DVec3::Y * self.skeleton.shank_len;
                    // Without a supporting ski the feet are free to
                    // trail during the roll. Bring them in to stand up.
                    self.trunk.draw_in(
                        foot - pelvis_p,
                        lower,
                        snapshot.rise,
                        snapshot.skis[1 - side_idx].attached,
                    ) * loose
                } else {
                    0.
                };
                if pull > 0. {
                    lower = upper * DQuat::from_rotation_x((knee + pull).min(lim.knee_flex.1));
                }
            }
            let ankle = mid - lower * DVec3::Y * self.skeleton.shank_len;
            world[b_thigh.idx()] = RigidTransform::new(hip_p, upper);
            world[b_shank.idx()] = RigidTransform::new(mid, lower);
            // Reachable targets lock exactly. For contradictory inputs keep
            // the leg connected instead of stretching the mesh to a stray ski.
            // After flexion is limited, let a free ski follow the shin at
            // the limit of the boot cuff. The snow dictates pitch on landing.
            let shin = (boot_tf.q.conjugate() * lower) * DVec3::Y;
            let pitch = shin.z.atan2(shin.y);
            let limit = self.tuning.flight.ankle[0];
            let flex = (pitch - pitch.clamp(-limit, limit)) * flight.hanging();
            let boot_q = boot_tf.q * DQuat::from_rotation_x(flex);
            world[b_boot.idx()] = RigidTransform::new(ankle, boot_q.slerp(lower, loose));
            self.trunk.snow.free_foot(world, side_idx, loose, lim, dt);
            self.binding[side_idx] = snapshot.skis[side_idx].attached.then_some(boot_tf.q);
        }
        if snapshot.mode == SkierMode::Skiing && snapshot.skis.iter().all(|s| s.attached) {
            let shape = SkiShape::preset(self.skis);
            let bones = [Bone::BootL, Bone::BootR];
            let mut feet = bones.map(|b| world[b.idx()]);
            clear::shovels(
                &mut feet,
                snow_up,
                shape.tip(),
                2. * shape.half_width(shape.wide_tip),
            );
            for (bone, foot) in bones.into_iter().zip(feet) {
                world[bone.idx()] = foot;
            }
        }
        clear::knees(world, lim);

        // Blend in joint space before projecting limits. World-space blends
        // between two folded poses can shorten bones or reverse hinges.
        // Match the chest centre as well as its orientation. The physical
        // upper body is a single hinged mass. A curved spine carries less
        // forward pitch at the shoulders to leave room for the neck.
        let chest = snapshot.pelvis.inv_point(snapshot.upper.p);
        let chest_pitch = chest.z.atan2(chest.y).clamp(-0.3, 0.65);
        // Keep the deliberate fore-aft shift visible through the posture
        // correction that normally holds the shoulders upright.
        let ready = (0.025 + 0.12 * snapshot.control.stance - 0.92 * chest_pitch) * (1. - tuck);
        // Look back over one shoulder while travelling tails first. Ease
        // the chest into the look and keep the eyes free for the landing.
        const LOOK_SPEED: f64 = 1.2;
        if speed < LOOK_SPEED || path.z > -0.18 || snapshot.trick.on {
            self.shoulder = 0.;
        } else if self.shoulder == 0. && path.z < -0.52 {
            let looking = self.head_local_q.map_or(0., |q| (q * DVec3::Z).x);
            self.shoulder = if looking.abs() > 0.2 { looking } else { path.x }.signum();
        }
        // Look into the turn, or downhill on a traverse. A clear sideways
        // slide takes priority. Wait for a sustained change and let the
        // chest finish opening before considering the other side again.
        let toward = if path.x.abs() > 0.30 {
            path.x
        } else if avg_edge.abs() > 0.18 {
            -turn
        } else {
            -across.y
        };
        if on_snow > 0.9
            && speed > 3.
            && path.z < -0.55
            && self.shoulder_turn * self.shoulder > 0.7
            && toward * self.shoulder < -0.23
        {
            self.other_side_secs += dt;
            // An edge matching the steering input confirms the new turn
            // sooner than the changing weight on a skating ski.
            let steering = avg_edge * snapshot.control.stick > 0.12;
            let hold = if steering { 0.18 } else { 0.36 };
            if self.other_side_secs >= hold {
                self.shoulder = -self.shoulder;
                self.other_side_secs = 0.;
            }
        } else {
            self.other_side_secs = 0.;
        }
        self.shoulder = slide::over(&snapshot.grind, self.shoulder, path);
        let turn_back = self.shoulder * smoothstep(0.18, 0.9, -path.z);
        let reach = (turn_back - self.shoulder_turn) * (1. - (-dt * 9.).exp());
        self.shoulder_turn += reach.clamp(-4. * dt, 4. * dt);
        // Open the shoulders further on snow to see past the leading
        // hip. Leave the airborne look and rail balance to their poses.
        let over_shoulder =
            self.shoulder_turn * (1. - fall) * (1. - snapshot.grind.stance) * (1. - tuck);
        let switch = over_shoulder * (1. - flight.aloft);
        let open = switch.abs();
        // Hinge over the knees as the hands come up. The helmet view
        // already brings the gloves forward to meet the line of sight.
        let fold = tuck * (1. - flight.aloft) * (1. - self.worn);
        // On a steep traverse the uphill shoulder can be only a forearm
        // above the snow. Stay over the downhill ski through a slow slip.
        let bank = if snapshot.mode == SkierMode::Skiing {
            smoothstep(0.22, 0.72, across.y.abs())
                * (1. - smoothstep(1.8, 5.8, speed))
                * (1. - flight.aloft)
                * (1. - fall)
                * (1. - tuck)
        } else {
            0.
        };
        let rest_on_edge = bank * (1. - smoothstep(0., 0.20, stroke));
        let posture = DVec3::new(
            ready
                + rise * 0.35
                + press * 0.21
                + tuck * (0.42 - 0.65 * chest_pitch)
                + 0.38 * fold
                + self.torso_pitch_lag.pos
                + folded.x
                + breath * 0.012,
            folded.y + self.shoulder_turn * 0.52 + switch * 0.20
                - upright_factor * 0.034 * (t * 2.1).sin() * (1. - flight.aloft),
            folded.z - self.hip_hike_roll.pos * 0.65 + 0.20 * across.y * rest_on_edge,
        ) + self.guard.chest() * (1. - flight.aloft);
        let delta = (skiing.q.conjugate() * snapshot.upper.q)
            .slerp(relative(RagdollBone::Pelvis, RagdollBone::Chest), fall);
        let spine = Spine::new(delta, posture * (1. - fall), lim).after(
            self.spine,
            dt,
            snapshot.mode != SkierMode::Crashed && fall == 0.,
        );
        self.spine = Some(spine);
        let spine_lag_dy = ((self.torso_y_lag.pos - pelvis_y_offset) * 0.35).clamp(-0.022, 0.022);
        let mut parent = Bone::Pelvis;
        for (i, child) in [Bone::Spine1, Bone::Spine2, Bone::Spine3]
            .into_iter()
            .enumerate()
        {
            let mut offset = self.skeleton.local_offset(parent, child);
            if i == 0 {
                offset.y += spine_lag_dy * (1. - fall);
            }
            let p = world[parent.idx()].point(offset);
            world[child.idx()] =
                RigidTransform::new(p, pelvis_q * spine.rotation((i + 1) as f64 / 3.));
            parent = child;
        }

        if fall > 0. {
            // The collision rig puts its shoulder sockets higher than the
            // jacket's bind pose. Match their midpoint so both elbows press
            // the same snow as the solver. Spread the difference up the back
            // and keep the hips pinned to the pelvis through the blend.
            let chest = rag[RagdollBone::Chest as usize];
            let socket_y = self.skeleton.local_offset(Bone::Spine3, Bone::ClavicleL).y
                + self
                    .skeleton
                    .local_offset(Bone::ClavicleL, Bone::UpperArmL)
                    .y;
            let back = world[Bone::Spine3.idx()];
            let target = (chest.p - fallen.p + chest.q * DVec3::Y * 0.095) * scale;
            let actual = back.p - pelvis_tf.p + back.q * DVec3::Y * socket_y;
            let reach = (target - actual).clamp_length_max(0.105) * fall;
            for (i, b) in [Bone::Spine1, Bone::Spine2, Bone::Spine3]
                .into_iter()
                .enumerate()
            {
                world[b.idx()].p += reach * ((i + 1) as f64 / 3.);
            }
        }
        let spine3_tf = world[Bone::Spine3.idx()];
        world[Bone::Pack.idx()] =
            spine3_tf.compose(self.skeleton.local_bind(Bone::Spine3, Bone::Pack));

        // --- 3. HEAD & NECK (look ahead ~1 s, glance into next turn, big-landing shake-off) ---
        let neck_p = spine3_tf.point(self.skeleton.local_offset(Bone::Spine3, Bone::Neck));
        let approx_head_p =
            neck_p + spine3_tf.q * self.skeleton.local_offset(Bone::Neck, Bone::Head);

        // Personality 1: glance into the upcoming turn just before edge change, plus turn look-in.
        let edge_t = snapshot.control.edge_target;
        let desired_glance = if view.look_ahead.is_some() {
            0.0
        } else if edge_t * self.edge_rate < -0.04 {
            let t_to_zero = (-edge_t / self.edge_rate).clamp(0.0, 2.0);
            if t_to_zero < 0.45 {
                // Turning right (edge > 0) ending -> next turn is LEFT (+yaw).
                let next_sign = if edge_t > 0.0 { 1.0 } else { -1.0 };
                let urgency = 1.0 - (t_to_zero / 0.45);
                next_sign * self.tuning.turn_glance_rad * (0.55 + 0.45 * urgency)
            } else {
                // Mid-turn look-in toward active carve apex (right turn => -yaw).
                (-edge_t * 0.24).clamp(-0.22, 0.22)
            }
        } else {
            (-edge_t * 0.24).clamp(-0.22, 0.22)
        };
        self.glance_yaw.step(desired_glance, 11.0, 1.0, dt);

        // Personality 2: small crisp head shake-off after a big landing.
        let (shakeoff_yaw, shakeoff_roll, hand_shakeoff) = if self.shakeoff_active {
            let u = (self.shakeoff_elapsed / 0.62).clamp(0.0, 1.0);
            let env = (PI * u).sin().powi(2) * self.shakeoff_amp;
            let osc = (u * 2.0 * core::f64::consts::TAU).sin();
            (0.16 * env * osc, 0.05 * env * osc, 0.045 * env * osc)
        } else {
            (0.0, 0.0, 0.0)
        };

        let look_target = if let Some(target) = view.look_ahead {
            target
        } else if let Some(target) = flight.gaze(approx_head_p, snapshot.velocity) {
            target
        } else if speed > LOOK_SPEED {
            let vel_dir = snapshot.velocity / speed;
            approx_head_p + vel_dir * (speed * self.tuning.look_ahead_secs).max(6.0)
        } else {
            approx_head_p + (spine3_tf.q * DVec3::Z) * 10.0
        };

        let gaze = slide::gaze(&snapshot.grind, look_target - approx_head_p, approx_head_p);
        let mut look_dir = gaze.normalize_or(spine3_tf.q * DVec3::Z);
        if view.look_ahead.is_none() {
            // Turn the gaze in world space so a glance doesn't bank the goggles.
            // In the air the eyes go all the way down to the landing.
            look_dir.y *= 0.60 + 0.40 * flight.aloft;
            look_dir = DQuat::from_rotation_y(self.glance_yaw.pos) * look_dir.normalize();
        }
        let horizon_up = if look_dir.y.abs() > 0.999 {
            DVec3::Z
        } else {
            DVec3::Y.lerp(spine3_tf.q * DVec3::Y, flight.over())
        };
        let desired_head_world_q = look_rotation(look_dir, horizon_up);
        let mut desired_head_local = spine3_tf.q.conjugate() * desired_head_world_q;
        if desired_head_local.w < 0.0 {
            desired_head_local = -desired_head_local;
        }
        let (mut hp, mut hy, mut hr) = quat_to_yxz_pitch_yaw_roll(desired_head_local);
        if self.shoulder != 0. && view.look_ahead.is_none() {
            hy = self.shoulder * hy.abs();
        }
        // Add turn-glance & big-landing shake-off + subtle bump pitch stabilization.
        let head_bump_pitch =
            ((self.head_y_lag.pos - self.torso_y_lag.pos) * 0.6).clamp(-0.10, 0.10);
        hp += head_bump_pitch;
        hy += shakeoff_yaw;
        hr += shakeoff_roll;

        // A glance left over from braking can pick the wrong shoulder
        // when starting backwards. At walking pace centre the gaze first,
        // then let the head follow the shoulders into the traverse.
        let yaw_limit = if view.look_ahead.is_none()
            && snapshot.mode == SkierMode::Skiing
            && snapshot.grind.stance == 0.
        {
            let backing = smoothstep(0.18, 0.52, -path.z);
            // Let a slow skier look back once the shoulders open.
            let ready = smoothstep(LOOK_SPEED, 1.8, speed).max(smoothstep(0.60, 0.90, open));
            lim.head_yaw * (1. - backing * (1. - ready))
        } else {
            lim.head_yaw
        };
        let clamped_head_local = yxz_to_quat(
            hp.clamp(lim.head_pitch.0, lim.head_pitch.1),
            hy.clamp(-yaw_limit, yaw_limit),
            hr.clamp(-lim.head_roll, lim.head_roll),
        );

        // Start with the eyes on the path. Easing out of the bind pose
        // would nod the head and pull the hair off the hood at spawn.
        let gaze = self.head_local_q.get_or_insert(clamped_head_local);
        let head_alpha = 1.0 - (-dt / self.tuning.head_smooth_tau.max(0.01)).exp();
        if gaze.dot(clamped_head_local) < 0.0 {
            *gaze = -*gaze;
        }
        // A change of gaze across the landing or the edge of a spin
        // takes time even when the target itself has jumped.
        let arc = 2. * gaze.dot(clamped_head_local).clamp(0., 1.).acos();
        let quick = 6.0 + 6.0 * slide::share(&snapshot.grind);
        let head_alpha = head_alpha.min(quick * dt / arc.max(1e-6));
        *gaze = gaze.slerp(clamped_head_local, head_alpha).normalize();

        let blended = gaze.slerp(relative(RagdollBone::Chest, RagdollBone::Head), fall);
        let (pitch, yaw, roll) = quat_to_yxz_pitch_yaw_roll(blended);
        let head = yxz_to_quat(
            pitch.clamp(lim.head_pitch.0, lim.head_pitch.1),
            yaw.clamp(-lim.head_yaw, lim.head_yaw),
            roll.clamp(-lim.head_roll, lim.head_roll),
        );
        let neck_local_q = DQuat::IDENTITY.slerp(head, 0.40).normalize();
        let head_rel_q = neck_local_q.conjugate() * head;
        let neck_tf = RigidTransform::new(neck_p, spine3_tf.q * neck_local_q);
        let head_p = neck_tf.point(self.skeleton.local_offset(Bone::Neck, Bone::Head));
        let head_tf = RigidTransform::new(head_p, neck_tf.q * head_rel_q);
        world[Bone::Neck.idx()] = neck_tf;
        world[Bone::Head.idx()] = head_tf;

        // With the head and feet fitted, turn through the gap and then
        // let the hands reach from the new shoulder positions.
        let size = Dimensions {
            scale: self.skeleton.scale,
            pack: self.cloth.pack,
        };
        self.trunk
            .settle(snapshot, world, self.skis, size, view.ground, dt);
        let spine3_tf = world[Bone::Spine3.idx()];

        // --- 4. ARMS IK & POLES ---
        let carve_depth = smoothstep(0., 0.55, turn.abs()) * (1. - tuck);
        let skiing = snapshot.mode == SkierMode::Skiing;
        let free = if !equipped && (skiing || snapshot.mode == SkierMode::Airborne) {
            flight.free_hands() * (1. - snapshot.grind.stance) * (1. - open)
        } else {
            0.
        };
        // Helmet reaches farther forward, nearly along the shafts.
        // Ease the roll and lower the baskets together so the fingers
        // don't fold back over the cuffs. On steep pitches the grips
        // need more height to stay above the elbows.
        let helmet_tuck = if skiing && equipped {
            self.worn * (1. - open) * smoothstep(0.30, 1., tuck) * snow_up.y.powi(2)
        } else {
            0.
        };
        let loose = free * (1. - tuck);
        let tucked = free * tuck;
        // Effort can fall away in one tick as a ski unloads. Let the
        // elbows spread and settle at the same rate as the gloves.
        let flail = smoothstep(0.35, 1., effort) * balance.abs() * (1. - flight.aloft);
        self.elbow_flare
            .step(flail, self.tuning.hand_spring_omega, 1., dt);
        let arm_bump_lag_y = ((self.torso_y_lag.pos - pelvis_y_offset) * 0.85).clamp(-0.08, 0.08);

        // The grip and the shaft need different allowances. The skier
        // can hold a hand against the chest while the pole goes outside.
        let [trunk, thigh] = (self.tuning.flight.clear).map(|v| v * self.skeleton.scale);
        let at = |bone: Bone| world[bone.idx()].p;
        let body = [
            (Bone::Pelvis, Bone::Spine2, trunk),
            (Bone::Spine2, Bone::Neck, trunk),
            (Bone::ThighL, Bone::ShankL, thigh),
            (Bone::ThighR, Bone::ShankR, thigh),
        ]
        .map(|(from, to, thick)| Thick {
            from: at(from),
            to: at(to),
            thick,
        });
        let room = self.skeleton.scale * (1. + 0.2 * self.skeleton.girth);
        let mut shaft = [
            body[0],
            body[1],
            body[2],
            body[3],
            Thick {
                from: at(Bone::ShankL),
                to: at(Bone::BootL),
                thick: 0.115 * room,
            },
            Thick {
                from: at(Bone::ShankR),
                to: at(Bone::BootR),
                thick: 0.115 * room,
            },
        ];
        for trunk in &mut shaft[..2] {
            trunk.thick = 0.234 * room;
        }

        // In a spin the tucked legs sweep across the shaft faster than
        // the wrist can follow. Leave a little lead at the knee and cuff.
        for part in &mut shaft[2..] {
            part.thick += 0.036 * room * flight.aloft;
        }

        // Only visible, attached skis reach into the path of a swinging
        // pole. A released ski has its own path back to the binding.
        let mut obstacles = [shaft[0]; 8];
        let mut count = 0;
        if snapshot.mode == SkierMode::Crashed {
            count = shaft.len();
            obstacles[..count].copy_from_slice(&shaft);
            for ski in self.trunk.bases.iter().flatten() {
                obstacles[count] = *ski;
                count += 1;
            }
        }

        let cuffs = [shaft[4], shaft[5]].map(|part| Thick {
            thick: part.thick + 0.05 * room,
            ..part
        });

        let mut shortfall = [None; 2];
        // When lying on one side, seat the lower arm first. The other
        // glove can then come to rest beside the fitted sleeve.
        let mut sides = [(0usize, 1.0f64), (1usize, -1.0f64)];
        let side_on = if !equipped && snapshot.mode == SkierMode::Crashed {
            (spine3_tf.q * DVec3::X).dot(self.trunk.snow.up)
        } else {
            0.
        };
        if side_on > 0. {
            sides.reverse();
        }
        let mut brace = None;
        for (side_idx, sign) in sides {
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

            // Start opening the loaded arm before the pole drags. The
            // grip has to clear the shin through the end of a hard stop.
            let drag = if skiing && equipped {
                smoothstep(6., 25., -sign * snapshot.control.pole)
            } else {
                0.
            };

            // Keep the elbows bent when a bank, soft snow and a balance
            // correction all ask the same arm to reach out at once.
            let lead = sign * (0.011 * (t * 2.1).sin() + 0.045 * turn);
            let reach = (-sign * balance).max(0.);
            let mut local_target = DVec3::new(
                sign * (0.35 + 0.07 * (reach + drag)),
                -0.289 + 0.075 * sign * balance,
                0.365 + lead,
            );
            // At rest, bring the hands back over the pole tips and soften
            // the elbows. Release into the downhill stance as we push off.
            let rest = (1. - smoothstep(0.3, 3.2, speed)) * (1. - flight.aloft);
            local_target +=
                DVec3::new(-sign * 0.025, 0.055 + sign * 0.015, -0.067 + sign * 0.022) * rest;
            let high_side = sign * across.y > 0.;
            let uphill = if high_side { rest_on_edge } else { 0. };
            local_target += DVec3::new(-sign * 0.055, 0., 0.10) * uphill;

            // Natural inertia lag over bumps and landing absorption follow-through.
            local_target.y += arm_bump_lag_y;
            let land_arm = (self.landing_torso_follow.pos / 0.35).clamp(0.0, 1.0);
            if land_arm > 0.01 {
                local_target += DVec3::new(sign * 0.14, -0.06, 0.04) * land_arm;
            }

            // Powder: hands wider and higher for balance in deep snow.
            local_target += DVec3::new(sign * 0.045, 0.045, -0.024) * powder_factor;

            // Open the elbows a little and let the outside hand lead.
            if sign * turn < 0. {
                local_target += DVec3::new(sign * 0.025, 0.025, 0.015) * carve_depth;
            } else {
                local_target += DVec3::new(sign * 0.025, 0.05, 0.025) * carve_depth;
            }

            // Subtle next-turn hand prep matching the head glance.
            local_target.z += (self.glance_yaw.pos * sign * 0.12).clamp(-0.04, 0.05);

            // In switch let the leading glove follow the look over
            // the shoulder while the other one stays out for balance.
            let look = self.shoulder_turn * sign;
            local_target.z -= 0.085 * look;
            local_target.x += sign * 0.065 * look.max(0.);
            // Carry the leading glove low by the hip and the other
            // higher, with room for either arm to swing into a stride.
            local_target += DVec3::new(-sign * 0.075 * open, -sign * 0.055 * switch, -0.16 * open);

            // Fighting for balance on the snow.
            if flail > 0.01 {
                let phase = t * 5.2 + if side_idx == 0 { 0.0 } else { 1.8 };
                local_target += DVec3::new(
                    sign * (0.14 * flail + 0.05 * flail * phase.sin()),
                    0.075 * flail + 0.04 * flail * (phase * 1.15).cos(),
                    0.03 * flail * phase.cos(),
                );
            }

            // Edge, counterbalance and recovery all ask for a raised
            // glove. Spend one shared shoulder reach on those requests.
            local_target.y = local_target.y.min(-0.10);
            local_target = flight.hand(&self.tuning.flight, side_idx, local_target, tip, t);
            if !equipped {
                // Hang the hands beside the thighs. Open them for balance
                // at speed and let the outside hand lead through a turn.
                let pace = smoothstep(1., 14., speed);
                let beside = DVec3::new(
                    sign * (0.065 * pace - 0.04 + 0.08 * (sign * turn).max(0.)),
                    -0.19 + 0.03 * pace - 0.055 * rest - 0.05 * sign * balance,
                    -0.23 + 0.025 * rest - 0.12 * sign * turn,
                );
                let switched = DVec3::new(-sign * 0.03, -0.065, -0.09);
                local_target += beside * free + switched * open;
                if skiing {
                    // Start opening the trailing arm as soon as the skis touch.
                    // Waiting for the chest to turn traps the glove between the knees.
                    let trail = (-sign * over_shoulder).max(0.) * smoothstep(12., 24., speed);
                    let width = 0.28 + 0.24 * flight.aloft;
                    local_target += DVec3::new(sign * width, 0.18, -0.12) * trail;
                }
            }
            local_target = slide::hand(&snapshot.grind, &self.tuning, sign, local_target, t);
            // Carry the grips low in the helmet view. Lifting them to
            // eye level can put the snow beyond the reach of the pole.
            let lift = DVec3::new(0., 0.08, 0.025)
                .lerp(DVec3::new(-sign * 0.006, 0.132, 0.072), flight.aloft);
            local_target += lift * self.worn;

            // Big-landing shake-off flick in hands/wrists.
            if hand_shakeoff.abs() > 1e-5 {
                local_target += DVec3::new(sign * hand_shakeoff, -hand_shakeoff.abs() * 0.6, 0.0);
            }

            // Bring the hands together below the chin with the elbows
            // underneath them, even when the chest points downhill.
            if tuck > 0.01 {
                let low = local_target.y;
                let tuck_target = DVec3::new(sign * 0.10, 0.33, 0.31)
                    .lerp(DVec3::new(sign * 0.12, 0.33, 0.48), self.worn);
                local_target = local_target.lerp(tuck_target, tuck);
                // Leave space for the thumbs and carry the empty gloves
                // past the knees, with the forearms just outside them.
                local_target += DVec3::new(sign * 0.05, 0.065, 0.) * tucked;
                // Empty hands start beside the hips. Swing them up and over
                // the knees so a half tuck doesn't fold the elbows behind
                // the ribs. The arc meets both poses at their usual reach.
                local_target += DVec3::new(0., 0.54, 0.62) * (loose * tuck);
                // A shallow compression in a turn should bring empty gloves
                // forward before they lift towards the chin.
                local_target.y -= (local_target.y - low) * loose * (1. - flight.aloft);
            }

            local_target +=
                DVec3::new(sign * 0.025, -0.025, 0.065) * self.pole_plants[side_idx].flick();

            // Pushing off: both hands reach, drive back past the hips and
            // swing forward again. The pole stays outside a leg that skates.
            let boot = snapshot.boots[side_idx].p - snapshot.pelvis.p;
            let aside = (sign * boot.dot(across) - 0.22).max(0.);
            if skiing && stroke == 0. {
                let forward = across.cross(snow_up);
                let backwards = snapshot.velocity.dot(forward) < -0.5;
                if !equipped || backwards {
                    // The opposite hand follows the leading boot. Use the
                    // real separation, including in a replay or a remote pose.
                    let span = snapshot.boots[1 - side_idx].p - snapshot.boots[side_idx].p;
                    let stride = span.dot(forward).clamp(-0.12, 0.12)
                        * smoothstep(0.32, 0.56, span.dot(across).abs());
                    local_target += DVec3::new(0., 0.25, 1.12 + 0.25 * open) * stride * (1. - tuck);
                }
            }
            if stroke > 0. {
                // Reach and press along the slope. In the frame of a
                // bent chest the hands would drive up behind the back.
                let forward = across.cross(snow_up);
                let stroke_point = |out, high, ahead| {
                    spine3_tf.q.conjugate()
                        * (across * (sign * (out + 0.5 * aside)) + snow_up * high + forward * ahead)
                };
                // Leave room for a planted shaft to angle back as the
                // skier loads it, even with a high chest at rest.
                let reach = stroke_point(0.30, -0.13, 0.49);
                let finish = stroke_point(0.34, -0.48, -0.36);
                local_target = if stroke <= 1. {
                    let u = smoothstep(0.10, 0.96, stroke);
                    let dip = stroke_point(0., -0.07 * (u * std::f64::consts::PI).sin(), 0.);
                    local_target.lerp(reach.lerp(finish, u) + dip, smoothstep(0., 0.14, stroke))
                } else {
                    finish.lerp(local_target, smoothstep(1., 1.84, stroke))
                };
            }

            if free > 0. {
                // Judge clearance in the chest frame. Braking can bring the
                // hip under a shoulder and trap the glove behind the thigh.
                let leg = body[2 + side_idx];
                let chest = spine3_tf.inverse();
                let hip = chest.point(leg.from).x * sign / scale;
                let knee = chest.point(leg.to).y / scale;
                let inside = smoothstep(0.12, 0.22, hip) * smoothstep(-0.67, -0.44, knee);
                local_target += DVec3::new(sign * 0.08, 0.14, 0.10) * (loose * inside);
                // In a deep tuck lift the forearm over the rising knee.
                let high = smoothstep(0.08, 0.21, knee);
                local_target += DVec3::new(sign, 1., -1.) * (0.05 * tucked * high);
            }

            // Breathing & subtle shake on hands.
            local_target.y += breath * 0.008 + shake_y * 0.8;

            // Arms of this skier's length, around this skier's belly.
            local_target.x += sign * 0.035 * self.skeleton.girth.max(0.);
            local_target *= self.skeleton.scale;

            // A hand on a ski.
            let grab = flight.holds(&self.tuning.flight, sign);
            let holds = grab.map_or(0., |(firm, ..)| firm);
            let mut on_ski = None;
            if let Some((_, left, spot)) = grab {
                let boot = if left { Bone::BootL } else { Bone::BootR };
                // The reach scales with the skier. The ski doesn't.
                // Leave a palm's width at the end of a short ski.
                let mut grip = spot * self.skeleton.scale;
                let ski = SkiShape::preset(self.skis);
                let ankle = firn_sim::skier::ANKLE.z;
                grip.z = grip
                    .z
                    .clamp(ski.tail() + 0.05 - ankle, ski.tip() - 0.05 - ankle);
                let spot = world[boot.idx()].point(grip);
                local_target = local_target.lerp(spine3_tf.inverse().point(spot), holds);
                on_ski = Some((usize::from(!left), spot));
            }

            // Clamp hand target above snow surface when leaning low into a carve.
            // The branch already drives a spring. A second lag would
            // bring the glove in only after the tree had gone by.
            let guard =
                self.guard.glove(side_idx, sign) * self.skeleton.scale * (1. - flight.aloft);
            let raw_world = spine3_tf.point(local_target + guard);
            let snow_y = (view.ground)(raw_world.x, raw_world.z);
            let clamped_local = if raw_world.y < snow_y + 0.14 || uphill > 0. {
                // Lifting straight up a steep face straightens the arm.
                // Move the uphill wrist away from the snow instead, with
                // enough room for the glove and the end of the handle.
                let depth = snow_y - raw_world.y;
                let lift = DVec3::Y * (depth + 0.14).max(0.);
                let away = snow_up * (depth * snow_up.y + 0.22 * scale).max(0.);
                let lifted = raw_world + lift.lerp(away, uphill);
                spine3_tf.inverse().point(lifted) - guard
            } else {
                local_target
            };

            // Critically damped spring smoothing in Spine3 local frame.
            let quick = if stroke > 0. { 2. } else { 1. + holds };
            self.hand_springs[side_idx].step(
                clamped_local,
                self.tuning.hand_spring_omega * quick,
                1.0,
                dt,
            );
            let hand_target_world = spine3_tf.point(self.hand_springs[side_idx].pos + guard);
            let outwards = spine3_tf.q * DVec3::X * sign;
            // On a bank the knee can come up past an open glove. Leave
            // room for the fingers beyond the wrist as the leg bends.
            let hand_target_world = if loose > 0. {
                let leg = Thick {
                    thick: 0.19 * room,
                    ..body[2 + side_idx]
                };
                let palm = hand_target_world - spine3_tf.q * DVec3::Y * (0.085 * scale);
                hand_target_world + (clear::hand(palm, &[leg], outwards) - palm) * loose
            } else {
                hand_target_world
            };
            // A pole handle projects beyond the glove. If the shin
            // is tucked beside it, move the grip too. Rotating the
            // shaft alone cannot clear an intersection at its pivot.
            let hand_target_world = if flight.aloft > 0.001 {
                let clear = clear::hand(hand_target_world, &body, outwards);
                hand_target_world.lerp(clear::hand(clear, &cuffs, outwards), flight.aloft)
            } else {
                hand_target_world
            };
            // A hard stop rotates the shoulders across the skis. Place
            // the loaded hand outside the shin before setting its pole
            // down, so the shaft can still reach the snow beside the boot.
            let outside = pelvis_q * DVec3::X * sign;
            let boot = world[[Bone::BootL, Bone::BootR][side_idx].idx()].p;
            let across_boot = (boot - hand_target_world).dot(outside);
            let hand_target_world =
                hand_target_world + outside * (across_boot + 0.07 * room).max(0.) * drag;
            // Once it is there it stays there.
            let hand_target_world = on_ski.map_or(hand_target_world, |(_, spot)| {
                hand_target_world.lerp(spot, holds)
            });

            // Clavicle subtle shrug/protraction following arm target.
            let clav_p = spine3_tf.point(self.skeleton.local_offset(Bone::Spine3, b_clav));
            let target_rel = self.hand_springs[side_idx].pos;
            let clav_raise = ((target_rel.y + 0.22) * 0.25).clamp(-0.14, 0.20);
            let clav_protract = ((target_rel.z - 0.30) * 0.22).clamp(-0.12, 0.18);
            let clav_local_q = DQuat::from_rotation_z(sign * clav_raise)
                * DQuat::from_rotation_y(-sign * clav_protract);
            // Reach from the shoulder for a distant edge. Swing the
            // collarbone toward the grip before pulling a knee higher
            // or straightening the elbow against its stop.
            let shoulder_offset = self.skeleton.local_offset(b_clav, b_upper);
            let clav_local_q = if holds > 0. {
                let across = clav_local_q * shoulder_offset;
                let to_hand = spine3_tf.q.conjugate() * (hand_target_world - clav_p) - across;
                let reach = self.skeleton.upper_arm_len + self.skeleton.forearm_len;
                let need = (to_hand.length() - 0.96 * reach) / across.length();
                let axis = across.normalize().cross(to_hand.normalize_or_zero());
                DQuat::from_scaled_axis(axis * need.clamp(0., 0.44) * holds) * clav_local_q
            } else {
                clav_local_q
            };
            let clav_tf = RigidTransform::new(
                clav_p,
                spine3_tf.q * clav_local_q.slerp(DQuat::IDENTITY, fall),
            );
            world[b_clav.idx()] = clav_tf;

            let shoulder_p = clav_tf.point(shoulder_offset);

            // Elbow pole: points backward & outward in athletic stance, pulls in & down in tuck.
            let elbow_local_pole = DVec3::new(
                sign * (0.015
                    + 0.38 * carve_depth
                    + 0.16 * self.elbow_flare.pos.max(flight.fight)
                    + self.tuning.flight.grabs.elbow * holds),
                -0.62,
                -0.74,
            )
            // On approach drop the elbow under the glove so the wrist
            // can come forward without folding across the jacket.
            .lerp(DVec3::new(sign * 0.26, -1., -0.28), flight.approach())
            // In a tuck chest-forward points toward the snow. Keep elbows
            // outside the ribs as the hands come together under the chin.
            .lerp(DVec3::new(sign * (0.35 + 0.40 * free), -0.80, 0.38), tuck);
            let elbow_local_pole =
                slide::elbow(&snapshot.grind, sign, elbow_local_pole).normalize();
            // Keep the elbow under the uphill grip, close to the ribs.
            let elbow_pole_world =
                spine3_tf.q * elbow_local_pole.lerp(DVec3::new(sign * 0.12, -0.82, -0.42), uphill);

            let arm_sol = solve_two_bone(
                shoulder_p,
                hand_target_world,
                elbow_pole_world,
                self.skeleton.upper_arm_len,
                self.skeleton.forearm_len,
                self.tuning.arm_soft_ratio,
                false,
            );

            let (arm, fore, hand) = if side_idx == 0 {
                (
                    RagdollBone::UpperArmL,
                    RagdollBone::ForearmL,
                    RagdollBone::HandL,
                )
            } else {
                (
                    RagdollBone::UpperArmR,
                    RagdollBone::ForearmR,
                    RagdollBone::HandR,
                )
            };
            let shoulder = (clav_tf.q.conjugate() * arm_sol.upper_q)
                .slerp(relative(RagdollBone::Chest, arm), fall);
            let upper = clav_tf.q * socket(shoulder, false, lim);
            let folded = hinge_bend_angle(rag[arm as usize].q, rag[fore as usize].q);
            let elbow = (arm_sol.bend_angle + fall * (folded - arm_sol.bend_angle))
                .clamp(lim.elbow_flex.0, lim.elbow_flex.1);
            let tuck_grip = smoothstep(0., 0.32, tuck);
            // The elbow reaches first in a push. Keep the handle upright
            // a little longer while the basket takes the load.
            let support = if high_side {
                bank * (1. - smoothstep(0., 0.72, stroke))
            } else {
                0.
            };
            let wanted = if equipped {
                // Straighten the wrist first, then roll the forearm
                // inwards to lay the shaft alongside the sleeve. Bending
                // the wrist alone leaves the handle across the fingers.
                let bend = WRIST_REST * (1. - tuck_grip) * (1. - support) * (1. - open);
                let roll = sign
                    * (1.30 * uphill - 1.45 * smoothstep(0., 0.60, tuck) + 1.10 * helmet_tuck)
                    + switch * 0.70;
                let rest = DQuat::from_rotation_y(roll) * DQuat::from_rotation_x(bend);
                hold_pole(rest, self.held[side_idx])
            } else {
                // As the arms come forward, roll the palms toward the
                // snow and straighten the wrists in line with the sleeves.
                let roll = 0.45 * loose + 1.10 * tucked;
                let bend = 0.22 * loose - 0.14 * (1. - tucked);
                let rest = DQuat::from_rotation_y(-sign * roll) * DQuat::from_rotation_x(bend);
                // A loose glove hangs under gravity and trails a change
                // of direction. Bend about the wrist, keeping the palm
                // and fingers together. The sleeve is already sprung.
                let swing = loose * (1. - flight.aloft);
                let velocity = spine3_tf.q * self.hand_springs[side_idx].vel / scale;
                let pull = (DVec3::NEG_Y * 9.81 - self.filtered_accel) * 0.014 - velocity * 0.10;
                let lower = upper * DQuat::from_rotation_x(-elbow);
                let lag = (rest * DVec3::NEG_Y).cross(lower.conjugate() * pull);
                DQuat::from_scaled_axis(lag.clamp_length_max(0.24) * swing) * rest
            };
            let follow = 1. - (-dt / WRIST_SECS).exp();
            self.wrists[side_idx] = self.wrists[side_idx].slerp(wanted, follow).normalize();
            let wrist_q = self.wrists[side_idx].slerp(relative(fore, hand), fall);
            let joint = RigidTransform::new(shoulder_p, clav_tf.q);
            let (upper, hinge) = if equipped {
                self.trunk
                    .sleeve(side_idx, joint, upper, elbow, &self.skeleton, dt)
            } else {
                let arm = FreeArm {
                    joint,
                    upper,
                    flex: elbow,
                    wrist: wrist_q,
                    elbow_room: people::sleeve_room(self.look.part(Part::Jacket).style),
                    brace,
                };
                let slope = skiing.then(|| {
                    (
                        raw_world.with_y(snow_y),
                        snow_up,
                        1. - crate::poles::give(avg_hardness),
                    )
                });
                self.trunk
                    .free_arm(side_idx, arm, &self.skeleton, slope, dt)
            };
            let lower = upper * hinge;
            let mid = shoulder_p - upper * DVec3::Y * self.skeleton.upper_arm_len;
            let wrist = mid - lower * DVec3::Y * self.skeleton.forearm_len;
            if let Some((leg, spot)) = on_ski {
                shortfall[leg] = Some(pelvis_q.inverse() * (spot - wrist) * holds.powi(4));
            }
            world[b_upper.idx()] = RigidTransform::new(shoulder_p, upper);
            world[b_fore.idx()] = RigidTransform::new(mid, lower);
            let grip_q = lower * wrist_q;
            let hand_tf = RigidTransform::new(wrist, grip_q);
            world[b_hand.idx()] = hand_tf;

            let grip_offset = self.skeleton.local_offset(b_hand, b_pole);
            let grip_p = hand_tf.point(grip_offset);
            if !equipped {
                if side_on.abs() > 0.35 {
                    brace = Some(([mid, wrist], fall * smoothstep(0.35, 0.80, side_on.abs())));
                }
                // Keep the finger bones in the hand's frame for grabs and
                // falls. Skip pole targeting, strap inertia and plants.
                let fist = [Bone::FistL, Bone::FistR][side_idx];
                let fingers = RigidTransform::new(grip_p, hand_tf.q);
                world[fist.idx()] = fingers;
                world[b_pole.idx()] = fingers;
                continue;
            }

            // Near rest a ski can point across the direction of a slip.
            // Let the shaft pick up the trail as the skier gets moving.
            let ski_fwd = snapshot.boots[side_idx].forward();
            let travel_fwd = ski_fwd.lerp(
                snapshot.velocity.normalize_or(ski_fwd),
                smoothstep(0.7, 2.3, speed),
            );
            let trail_back = -travel_fwd;
            let trail_out = (spine3_tf.q * DVec3::X) * sign;
            let speed_sweep = (speed / 22.0).clamp(0.0, 1.0);
            // The shafts trail along the path. In a spin or a flip they go with the body:
            // held to the path, they are swept once round the skier with every turn.
            let around = flight.aloft * flight.turning();
            let trail_back = trail_back.lerp(pelvis_q * DVec3::NEG_Z, around);
            let desired_trail_dir = if tuck > 0.15 {
                let natural = (DVec3::NEG_Y * (0.85 - 0.35 * speed_sweep)
                    + trail_back * (0.45 + 0.45 * speed_sweep)
                    + trail_out * 0.22)
                    .normalize();
                let tucked = (trail_back * 0.96 + DVec3::NEG_Y * 0.14 + trail_out * 0.34
                    - snow_up * (0.72 * helmet_tuck))
                    .normalize();
                natural.lerp(tucked, tuck).normalize()
            } else {
                let inertia = -self.filtered_accel * 0.015;
                (DVec3::NEG_Y * (0.85 - 0.25 * speed_sweep + lead)
                    + trail_back * (0.44 + 0.33 * speed_sweep - lead)
                    + trail_out * (0.205 + 0.9 * lead)
                    + inertia)
                    .normalize_or(DVec3::NEG_Y)
            };
            // They lag a little behind a hand on the move.
            let lag = spine3_tf.q * self.hand_springs[side_idx].vel * -0.10;
            let body = (pelvis_q * flight.pole(sign) + lag).normalize_or(DVec3::NEG_Y);
            // Open the trail while the elbows fold under the grips, then
            // bring the baskets back in as the skier settles into the tuck.
            // In switch the trailing shaft must also clear the skating boot.
            let fan = 0.88 * tuck * (1. - tuck) + 0.30 * open;
            let trail = (desired_trail_dir + trail_out * fan).normalize_or(desired_trail_dir);
            // Let the uphill basket settle beside the back of the ski.
            // A vertical pole would have to pass through the bent leg.
            let trail = if uphill > 0. {
                let beside =
                    (-travel_fwd - sign * across * 0.72 - snow_up * 0.38).normalize_or(trail);
                trail.lerp(beside, uphill).normalize_or(trail)
            } else {
                trail
            };
            let desired_trail_dir = trail
                .lerp(body, flight.aloft * (1. - tuck))
                .normalize_or(body);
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

            // The tips trail the direction of travel. While pivoting
            // through switch that would sweep one pole across both
            // knees. Carry it around the outside hip instead.
            let inward = (0.16 - trail_world_dir.dot(outside)).max(0.);
            let carried = trail_world_dir + outside * inward * (1. - flight.aloft);
            let trail_world_dir = clear::pole(
                grip_p,
                carried.normalize_or(trail_world_dir),
                self.skeleton.pole_len,
                &shaft,
                outwards,
            );
            let sleeve = tuck_grip.max(support) * room;
            let trail_world_dir = if sleeve > 0. {
                clear::pole(
                    grip_p,
                    trail_world_dir,
                    self.skeleton.pole_len,
                    &[
                        Thick {
                            from: shoulder_p,
                            to: mid,
                            thick: 0.092 * sleeve,
                        },
                        Thick {
                            from: mid,
                            to: wrist,
                            thick: 0.079 * sleeve,
                        },
                    ],
                    outwards,
                )
            } else {
                trail_world_dir
            };

            let hard = 0.5 * (snapshot.skis[0].hardness + snapshot.skis[1].hardness);
            let sink = crate::poles::sink(hard, speed);
            // The strap swings freely until the skier starts to brace.
            let (length, strap) = (self.skeleton.pole_len, &mut self.straps[side_idx]);
            let (grip_p, pole_dir, held) = if snapshot.rise > 0. {
                let last = self.pole_axes[side_idx].unwrap_or(trail_world_dir);
                let release = smoothstep(0.70, 0.96, snapshot.rise);
                let regrip = smoothstep(0.46, 0.82, snapshot.rise);
                let away = (grip_p - spine3_tf.p).lerp(trail_world_dir, regrip);
                // Transfer weight to the boots and pick the basket up a
                // few centimetres while swinging it round to the new stance.
                let unload = smoothstep(0.49, 0.72, snapshot.rise);
                let skim = 0.052 * unload - sink.min(0.022);
                let floor = |x, z| (view.ground)(x, z) + skim * (1. - release) - sink * release;
                let load = smoothstep(0.09, 0.29, snapshot.rise) * (1. - unload);
                let (pin, slide) = strap.brace(grip_p, length, &floor, load);
                // Load the grip only as the pole points down. On an
                // upturned pole the same slide buries the cap by the glove.
                let slide = slide * (1. - smoothstep(-0.35, 0.05, last.dot(snow_up)));
                let aim = away.normalize_or(last).lerp(pin, load);
                let mut dir = super::plant::brace(
                    grip_p,
                    last,
                    &mut self.brace_rate[side_idx],
                    aim,
                    length + slide,
                    &floor,
                    snapshot.rise,
                    dt,
                );
                // Let a swinging basket run on while the hand takes
                // hold. A pole overhead must not dive straight to its
                // planting speed on the first frame of the rise.
                let catch = smoothstep(0., 0.18, snapshot.rise);
                if catch < 1. {
                    let free = strap.swing(grip_p, length, spine3_tf.p, &floor, dt);
                    let free = super::plant::sweep(last, free, 10. * dt);
                    dir = free.lerp(dir, catch).normalize_or(dir);
                }
                // Follow the trail around the hand until the skier is
                // up. Blending straight to a free pole on a steep slope
                // can swing the tip through the hill to the other side.
                let dir = super::plant::clear_snow(grip_p, dir, DVec3::Y, length + slide, &floor);
                let dir = super::plant::sweep(last, dir, 14. * dt);
                (grip_p + dir * slide, dir, catch >= 1.)
            } else if snapshot.mode == SkierMode::Crashed && fall > 0. {
                let grip = grip_p.lerp(hand_tf.point(grip_offset), fall);
                let floor = |x, z| (view.ground)(x, z) - sink.min(0.022);
                // The basket already has momentum at impact. Let the strap
                // take it straight away instead of continuing to steer it
                // toward a plant until the shoulders have rolled over.
                let target = strap.swing(grip, length, spine3_tf.p, &floor, dt);
                let dir = self.pole_axes[side_idx]
                    .map_or(target, |last| super::plant::sweep(last, target, 10. * dt));
                (grip, dir, false)
            } else {
                // Carried clear of the snow on the move, dragged where the
                // skier leans on one, and set down to stand.
                let moving = if skiing {
                    // On a sliding get-up the baskets are still on the snow
                    // when steering resumes. Lift them with the skiing stance.
                    smoothstep(1., 2.5, speed) * (1. - fall)
                } else {
                    0.
                };
                // Both tips stay in the snow behind the hands through a push.
                let pushing = smoothstep(0., 0.18, stroke) * (1. - smoothstep(1., 1.42, stroke));
                let beside = (sign * across - travel_fwd * 0.5)
                    .lerp(sign * across * (0.15 + aside) - travel_fwd, pushing);
                let (grip_p, pole_dir) = self.pole_plants[side_idx].swing(
                    grip_p,
                    Hold {
                        previous: self.pole_axes[side_idx],
                        trail: trail_world_dir,
                        lift: self.tuning.pole_carry * moving,
                        drag: drag.max(pushing),
                        beside,
                        rising: if skiing { fall } else { 0. },
                    },
                    snow_up,
                    sign * across + travel_fwd * 0.18,
                    self.skeleton.pole_len,
                    &|x, z| (view.ground)(x, z) - sink,
                    &self.tuning,
                    dt,
                );
                (grip_p, pole_dir, true)
            };
            // The next plant starts at the visible basket, even after a fall.
            let pole = Pole {
                radius: super::people::basket_radius(self.look.part(Part::Poles).style),
                grip: grip_p,
                dir: pole_dir,
                previous: self.pole_axes[side_idx],
                length,
            };
            let pole_dir = self.trunk.pole(
                side_idx,
                pole,
                &obstacles[..count],
                trail_out,
                view.ground,
                dt,
            );
            if held {
                strap.hold(grip_p, pole_dir, length, snapshot.velocity);
            }
            self.pole_axes[side_idx] = Some(pole_dir);
            self.held[side_idx] = (lower.conjugate() * pole_dir).normalize_or(DVec3::NEG_Z);
            // Keep the bend beside the thigh as the wrist turns.
            let pole_fwd = if self.look.part(Part::Poles).style == super::people::RACE_POLE {
                pole_dir.cross(spine3_tf.q * DVec3::X)
            } else {
                hand_tf.q * DVec3::Z
            };
            let pole_q = limb_frame(pole_dir, pole_fwd);
            world[b_pole.idx()] = RigidTransform::new(grip_p, pole_q);
            // Where the wrist gives up the fingers follow the pole, the grip rolls in them.
            let turn = DQuat::from_rotation_arc(hand_tf.q * DVec3::NEG_Z, pole_dir)
                .to_scaled_axis()
                .clamp_length_max(FINGER_RANGE);
            let fist = [Bone::FistL, Bone::FistR][side_idx];
            world[fist.idx()] =
                RigidTransform::new(grip_p, DQuat::from_scaled_axis(turn) * hand_tf.q);
        }
        self.flight.reaches(shortfall, dt);
    }

    fn update_pole_plant_triggers(&mut self, snapshot: &Snapshot, dt: f64, speed: f64, tuck: f64) {
        self.plant_cooldown = (self.plant_cooldown - dt).max(0.0);
        // The skis often flatten and bite again on the same side as
        // the weight comes back onto them. Wait one prediction window
        // before trusting that slope. A real edge change can still fire.
        self.edge_settle = if snapshot.mode == SkierMode::Airborne
            || snapshot.control.stroke > 0.
            || snapshot
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::Landing { .. }))
        {
            self.tuning.pole_plant_lead_secs
        } else {
            (self.edge_settle - dt).max(0.)
        };
        if snapshot.mode != SkierMode::Skiing
            || snapshot.control.stroke > 0.
            || snapshot.trick.on
            || tuck > 0.45
            || speed < 2.0
            || self.ragdoll_blend > 0.
            || snapshot.grind.stance > 0.
        {
            self.pole_plants = [Plant::Free; 2];
            return;
        }

        // Carry the poles through a tuck or a tails-first stride. The
        // alternating skate edges would otherwise call for a plant.
        // Let any tip already planted finish its contact.
        if tuck > 0.02 || snapshot.velocity.dot(snapshot.pelvis.forward()) < -0.18 * speed {
            return;
        }

        let mut trigger_side: Option<usize> = None;

        // 1. Predict upcoming EdgeChange from control.edge_target crossing toward zero.
        let edge_t = snapshot.control.edge_target;
        if self.plant_cooldown <= 0.0 && self.edge_settle <= 0. && edge_t * self.edge_rate < -0.02 {
            let t_to_zero = -edge_t / self.edge_rate;
            if t_to_zero > 0.03 && t_to_zero <= self.tuning.pole_plant_lead_secs {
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
            self.pole_plants[side] = Plant::Reach(0.);
            self.plant_cooldown = 0.55;
        }
    }

    fn solve_skis(
        &mut self,
        snapshot: &Snapshot,
        world: &mut [RigidTransform; BONE_COUNT],
        dt: f64,
    ) {
        let shape = SkiShape::preset(self.skis);
        // While the mesh of other skis is being made, the bend of those says nothing
        // about the ones on the feet.
        let others = self.requested_skis != self.skis;
        for side_idx in 0..2 {
            let ski = &snapshot.skis[side_idx];
            let mut ski_tf = RigidTransform::new(ski.pose.p, ski.pose.q);
            let boot = world[[Bone::BootL, Bone::BootR][side_idx].idx()];
            if ski.attached {
                // Keep the entire binding in the boot frame when IK limits
                // a grab. Loose skis have their own independent trajectory.
                ski_tf = RigidTransform::new(boot.point(-firn_sim::skier::ANKLE), boot.q);
                if snapshot.mode == SkierMode::Crashed {
                    self.trunk.bound(side_idx, ski.pose, ski_tf);
                }
            } else if snapshot.mode == SkierMode::Crashed {
                self.trunk.loose(side_idx, snapshot.rise, &mut ski_tf);
            }
            let heel = [Bone::HeelL, Bone::HeelR][side_idx];
            let pivot = self
                .skeleton
                .local_offset(Bone::ski_bone(side_idx, SKI_BONES / 2), heel);
            let turn = self.heels[side_idx].turn(ski_tf, boot, ski.attached, snapshot.rise, dt);
            world[heel.idx()] = ski_tf.compose(RigidTransform::new(pivot, turn));

            // A falling ski still carries its bend and twist as it unloads.
            // Older falls supplied either no profile or a generic length.
            let mut bend = ski.nodes;
            let profile = !others
                && (bend[0].s - shape.tail()).abs() < 0.001
                && (bend[bend.len() - 1].s - shape.tip()).abs() < 0.001;
            for node in &mut bend {
                if profile {
                    // The unloaded shape is already in the mesh.
                    node.height -= shape.base(node.s);
                } else {
                    (node.height, node.twist) = (0., 0.);
                }
            }
            let unloading = profile && snapshot.mode == SkierMode::Crashed;
            for (seg, flex) in self.bends[side_idx].iter_mut().enumerate() {
                let bone = Bone::ski_bone(side_idx, seg);
                let s = self.skeleton.bind[bone.idx()].p.z;
                let local_tf = flex.section(&bend, s, dt, unloading);
                world[bone.idx()] = ski_tf.compose(local_tf);
            }
        }
    }
}

/// How fast the hips follow into the crouch of a landing, 1/s.
const LANDING_DIP: f64 = 40.0;
/// See [`Animator::parts`], m.
pub const THICK: f64 = 0.35;
/// Bend of a relaxed wrist, rad.
const WRIST_REST: f64 = -0.62;
/// How far a wrist turns from rest to keep hold of a pole, rad.
const WRIST_RANGE: f64 = 0.95;
/// How far the fingers turn on from there, rad.
const FINGER_RANGE: f64 = 0.70;
/// How fast it follows, s.
const WRIST_SECS: f64 = 0.05;

/// Turn of the hand against the forearm that lays the pole into the fist,
/// where it runs from the thumb (+Z) to the little finger. `pole` is its
/// direction toward the tip in the frame of the forearm.
fn hold_pole(rest: DQuat, pole: DVec3) -> DQuat {
    let turn = DQuat::from_rotation_arc(rest * DVec3::NEG_Z, pole).to_scaled_axis();
    DQuat::from_scaled_axis(turn.clamp_length_max(WRIST_RANGE)) * rest
}

#[inline]
fn blend_rigid(a: RigidTransform, b: RigidTransform, t: f64) -> RigidTransform {
    let qa = a.q;
    let qb = if qa.dot(b.q) < 0.0 { -b.q } else { b.q };
    RigidTransform::new(a.p.lerp(b.p, t), qa.slerp(qb, t))
}

fn quat_to_yxz_pitch_yaw_roll(q: DQuat) -> (f64, f64, f64) {
    let m = glam::DMat3::from_quat(q.normalize());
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
