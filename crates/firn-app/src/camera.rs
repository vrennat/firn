//! Camera rig: low travel-following chase, close chase, first-person, scout
//! free-flight, uphill look-back, 3D mountain overview, attract, and replay
//! conversion (SPEC section 13.1).

use crate::game::trail::Trail;
use crate::replay::ReplayFrame;
use crate::settings::CameraPreset;
use firn_sim::{
    input::InputFrame,
    math::wrap_angle,
    snapshot::{SimEvent, Snapshot},
    terrain::Terrain,
};
use firn_world::World;
use glam::{DQuat, DVec2, DVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    pub distance: f64,
    pub height: f64,
    pub spring: f64,
    pub fov: f64,
    pub widen: f64,
    pub roll: f64,
    pub shake: f64,
    pub compression: f64,
    pub flight_speed: f64,
    pub height_response: f64,
    pub inside: f64,
    pub clearance: f64,
}

impl Default for Settings {
    fn default() -> Self {
        ron::from_str(include_str!("../../../data/camera.ron")).unwrap()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: DVec3,
    pub direction: DVec3,
    pub roll: f64,
    pub fov: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            eye: DVec3::new(0.0, 2.0, -5.0),
            direction: DVec3::Z,
            roll: 0.0,
            fov: 57.0,
        }
    }
}

impl View {
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let f = self.direction.as_vec3().normalize_or(Vec3::Z);
        let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(f);
        let y = 1.0 / (self.fov.to_radians() as f32 * 0.5).tan();
        // Infinite reverse Z maintains precision across the valley.
        Mat4::from_rotation_z(self.roll as f32)
            * Mat4::from_rows(
                (right * (y / aspect.max(0.1))).extend(0.),
                (up * y).extend(0.),
                glam::Vec4::W * 0.06,
                f.extend(0.),
            )
    }

    /// Projects a world-space point into normalized `[0, 1] x [0, 1]` screen
    /// coordinates (top-left origin). Returns `None` if behind the camera.
    pub fn project_uv(&self, world: DVec3, aspect: f32) -> Option<(f32, f32)> {
        let clip = self.matrix(aspect) * (world - self.eye).as_vec3().extend(1.0);
        if clip.w <= 0.08 {
            return None;
        }
        let ndc_x = clip.x / clip.w;
        let ndc_y = clip.y / clip.w;
        Some((0.5 + 0.5 * ndc_x, 0.5 - 0.5 * ndc_y))
    }

    /// Converts a cinematic [`ReplayFrame`] (`+Z` forward, `+Y` up, `+X` left)
    /// into a renderer [`View`].
    pub fn from_replay(frame: &ReplayFrame) -> Self {
        let dir = (frame.camera_orientation * DVec3::Z).normalize_or(DVec3::Z);
        let cam_up = (frame.camera_orientation * DVec3::Y).normalize_or(DVec3::Y);
        let right = dir.cross(DVec3::Y).normalize_or(DVec3::X);
        let ref_up = right.cross(dir).normalize_or(DVec3::Y);
        let roll = (-cam_up.dot(right)).atan2(cam_up.dot(ref_up));
        Self {
            eye: frame.camera_position,
            direction: dir,
            roll: roll.clamp(-0.6, 0.6),
            fov: f64::from(frame.fov_y_rad).to_degrees().clamp(22.0, 110.0),
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Mode {
    #[default]
    Chase,
    Close,
    First,
    Scout,
    Back,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chase => "Chase",
            Self::Close => "Close",
            Self::First => "First Person",
            Self::Scout => "Scout",
            Self::Back => "Look Back",
        }
    }

    pub fn from_preset(preset: CameraPreset) -> Self {
        match preset {
            CameraPreset::Chase => Self::Chase,
            CameraPreset::Close => Self::Close,
            CameraPreset::First => Self::First,
        }
    }
}

pub struct Camera {
    pub cfg: Settings,
    pub mode: Mode,
    pub user_fov: Option<f64>,
    pub reduced_motion: bool,
    angles: DVec2,
    velocity: DVec2,
    free: DVec3,
    trauma: f64,
    landing: f64,
    ready: bool,
    height: f64,
    boom: f64,
    side: f64,
    overview_eye: DVec3,
    overview_target: DVec3,
    overview_ready: bool,
    lookback_yaw: f64,
    lookback_pitch: f64,
    lookback_zoom: f64,
    lookback_ready: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            cfg: Settings::default(),
            mode: Mode::Chase,
            user_fov: None,
            reduced_motion: false,
            angles: DVec2::ZERO,
            velocity: DVec2::ZERO,
            free: DVec3::ZERO,
            trauma: 0.0,
            landing: 0.0,
            ready: false,
            height: 0.0,
            boom: 1.0,
            side: 0.0,
            overview_eye: DVec3::ZERO,
            overview_target: DVec3::ZERO,
            overview_ready: false,
            lookback_yaw: 0.0,
            lookback_pitch: 0.14,
            lookback_zoom: 1.0,
            lookback_ready: false,
        }
    }
}

impl Camera {
    pub fn cycle(&mut self) {
        use Mode::*;
        self.mode = match self.mode {
            Chase => Close,
            Close => First,
            First => Scout,
            Scout => Back,
            Back => Chase,
        };
        self.ready = false;
    }

    /// Cycles between skiing camera views (`Chase` -> `Close` -> `First`).
    pub fn cycle_ski_mode(&mut self) {
        use Mode::*;
        self.mode = match self.mode {
            Chase => Close,
            Close => First,
            First | Scout | Back => Chase,
        };
        self.ready = false;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.ready = false;
        }
    }

    pub fn reset_cut(&mut self) {
        self.ready = false;
        self.trauma = 0.0;
        self.landing = 0.0;
    }

    /// Places the Scout free-flight camera just above a drop point facing down
    /// the fall line.
    pub fn snap_scout_to(&mut self, position: DVec3, facing: DVec3) {
        let flat = DVec3::new(facing.x, 0.0, facing.z).normalize_or(DVec3::Z);
        self.mode = Mode::Scout;
        self.free = position + DVec3::Y * 5.0 - flat * 4.0;
        self.angles = DVec2::new(flat.x.atan2(flat.z), -0.30);
        self.velocity = DVec2::ZERO;
        self.ready = true;
    }

    pub fn reset_look_back(&mut self) {
        self.lookback_yaw = 0.0;
        self.lookback_pitch = 0.14;
        self.lookback_zoom = 1.0;
        self.lookback_ready = false;
    }

    /// Smoothly frames the 3D mountain overview around the selected drop point,
    /// showing both the summit launch and the skiable face below.
    pub fn overview_view(
        &mut self,
        world: &World,
        drop_index: usize,
        orbit_input: DVec2,
        dt: f64,
    ) -> View {
        let dt = dt.clamp(0.0, 0.05);
        let drops = world.drop_points();
        let idx = drop_index.min(drops.len().saturating_sub(1));
        let (target, desired_eye) = if let Some(dp) = drops.get(idx) {
            let down = DVec3::new(dp.facing.x, 0.0, dp.facing.z).normalize_or(DVec3::Z);
            let right = DVec3::Y.cross(down).normalize_or(DVec3::X);
            // Sit out over the face looking slightly up toward the drop ridge
            // so the selected drop point and the vertical bowl below fill the frame.
            let mid_x = (dp.position.x + down.x * 165.0).clamp(60.0, 3140.0);
            let mid_z = (dp.position.z + down.z * 165.0).clamp(60.0, 3140.0);
            let mid_y = world.height(mid_x, mid_z);
            let focus = dp.position.lerp(DVec3::new(mid_x, mid_y, mid_z), 0.32) + DVec3::Y * 8.0;

            let yaw = orbit_input.x * 0.55;
            let pitch = orbit_input.y * 0.25;
            let offset_dir = (down * yaw.cos() + right * yaw.sin()).normalize();
            let dist = 340.0;
            let mut eye = focus + offset_dir * dist + DVec3::Y * (75.0 + pitch * 110.0);
            eye.x = eye.x.clamp(20.0, 3180.0);
            eye.z = eye.z.clamp(20.0, 3180.0);
            eye.y = eye.y.max(world.height(eye.x, eye.z) + 28.0);
            (focus, eye)
        } else {
            let focus = DVec3::new(1600.0, world.height(1600.0, 1200.0), 1200.0);
            let eye = DVec3::new(1600.0, focus.y + 240.0, 2200.0);
            (focus, eye)
        };

        if !self.overview_ready || self.reduced_motion {
            self.overview_eye = desired_eye;
            self.overview_target = target;
            self.overview_ready = true;
        } else {
            let alpha = 1.0 - (-dt * 4.5).exp();
            self.overview_eye = self.overview_eye.lerp(desired_eye, alpha);
            self.overview_target = self.overview_target.lerp(target, alpha);
        }

        View {
            eye: self.overview_eye,
            direction: (self.overview_target - self.overview_eye).normalize_or(-DVec3::Z),
            roll: 0.0,
            fov: 54.0,
        }
    }

    /// Frames the mountain face looking uphill from below the skier so your
    /// skied line is clearly visible across the slope.
    pub fn look_back_view(
        &mut self,
        trail: &Trail,
        skier_pos: DVec3,
        terrain: &dyn Terrain,
        look: DVec2,
        zoom_delta: f64,
        dt: f64,
    ) -> View {
        let dt = dt.clamp(0.0, 0.05);
        self.lookback_yaw = (self.lookback_yaw + look.x * dt * 1.4).clamp(-1.15, 1.15);
        self.lookback_pitch = (self.lookback_pitch + look.y * dt * 0.9).clamp(-0.20, 0.65);
        self.lookback_zoom = (self.lookback_zoom - zoom_delta * dt * 0.8).clamp(0.45, 2.2);

        let (target, downhill_dir, span) = if let Some((lo, hi, start, end)) = trail.summary() {
            let center = (lo + hi) * 0.5;
            let raw = DVec3::new(end.x - start.x, 0.0, end.z - start.z);
            let dir = raw.normalize_or(DVec3::Z);
            let span = (hi - lo).length().clamp(28.0, 420.0);
            (center + DVec3::Y * 4.0, dir, span)
        } else {
            let s = terrain.surface(skier_pos.x, skier_pos.z);
            let down = DVec3::new(-s.dhdx, 0.0, -s.dhdz).normalize_or(DVec3::Z);
            (skier_pos - down * 25.0 + DVec3::Y * 8.0, down, 60.0)
        };

        let right = DVec3::Y.cross(downhill_dir).normalize_or(DVec3::X);
        let horiz_dir = (downhill_dir * self.lookback_yaw.cos()
            + right * self.lookback_yaw.sin())
        .normalize();
        let dist = (span * 0.95).clamp(32.0, 320.0) * self.lookback_zoom;
        let elev = self.lookback_pitch;
        let mut eye = target + horiz_dir * (dist * elev.cos()) + DVec3::Y * (dist * elev.sin());
        let min_y = terrain.height(eye.x, eye.z) + 4.5;
        if eye.y < min_y {
            eye.y = min_y;
        }
        self.lookback_ready = true;

        View {
            eye,
            direction: (target - eye).normalize_or(-DVec3::Z),
            roll: 0.0,
            fov: 52.0,
        }
    }

    pub fn update(
        &mut self,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        input: InputFrame,
        look: DVec2,
    ) -> View {
        let c = self.cfg;
        let dt = dt.min(0.05);
        for e in &s.events {
            match *e {
                SimEvent::Landing { speed } => {
                    self.landing = (speed / 7.).min(1.);
                    self.trauma = self.landing;
                }
                SimEvent::BodyImpact { speed, .. } | SimEvent::ObstacleHit { speed, .. } => {
                    self.trauma = (speed / 9.).min(1.)
                }
                SimEvent::Crash { .. } => self.trauma = 1.,
                _ => {}
            }
        }
        let speed = s.velocity.length();
        // Chase follows direction of travel, not ski yaw (SPEC 13.1).
        let heading = if speed > 0.7 {
            s.velocity
        } else {
            s.pelvis.forward()
        };
        let mut p = s.com;
        let yaw = heading.x.atan2(heading.z);
        // A chord across several bumps gives the fall line without chasing
        // individual mogul normals. Predict descent before filtering height.
        let ground =
            |offset: f64| terrain.height(p.x + yaw.sin() * offset, p.z + yaw.cos() * offset);
        let grade = (ground(5.) - ground(-2.)) / 7.;
        let pitch = grade.atan();
        if !self.ready {
            self.height = p.y;
            self.boom = 1.;
            self.side = 0.;
        }
        self.height += speed * pitch.sin() * dt;
        self.height += (p.y - self.height) * (1. - (-dt * c.height_response).exp());
        self.height = self.height.clamp(p.y - 0.46, p.y + 0.46);
        p.y = self.height;
        self.side += (-c.inside * s.control.edge_target - self.side) * (1. - (-dt * 7.).exp());
        let scout = self.mode == Mode::Scout;
        if scout {
            self.angles += DVec2::new(-look.x, look.y) * dt * 1.9;
        } else {
            let target = DVec2::new(yaw - look.x * 1.65, pitch + look.y * 0.68);
            if !self.ready {
                self.angles = target;
                self.velocity = DVec2::ZERO;
            }
            let delta = DVec2::new(
                wrap_angle(self.angles.x - target.x),
                self.angles.y - target.y,
            );
            let w = c.spring;
            let e = (-w * dt).exp();
            let b = self.velocity + w * delta;
            self.angles = target + (delta + b * dt) * e;
            self.velocity = (self.velocity - b * w * dt) * e;
        }
        self.ready = true;
        self.angles.y = self.angles.y.clamp(-1.47, 1.47);
        let q = DQuat::from_rotation_y(self.angles.x) * DQuat::from_rotation_x(-self.angles.y);
        let f = q * DVec3::Z;
        let up = q * DVec3::Y;
        self.trauma = (self.trauma - dt * 1.6).max(0.);
        self.landing *= (-7. * dt).exp();
        let motion_scale = if self.reduced_motion { 0.0 } else { 1.0 };
        let jitter = c.shake * self.trauma.powi(2) * motion_scale;
        let mut eye =
            p - f * c.distance + up * (c.height - c.compression * self.landing * motion_scale);
        let mut target = p + f * 1.6;
        match self.mode {
            Mode::Chase => {}
            Mode::Close => eye = p - f * 2.35 + up * 0.72,
            Mode::Back => {
                eye = p + f * c.distance + up * 0.95;
                target = p - f * 1.2;
            }
            Mode::First => {
                eye = s.upper.p + DVec3::Y * 0.39 + f * 0.22;
                target = eye + f;
            }
            Mode::Scout => {
                eye = self.free
                    + (f * input.stance() - q * DVec3::X * input.steer()
                        + DVec3::Y * (input.right() - input.left()))
                        * c.flight_speed
                        * dt;
                target = eye + f;
            }
        }
        if matches!(self.mode, Mode::Chase | Mode::Close | Mode::Back) {
            eye += q * DVec3::X * (self.side * motion_scale);
            let arm = eye - p;
            let mut reach = 1.0_f64;
            terrain.obstacles(p.x, p.z, arm.length() + 3., &mut |o| {
                let v = o.position - p;
                let t = ((v.x * arm.x + v.z * arm.z) / (arm.x * arm.x + arm.z * arm.z).max(0.001))
                    .clamp(0., 1.);
                let gap = v - arm * t;
                if gap.y > o.radius + c.clearance || gap.y < -o.height - o.radius - c.clearance {
                    return;
                }
                let r = gap.x.hypot(gap.z) - o.radius;
                let f = firn_sim::math::smoothstep(c.clearance, c.clearance + 1.5, r);
                reach = reach.min((t - 0.18).max(0.34) * (1. - f) + f);
            });
            for k in 1..=12 {
                let t = k as f64 / 12.;
                let point = p + arm * t;
                let gap = point.y - terrain.height(point.x, point.z);
                if gap < c.clearance {
                    reach = reach.min((t - 0.1).max(0.34));
                }
            }
            self.boom +=
                (reach - self.boom) * (1. - (-dt * if reach < self.boom { 25. } else { 4. }).exp());
            eye = p + arm * self.boom;
            target = p + (target - p) * self.boom;
        }
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + 0.28);
        self.free = eye;
        eye += jitter * DVec3::new((113. * s.time).sin(), (87. * s.time).sin(), 0.);
        let base_fov = self.user_fov.unwrap_or(c.fov);
        View {
            eye,
            direction: if scout {
                f
            } else {
                (target - eye).normalize_or(DVec3::Z)
            },
            roll: if scout {
                0.
            } else {
                (c.roll * s.control.edge_target + jitter * (69. * s.time).sin()) * motion_scale
            },
            fov: (base_fov + c.widen * motion_scale * (speed / 32.).min(1.)).clamp(25., 115.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::Ride;
    use firn_sim::test_hill::Lane;

    #[test]
    fn chase_keeps_head_and_centre_in_safe_area_at_sixty_hz() {
        for lane in [Lane::Groomed, Lane::Moguls] {
            let mut ride = Ride::new(lane);
            let mut camera = Camera::default();
            let dt = 1. / 60.;
            let mut worst = 0_f32;
            for _ in 0..1440 {
                let s = ride.advance(dt, InputFrame::default());
                let v = camera.update(&s, &*ride.hill, dt, InputFrame::default(), DVec2::ZERO);
                for p in [s.com, s.upper.point(DVec3::Y * 0.54)] {
                    let clip = v.matrix(16. / 9.) * (p - v.eye).as_vec3().extend(1.);
                    let ndc = clip.x.abs().max(clip.y.abs()) / clip.w;
                    worst = worst.max(ndc);
                    assert!(
                        clip.w > 0.06 && ndc < 0.8,
                        "{lane:?} tick {} {clip:?}",
                        s.tick
                    );
                }
            }
            eprintln!("{lane:?} largest absolute NDC {worst}");
        }
    }

    #[test]
    fn blue_amphitheatre_frames_animated_helmet_on_descent() {
        use crate::character::{AnimView, Animator, Bone, CharacterTuning};
        let mut ride = Ride::mountain(3, None).unwrap();
        let mut animator = Animator::new(&CharacterTuning::default());
        let mut camera = Camera::default();
        let dt = 1. / 60.;
        for _ in 0..600 {
            let s = ride.advance(dt, InputFrame::default());
            let hill = &*ride.hill;
            let view = camera.update(&s, hill, dt, InputFrame::default(), DVec2::ZERO);
            let pose = animator.update(
                &s,
                &AnimView {
                    ground: &|x, z| hill.height(x, z),
                    dt,
                    look_ahead: None,
                },
            );
            let head =
                animator
                    .skeleton()
                    .world_bone_position(Bone::Head, pose.origin, &pose.bones);
            for point in [s.com, head + DVec3::Y * 0.19] {
                let clip = view.matrix(3024. / 1964.) * (point - view.eye).as_vec3().extend(1.);
                assert!(
                    clip.w > 0.06 && clip.x.abs().max(clip.y.abs()) < 0.8 * clip.w,
                    "tick {} {clip:?}",
                    s.tick
                );
            }
        }
    }
}
