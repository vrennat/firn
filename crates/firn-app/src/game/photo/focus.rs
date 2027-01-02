//! Focus follows a world point until the photographer turns the distance ring.
//! Dropping a pending reading (new spot, Auto, manual, Reset or Back) also
//! discards its reply, even if the GPU is still working on the old frame.
use super::{DVec3, Photo, View};
use crate::camera::photo::Focus;
use std::sync::mpsc::{Receiver, TryRecvError};

// Third stops from f/1.4 to f/16, followed by all-in-focus.
pub(crate) const APERTURES: [f32; 23] = [
    1.4, 1.6, 1.8, 2., 2.2, 2.5, 2.8, 3.2, 3.5, 4., 4.5, 5., 5.6, 6.3, 7.1, 8., 9., 10., 11., 13.,
    14., 16., 0.,
];
const NEAR: f64 = 0.06;
pub(crate) const FAR: f64 = 10_000.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Plane {
    Auto,
    Spot(Option<DVec3>), // Clear sky focuses at infinity.
    Manual(f64),
}

impl Plane {
    pub(super) fn manual(m: f64) -> Self {
        Self::Manual(m.clamp(NEAR, FAR))
    }

    pub fn metres(fraction: f32) -> f64 {
        NEAR * (FAR / NEAR).powf(f64::from(fraction))
    }

    pub fn fraction(m: f64) -> f32 {
        ((m / NEAR).ln() / (FAR / NEAR).ln()) as f32
    }
}

pub(crate) struct Controls {
    pub tools: bool,
    pub peaking: bool,
    pub stop: usize,
    pub plane: Plane,
    pub pick: Option<[f32; 2]>,
    reading: Option<Receiver<Option<DVec3>>>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            tools: false,
            peaking: true,
            stop: 9,
            plane: Plane::Auto,
            pick: None,
            reading: None,
        }
    }
}

impl Controls {
    pub(super) fn set(&mut self, plane: Plane) {
        self.plane = plane;
        self.reading = None;
        self.pick = None;
    }

    pub(super) fn spot(&mut self, uv: [f32; 2]) {
        self.tools = true;
        self.reading = None;
        self.pick = Some(uv);
    }

    pub fn resolve(
        &mut self,
        begin: impl FnOnce([f32; 2]) -> Receiver<Option<DVec3>>,
    ) -> Result<(), TryRecvError> {
        let Some(uv) = self.pick else { return Ok(()) };
        let reading = self.reading.get_or_insert_with(|| begin(uv));
        match reading.try_recv() {
            Ok(point) => self.set(Plane::Spot(point)),
            Err(TryRecvError::Empty) => return Err(TryRecvError::Empty),
            Err(e) => {
                self.set(self.plane);
                return Err(e);
            }
        }
        Ok(())
    }
}

impl Photo {
    pub fn target(&self) -> Option<DVec3> {
        match self.focus.plane {
            Plane::Auto if self.camera.view.shot.worn == 0. => Some(self.camera.subject),
            Plane::Spot(point) => point,
            _ => None,
        }
    }

    pub fn distance(&self) -> f64 {
        if let Plane::Manual(m) = self.focus.plane {
            return m;
        }
        let view = self.camera.view;
        // Depth is along the optical axis, even at the edge of a fisheye.
        self.target()
            .map(|p| (p - view.eye).dot(view.direction))
            .filter(|&m| m >= NEAR)
            .unwrap_or(FAR)
            .min(FAR)
    }

    pub fn view(&self) -> View {
        let mut view = self.camera.view;
        view.shot.focus = Focus {
            distance: self.distance() as f32,
            finish: self.lens.finish(),
            aperture: APERTURES[self.focus.stop],
            peaking: self.focus.tools && self.focus.peaking && !self.hidden,
        };
        // A lens tilt changes depth across the picture. Keep the picked
        // world point sharp even when it is away from the centre.
        let tilt = view.shot.focus.finish[3];
        if tilt != 0.
            && let Some((_, y)) = self.target().and_then(|p| view.project_uv(p, 1.))
        {
            view.shot.focus.distance *= (1. + tilt * (y - 0.5)).max(0.05);
        }
        view
    }
}
