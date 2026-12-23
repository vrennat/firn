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
    height_response: f64,
    inside: f64,
    clearance: f64,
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
    height: f64,
    boom: f64,
    side: f64,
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
        if matches!(self.mode, Mode::Chase | Mode::Close | Mode::Back) {
            eye += q * DVec3::X * self.side;
            let arm = eye - p;
            let mut reach = 1.0_f64;
            // Start easing before a trunk reaches the line of sight, retract
            // quickly on approach, and extend more slowly after passing it.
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
