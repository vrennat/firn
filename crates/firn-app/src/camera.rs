//! Cameras: the views to ski with, scout free-flight, 3D
//! mountain overview, attract, and replay conversion (SPEC section 13.1).

mod fall;
mod flight;
pub mod lens;
mod mount;
mod overview;
pub(crate) mod photo;
mod prefs;
mod response;
pub mod rig;
mod scout;

use crate::character::springs::DampedSpring1;
use crate::replay::{ReplayFrame, ShotKind};
use firn_sim::{
    input::InputFrame,
    math::{lerp, smoothstep, wrap_angle},
    skier::Landed,
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::{ObstacleKind, Terrain},
};
use glam::{DQuat, DVec2, DVec3, Mat4, Vec3, Vec4};
pub(crate) use mount::helmet_eye;
pub use prefs::{CameraPreset, Prefs};
pub use rig::Rig;
use serde::{Deserialize, Serialize};

/// The field of view the rigs are drawn up for, degrees. The player's own
/// setting makes every view wider or narrower by its difference from this.
pub const PLAIN_FOV: f64 = 57.0;

/// How much of what speed does to a view shows all the time under Reduced Motion. The snow
/// then runs about as fast as it did before the views answered speed.
const STEADY: f64 = 0.05;

/// The hardest a skier pulls away from the camera or runs up on it, m/s2. A landing or a
/// knock changes the speed much faster, and is not meant to throw the camera about.
const PULL: f64 = 14.;

/// The skier runs up on the camera, or pulls away from it, by no more than this share of
/// the arm.
const CLOSE: f64 = 0.22;
const AWAY: f64 = 0.30;

/// The furthest the arm stands to the side to look past the skier, m.
const ASIDE: f64 = 1.2;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    /// Speed of the scout camera, m/s.
    pub flight_speed: f64,
    /// How fast the camera follows the skier up and down, per second.
    pub height_response: f64,
    /// Room kept to trees and rocks, m.
    pub clearance: f64,
    pub pace: response::Pace,
    /// See [`Shot::smear`].
    pub smear: [f64; 3],
    pub air: flight::Tuning,
    pub action: Rig,
    pub chase: Rig,
    pub helmet: Rig,
    pub ski: Rig,
    pub drone: Rig,
    /// Every view during a fall.
    pub fall: fall::Tuning,
}

impl Settings {
    pub fn rig(&self, mode: Mode) -> &Rig {
        match mode {
            Mode::Action => &self.action,
            Mode::Chase | Mode::Scout => &self.chase,
            Mode::Helmet => &self.helmet,
            Mode::Ski => &self.ski,
            Mode::Drone => &self.drone,
        }
    }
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
    pub shot: Shot,
}

impl View {
    /// Turned down and to the left, rad.
    pub fn nodded(self, [down, left]: [f64; 2]) -> Self {
        if down == 0. && left == 0. {
            return self;
        }
        let right = self.direction.cross(DVec3::Y).normalize_or_zero();
        let turn = DQuat::from_rotation_y(left) * DQuat::from_scaled_axis(-right * down);
        Self {
            direction: turn * self.direction,
            ..self
        }
    }
}

/// What the lens and the body of the camera do to the picture. The default is a
/// plain one: straight lines, no blur of its own, brightness as metered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// How much of the wearer's head and torso to hide. Fades out when
    /// the camera leaves the skier to watch a fall.
    pub worn: f64,
    /// Peripheral falloff and colour at the rim of a wide action lens.
    pub optics: f64,
    /// See [`lens::Lens::bend`].
    pub bend: f64,
    /// How long the shutter is open, s. What is on the way through the picture is drawn
    /// as long as it goes in that time, at any frame rate.
    pub shutter: f64,
    /// The picture is sharp this near its middle and shows all of the blur this far
    /// from it, both with 1 for its width and its height. And the longest blur, in widths.
    pub smear: [f64; 3],
    /// Brighter or darker than metered, in stops.
    pub stops: f64,
    /// Snow stuck to the glass, 0 to 1.
    pub glass: f64,
    /// Only the independent Photo Mode lens sets this.
    pub focus: photo::Focus,
}

impl Default for Shot {
    fn default() -> Self {
        Self {
            worn: 0.0,
            optics: 0.0,
            bend: 0.0,
            shutter: 1. / 120.,
            smear: [0.0, 0.01, 0.02],
            stops: 0.0,
            glass: 0.0,
            focus: photo::Focus::default(),
        }
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            eye: DVec3::new(0.0, 2.0, -5.0),
            direction: DVec3::Z,
            roll: 0.0,
            fov: PLAIN_FOV,
            shot: Shot::default(),
        }
    }
}

impl View {
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let f = self.direction.as_vec3().normalize_or(Vec3::Z);
        let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(f);
        let (sin, cos) = (self.roll as f32).sin_cos();
        let (right, up) = (right * cos - up * sin, right * sin + up * cos);
        let aspect = aspect.max(0.1);
        let y = 1.0 / lens::edge(self.fov, self.shot.bend, f64::from(aspect)).0 as f32;
        // Infinite reverse Z maintains precision across the valley.
        Mat4::from_rows(
            (right * (y / aspect)).extend(0.),
            (up * y).extend(0.),
            Vec4::W * 0.06,
            f.extend(0.),
        )
    }

    /// How the picture bends, for `lens.wgsl`.
    pub fn lens(&self, aspect: f32) -> Vec4 {
        lens::uniform(self.fov, self.shot.bend, f64::from(aspect.max(0.1)))
    }

    /// Projects a world-space point into normalized `[0, 1] x [0, 1]` screen
    /// coordinates (top-left origin). Returns `None` if behind the camera.
    pub fn project_uv(&self, world: DVec3, aspect: f32) -> Option<(f32, f32)> {
        let clip = self.matrix(aspect) * (world - self.eye).as_vec3().extend(1.0);
        if clip.w <= 0.08 {
            return None;
        }
        let at = glam::Vec2::new(clip.x, clip.y) / clip.w;
        let at = lens::place(at.as_dvec2(), self.lens(aspect)).as_vec2();
        Some((0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y))
    }

    /// Converts a cinematic [`ReplayFrame`] (`+Z` forward, `+Y` up, `+X` left)
    /// into a renderer [`View`].
    pub fn from_replay(frame: &ReplayFrame) -> Self {
        let dir = (frame.camera_orientation * DVec3::Z).normalize_or(DVec3::Z);
        let cam_up = (frame.camera_orientation * DVec3::Y).normalize_or(DVec3::Y);
        let right = dir.cross(DVec3::Y).normalize_or(DVec3::X);
        let ref_up = right.cross(dir).normalize_or(DVec3::Y);
        let roll = (-cam_up.dot(right)).atan2(cam_up.dot(ref_up));
        // Free Orbit retains the underlying cut's kind but leaves the mount.
        let helmet = frame.shot_kind == ShotKind::Helmet && !frame.free_orbit;
        Self {
            eye: frame.camera_position,
            direction: dir,
            roll: roll.clamp(-0.6, 0.6),
            fov: f64::from(frame.fov_y_rad)
                .to_degrees()
                .clamp(crate::replay::director::TELEPHOTO_DEG, 110.0),
            shot: Shot {
                worn: f64::from(helmet),
                ..Shot::default()
            },
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Mode {
    #[default]
    Action,
    Chase,
    Helmet,
    Ski,
    Drone,
    Scout,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scout => "Scout",
            _ => self.preset().label(),
        }
    }

    /// The view whose name begins with `name`, whatever the case and spaces.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn named(name: &str) -> Option<Self> {
        let plain = |s: &str| s.replace(' ', "").to_lowercase();
        CameraPreset::ALL
            .into_iter()
            .find(|p| plain(p.label()).starts_with(&plain(name)))
            .map(Self::from_preset)
    }

    pub fn from_preset(preset: CameraPreset) -> Self {
        match preset {
            CameraPreset::Action => Self::Action,
            CameraPreset::Chase => Self::Chase,
            CameraPreset::First => Self::Helmet,
            CameraPreset::Ski => Self::Ski,
            CameraPreset::Drone => Self::Drone,
        }
    }

    fn preset(self) -> CameraPreset {
        CameraPreset::ALL
            .into_iter()
            .find(|&p| Self::from_preset(p) == self)
            .unwrap_or_default()
    }

    fn next(self) -> Self {
        let all = CameraPreset::ALL;
        let i = all.iter().position(|&p| Self::from_preset(p) == self);
        Self::from_preset(all[i.map_or(0, |i| (i + 1) % all.len())])
    }
}

#[derive(Clone)]
pub struct Camera {
    pub cfg: Settings,
    pub mode: Mode,
    pub user_fov: Option<f64>,
    pub reduced_motion: bool,
    /// The player's share of the bend of the lenses and of the shaking, 0 to 1.
    pub curve: f64,
    pub shake: f64,
    angles: DVec2,
    velocity: DVec2,
    free: DVec3,
    /// The way the last picture looked.
    way: DVec3,
    trauma: f64,
    impact_age: f64,
    response: response::Response,
    ready: bool,
    height: f64,
    boom: f64,
    /// How far the arm stands to the left of the skier, m.
    side: f64,
    /// The side it keeps to while he would hide a tree or rock, 1 for the left and 0 with
    /// nothing ahead, and how far it has to stand there, m.
    keep: f64,
    clear: DampedSpring1,
    /// Lifts the end of the arm over a lip or a bank behind the skier, m.
    raised: f64,
    mount: mount::Mount,
    /// Steepness of the slope ahead, smoothed, radians.
    steep: f64,
    /// Where the camera hangs beside its place, and how fast that changes.
    drag: DVec3,
    drift: DVec3,
    /// The way the skier travels, and how far he has pulled away along it, m.
    course: DVec3,
    behind: DampedSpring1,
    /// Which side of him the camera keeps to, -1 to 1 for the right, and how far it
    /// looks into the turn.
    shoulder: f64,
    into: DampedSpring1,
    fov: f64,
    /// The player's settings that shape the view, at the last picture.
    asked: (Option<f64>, bool),
    last_velocity: DVec3,
    glass: f64,
    witness: fall::Witness,
    /// Eye of the view in use from the middle of the body, before a fall takes over.
    next: DVec3,
    flight: flight::Flight,
    overview: overview::Overview,
    scout: scout::Scout,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            cfg: Settings::default(),
            mode: Mode::default(),
            user_fov: None,
            reduced_motion: false,
            curve: 1.0,
            shake: 1.0,
            angles: DVec2::ZERO,
            velocity: DVec2::ZERO,
            free: DVec3::ZERO,
            way: DVec3::Z,
            trauma: 0.0,
            impact_age: 0.0,
            response: Default::default(),
            ready: false,
            height: 0.0,
            boom: 1.0,
            side: 0.0,
            keep: 0.0,
            clear: DampedSpring1::new(0.),
            raised: 0.0,
            mount: mount::Mount::default(),
            steep: 0.0,
            drag: DVec3::ZERO,
            drift: DVec3::ZERO,
            course: DVec3::Z,
            behind: DampedSpring1::new(0.),
            shoulder: 0.0,
            into: DampedSpring1::new(0.),
            fov: PLAIN_FOV,
            asked: (None, false),
            last_velocity: DVec3::ZERO,
            glass: 0.0,
            witness: fall::Witness::default(),
            next: DVec3::ZERO,
            flight: flight::Flight::default(),
            overview: Default::default(),
            scout: Default::default(),
        }
    }
}

impl Camera {
    fn adjusted_fov(&self, fov: f64) -> f64 {
        let wider = self.user_fov.unwrap_or(PLAIN_FOV) - PLAIN_FOV;
        (fov + wider).clamp(25., 115.)
    }

    fn lens_range(&self, lens: lens::Lens) -> [f64; 2] {
        [lens.fov, lens.fov + lens.widen].map(|angle| self.adjusted_fov(angle))
    }

    /// Vertical angles of this lens on snow, at rest and at full speed.
    pub fn ski_fov(&self, mode: Mode) -> [f64; 2] {
        let [slow, full] = self.lens_range(self.cfg.rig(mode).lens);
        if self.reduced_motion {
            [slow + STEADY * (full - slow); 2]
        } else {
            [slow, full]
        }
    }

    /// Goes on to the next view to ski with.
    pub fn cycle_ski_mode(&mut self) {
        self.set_mode(self.mode.next());
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.scout = Default::default();
            self.mode = mode;
            self.ready = false;
        }
    }

    pub fn reset_cut(&mut self) {
        self.ready = false;
        self.trauma = 0.0;
        self.impact_age = 0.0;
        self.glass = 0.0;
        self.witness = Default::default();
        self.flight = Default::default();
    }

    /// Places the Scout free-flight camera just above a drop point facing down
    /// the fall line.
    pub fn snap_scout_to(&mut self, position: DVec3, facing: DVec3) {
        self.reset_cut();
        self.scout = Default::default();
        let flat = DVec3::new(facing.x, 0.0, facing.z).normalize_or(DVec3::Z);
        self.mode = Mode::Scout;
        self.free = position + DVec3::Y * 5.0 - flat * 4.0;
        self.angles = DVec2::new(flat.x.atan2(flat.z), -0.30);
        self.velocity = DVec2::ZERO;
        self.ready = true;
    }

    /// The numbers of the view in use.
    pub fn rig(&self) -> Rig {
        *self.cfg.rig(self.mode)
    }

    pub fn update(
        &mut self,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        input: InputFrame,
        look: DVec2,
    ) -> View {
        // A replay that starts over or is wound back goes to an earlier time.
        let dt = dt.clamp(0., 0.05);
        let cut = !self.ready;
        self.response.update(&self.cfg.pace, s, dt, cut);
        self.feel(s, dt);
        if self.rig().worn {
            // A change of camera mid-fall must not carry the outside view
            // (or its return spring) onto the helmet.
            self.witness = Default::default();
        } else if self.mode != Mode::Scout && self.ready {
            let (mut c, last) = (self.cfg.fall, [self.free, self.way]);
            if self.witness.manual() || look != DVec2::ZERO {
                c.floor = c.floor.max(self.rig().floor);
            }
            self.witness.step(&c, s, terrain, dt, last, self.next, look);
        }
        self.flight.step(&self.cfg.air, s, terrain, dt);
        let share = self.witness.weight();
        let (calm, fast) = if self.reduced_motion {
            (0.0, STEADY)
        } else {
            (1.0, self.response.fast.pos)
        };
        // Where the player's own setting leaves less room, all of the change gets smaller
        // instead of stopping short, or he would grow as he goes faster. A third of it stays
        // with the widest lens too, which has nothing else to show speed with.
        let rig = self.rig();
        let [slow, full] = self.lens_range(rig.lens);
        let part = (full - slow) / rig.lens.widen.max(1e-6);
        let rig = rig.at(fast * lerp(0.33, 1., part.clamp(0., 1.)));
        let mut eye;
        let mut direction;
        let mut roll = rig.roll * self.response.lean * calm;
        if self.mode == Mode::Scout {
            (eye, direction) = self.fly(terrain, dt, input, look);
        } else {
            let orbit = if rig.worn || s.mode == SkierMode::Crashed {
                DVec2::ZERO
            } else {
                look
            };
            let slope = self.turn(s, terrain, dt, orbit, &rig);
            if share >= 1. {
                // Nothing to swing round to when the skier stands again.
                (self.angles.x, self.velocity.x) = (self.witness.yaw(), 0.);
            }
            (eye, direction) = if rig.worn {
                if !self.ready {
                    self.mount = mount::Mount::default();
                }
                let tilt =
                    self.mount.step(s, dt, self.response.compression.max(0.)) * self.shake * calm;
                let (place, aim, bank) = self.ride_along(s, dt, slope, &rig, look, tilt);
                roll = bank;
                (place, aim)
            } else {
                self.follow(s, terrain, dt, slope, &rig, calm)
            };
        }
        self.next = eye - s.com;
        if share > 0. {
            (eye, direction) = self.witness.mix(s.com, [eye, direction]);
        }
        self.ready = true;
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + rig.floor);
        let flex = rig.flex * self.shake * calm * (1. - share);
        let [aside, up] = self.response.give.map(|g| g.pos * flex);
        if self.mode != Mode::Scout && up != 0. {
            // The end of the pole sags when he is thrown up, and so it looks up.
            direction = Self::raise(direction, up);
        }
        (self.free, self.way) = (eye, direction);
        // The mount flexes along the camera axes. Start a knock at its
        // contact time so the first kick never depends on the replay clock.
        let movement = rig.shake * self.shake * calm * (1. - share);
        let jolt = movement * self.trauma.powi(2);
        let age = self.impact_age;
        if self.mode != Mode::Scout && movement > 0. {
            let right = direction.cross(DVec3::Y).normalize_or_zero();
            let up = right.cross(direction);
            let bounce = self.response.vibration(s.time) * movement;
            eye += right * (jolt * 0.42 * (29. * age).sin())
                + up * (bounce - jolt * 0.65 * (43. * age).sin());
            eye.y = eye.y.max(terrain.height(eye.x, eye.z) + rig.floor);
            if !rig.worn || (jolt > 0. && direction.y.abs() < 0.99) {
                direction = Self::raise(direction, -0.24 * jolt * (32. * age).sin());
            }
        }
        if rig.worn && s.mode == SkierMode::Crashed {
            // The snow floor can lift a downturned lens into the head.
            // Clear the helmet after shake, then check the new patch of snow.
            let head = s.ragdoll[firn_sim::snapshot::RagdollBone::Head as usize].p;
            let offset = eye - head;
            if offset.length_squared() < 0.16 * 0.16 {
                let away = offset.with_y(offset.y.max(0.)).normalize_or(DVec3::Y);
                eye = head + away * 0.16;
                eye.y = eye.y.max(terrain.height(eye.x, eye.z) + rig.floor);
            }
        }
        let worn = f64::from(rig.worn);
        let shot = Shot {
            worn,
            optics: worn * self.curve * calm,
            bend: (rig.lens.bend + (self.cfg.fall.bend - rig.lens.bend) * share) * self.curve,
            shutter: rig.shutter,
            smear: self.cfg.smear,
            stops: rig.stops,
            glass: self.glass * calm,
            focus: photo::Focus::default(),
        };
        if self.mode == Mode::Scout {
            return View {
                eye,
                direction,
                roll: 0.,
                fov: self.user_fov.unwrap_or(PLAIN_FOV),
                shot,
            };
        }
        let aloft = self.cfg.air.wide * calm * self.flight.share(rig.aloft);
        let fov = lerp(slow, full, fast) + aloft;
        let fov = lerp(fov, self.adjusted_fov(self.cfg.fall.fov), share);
        // A fall moves the whole camera, and the lens goes with it, or he would look small
        // until it has closed. The player's own change of it shows at once.
        let asked = (self.user_fov, self.reduced_motion);
        let cut = cut || std::mem::replace(&mut self.asked, asked) != asked;
        let step = self.cfg.pace.zoom * (1. + 5. * share) * dt;
        let step = if cut { f64::MAX } else { step };
        self.fov += (fov - self.fov).clamp(-step, step);
        View {
            eye,
            direction,
            roll: if self.reduced_motion {
                0.0
            } else {
                roll * (1. - share) + aside + 0.22 * jolt * (24. * age).cos()
            },
            fov: self.fov.clamp(25., 115.),
            shot,
        }
    }

    /// Keep the selected lens. External cameras orbit to the other end of
    /// their arm. The helmet looks back over the skier even during a spin.
    pub(crate) fn look_behind(&self, s: &Snapshot, terrain: &dyn Terrain, forward: View) -> View {
        let rig = self.rig();
        if !rig.worn && self.mode != Mode::Scout {
            // Half a turn around the slope normal preserves the camera's
            // position above the run, even when looking back up a steep pitch.
            let up = self.facing() * DVec3::Y;
            let turn = |v: DVec3| 2. * up * up.dot(v) - v;
            let pivot = s.com.with_y(self.height);
            let arm = turn(forward.eye - pivot);
            let room = self.cfg.clearance.min(0.5 * (0.9 + rig.up).max(0.1));
            let reach = self.clear_arm(terrain, pivot, arm, true, room);
            let mut eye = pivot + arm * reach;
            eye.y = eye.y.max(terrain.height(eye.x, eye.z) + rig.floor);
            let aim = pivot + (arm + turn(forward.direction) * arm.length()) * reach;
            return View {
                eye,
                direction: (aim - eye).normalize_or(turn(forward.direction)),
                roll: 0.,
                ..forward
            };
        }
        let bearing = DVec3::new(self.angles.x.sin(), 0., self.angles.x.cos());
        let back = if s.velocity.length() > 1. || s.trick.on {
            -self.course.with_y(0.).normalize_or(bearing)
        } else {
            -bearing
        };
        let mut eye = s.com.with_y(self.height + 1.1) + back * 0.45;
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + 0.75);
        // Aim just below the reverse slope so a close follower stays in frame.
        View {
            eye,
            direction: Self::raise(back, (-self.steep - 0.1).clamp(-0.8, 0.8)),
            roll: 0.,
            ..forward
        }
    }

    /// Landings, knocks and snow in the face since the last frame.
    fn feel(&mut self, s: &Snapshot, dt: f64) {
        self.trauma = (self.trauma - dt * 1.6).max(0.);
        self.impact_age += dt;
        let mut hit = 0_f64;
        for e in &s.events {
            let impulse = match *e {
                SimEvent::Landing { speed } => {
                    let weight = (speed / 7.).clamp(0., 1.);
                    self.response.land(weight);
                    weight
                }
                SimEvent::BodyImpact { speed, .. } | SimEvent::ObstacleHit { speed, .. } => {
                    (speed / 9.).clamp(0., 1.)
                }
                SimEvent::Trick {
                    landed: Landed::Sketchy,
                    ..
                } => 0.48,
                SimEvent::Crash { .. } => smoothstep(2., 16., s.velocity.length()),
                SimEvent::WaterEntry { velocity, .. } => smoothstep(2., 25., velocity.length()),
                _ => 0.,
            };
            hit = hit.max(impulse);
        }
        if hit > self.trauma {
            self.impact_age = 0.;
            self.trauma = hit;
        }
        // Snow over the knees at speed flies into the lens, not every ride in
        // powder. The wind clears it again.
        let deep = s.skis.iter().map(|k| k.sinkage).fold(0., f64::max);
        let speed = s.velocity.length();
        let plume = smoothstep(3., 24., s.skis[0].spray_rate + s.skis[1].spray_rate);
        let hit = smoothstep(0.24, 0.5, deep) * smoothstep(4., 17., speed) * plume;
        // In a fall it steps back out of the snow, and has to show the skier.
        let (hit, dry) = if s.mode == SkierMode::Crashed {
            (0., 3.5)
        } else {
            (hit * 0.72, 0.42 + 0.036 * speed)
        };
        self.glass += (hit - self.glass).max(0.) * (1. - (-5. * dt).exp());
        self.glass *= (-dry * dt).exp();
    }

    /// Swings the camera round to the way the skier travels, not where his skis
    /// point (SPEC 13.1). Returns how steep the slope ahead is, radians.
    fn turn(
        &mut self,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        look: DVec2,
        rig: &Rig,
    ) -> f64 {
        let speed = s.velocity.length();
        // At the top of a wall the motion can be almost vertical. Hold
        // the last bearing instead of following a spinning pair of boots.
        let heading = if s.velocity.x.hypot(s.velocity.z) > 0.7 {
            s.velocity
        } else if self.ready && (speed > 0.7 || s.trick.on) {
            DVec3::new(self.angles.x.sin(), 0., self.angles.x.cos())
        } else {
            s.pelvis.forward()
        };
        let p = s.com;
        let yaw = heading.x.atan2(heading.z);
        // A chord across several bumps gives the fall line without chasing
        // individual mogul normals. Predict descent before filtering height.
        let ground =
            |offset: f64| terrain.height(p.x + yaw.sin() * offset, p.z + yaw.cos() * offset);
        let mut pitch = ((ground(5.) - ground(-2.)) / 7.).atan();
        if rig.aloft > 0. {
            // Over an edge the skier flies on, and the camera with them.
            pitch = pitch.max(flight::path(s.velocity, 5.) - self.cfg.air.edge);
        }
        if !self.ready {
            self.height = p.y;
            self.boom = 1.;
            (self.side, self.keep, self.raised) = (0., 0., 0.);
            self.drag = DVec3::ZERO;
            self.drift = DVec3::ZERO;
            self.course = heading.normalize_or(DVec3::Z);
            self.behind = DampedSpring1::new(0.);
            (self.shoulder, self.into) = (0., self.behind);
            self.last_velocity = s.velocity;
        }
        if speed > 1. {
            // The way over the last eighth of a second. A single bump does not turn it.
            let way = s.velocity / speed;
            let turned = self.course.lerp(way, 1. - (-dt * 8.).exp());
            self.course = turned.normalize_or(way);
        }
        let aloft = self.flight.share(rig.aloft);
        let climb = speed * pitch.sin();
        self.height += (climb + (s.velocity.y - climb) * aloft) * dt;
        self.height += (p.y - self.height) * (1. - (-dt * self.cfg.height_response).exp());
        let slack = 0.46 + (self.cfg.air.slack - 0.46) * aloft;
        self.height = self.height.clamp(p.y - slack, p.y + slack);
        // Off the snow the slope below says nothing about the way.
        let pitch = self.flight.pitch(pitch, rig.aloft);
        let lean = self.response.lean;
        let turning = s.mode == SkierMode::Skiing;
        // After a turn it stays on the inside of it. A small correction does not count. It
        // changes over in about a third of a second: on the way it is right behind him.
        if turning && lean.abs() > 0.2 {
            self.shoulder += (lean.signum() - self.shoulder) * (1. - (-dt * 3.5).exp());
        }
        let into = if turning { lean } else { 0. };
        self.into.step(into, 6., 1., dt);
        let target = DVec2::new(yaw - look.x * 1.65, pitch + look.y * 0.68);
        if !self.ready {
            self.angles = target;
            self.velocity = DVec2::ZERO;
            self.steep = pitch;
        }
        let delta = DVec2::new(
            wrap_angle(self.angles.x - target.x),
            self.angles.y - target.y,
        );
        let w = rig.spring;
        let e = (-w * dt).exp();
        let b = self.velocity + w * delta;
        self.angles = target + (delta + b * dt) * e;
        self.velocity = (self.velocity - b * w * dt) * e;
        self.angles.y = self.angles.y.clamp(-1.47, 1.47);
        self.steep += (pitch - self.steep) * (1. - (-dt * w * 0.5).exp());
        self.steep
    }

    fn facing(&self) -> DQuat {
        DQuat::from_rotation_y(self.angles.x) * DQuat::from_rotation_x(-self.angles.y)
    }

    /// Looks `up` radians further up than `way`.
    fn raise(way: DVec3, up: f64) -> DVec3 {
        let flat = way.x.hypot(way.z);
        let pitch = (way.y.atan2(flat) + up).clamp(-1.47, 1.47);
        let ahead = DVec3::new(way.x, 0., way.z).normalize_or(DVec3::Z);
        ahead * pitch.cos() + DVec3::Y * pitch.sin()
    }

    fn follow(
        &mut self,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        slope: f64,
        rig: &Rig,
        calm: f64,
    ) -> (DVec3, DVec3) {
        let c = self.cfg;
        let p = DVec3::new(s.com.x, self.height, s.com.z);
        let q = self.facing();
        let f = q * DVec3::Z;
        let up = q * DVec3::Y;
        self.hang(s, dt, rig, calm);
        let air = self.flight.share(rig.aloft);
        let rig = &Rig {
            back: rig.back + c.air.back * air,
            up: rig.up - c.air.down * air,
            tilt: rig.tilt - c.air.tilt * air,
            ..*rig
        };
        self.stand_aside(s, terrain, dt, rig, [p, f], calm);
        let sway =
            rig.sway * self.shake * calm * (0.35 + 0.65 * (s.velocity.length() / 25.).min(1.));
        let wave = |a: f64, b: f64| (a * s.time).sin() * 0.6 + (b * s.time + 1.3).sin() * 0.4;
        let arm = up
            * (rig.up - rig.press * self.response.compression * self.shake * calm
                + sway * wave(2.9, 5.3))
            - f * rig.back
            + q * DVec3::X * (self.side - rig.side + sway * wave(2.1, 3.7))
            + self.drag
            - self.course * soft(self.behind.pos, [CLOSE, AWAY].map(|k| k * rig.back));
        // The end of the arm hangs this far above an even slope at the least.
        let room = c.clearance.min(0.5 * (0.9 + rig.up).max(0.1));
        // Snow between him and the end of the arm lifts the end over it. Coming closer
        // would put his back before everything just as he flies off a lip.
        let over = |end: DVec3| {
            (1..=12).fold(0_f64, |most, k| {
                let t = f64::from(k) / 12.;
                let point = s.com.lerp(end, t);
                let snow = terrain.height(point.x, point.z) + lerp(0.2, room, t);
                most.max((snow - point.y) / t)
            })
        };
        let lift = over(p + arm).min(rig.back.max(0.));
        let rate = if lift > self.raised { 10. } else { 2.5 };
        self.raised += (lift - self.raised) * (1. - (-dt * rate).exp());
        // A wall too high for that still brings it in.
        let steep = over(p + arm + DVec3::Y * lift) > 0.05;
        let arm = arm + DVec3::Y * self.raised;
        let reach = self.clear_arm(terrain, p, arm, steep, room);
        let rate = if reach < self.boom { 18. } else { 4. };
        // A long arm comes in at 22 m/s at most, or the picture jumps.
        self.boom += ((reach - self.boom) * (1. - (-dt * rate).exp()))
            .max(-22. * dt / arm.length().max(0.1));
        let mut eye = p + arm * self.boom;
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + rig.floor);
        let way = (p + f * (rig.ahead * self.boom) - eye).normalize_or(DVec3::Z);
        // Into the turn, where the way goes on.
        let way = DQuat::from_rotation_y(-rig.glance * self.into.pos * calm) * way;
        let lift = rig.tilt.to_radians() + rig.level * (-slope).max(0.);
        let mut aim = Self::raise(way, lift);
        if self.mode == Mode::Drone {
            // The horizon correction on a steep face can leave the skier
            // below the picture. Look down only as far as the boots need in the
            // lens as it is now: any further costs the horizon.
            let narrow = self.lens_range(rig.lens)[0];
            let lens = if self.ready {
                self.fov.max(narrow)
            } else {
                narrow
            };
            let rider = (s.com - DVec3::Y * 1.1 - eye).normalize_or(aim);
            let angle = rider.angle_between(aim);
            let limit = lens.to_radians() * 0.43;
            if angle > limit {
                aim = rider.slerp(aim, limit / angle);
            }
        }
        (eye, aim)
    }

    /// How far a camera can extend from its pivot before it hits scenery.
    pub(crate) fn clear_arm(
        &self,
        terrain: &dyn Terrain,
        p: DVec3,
        arm: DVec3,
        steep: bool,
        room: f64,
    ) -> f64 {
        let c = self.cfg;
        let mut reach = 1.0_f64;
        terrain.obstacles(p.x, p.z, arm.length() + 3., &mut |o| {
            let v = o.position - p;
            let t = ((v.x * arm.x + v.z * arm.z) / (arm.x * arm.x + arm.z * arm.z).max(0.001))
                .clamp(0., 1.);
            let gap = v - arm * t;
            // A rock is a ball, often half buried, and a tree is a post.
            let r = if o.kind == ObstacleKind::Rock {
                gap.length()
            } else if gap.y > o.radius + c.clearance || gap.y < -o.height - o.radius - c.clearance {
                return;
            } else {
                gap.x.hypot(gap.z)
            } - o.radius;
            let f = smoothstep(c.clearance, c.clearance + 1.5, r);
            reach = reach.min((t - 0.18).max(0.34) * (1. - f) + f);
        });
        for k in (1..=12).filter(|_| steep) {
            let t = k as f64 / 12.;
            let point = p + arm * t;
            let gap = point.y - terrain.height(point.x, point.z);
            if gap < room {
                reach = reach.min((t - 0.1).max(0.34));
            }
        }
        reach
    }

    /// Moves the arm to the inside of a turn and a little beside him on the straight, and
    /// far enough to one side that he does not hide a tree or rock he is about to reach.
    fn stand_aside(
        &mut self,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        rig: &Rig,
        [p, f]: [DVec3; 2],
        calm: f64,
    ) {
        let lean = self.response.lean;
        let straight = (1. - lean.abs()).max(0.) * self.response.fast.pos;
        let inside = -(rig.inside * lean + rig.beside * straight * self.shoulder) * calm;
        let mut need: Option<f64> = None;
        if rig.inside > 0. && s.mode == SkierMode::Skiing {
            let speed = s.velocity.length();
            let ahead = f.with_y(0.).normalize_or(DVec3::Z);
            let left = DVec3::Y.cross(ahead);
            // The arm takes most of a second to get there, and has to be there a second
            // before he is.
            let far = (speed * 2.).clamp(10., 60.);
            let middle = p + ahead * (far * 0.5);
            terrain.obstacles(middle.x, middle.z, far * 0.5 + 3., &mut |o| {
                let off = o.position - p;
                let (along, beside) = (off.dot(ahead), off.dot(left));
                if !(2.5..far).contains(&along) || beside.abs() > o.radius + 1.8 {
                    return;
                }
                if self.keep == 0. {
                    // To the side of him where it shows already, unless he would cover it
                    // from there just before he is at it.
                    let shows = beside * rig.back + self.side * along;
                    let side = if shows < 0. { -1. } else { 1. };
                    let last = (speed * 0.3).max(3.);
                    let ends = (0.27 * (rig.back + last) - side * beside * rig.back) / last;
                    let other = ends > 0.7 * ASIDE && side * beside < 0.;
                    self.keep = if other { -side } else { side };
                    self.clear = DampedSpring1::new(self.keep * self.side);
                }
                // From the end of the arm he covers a strip as wide as his arms, which gets
                // wider with the distance. It has to leave the middle of the thing free, and
                // a little more, when the arm has come round.
                let soon = (along - speed * 0.3).max(3.);
                let half = 0.36;
                let free = half + 0.5 * o.radius - self.keep * beside;
                let stand = half + rig.back * free / soon;
                need = Some(need.map_or(stand, |n| n.max(stand)).min(ASIDE));
            });
        }
        let mut target = inside;
        if self.keep != 0. {
            // In a turn trees come and go before him many times a second. It takes its time
            // to go back.
            let (to, rate) = need.map_or((-ASIDE, 2.), |n| (n, 4.));
            self.clear.step(to, rate, 1., dt);
            if need.is_none() && self.clear.pos < self.keep * inside {
                self.keep = 0.;
            } else {
                target = self.keep * self.clear.pos.max(self.keep * inside);
            }
        }
        self.side += (target - self.side) * (1. - (-dt * 7.).exp());
    }

    /// The arm or the drone gives way when the skier changes speed, then catches up. A
    /// skier who speeds up pulls away from it, and one who brakes comes closer. At a
    /// steady speed it stands exactly in its place.
    fn hang(&mut self, s: &Snapshot, dt: f64, rig: &Rig, calm: f64) {
        let last = std::mem::replace(&mut self.last_velocity, s.velocity);
        let (change, speed) = (s.velocity - last, s.velocity.length());
        if rig.trail <= 0. || calm == 0. {
            self.behind = DampedSpring1::new(0.);
        } else {
            // Off the snow both of them fall, and nothing pulls them apart.
            if s.mode == SkierMode::Skiing {
                let gain = speed - last.length();
                self.behind.vel += gain.clamp(-PULL * dt, PULL * dt);
            }
            self.behind.step(0., rig.trail, 1., dt);
        }
        if rig.carry <= 0. || calm == 0. {
            (self.drag, self.drift) = (DVec3::ZERO, DVec3::ZERO);
            return;
        }
        // A crash or a new start is a jump in speed and no push on the camera.
        if change.length() < 6. {
            self.drift -= change - self.course * change.dot(self.course);
        }
        let e = (-rig.carry * dt).exp();
        let b = self.drift + rig.carry * self.drag;
        self.drag = (self.drag + b * dt) * e;
        self.drift = (self.drift - b * rig.carry * dt) * e;
        self.drag = self.drag.clamp_length_max(0.35 * rig.back.abs());
    }
}

/// Goes on more and more slowly, and never past the first limit below 0 or the second
/// above it.
fn soft(x: f64, [below, above]: [f64; 2]) -> f64 {
    let most = if x < 0. { below } else { above };
    most * (x / most.max(1e-6)).tanh()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::Ride;
    use firn_sim::{
        snow::{ContactProfile, SurfaceDesc},
        terrain::{Bounds, Obstacle, SurfacePoint},
        test_hill::Lane,
    };

    #[test]
    fn steadying_a_flip_keeps_the_jacket_out_of_the_lens() {
        let ride = Ride::new(Lane::Groomed);
        for (yaw, sign) in [
            (0., 1.),
            (std::f64::consts::PI, 1.),
            (std::f64::consts::PI, -1.),
        ] {
            let mut camera = Camera {
                mode: Mode::Helmet,
                ..Camera::default()
            };
            let mut s = ride.snapshot().clone();
            s.velocity = DVec3::Z * 19.;
            s.mode = SkierMode::Airborne;
            s.trick.on = true;
            s.com.y += 6.;
            let mut last: Option<View> = None;
            for i in 0..=96 {
                let angle = sign * f64::from(i) * std::f64::consts::TAU / 96.;
                s.upper.q = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(angle);
                s.upper.p = s.com + s.upper.up() * 0.28;
                s.pelvis.p = s.com - s.upper.up() * 0.15;
                let v = camera.update(
                    &s,
                    &*ride.hill,
                    1. / 60.,
                    InputFrame::default(),
                    DVec2::ZERO,
                );
                let chest = (s.upper.p - v.eye).dot(v.direction);
                assert!(chest < 0.05, "frame {i}, chest {chest} m in front");
                let height = (v.eye - s.upper.p).dot(s.upper.up());
                assert!(height > 0.1, "yaw {yaw} flip {angle}, eye height {height}");
                if let Some(prev) = last {
                    assert!(v.eye.distance(prev.eye) < 0.12);
                }
                last = Some(v);
            }
        }
    }

    #[test]
    fn reduced_motion_and_lens_settings_apply_to_the_helmet() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::Z * 24.;
        s.events.push(SimEvent::Landing { speed: 6. });
        let mode = Mode::Helmet;
        let view = |reduced_motion, shake, curve| {
            Camera {
                mode,
                reduced_motion,
                shake,
                curve,
                ..Camera::default()
            }
            .update(
                &s,
                &*ride.hill,
                1. / 60.,
                InputFrame::default(),
                DVec2::ZERO,
            )
        };
        let full = view(false, 1., 1.);
        let still = view(true, 1., 1.);
        let plain = view(false, 0., 0.);
        assert_eq!(still.shot.worn, 1.);
        assert_eq!(
            (still.shot.optics, plain.shot.optics, plain.shot.bend),
            (0., 0., 0.)
        );
        assert!(full.shot.optics > 0.);
        // It looks further down with speed, but not under Reduced Motion.
        let calm = view(true, 0., 0.);
        assert!(still.direction.distance(calm.direction) < 1e-12);
        assert_ne!(full.direction, plain.direction);
        // A lens the player has just chosen shows in the next picture.
        let mut camera = Camera {
            mode,
            ..Camera::default()
        };
        let mut fov = |own| {
            camera.user_fov = own;
            let still = InputFrame::default();
            (camera.update(&s, &*ride.hill, 1. / 60., still, DVec2::ZERO)).fov
        };
        assert!((fov(None) - 10. - fov(Some(PLAIN_FOV - 10.))).abs() < 0.3);
    }

    #[test]
    fn a_gap_in_contact_does_not_jerk_a_worn_camera_off_a_traverse() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.upper.q = DQuat::from_rotation_y(2.25) * DQuat::from_rotation_x(0.5);
        s.velocity = DVec3::Z * 15.;
        let mode = Mode::Helmet;
        let mut camera = Camera {
            mode,
            ..Default::default()
        };
        let mut aim = |mode| {
            s.mode = mode;
            camera
                .update(&s, &*ride.hill, 0.016, InputFrame::default(), DVec2::ZERO)
                .direction
        };
        let before = aim(SkierMode::Skiing);
        let over = aim(SkierMode::Airborne);
        let back = aim(SkierMode::Skiing);
        assert!(before.angle_between(over) < 0.11);
        assert!(over.angle_between(back) < 0.11);
    }

    /// With a constant path the helmet still makes the whole turn, even
    /// through upside down. Measure camera axes, since yaw is singular there.
    #[test]
    fn the_skier_carries_the_camera_through_a_spin_and_a_flip() {
        let ride = Ride::new(Lane::Groomed);
        let mode = Mode::Helmet;
        for axis in [DVec3::Y, DVec3::X] {
            let mut cam = Camera {
                mode,
                ..Default::default()
            };
            let mut s = ride.snapshot().clone();
            s.com.y += 5.;
            s.mode = SkierMode::Airborne;
            s.trick.on = true;
            s.velocity = DVec3::Z * 18.;
            let mut last: Option<(DVec3, DVec3)> = None;
            let mut arc = 0.;
            for frame in 0..=90 {
                let angle = f64::from(frame) * std::f64::consts::TAU / 90.;
                s.upper.q = DQuat::from_axis_angle(axis, angle);
                s.upper.p = s.com + s.upper.up() * 0.2;
                s.pelvis.q = s.upper.q;
                s.pelvis.p = s.com - s.upper.up() * 0.19;
                let v = cam.update(
                    &s,
                    &*ride.hill,
                    1. / 60.,
                    InputFrame::default(),
                    DVec2::ZERO,
                );
                let up = v.matrix(1.).row(1).truncate().normalize().as_dvec3();
                if let Some((d, u)) = last {
                    let step = d.angle_between(v.direction).to_degrees();
                    assert!(
                        step < 6. && up.angle_between(u).to_degrees() < 6.,
                        "{mode:?} {axis:?} frame {frame} jumped {step}"
                    );
                    arc += step;
                }
                assert_eq!(v.shot.worn, 1.);
                assert!(
                    v.direction.dot(s.upper.forward()) > 0.76,
                    "{mode:?} {axis:?} left the skier at {frame}, {v:?}"
                );
                last = Some((v.direction, up));
            }
            assert!(arc > 305. && arc < 370., "{mode:?} followed {arc}°");
        }
    }

    #[test]
    fn look_behind_tracks_travel_through_a_spin_even_with_a_worn_camera() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::Z * 19.;
        s.mode = SkierMode::Airborne;
        s.trick.on = true;
        s.com.y += 6.;
        for reduced_motion in [false, true] {
            let mut cam = Camera {
                mode: Mode::Helmet,
                reduced_motion,
                ..Default::default()
            };
            for i in 0..=60 {
                s.upper.q = DQuat::from_rotation_y(f64::from(i) * std::f64::consts::TAU / 60.);
                s.pelvis.q = s.upper.q;
                let normal = cam.update(
                    &s,
                    &*ride.hill,
                    1. / 60.,
                    InputFrame::default(),
                    DVec2::ZERO,
                );
                let rear = cam.look_behind(&s, &*ride.hill, normal);
                assert!(rear.direction.z < -0.8);
                assert_eq!(rear.roll, 0.);
            }
        }
    }

    #[test]
    fn the_helmet_turns_before_the_path_changes() {
        let ride = Ride::new(Lane::Groomed);
        let mode = Mode::Helmet;
        let mut cam = Camera {
            mode,
            ..Default::default()
        };
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::Z * 20.;
        s.pelvis.q = DQuat::IDENTITY;
        let mut view = View::default();
        for i in 0..=15 {
            let t = f64::from(i) / 15.;
            s.upper.q = DQuat::from_rotation_y(t * 0.65)
                * DQuat::from_rotation_x(0.45)
                * DQuat::from_rotation_z(t * 0.33);
            view = cam.update(&s, &*ride.hill, 1. / 60., Default::default(), DVec2::ZERO);
        }
        let heading = view.direction.x.atan2(view.direction.z);
        assert!(
            heading > 0.26 && view.roll > 0.045,
            "{mode:?} heading {heading}, roll {}",
            view.roll
        );
        assert!(
            view.eye.distance(s.upper.p) < 0.48,
            "{mode:?} slipped off the body"
        );
    }

    #[test]
    fn chase_keeps_head_and_centre_in_safe_area_at_sixty_hz() {
        for lane in [Lane::Groomed, Lane::Moguls] {
            let mut ride = Ride::new(lane);
            let mut camera = Camera {
                mode: Mode::Chase,
                ..Camera::default()
            };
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
    fn drone_keeps_the_skier_in_frame_on_a_steep_face() {
        use firn_sim::{snow::SnowPreset, test_hill::Plane};
        let hill = Plane::preset(59.4, SnowPreset::FirmGroomed);
        for reduced_motion in [false, true] {
            for user_fov in [None, Some(50.)] {
                let mut cam = Camera {
                    mode: Mode::Drone,
                    reduced_motion,
                    user_fov,
                    ..Default::default()
                };
                let velocity = DVec3::new(0., -hill.slope.sin(), hill.slope.cos()) * 9.76;
                for tick in 0..120 {
                    let time = f64::from(tick) / 60.;
                    let s = Snapshot {
                        time,
                        velocity,
                        com: velocity * time + DVec3::Y * 1.1,
                        ..Default::default()
                    };
                    let v = cam.update(&s, &hill, 1. / 60., InputFrame::default(), DVec2::ZERO);
                    assert!(v.eye.distance(s.com) > 7.);
                    for height in [-1.1, 0., 0.8] {
                        let (_, y) = v.project_uv(s.com + DVec3::Y * height, 16. / 9.).unwrap();
                        assert!(
                            (0.03..0.97).contains(&y),
                            "{time} s, height {height} at {y}"
                        );
                    }
                }
            }
        }
    }

    /// A start, a fast stretch, turns and a hard stop on an even slope. `side` is 1, or -1
    /// for the same ride seen in a mirror. Gives time, speed, skier and view.
    fn sprint(mode: Mode, hz: f64, side: f64, steady: bool) -> Vec<(f64, f64, DVec3, View)> {
        use firn_sim::{snow::SnowPreset, test_hill::Plane};
        let hill = Plane::preset(18., SnowPreset::FirmGroomed);
        let mut camera = Camera {
            mode,
            reduced_motion: steady,
            ..Camera::default()
        };
        // The slow sway of the arm does not know left from right.
        camera.cfg.action.sway = 0.;
        let (dt, mut speed, mut yaw, mut at) = (1. / hz, 3_f64, 0_f64, DVec3::ZERO);
        (0..(20. * hz) as usize)
            .map(|i| {
                let t = i as f64 * dt;
                let gain = match t {
                    2.0..7.4 => 5.,
                    15.0.. => -8.,
                    _ => 0.,
                };
                speed = (speed + gain * dt).max(0.);
                let turn = if (10.0..15.).contains(&t) {
                    -0.4 * side * ((t - 10.) * 1.26).sin()
                } else {
                    0.
                };
                yaw += turn * dt;
                let flat = DVec3::new(yaw.sin(), 0., yaw.cos());
                let velocity = (flat - DVec3::Y * flat.z * hill.slope.tan()).normalize() * speed;
                at += velocity * dt;
                let mut s = Snapshot {
                    time: t,
                    velocity,
                    com: at + DVec3::Y * 0.95,
                    ..Default::default()
                };
                s.pelvis.p = s.com;
                s.control.edge_target = -turn / 0.4;
                let view = camera.update(&s, &hill, dt, InputFrame::default(), DVec2::ZERO);
                (t, speed, s.com, view)
            })
            .collect()
    }

    /// The old lens went from 82 to 85 degrees and the arm gave way by 10 cm. The player did
    /// not feel the speed.
    #[test]
    fn speed_shows_and_the_camera_never_whips() {
        for mode in [Mode::Action, Mode::Chase] {
            let ride = sprint(mode, 60., 1., false);
            let at = |t: f64| &ride[(t * 60.).round() as usize];
            let away = |t: f64| (at(t).3.eye - at(t).2).length();
            let [slow, fast] = [1.9, 9.9].map(|t| at(t).3);
            assert!(
                fast.fov - slow.fov > 18.,
                "{mode:?} {} {}",
                slow.fov,
                fast.fov
            );
            // The skier pulls away from a push, and comes close when he brakes.
            let push = (120..444).map(|i| (ride[i].3.eye - ride[i].2).length());
            let push = push.fold(0., f64::max) - away(1.9);
            assert!((0.15..1.1).contains(&push), "{mode:?} falls {push} m back");
            let brake = away(14.9) - away(15.8);
            assert!(
                (0.2..1.).contains(&brake),
                "{mode:?} closes in by {brake} m"
            );
            let most = Camera::default().cfg.pace.zoom / 60. + 1e-9;
            for w in ride.windows(2) {
                let ([a, b], t) = ([&w[0], &w[1]], w[1].0);
                assert!((b.3.fov - a.3.fov).abs() <= most, "{mode:?} zooms at {t}");
                assert!(
                    (b.3.eye - b.2).length() > 1.5,
                    "{mode:?} in the skier at {t}"
                );
                let step = ((b.3.eye - b.2) - (a.3.eye - a.2)).length();
                let turn = a.3.direction.angle_between(b.3.direction);
                assert!(step < 0.06 && turn < 0.02, "{mode:?} {step} {turn} at {t}");
            }
            let mirror = |v: DVec3| DVec3::new(-v.x, v.y, v.z);
            for (a, b) in ride.iter().zip(sprint(mode, 60., -1., false)) {
                assert!(
                    a.3.eye.distance(mirror(b.3.eye)) < 1e-6,
                    "{mode:?} at {}",
                    a.0
                );
                assert!(a.3.direction.distance(mirror(b.3.direction)) < 1e-6);
            }
            for (a, b) in ride
                .iter()
                .zip(sprint(mode, 120., 1., false).iter().step_by(2))
            {
                let off = ((a.3.eye - a.2) - (b.3.eye - b.2)).length();
                assert!(
                    off < 0.08,
                    "{mode:?}: {off} m between 60 and 120 Hz at {}",
                    a.0
                );
            }
            let calm = sprint(mode, 60., 1., true);
            assert!(calm.iter().all(|c| c.3.fov == calm[0].3.fov));
        }
    }

    /// Every view over a real descent, one picture after the other.
    fn descend(
        mode: Mode,
        seconds: usize,
        change: impl Fn(&mut Camera),
        mut see: impl FnMut(&Snapshot, &Ride, &View),
    ) {
        let mut ride = Ride::mountain(firn_world::home(), 3, None).unwrap();
        let mut camera = Camera {
            mode,
            ..Camera::default()
        };
        change(&mut camera);
        let dt = 1. / 60.;
        for i in 0..seconds * 60 {
            // Long turns, linked, with a hard stop now and then.
            let t = i as f64 * dt;
            let steer = (t * 1.3).sin();
            let input =
                InputFrame::from_axes(steer, 0., 0., f64::from(i % 400 > 370), Default::default());
            let s = ride.advance(dt, input);
            let view = camera.update(&s, &*ride.hill, dt, InputFrame::default(), DVec2::ZERO);
            see(&s, &ride, &view);
        }
    }

    #[test]
    fn every_view_stays_above_the_snow_and_moves_smoothly() {
        for preset in CameraPreset::ALL {
            let mode = Mode::from_preset(preset);
            let mut last: Option<(View, DVec3)> = None;
            let mut worst = (0_f64, 0_f64);
            descend(
                mode,
                14,
                |_| {},
                |s, ride, v| {
                    let gap = v.eye.y - ride.hill.height(v.eye.x, v.eye.z);
                    assert!(gap > 0.15, "{mode:?}: {gap} m above the snow at {}", s.time);
                    assert!(v.direction.is_normalized() && v.eye.is_finite());
                    assert!((25.0..=115.0).contains(&v.fov));
                    if let Some((old, com)) = last {
                        // Measured from the skier, who is allowed to fall.
                        let step = ((v.eye - s.com) - (old.eye - com)).length();
                        worst.0 = worst.0.max(step);
                        worst.1 = worst.1.max(v.direction.angle_between(old.direction));
                    }
                    last = Some((*v, s.com));
                },
            );
            eprintln!(
                "{mode:?}: {:.3} m and {:.2} degrees in a frame",
                worst.0,
                worst.1.to_degrees()
            );
            assert!(
                worst.0 < 0.45 && worst.1 < 0.12,
                "{mode:?} jumps: {worst:?}"
            );
        }
    }

    /// Height on the picture, 0 at the bottom and 1 at the top.
    fn on_picture(v: &View, p: DVec3) -> Option<f32> {
        v.project_uv(p, 3024. / 1964.).map(|(_, y)| 1. - y)
    }

    #[test]
    fn the_views_to_ski_by_show_the_horizon_and_the_skis() {
        for mode in [Mode::Action, Mode::Chase, Mode::Drone] {
            let (mut horizon, mut skis, mut frames) = (0, 0, 0);
            descend(
                mode,
                14,
                |_| {},
                |s, _, v| {
                    frames += 1;
                    let level = DVec3::new(v.direction.x, 0., v.direction.z).normalize();
                    horizon += usize::from(
                        on_picture(v, v.eye + level * 9e4).is_some_and(|y| (0.6..1.0).contains(&y)),
                    );
                    let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
                    skis +=
                        usize::from(on_picture(v, foot).is_some_and(|y| (0.02..0.5).contains(&y)));
                },
            );
            eprintln!("{mode:?}: horizon {horizon}, skis {skis} of {frames}");
            assert!(
                horizon * 10 > frames * 9,
                "{mode:?} horizon {horizon} of {frames}"
            );
            // This line brushes past a crag 12 m high, where the camera comes close.
            // It was 17 of 20 while the lower half of that crag was missing.
            assert!(skis * 20 > frames * 16, "{mode:?} skis {skis} of {frames}");
        }
    }

    #[test]
    fn shake_and_curve_go_to_zero() {
        let mut landing = Snapshot::default();
        landing.events.push(SimEvent::Landing { speed: 7. });
        landing.velocity = DVec3::new(0., -4., 18.);
        landing.time = 0.31;
        let ride = Ride::new(Lane::Groomed);
        let look = |shake: f64, curve: f64, reduced_motion: bool| {
            let mut camera = Camera {
                shake,
                curve,
                reduced_motion,
                ..Camera::default()
            };
            camera.update(
                &landing,
                &*ride.hill,
                0.,
                InputFrame::default(),
                DVec2::ZERO,
            )
        };
        let still = look(0., 0., true);
        assert_eq!(
            (still.shot.bend, still.roll, still.shot.glass),
            (0., 0., 0.)
        );
        assert_eq!(look(0., 0., false).roll, 0.);
        assert_ne!(
            look(1., 1., false).roll,
            0.,
            "the knock itself does nothing"
        );
        assert!(look(1., 1., false).shot.bend > 0.3);
        assert_eq!(
            still.matrix(1.5),
            View {
                shot: Shot {
                    bend: 0.,
                    ..still.shot
                },
                ..still
            }
            .matrix(1.5)
        );
    }

    #[test]
    fn the_camera_button_steps_through_the_views_of_settings_in_their_order() {
        for (i, start) in CameraPreset::ALL.into_iter().enumerate() {
            let mode = Mode::from_preset(start);
            assert_eq!(Mode::named(mode.label()), Some(mode));
            let mut camera = Camera::default();
            camera.set_mode(mode);
            for step in 1..=CameraPreset::ALL.len() {
                camera.cycle_ski_mode();
                let at = (i + step) % CameraPreset::LABELS.len();
                assert_eq!(camera.mode.label(), CameraPreset::LABELS[at]);
            }
            assert_eq!(camera.mode, mode);
        }
    }

    #[test]
    fn a_descent_keeps_the_animated_helmet_in_the_frame() {
        use crate::character::{AnimView, Animator, Bone, CharacterTuning};
        let mut ride = Ride::mountain(firn_world::home(), 3, None).unwrap();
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

    /// Steadiness and framing of every camera over logged runs.
    /// `LOGS=a.csv:b.csv cargo test --release -p firn-app camera_audit -- --ignored --nocapture`
    #[test]
    #[ignore = "requires recorded runs listed in LOGS for camera measurements"]
    fn camera_audit_metrics() {
        use firn_sim::sim::TICK;
        let logs = std::env::var("LOGS").expect("LOGS names run logs, parted by colons");
        let dt = 1. / 60.;
        let ticks = (dt / TICK).round() as usize;
        for name in logs.split(':') {
            let run = crate::runlog::Run::parse(&std::fs::read_to_string(name).unwrap()).unwrap();
            let tape = run.tape();
            let max_ticks = tape.inputs.len().min(45_000);
            let mut ride = run.ride(&Default::default()).unwrap();
            let mut snaps = Vec::with_capacity(max_ticks / ticks);
            for t in (0..max_ticks).step_by(ticks) {
                let mut events = Vec::new();
                for k in t..(t + ticks).min(max_ticks) {
                    tape.step(&mut ride, k);
                    events.extend(ride.snapshot().events.iter().cloned());
                }
                let mut s = ride.snapshot().clone();
                s.events = events;
                snaps.push(s);
            }
            eprintln!(
                "=== CAMERA METRICS on {name} (n={} frames) ===",
                snaps.len()
            );
            for preset in CameraPreset::ALL {
                let mode = Mode::from_preset(preset);
                let (mut cam, mut cam_rm) = (
                    Camera {
                        mode,
                        ..Default::default()
                    },
                    Camera {
                        mode,
                        reduced_motion: true,
                        ..Default::default()
                    },
                );
                let (mut prev_d, mut prev_v, mut prev_a) =
                    (None::<DVec3>, None::<f64>, None::<f64>);
                let (mut jerks, mut ski_f, mut occ, mut hor, mut min_c, mut rm_roll) =
                    (Vec::new(), 0usize, 0usize, 0usize, f64::INFINITY, 0.0_f64);
                for s in &snaps {
                    let v = cam.update(s, &*ride.hill, dt, InputFrame::default(), DVec2::ZERO);
                    rm_roll = rm_roll.max(
                        cam_rm
                            .update(s, &*ride.hill, dt, InputFrame::default(), DVec2::ZERO)
                            .roll
                            .abs(),
                    );
                    min_c = min_c.min(v.eye.y - ride.hill.height(v.eye.x, v.eye.z));
                    if let Some(pd) = prev_d {
                        let av = pd.angle_between(v.direction) / dt;
                        if let Some(pv) = prev_v {
                            let aa = (av - pv) / dt;
                            if let Some(pa) = prev_a {
                                jerks.push((aa - pa).abs());
                            }
                            prev_a = Some(aa);
                        }
                        prev_v = Some(av);
                    }
                    prev_d = Some(v.direction);
                    if s.mode == SkierMode::Skiing && s.velocity.length() > 4.0 {
                        ski_f += 1;
                        let level = v.direction.with_y(0.).normalize_or(DVec3::Z);
                        hor += usize::from(
                            on_picture(&v, v.eye + level * 9e4)
                                .is_some_and(|y| (0.5..1.0).contains(&y)),
                        );
                        let axz = s.com + s.velocity.with_y(0.) * 2.0;
                        let ahead = DVec3::new(axz.x, ride.hill.height(axz.x, axz.z) + 0.8, axz.z);
                        if !cam.rig().worn
                            && let (Some((ax, ay)), Some((sx, sy)), Some((_, hy))) = (
                                v.project_uv(ahead, 16. / 9.),
                                v.project_uv(s.com, 16. / 9.),
                                v.project_uv(s.upper.p + DVec3::Y * 0.45, 16. / 9.),
                            )
                        {
                            let hw = (0.42
                                / ((s.com - v.eye).length().max(0.5)
                                    * (v.fov.to_radians() * 0.5).tan()
                                    * (16. / 9.))) as f32;
                            occ += usize::from(
                                (ax - sx).abs() < hw && ay >= hy.min(sy) - 0.02 && ay <= sy + 0.08,
                            );
                        }
                    }
                }
                jerks.sort_by(f64::total_cmp);
                let p95 = jerks.get(jerks.len() * 95 / 100).copied().unwrap_or(0.);
                let max = jerks.last().copied().unwrap_or(0.);
                eprintln!(
                    "  {mode:7?}: jerk_p95={p95:6.1} max={max:7.1} rad/s3 | 2s_occ={:5.1}% ({occ}/{ski_f}) | hor={:5.1}% | min_clr={min_c:4.2}m | rm_roll={rm_roll:.4}",
                    100. * occ as f64 / ski_f.max(1) as f64,
                    100. * hor as f64 / ski_f.max(1) as f64
                );
                assert_eq!(
                    rm_roll, 0.0,
                    "{mode:?} had non-zero roll under Reduced Motion"
                );
            }
        }
    }

    /// A slope with one rock on it, this far to the left of the way, or with a kicker
    /// 8 m long and 2.5 m high. Both are 60 m from the start.
    #[derive(Clone, Copy, Debug)]
    enum Course {
        Rock(f64),
        Kicker,
    }

    impl Course {
        const AT: f64 = 60.;
        const ROCK: f64 = 1.2;
    }

    impl Terrain for Course {
        fn surface(&self, _: f64, z: f64) -> SurfacePoint {
            let up = match self {
                Self::Kicker if z < Self::AT => ((z - Self::AT) / 8. + 1.).max(0.),
                _ => 0.,
            };
            SurfacePoint {
                height: -0.25 * z + 2.5 * up * up,
                dhdx: 0.,
                dhdz: -0.25 + 0.625 * up,
            }
        }
        fn profile(&self, _: f64, _: f64, _: &mut ContactProfile) {}
        fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
            Default::default()
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, f: &mut dyn FnMut(&Obstacle)) {
            if let Self::Rock(x) = *self {
                f(&Obstacle {
                    kind: ObstacleKind::Rock,
                    position: DVec3::new(x, -0.25 * Self::AT, Self::AT),
                    radius: Self::ROCK,
                    height: 2.,
                    variant: 0,
                });
            }
        }
        fn bounds(&self) -> Bounds {
            Bounds {
                min_x: -500.,
                min_z: -500.,
                max_x: 500.,
                max_z: 500.,
            }
        }
    }

    /// The new camera stood to one side of him and then moved to the other for a block of
    /// ice, which put him right before it. And on a kicker it ran into his back.
    #[test]
    fn he_never_covers_a_rock_or_the_landing() {
        let rocks = [-0.9, -0.4, 0., 0.4, 0.9].map(Course::Rock);
        for mode in [Mode::Action, Mode::Chase] {
            for (course, speed) in (rocks.map(|r| (r, 15.)).into_iter())
                .chain(rocks.map(|r| (r, 30.)))
                .chain([(Course::Kicker, 21.)])
            {
                let mut camera = Camera {
                    mode,
                    ..Default::default()
                };
                let (dt, mut feet, mut fall) = (1. / 60., DVec3::ZERO, 0_f64);
                let mut nearest = f64::MAX;
                let mut usual = 0.;
                for i in 0.. {
                    let on = course.surface(0., feet.z);
                    let air = matches!(course, Course::Kicker) && feet.z >= Course::AT;
                    fall = if air {
                        fall - 9.81 * dt
                    } else {
                        on.dhdz * speed
                    };
                    let velocity = DVec3::new(0., fall, speed);
                    feet += velocity * dt;
                    if !air {
                        feet.y = course.height(0., feet.z);
                    }
                    let mut s = Snapshot {
                        time: f64::from(i) * dt,
                        mode: [SkierMode::Skiing, SkierMode::Airborne][usize::from(air)],
                        com: feet + DVec3::Y * 0.95,
                        velocity,
                        ..Default::default()
                    };
                    s.pelvis.p = s.com;
                    let v = camera.update(&s, &course, dt, Default::default(), DVec2::ZERO);
                    if i == 0 {
                        // As after a turn to the right.
                        camera.shoulder = 1.;
                    }
                    let away = v.eye.distance(s.com);
                    let left = (Course::AT - feet.z) / speed;
                    if left > 0.6 {
                        usual = away;
                    }
                    nearest = nearest.min(away);
                    if let Course::Rock(x) = course {
                        // Nobody turns away in the last quarter of a second.
                        if left < 0.25 {
                            break;
                        }
                        // To the left of the way it looks, for each metre away.
                        let side = |p: DVec3| {
                            let off = p - v.eye;
                            off.dot(DVec3::Y.cross(v.direction).normalize()) / off.dot(v.direction)
                        };
                        let rock = DVec3::new(x, course.height(x, Course::AT) + 0.6, Course::AT);
                        let covers = 0.27 / away;
                        let off = (side(rock) - side(s.com)).abs();
                        assert!(
                            left > 1. || off > covers,
                            "{mode:?}, {course:?} at {speed} m/s: hidden {left:.2} s before"
                        );
                    } else if left < -0.6 {
                        break;
                    }
                }
                assert!(
                    nearest > (1. - CLOSE) * usual,
                    "{mode:?}, {course:?}: {nearest:.2} m from his back, and {usual:.2} before"
                );
            }
        }
    }
}
