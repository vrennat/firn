//! Replay playback controller, smooth bounded camera motion, free-orbit mode,
//! and plain-function controls for the game shell.

use firn_sim::math::{clamp, cos, look_rotation, sin};
use firn_sim::snapshot::Snapshot;
use firn_sim::terrain::Terrain;
use glam::{DQuat, DVec2, DVec3};

use super::buffer::ReplayClip;
use super::config::ReplayConfig;
use super::director::{
    Director, ShotKind, ShotPlan, handheld_offset, horizontal_travel, point_clear_of_obstacles,
    safe_look_rotation, skier_chest_world,
};

/// Per-frame output returned by [`ReplayPlayer::step`] for rendering and post-processing.
#[derive(Clone, Debug)]
pub struct ReplayFrame {
    /// Current playback timestamp on the clip timeline, s.
    pub replay_time: f64,
    /// Effective playback speed (`0.0` when paused, `< 1.0` in slow motion).
    pub playback_speed: f64,
    /// Camera world position, m.
    pub camera_position: DVec3,
    /// Camera orientation (`+Z` forward, `+Y` up, `+X` left).
    pub camera_orientation: DQuat,
    /// Vertical field of view, radians.
    pub fov_y_rad: f32,
    /// Focus plane distance for depth of field, m.
    pub focus_distance: f32,
    /// Lens aperture (f-stop).
    pub aperture: f32,
    /// True on the first frame or across any shot cut / scrub jump so temporal effects reset.
    pub cut: bool,
    /// Active shot kind (or current director shot while in free orbit).
    pub shot_kind: ShotKind,
    /// True when the player has taken manual free-orbit control.
    pub free_orbit: bool,
    /// Interpolated skier/ragdoll snapshot at `replay_time`.
    pub snapshot: Snapshot,
}

#[derive(Clone, Copy, Debug)]
struct FreeOrbitState {
    entered_at: Option<f64>,
    /// World-space offset from the skier, independent of turns and scrubs.
    pan: DVec3,
    yaw: f64,
    pitch: f64,
    visible_pitch: f64,
    distance: f64,
    fov_y_rad: f64,
}

#[derive(Clone, Copy, Debug)]
struct CameraKinematics {
    initialized: bool,
    pos: DVec3,
    vel: DVec3,
    rot: DQuat,
    fov_y_rad: f64,
}

impl Default for CameraKinematics {
    fn default() -> Self {
        Self {
            initialized: false,
            pos: DVec3::ZERO,
            vel: DVec3::ZERO,
            rot: DQuat::IDENTITY,
            fov_y_rad: 45.0f64.to_radians(),
        }
    }
}

/// Stateful replay player owned by the game shell while watching a replay.
#[derive(Clone, Debug)]
pub struct ReplayPlayer {
    config: ReplayConfig,
    director: Director,
    #[cfg(not(target_arch = "wasm32"))]
    clip: std::sync::Arc<ReplayClip>,
    #[cfg(target_arch = "wasm32")]
    clip: ReplayClip,
    plan: ShotPlan,
    flags: Vec<DVec3>,
    replay_time: f64,
    real_clock: f64,
    paused: bool,
    /// Optional user slow-motion override (`None` = use director's automatic slow-mo ramp).
    manual_speed: Option<f64>,
    #[cfg(not(target_arch = "wasm32"))]
    full_movie: bool,
    reduced_motion: bool,
    pending_cut: bool,
    last_shot_index: usize,
    last_segment: Option<u32>,
    orbit: FreeOrbitState,
    kinematics: CameraKinematics,
}

impl ReplayPlayer {
    #[cfg(test)]
    pub fn new(clip: ReplayClip, terrain: &dyn Terrain, config: ReplayConfig) -> Self {
        Self::with_air(clip, terrain, config, Default::default(), false)
    }

    /// Plan the shots with the same moving air as the replayed descent.
    pub(crate) fn with_air(
        clip: ReplayClip,
        terrain: &dyn Terrain,
        config: ReplayConfig,
        air: firn_sim::air::Air,
        moving_ground: bool,
    ) -> Self {
        let mut director = Director::new(config.director.clone());
        director.air = air;
        // A moving landing changes when playback seeks. Plan on its
        // original surface before the first seek, as for a whole movie.
        let plan = if moving_ground {
            director.plan(&clip, terrain)
        } else {
            director.outline(&clip, terrain)
        };
        let start = clip.start_time();
        let orbit = FreeOrbitState {
            entered_at: None,
            pan: DVec3::ZERO,
            yaw: 0.65,
            pitch: 0.25,
            visible_pitch: 0.25,
            distance: config.free_orbit.default_distance_m,
            fov_y_rad: f64::from(config.free_orbit.fov_y_deg).to_radians(),
        };
        Self {
            config,
            director,
            #[cfg(not(target_arch = "wasm32"))]
            clip: std::sync::Arc::new(clip),
            #[cfg(target_arch = "wasm32")]
            clip,
            plan,
            flags: Vec::new(),
            replay_time: start,
            real_clock: 0.0,
            paused: false,
            manual_speed: None,
            #[cfg(not(target_arch = "wasm32"))]
            full_movie: false,
            reduced_motion: false,
            pending_cut: true,
            last_shot_index: 0,
            last_segment: None,
            orbit,
            kinematics: CameraKinematics::default(),
        }
    }

    pub(crate) fn set_lip_flags(&mut self, world: &firn_world::World) {
        self.flags = world
            .mountain()
            .markers()
            .map(|m| DVec3::new(m.x, world.height(m.x, m.z), m.z))
            .collect::<Vec<_>>();
    }

    /// Follow the playback clock from the start of this attempt to the
    /// next restart. Count exposures with the same speed ramp as step_on.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run_movie_range(&self, fps: u32) -> Option<(f64, usize)> {
        let segment = self.clip.sample_snapshot(self.replay_time)?.segment_id;
        let frames = &self.clip.snapshots;
        let first = frames.partition_point(|s| s.segment_id < segment);
        let past = frames.partition_point(|s| s.segment_id <= segment);
        let start = frames[first].record_time;
        let end = frames[past - 1].record_time;
        let step = 1. / f64::from(fps);
        let mut time = start;
        // Reject a broken clock rather than exporting a truncated run.
        for count in 0..=60_000 {
            if time >= end - 1e-9 {
                return (count >= 2).then_some((start, count));
            }
            let speed = self
                .manual_speed
                .unwrap_or_else(|| self.plan.speed_at(time));
            let next = time + step * speed;
            if !next.is_finite() || next <= time {
                return None;
            }
            time = next;
        }
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_cuts_or_slow_motion(&self) -> bool {
        let frames = &self.clip.snapshots;
        self.manual_speed.is_some()
            || self.plan.slow_mo.is_some()
            || frames
                .first()
                .zip(frames.last())
                .is_some_and(|(first, last)| first.segment_id != last.segment_id)
    }

    /// The full recording, including cuts, on an ordinary 1× movie clock.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn full_movie_range(&self, fps: u32) -> Option<(f64, usize)> {
        let start = self.clip.start_time();
        let duration = self.clip.end_time() - start;
        if !duration.is_finite() {
            return None;
        }
        // Each exposure covers one output tick. Round away only floating
        // point noise at exact frame boundaries, so a minute is 3,600 frames.
        let frames = (duration * f64::from(fps) - 1e-8).ceil() as usize;
        (frames >= 2).then_some((start, frames))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn use_full_movie_clock(&mut self) {
        self.full_movie = true;
    }

    pub fn clip(&self) -> &ReplayClip {
        &self.clip
    }

    pub fn replay_time(&self) -> f64 {
        self.replay_time
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// True when the player forced slow motion, including while paused.
    pub(crate) fn manual_slow_motion(&self) -> bool {
        self.manual_speed.is_some()
    }

    pub fn is_free_orbit(&self) -> bool {
        self.orbit.entered_at.is_some()
    }

    /// Photo mode inherits the active pivot, never a previous orbit's pan.
    pub(crate) fn orbit_pan(&self) -> Option<DVec3> {
        self.is_free_orbit().then_some(self.orbit.pan)
    }

    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.reduced_motion = enabled;
    }

    pub(crate) fn set_aspect(&mut self, aspect: f64) {
        self.director.config.default_aspect = aspect;
    }

    /// Stop on a recorded sample, including the irregular last sample of a run.
    /// From an interpolated pose the first tap goes to the nearest sample in
    /// the requested direction. Neither end wraps.
    pub(crate) fn step_sample(&mut self, forward: bool) {
        let frames = &self.clip.snapshots;
        let index = if forward {
            frames.partition_point(|s| s.record_time <= self.replay_time)
        } else {
            frames
                .partition_point(|s| s.record_time < self.replay_time)
                .saturating_sub(1)
        };
        self.paused = true;
        if let Some(frame) = frames.get(index) {
            scrub(self, frame.record_time);
        }
    }

    /// Advances playback by `real_dt` seconds and produces the next [`ReplayFrame`].
    #[cfg(test)]
    pub fn step(&mut self, real_dt: f64, terrain: &dyn Terrain) -> Option<ReplayFrame> {
        self.step_on(real_dt, |_| terrain)
    }

    // A moving landing follows the sampled solver time, including on the
    // first frame of an export or a cut across a restart.
    pub(crate) fn step_on<'a>(
        &mut self,
        real_dt: f64,
        terrain_at: impl FnOnce(f64) -> &'a dyn Terrain,
    ) -> Option<ReplayFrame> {
        if self.clip.is_empty() {
            return None;
        }
        let dt = if self.paused {
            0.0
        } else {
            real_dt.clamp(0.0, 0.1)
        };
        // Hold handheld motion on the same frame as the skier.
        self.real_clock += dt;

        let speed = self
            .manual_speed
            .unwrap_or_else(|| self.plan.speed_at(self.replay_time));
        #[cfg(not(target_arch = "wasm32"))]
        let speed = if self.full_movie { 1. } else { speed };
        let playback_speed = if self.paused { 0. } else { speed };

        let start = self.clip.start_time();
        let end = self.clip.end_time();
        let before = self.replay_time;
        let elapsed = dt * playback_speed;
        let duration = end - start;
        #[cfg(not(target_arch = "wasm32"))]
        let looping = !self.full_movie;
        #[cfg(target_arch = "wasm32")]
        let looping = true;
        let wrapped = looping && duration > 0.0 && before + elapsed > end;
        self.replay_time = if wrapped {
            self.pending_cut = true;
            start + (before - start + elapsed) % duration
        } else {
            (before + elapsed).min(end)
        };

        let mut sampled = self.clip.sample_snapshot(self.replay_time)?;
        let terrain = terrain_at(sampled.snapshot.time);
        // Emit only events traversed by playback, never those skipped by a seek.
        // For sub-frame loops coalesce repeated copies of the same impulse.
        if elapsed > 0.0 && duration > 0.0 {
            let events = &self.clip.events;
            let split = events.partition_point(|e| e.record_time <= before);
            let limit = events.partition_point(|e| e.record_time <= self.replay_time);
            let out = &mut sampled.snapshot.events;
            if wrapped {
                out.extend(
                    events[split..]
                        .iter()
                        .filter(|e| e.record_time <= end)
                        .map(|e| e.event),
                );
                let prefix = if elapsed >= duration { split } else { limit };
                out.extend(
                    events[..prefix]
                        .iter()
                        .filter(|e| e.record_time >= start)
                        .map(|e| e.event),
                );
            } else {
                out.extend(events[split..limit].iter().map(|e| e.event));
            }
        }
        let shot_index = self.plan.shot_index_at(self.replay_time);
        let ready = self.plan.shots.len();
        if ready < self.plan.cuts.len() {
            // One more camera per frame, or catch up immediately on a
            // scrub. Resizing reframes playback but must not recut the film.
            let planner = Director {
                config: self.config.director.clone(),
                air: self.director.air,
            };
            planner.place_through(
                &mut self.plan,
                ready.max(shot_index),
                &self.clip,
                terrain,
                &self.flags,
            );
        }
        let shot = self.plan.shots.get(shot_index)?.clone();
        let shot_kind = shot.kind;
        let min_clear = self.director.clearance_for(&shot);

        let mut cut = self.pending_cut || self.last_segment != Some(sampled.segment_id);
        self.last_segment = Some(sampled.segment_id);
        if !self.is_free_orbit() && shot_index != self.last_shot_index {
            cut = true;
        }
        self.pending_cut = false;
        self.last_shot_index = shot_index;

        let chest = skier_chest_world(&sampled.snapshot);
        let target = chest + self.orbit_pan().unwrap_or_default();
        let (cam_pos, cam_rot, fov_y_rad, aperture) = if self.is_free_orbit() {
            self.evaluate_free_orbit(target, terrain)
        } else {
            let ideal = self.director.evaluate_ideal_camera(
                &shot,
                self.replay_time,
                &sampled.snapshot,
                terrain,
            );
            let motion = match shot_kind {
                ShotKind::LongLensFollow | ShotKind::HelicopterOrbit => {
                    sampled.snapshot.velocity * playback_speed
                }
                ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow => {
                    horizontal_travel(&sampled.snapshot)
                        * (shot.params.track_slide_ms * playback_speed)
                }
                ShotKind::SkiTip | ShotKind::Helmet => DVec3::ZERO,
            };
            // A mounted camera is rigidly attached. A trailing spring would
            // travel backwards through the skier on a fast descent.
            let mounted = matches!(shot_kind, ShotKind::SkiTip | ShotKind::Helmet);
            self.advance_kinematics(ideal, dt, cut || mounted, motion, min_clear, terrain);
            let k = self.kinematics;
            (k.pos, k.rot, k.fov_y_rad, ideal.aperture)
        };

        // Add subtle organic handheld breathing (strictly off when reduced_motion is set or in free orbit).
        let (final_pos, final_rot) = if self.is_free_orbit() || self.reduced_motion {
            (cam_pos, cam_rot)
        } else {
            let dc = &self.config.director;
            let (h_pos_local, h_rot) = handheld_offset(
                self.real_clock,
                dc.handheld_pos_m,
                dc.handheld_rot_rad,
                dc.handheld_freq_hz,
                self.reduced_motion,
            );
            let mut p = cam_pos + cam_rot * h_pos_local;
            p.y = p.y.max(terrain.height(p.x, p.z) + min_clear);
            (p, (cam_rot * h_rot).normalize())
        };

        // Shot planning samples only a few points. Spring motion, sway and
        // manual orbit can all put the actual lens inside a trunk between them.
        let margin = self.config.director.obstacle_clearance_m;
        let mut eye = final_pos;
        let mut rotation = final_rot;
        if !point_clear_of_obstacles(eye, margin, terrain) {
            let arm = eye - target;
            let floor = if self.is_free_orbit() {
                self.config.director.min_ground_clearance_m
            } else {
                min_clear
            };
            // Try nearby angles first, retaining orbit distance and elevation.
            let mut clear = false;
            for step in 1..=36 {
                let angle = (step as f64 * 5.0).to_radians();
                for yaw in [angle, -angle] {
                    let candidate = target + DQuat::from_rotation_y(yaw) * arm;
                    if candidate.y >= terrain.height(candidate.x, candidate.z) + floor
                        && point_clear_of_obstacles(candidate, margin, terrain)
                    {
                        eye = candidate;
                        clear = true;
                        break;
                    }
                }
                if clear {
                    break;
                }
            }
            if !clear {
                // Enclosed by obstacles. Rise just above the highest local top.
                terrain.obstacles(eye.x, eye.z, margin, &mut |o| {
                    eye.y = eye
                        .y
                        .max(o.position.y + o.height.max(o.radius) + margin + 0.01);
                });
            }
            rotation = safe_look_rotation(target - eye, DVec3::Y);
            cut = true;
        }

        // Check the actual lens after tracking lag, sway and obstacle avoidance.
        // Manual framing and the forward-facing helmet are intentional.
        let (eye, rotation, fov_y_rad) = if self.is_free_orbit() || shot_kind == ShotKind::Helmet {
            (eye, rotation, fov_y_rad)
        } else {
            self.director.frame_skier(
                &sampled.snapshot,
                eye,
                rotation,
                fov_y_rad,
                min_clear,
                terrain,
            )
        };
        // post.wgsl compares linear forward depth. The orbit pivot controls
        // composition only, and can be metres in front of or behind the skier.
        let depth = (chest - eye).dot(rotation * DVec3::Z);
        let focus = if depth > 0. {
            depth
        } else {
            eye.distance(target)
        };
        Some(ReplayFrame {
            replay_time: self.replay_time,
            playback_speed,
            camera_position: eye,
            camera_orientation: rotation,
            fov_y_rad: fov_y_rad as f32,
            focus_distance: focus.clamp(0.4, 250.) as f32,
            aperture,
            cut,
            shot_kind,
            free_orbit: self.is_free_orbit(),
            snapshot: sampled.snapshot,
        })
    }

    fn advance_kinematics(
        &mut self,
        ideal: super::director::IdealCamera,
        dt: f64,
        cut: bool,
        motion: DVec3,
        min_clear: f64,
        terrain: &dyn Terrain,
    ) {
        if !cut && self.kinematics.initialized && dt == 0.0 {
            return;
        }
        let dc = &self.config.director;
        let motion = motion.clamp_length_max(dc.max_camera_speed_ms);
        if cut || !self.kinematics.initialized {
            self.kinematics = CameraKinematics {
                initialized: true,
                pos: ideal.position,
                vel: motion,
                rot: ideal.orientation,
                fov_y_rad: ideal.fov_y_rad,
            };
            return;
        }

        // Critically-damped spring toward ideal position with strict acceleration and speed caps.
        let kp = 28.0;
        let kd = 10.6;
        let mut target_pos = ideal.position;
        let ideal_floor = terrain.height(target_pos.x, target_pos.z) + min_clear + 0.04;
        target_pos.y = target_pos.y.max(ideal_floor);

        // Damp relative to the moving rig. Damping world velocity creates
        // a steady lag of speed * kd / kp (over 11 metres at 30 m/s).
        let err = target_pos - (self.kinematics.pos + motion * dt);
        let mut accel = err * kp + (motion - self.kinematics.vel) * kd;
        let accel_mag = accel.length();
        if accel_mag > dc.max_camera_accel_ms2 {
            accel *= dc.max_camera_accel_ms2 / accel_mag;
        }
        let mut new_vel = self.kinematics.vel + accel * dt;
        let speed = new_vel.length();
        if speed > dc.max_camera_speed_ms {
            new_vel *= dc.max_camera_speed_ms / speed;
        }
        let mut new_pos = self.kinematics.pos + new_vel * dt;
        // Never allow damped overshoot to dip into terrain; keep velocity synced to actual motion.
        let floor_y = terrain.height(new_pos.x, new_pos.z) + min_clear;
        if new_pos.y < floor_y {
            new_pos.y = floor_y;
            new_vel = (new_pos - self.kinematics.pos) / dt;
        }

        // Track the planned subject from the eye we will actually draw.
        let aim = safe_look_rotation(ideal.target - new_pos, DVec3::Y);
        let angle = self.kinematics.rot.angle_between(aim);
        // A close trackside pass can exceed the normal pan rate. Allow
        // enough movement to keep the aim inside the middle of the lens.
        let max_step_angle = (dc.max_turn_rate_rad_s * dt).max(angle - ideal.fov_y_rad * 0.10);
        let new_rot = if angle <= max_step_angle || angle < 1e-6 {
            aim
        } else {
            self.kinematics.rot.slerp(aim, max_step_angle / angle)
        };

        let fov_alpha = 1.0 - (-8.0 * dt).exp();
        let new_fov =
            self.kinematics.fov_y_rad + (ideal.fov_y_rad - self.kinematics.fov_y_rad) * fov_alpha;

        self.kinematics.pos = new_pos;
        self.kinematics.vel = new_vel;
        self.kinematics.rot = new_rot.normalize();
        self.kinematics.fov_y_rad = new_fov;
    }

    /// Take over the visible camera, which may be a skiing preset, a
    /// corrected eye beside a tree, or a handheld director shot.
    pub(crate) fn orbit_from(&mut self, eye: DVec3, fov_y_rad: f64) {
        let Some(frame) = self.clip.sample_snapshot(self.replay_time) else {
            return;
        };
        let offset = eye - skier_chest_world(&frame.snapshot);
        let dist = offset.length();
        let limits = &self.config.free_orbit;
        self.orbit.entered_at = Some(self.replay_time);
        self.orbit.pan = DVec3::ZERO;
        if dist < 0.8 {
            // A worn lens has no useful bearing. Pull back behind the skier.
            self.recenter_orbit(&frame.snapshot);
            return;
        }
        self.orbit.distance = clamp(dist, limits.min_distance_m, limits.max_distance_m);
        self.orbit.pitch = clamp(
            (offset.y / dist).clamp(-1., 1.).asin(),
            limits.min_pitch_rad,
            limits.max_pitch_rad,
        );
        self.orbit.visible_pitch = self.orbit.pitch;
        self.orbit.yaw = offset.x.atan2(offset.z);
        self.orbit.fov_y_rad = fov_y_rad;
    }

    /// Recover a skier-centred view without leaving orbit or changing playback.
    pub(crate) fn recenter_orbit(&mut self, snap: &Snapshot) {
        let behind = -horizontal_travel(snap);
        let limits = &self.config.free_orbit;
        self.orbit.pan = DVec3::ZERO;
        self.orbit.distance = limits.default_distance_m;
        self.orbit.pitch = 0.25;
        self.orbit.visible_pitch = self.orbit.pitch;
        self.orbit.yaw = behind.x.atan2(behind.z);
        self.orbit.fov_y_rad = f64::from(limits.fov_y_deg).to_radians();
    }

    fn evaluate_free_orbit(
        &mut self,
        target: DVec3,
        terrain: &dyn Terrain,
    ) -> (DVec3, DQuat, f64, f32) {
        let horizontal = DVec3::new(sin(self.orbit.yaw), 0., cos(self.orbit.yaw));
        let eye = |pitch| {
            target + (horizontal * cos(pitch) + DVec3::Y * sin(pitch)) * self.orbit.distance
        };
        let floor =
            |p: DVec3| terrain.height(p.x, p.z) + self.config.director.min_ground_clearance_m;
        let mut pos = eye(self.orbit.pitch);
        if pos.y < floor(pos) {
            // Search the orbit itself. A vertical lift would violate maximum zoom.
            let mut low = self.orbit.pitch;
            let mut high = self.config.free_orbit.max_pitch_rad;
            for _ in 0..14 {
                let mid = (low + high) * 0.5;
                let candidate = eye(mid);
                if candidate.y < floor(candidate) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            pos = eye(high);
            // If even maximum pitch is buried, ground clearance takes priority.
            pos.y = pos.y.max(floor(pos));
        }
        // Always use the real horizon. Pitch stops short of either pole, so
        // there is no need to switch the up vector for a top-down view.
        let rot = look_rotation(target - pos, DVec3::Y);
        self.orbit.visible_pitch = (-(rot * DVec3::Z).y).clamp(-1., 1.).asin();
        (
            pos,
            rot,
            self.orbit.fov_y_rad,
            self.config.free_orbit.aperture,
        )
    }
}

// ---------------------------------------------------------------------------
// Plain-function player controls for the app shell
// ---------------------------------------------------------------------------

/// Toggles between play and pause.
pub fn toggle_pause(player: &mut ReplayPlayer) {
    player.paused = !player.paused;
}

/// Scrubs directly to an absolute `replay_time` (clamped to clip bounds) and marks a cut.
pub fn scrub(player: &mut ReplayPlayer, replay_time: f64) {
    let start = player.clip.start_time();
    let end = player.clip.end_time();
    player.replay_time = clamp(replay_time, start, end);
    player.pending_cut = true;
}

/// Scrubs relatively by `delta_s` seconds (positive forward, negative backward).
pub fn scrub_delta(player: &mut ReplayPlayer, delta_s: f64) {
    scrub(player, player.replay_time + delta_s);
}

/// Toggles manual slow-motion (`config.director.slow_mo_scale`) on and off.
pub fn toggle_slow_motion(player: &mut ReplayPlayer) {
    if player.manual_speed.is_some() {
        player.manual_speed = None;
    } else {
        player.manual_speed = Some(player.config.director.slow_mo_scale);
    }
}

/// Jumps to the start of the next planned shot (wrapping around to shot 0).
pub fn next_shot(player: &mut ReplayPlayer) {
    if player.plan.cuts.is_empty() {
        return;
    }
    let cur = player.plan.shot_index_at(player.replay_time);
    let next = (cur + 1) % player.plan.cuts.len();
    player.replay_time = player.plan.cuts[next].0;
    player.pending_cut = true;
}

/// Jumps to the start of the previous planned shot (or restarts current shot if > 0.6 s in).
pub fn prev_shot(player: &mut ReplayPlayer) {
    if player.plan.cuts.is_empty() {
        return;
    }
    let cur = player.plan.shot_index_at(player.replay_time);
    let cur_start = player.plan.cuts[cur].0;
    let target_idx = if player.replay_time - cur_start > 0.6 {
        cur
    } else if cur == 0 {
        player.plan.cuts.len() - 1
    } else {
        cur - 1
    };
    player.replay_time = player.plan.cuts[target_idx].0;
    player.pending_cut = true;
}

/// Enters manual free-orbit camera mode centered on the skier.
pub fn enter_free_orbit(player: &mut ReplayPlayer) {
    if player.is_free_orbit() {
        return;
    }
    if player.kinematics.initialized {
        player.orbit_from(player.kinematics.pos, player.kinematics.fov_y_rad);
    } else {
        player.orbit.entered_at = Some(player.replay_time);
    }
}

/// Exits manual free-orbit mode back to the director's planned cameras.
pub fn exit_free_orbit(player: &mut ReplayPlayer) {
    if let Some(from) = player.orbit.entered_at.take() {
        // Looking around on a paused frame leaves the previous spring
        // exactly where it was. Only a different pose needs a new cut.
        player.pending_cut |= player.replay_time != from;
    }
}

/// Rotate around the subject, truck in the image plane and dolly independently.
/// The left stick travels a fraction of the view per second at any distance.
pub fn orbit_camera(player: &mut ReplayPlayer, look: DVec2, pan: DVec2, zoom: f64, dt: f64) {
    if !player.is_free_orbit() {
        enter_free_orbit(player);
    }
    let fc = &player.config.free_orbit;
    let orbit = &mut player.orbit;
    if pan != DVec2::ZERO {
        let right = DVec3::new(cos(orbit.yaw), 0., -sin(orbit.yaw));
        let up =
            DVec3::Y * cos(orbit.visible_pitch) - right.cross(DVec3::Y) * sin(orbit.visible_pitch);
        let height = 2. * orbit.distance * (orbit.fov_y_rad * 0.5).tan();
        let movement = pan.clamp_length_max(1.) * (height * dt * 0.7);
        orbit.pan =
            (orbit.pan + right * movement.x + up * movement.y).clamp_length_max(fc.max_distance_m);
    }
    orbit.yaw = firn_sim::math::wrap_angle(orbit.yaw + look.x * dt * 1.8);
    if look.y != 0. {
        // Start from the lens the player can see. Reversing at the snow
        // surface should lift immediately, even after holding Down.
        orbit.pitch = clamp(
            orbit.visible_pitch + look.y * dt * 1.2,
            fc.min_pitch_rad,
            fc.max_pitch_rad,
        );
    }
    orbit.distance = clamp(
        orbit.distance * (zoom * dt * 1.4).exp(),
        fc.min_distance_m,
        fc.max_distance_m,
    );
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn first_shot_opens_before_the_rest_and_a_seek_keeps_the_edit() {
    use super::ReplayBuffer;
    use firn_sim::{
        demo::DemoSim,
        test_hill::{Lane, TestHill},
    };
    let hill = TestHill::default();
    let cfg = ReplayConfig::default();
    let mut tape = ReplayBuffer::new(&cfg);
    let mut sim = DemoSim::new(Lane::Powder.centre(), 25., 13.);
    for _ in 0..12_000 {
        sim.step(&hill);
        tape.record(sim.snapshot(), &[], &[]);
    }
    let clip = tape.freeze_through(sim.snapshot());
    let mut player = ReplayPlayer::new(clip, &hill, cfg);
    let whole = player.director.plan(&player.clip, &hill);
    assert!(whole.shots.len() > 2);
    player.step(0., &hill).unwrap();
    assert_eq!(player.plan.shots, whole.shots[..1]);
    assert_eq!(player.plan.slow_mo, whole.slow_mo);
    player.set_aspect(0.75);
    prev_shot(&mut player);
    assert_eq!(player.replay_time(), whole.shots.last().unwrap().start_time);
    player.step(0., &hill).unwrap();
    assert_eq!(player.plan.shots, whole.shots);
    next_shot(&mut player);
    assert_eq!(player.replay_time(), whole.shots[0].start_time);
}
