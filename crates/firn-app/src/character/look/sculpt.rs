//! Saved faces use the original seven landmarks. A quarter step between
//! landmarks fits in two more bits. Keep zero reserved for inheritance.
use serde::{Deserialize, Serialize};

/// In share order: jaw, chin, cheeks, eye spacing, eye opening, brows, nose
/// width, bridge, mouth, lips, age, freckles, iris and facial balance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sculpt(pub [u8; 14]);

impl Sculpt {
    /// Original steps including inheritance. Eye colours still use these directly.
    pub const STEPS: u8 = 8;
    pub const LAST: u8 = 25;
    pub const CENTRE: u8 = 13;
    const IRIS: usize = 12;

    /// Positions run from 1 to 25. Landmarks 1, 2, ... 7 sit at 1, 5, ... 25.
    /// The low three bits keep the nearest landmark, the next two select
    /// its offset in quarters (0, +1, +2, -1). Ties go to the lower landmark.
    pub fn level(self, i: usize) -> u8 {
        let raw = self.0[i];
        if i == Self::IRIS || raw == 0 {
            return raw.min(7);
        }
        let anchor = raw & 7;
        if anchor == 0 || raw > 31 {
            return Self::LAST;
        }
        let fraction = [1, 2, 3, 0][usize::from(raw >> 3)];
        (4 * (anchor - 1) + fraction).clamp(1, Self::LAST)
    }

    pub fn set_level(&mut self, i: usize, level: u8) {
        let level = level.min(Self::LAST);
        self.0[i] = if i == Self::IRIS || level == 0 {
            level.min(7)
        } else {
            let anchor = 1 + level / 4;
            anchor | ((level - 1) % 4) << 3
        };
    }

    pub fn offset(self, i: usize) -> f32 {
        match self.level(i) {
            0 => 0.,
            n => (f32::from(n) - f32::from(Self::CENTRE)) / 12.,
        }
    }

    /// Only the outermost interval reaches past the portrait range.
    pub fn extension(self, i: usize) -> f32 {
        let x = self.offset(i);
        x.signum() * (3. * x.abs() - 2.).max(0.)
    }

    pub(super) fn sanitized(mut self) -> Self {
        for i in 0..self.0.len() {
            if self.0[i] >= Self::STEPS {
                self.set_level(i, self.level(i));
            }
        }
        self
    }

    /// Both the settings file and share codes carry the same optional detail.
    pub(super) fn split(mut self) -> (Self, u32) {
        let mut fine = 0;
        for (i, step) in self.0.iter_mut().enumerate() {
            fine |= u32::from(*step >> 3) << (i * 2);
            *step &= 7;
        }
        (self, fine)
    }

    pub(super) fn with_fine(mut self, fine: u32) -> Self {
        for (i, step) in self.0.iter_mut().enumerate() {
            *step = (*step).min(7);
            if *step != 0 && i != Self::IRIS {
                *step |= ((fine >> (i * 2)) as u8 & 3) << 3;
            }
        }
        self
    }
}
