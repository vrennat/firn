//! An independent lens on a single pose. The ski rig and the replay director
//! never receive any of the photographer's movement.
use super::{DVec2, DVec3, Terrain, View};
use crate::replay::director::{point_clear_of_obstacles, skier_chest_world};
use firn_sim::snapshot::Snapshot;

pub(crate) const FOV: [f64; 2] = [3., 120.];
const PITCH: f64 = 89.5_f64.to_radians();
const CLEARANCE: f64 = 0.16;

/// Forward metres (the plane perpendicular to the lens), f-stop and a
/// viewfinder-only guide. A closed aperture (0) keeps the whole image sharp.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Focus {
    pub distance: f32,
    pub aperture: f32,
    pub finish: [f32; 4],
    pub peaking: bool,
}

pub(crate) struct Lens {
    pub view: View,
    pub orbit: bool,
    /// The frozen skier. A panned replay can orbit a different point.
    pub subject: DVec3,
    target: DVec3,
    initial: View,
    initial_orbit: Option<DVec3>,
}

impl Lens {
    pub fn new(mut view: View, skier: &Snapshot, orbit_pan: Option<DVec3>) -> Self {
        // Retain the actual projection, including the bend of a worn lens.
        view.shot.shutter = 0.;
        view.shot.glass = 0.;
        let chest = skier_chest_world(skier);
        let initial_orbit = orbit_pan.map(|pan| chest + pan);
        Self {
            initial: view,
            view,
            orbit: initial_orbit.is_some(),
            subject: chest,
            target: initial_orbit.unwrap_or(chest),
            initial_orbit,
        }
    }

    pub fn restore_lens(&mut self) {
        self.view.fov = self.initial.fov;
        self.view.shot.bend = self.initial.shot.bend;
        self.view.shot.optics = self.initial.shot.optics;
    }

    pub fn reset(&mut self) {
        self.view = self.initial;
        self.orbit = self.initial_orbit.is_some();
        if let Some(target) = self.initial_orbit {
            self.target = target;
        }
    }

    pub fn distance(&self) -> f64 {
        self.target.distance(self.view.eye)
    }

    pub fn toggle_orbit(&mut self, hill: &dyn Terrain) {
        self.orbit = !self.orbit;
        if self.orbit {
            // Explicitly choosing Orbit skier recentres even a panned replay.
            self.target = self.subject;
            // From a body-mounted lens pull back outside the model. Otherwise
            // hold the eye still and aim it at the skier, even in a fall.
            if self.distance() < 0.8 || self.view.shot.worn > 0. {
                let away = -self.view.direction.with_y(0.).normalize_or(DVec3::Z);
                self.place(self.target + away * 3. + DVec3::Y, hill);
            }
            self.aim();
        }
    }

    fn aim(&mut self) {
        self.view.direction = (self.target - self.view.eye).normalize_or(self.view.direction);
    }

    fn place(&mut self, mut eye: DVec3, hill: &dyn Terrain) {
        eye.y = eye.y.max(hill.height(eye.x, eye.z) + CLEARANCE);
        if point_clear_of_obstacles(eye, CLEARANCE, hill) {
            self.view.eye = eye;
            // Only hide the wearer's body for a camera still on that mount.
            let moved = eye.distance(self.initial.eye);
            self.view.shot.worn = self.initial.shot.worn * (1. - moved / 0.45).max(0.);
        }
    }

    /// Rates are in metres and radians per second. Vertical movement stays
    /// vertical even when the photographer banks the horizon.
    pub fn travel(&mut self, step: f64, motion: DVec3, look: DVec2, hill: &dyn Terrain) {
        if step == 0. || (motion == DVec3::ZERO && look == DVec2::ZERO) {
            return;
        }
        let forward = self.view.direction;
        let turned = |v: DVec3, angles: DVec2| {
            let yaw = v.x.atan2(v.z) + angles.x;
            let pitch = (v.y.clamp(-1., 1.).asin() + angles.y).clamp(-PITCH, PITCH);
            DVec3::new(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            )
        };
        if self.orbit {
            let angles = (look + motion.truncate()) * step * 1.6;
            let radius = (self.distance() * (-motion.z * step).exp()).clamp(0.55, 150.);
            let offset = turned(-forward, angles) * radius;
            self.place(self.target + offset, hill);
            self.aim();
        } else {
            let angles = DVec2::new(-look.x, look.y) * step * 1.6;
            if angles != DVec2::ZERO {
                self.view.direction = turned(forward, angles);
            }
            if motion != DVec3::ZERO {
                let right = self.view.direction.cross(DVec3::Y).normalize_or(-DVec3::X);
                let push = right * motion.x + DVec3::Y * motion.y + self.view.direction * motion.z;
                self.place(self.view.eye + push.clamp_length_max(1.) * step * 5., hill);
            }
        }
    }
}
