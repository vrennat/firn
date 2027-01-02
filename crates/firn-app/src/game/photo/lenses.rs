//! Photo lens starting points. Keep the full 24 mm frame height across crops.
use super::{APERTURES, Photo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LensChoice {
    Original,
    Wide,
    Street,
    Prime,
    Tilt,
    Macro,
    Portrait,
    Long,
}

impl LensChoice {
    pub const ALL: [Self; 8] = [
        Self::Original,
        Self::Wide,
        Self::Street,
        Self::Prime,
        Self::Tilt,
        Self::Macro,
        Self::Portrait,
        Self::Long,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Wide => "16 mm",
            Self::Street => "28 mm",
            Self::Prime => "35 mm",
            Self::Tilt => "Tilt 50",
            Self::Macro => "100 Macro",
            Self::Portrait => "105 mm",
            Self::Long => "400 mm",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&choice| choice == self).unwrap();
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    // Focal length in mm and starting aperture. A choice is a starting point,
    // so the player can still zoom and choose any stop after fitting it.
    fn exposure(self) -> (f64, f32) {
        match self {
            Self::Original => (0., 4.),
            Self::Wide => (16., 1.8),
            Self::Street => (28., 2.8),
            Self::Prime => (35., 1.8),
            Self::Tilt => (50., 2.),
            Self::Macro => (100., 2.8),
            Self::Portrait => (105., 2.8),
            Self::Long => (400., 8.),
        }
    }

    // Approximate the lens character with Kaito's median corner transmission,
    // red and blue radial offsets relative to green. Tilt uses a synthetic plane.
    pub(super) fn finish(self) -> [f32; 4] {
        match self {
            Self::Original => [0.; 4],
            Self::Wide => [0.577, 0.00012, -0.00012, 0.],
            Self::Street => [0.515, 0.00014, 0.00027, 0.],
            Self::Prime => [0.532, -0.00007, 0.00004, 0.],
            Self::Tilt => [0.88, 0., 0., -1.8],
            Self::Macro => [0.963, -0.00006, -0.00003, 0.],
            Self::Portrait => [0.742, -0.00036, 0.00003, 0.],
            Self::Long => [0.579, -0.00030, -0.00018, 0.],
        }
    }
}

impl Photo {
    pub(super) fn fit_lens(&mut self, choice: LensChoice) {
        self.lens_hold = 0.;
        self.lens = choice;
        let (mm, stop) = choice.exposure();
        self.focus.stop = APERTURES.iter().position(|&f| f == stop).unwrap();
        if choice == LensChoice::Original {
            self.camera.restore_lens();
        } else {
            let view = &mut self.camera.view;
            view.fov = 2. * (12. / mm).atan().to_degrees();
            view.shot.bend = 0.;
            view.shot.optics = 0.;
        }
    }
}
