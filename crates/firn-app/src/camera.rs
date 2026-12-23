use firn_sim::{
    input::InputFrame,
    math::wrap_angle,
    snapshot::{SimEvent, Snapshot},
    terrain::Terrain,
};
use glam::{DQuat, DVec2, DVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    distance: f64,
    height: f64,
    spring: f64,
    fov: f64,
    widen: f64,
    roll: f64,
    shake: f64,
    compression: f64,
    flight_speed: f64,
}
impl Default for Settings {
    fn default() -> Self {
        ron::from_str(include_str!("../../../data/camera.ron")).unwrap()
    }
}
#[derive(Clone, Copy)]
pub struct View {
    pub eye: DVec3,
    pub direction: DVec3,
    pub roll: f64,
    pub fov: f64,
}
impl View {
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let f = self.direction.as_vec3().normalize();
        let right = f.cross(Vec3::Y).normalize();
        let up = right.cross(f);
        let y = 1.0 / (self.fov.to_radians() as f32 * 0.5).tan();
        // Infinite reverse Z maintains precision across the valley.
        Mat4::from_rotation_z(self.roll as f32)
            * Mat4::from_rows(
                (right * (y / aspect)).extend(0.),
                (up * y).extend(0.),
                glam::Vec4::W * 0.06,
                f.extend(0.),
            )
    }
}
#[derive(Default, PartialEq, Clone, Copy)]
pub enum Mode {
    #[default]
    Chase,
    Close,
    First,
    Scout,
    Back,
}
#[derive(Default)]
pub struct Camera {
    pub cfg: Settings,
    pub mode: Mode,
    angles: DVec2,
    velocity: DVec2,
    free: DVec3,
    trauma: f64,
    landing: f64,
    ready: bool,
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
        let heading = if speed > 0.7 {
            s.velocity
        } else {
            s.pelvis.forward()
        };
        let p = s.com;
        let ahead = p + heading.normalize_or_zero() * 4.;
        let n = terrain.surface(ahead.x, ahead.z).normal();
        let yaw = heading.x.atan2(heading.z);
        let pitch = (-(yaw.sin() * n.x + yaw.cos() * n.z)).atan2(n.y);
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
        let jitter = c.shake * self.trauma.powi(2);
        let mut eye = p - f * c.distance + up * (c.height - c.compression * self.landing);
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
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + 0.28);
        self.free = eye;
        eye += jitter * DVec3::new((113. * s.time).sin(), (87. * s.time).sin(), 0.);
        View {
            eye,
            direction: if scout { f } else { (target - eye).normalize() },
            roll: if scout {
                0.
            } else {
                c.roll * s.control.edge_target + jitter * (69. * s.time).sin()
            },
            fov: (c.fov + c.widen * (speed / 32.).min(1.)).clamp(25., 115.),
        }
    }
}
