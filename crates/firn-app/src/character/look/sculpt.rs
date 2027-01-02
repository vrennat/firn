//! Saved faces use the original seven landmarks. A quarter step between
//! landmarks fits in two more bits. Keep zero reserved for inheritance.
//! Steps between the quarters and past the ends, and landmarks that came later, stand
//! beside them: a build that reads only the first finds a close match.

/// In share order: jaw, chin, cheeks, eye spacing, eye opening, brows, nose
/// width, bridge, mouth, lips, age, freckles, iris and facial balance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Sculpt(pub [u8; 14], More);

/// Zero says nothing new everywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct More {
    /// Half steps of [`Sculpt::level`] added to each landmark.
    between: [i8; 14],
    /// Landmarks that came later, 1 to 63 with the middle at 32. 0 is inherited.
    later: [u8; Sculpt::LATER],
}

impl Sculpt {
    /// Original steps including inheritance. Eye colours still use these directly.
    pub const STEPS: u8 = 8;
    pub const LAST: u8 = 25;
    pub const CENTRE: u8 = 13;
    /// Room for landmarks that came later.
    pub const LATER: usize = 16;
    /// The first of them follows the fourteen of F2. All are counted on from there:
    /// length of the nose and its tip, width of the chin, length of the face, fullness
    /// of the cheeks, edge of the jaw, then ridge, thickness and arch of the brows.
    pub const FIRST_LATER: usize = 14;
    /// Places between the middle and an end of a later landmark.
    const LATER_END: i8 = 31;
    /// Places between the middle and an end of F2, and past that end.
    pub const END: i8 = 24;
    pub const PAST: i8 = 12;
    const IRIS: usize = 12;
    /// Width and bridge of the nose, and the balance of the face. Farther out the others
    /// fold the skin over itself, tear it or leave the bone they belong to.
    const WIDER: [usize; 3] = [6, 7, 13];

    pub const fn of(landmarks: [u8; 14]) -> Self {
        Self(
            landmarks,
            More {
                between: [0; 14],
                later: [0; Self::LATER],
            },
        )
    }

    /// The farthest place of a landmark on both sides of its middle.
    pub fn most(i: usize) -> i8 {
        if i >= Self::FIRST_LATER {
            return Self::LATER_END;
        }
        Self::END
            + if Self::WIDER.contains(&i) {
                Self::PAST
            } else {
                0
            }
    }

    /// Where a landmark stands, in half steps from its middle. None is inherited.
    pub fn place(self, i: usize) -> Option<i8> {
        if i >= Self::FIRST_LATER {
            let at = self.1.later[i - Self::FIRST_LATER];
            return (at != 0).then(|| at as i8 - Self::LATER_END - 1);
        }
        let level = self.level(i);
        (level != 0).then(|| {
            let between = if i == Self::IRIS {
                0
            } else {
                self.1.between[i]
            };
            2 * (level as i8 - Self::CENTRE as i8) + between
        })
    }

    pub fn set_place(&mut self, i: usize, to: i8) {
        debug_assert!(i != Self::IRIS);
        let to = to.clamp(-Self::most(i), Self::most(i));
        if i >= Self::FIRST_LATER {
            self.1.later[i - Self::FIRST_LATER] = (to + Self::LATER_END + 1) as u8;
            return;
        }
        let level = (to.clamp(-Self::END, Self::END) + Self::END) / 2 + 1;
        self.set_level(i, level as u8);
        self.1.between[i] = to - 2 * (level - Self::CENTRE as i8);
    }

    /// Leaves a landmark to the face it stands on.
    pub fn inherit(&mut self, i: usize) {
        if i >= Self::FIRST_LATER {
            self.1.later[i - Self::FIRST_LATER] = 0;
        } else {
            self.set_level(i, 0);
        }
    }

    #[cfg(test)]
    pub(super) fn set_later(&mut self, i: usize, to: u8) {
        self.1.later[i] = to.min(63);
    }

    /// The nearest steps that every build knows.
    pub fn coarse(self) -> Self {
        Self::of(self.0)
    }

    pub(super) fn detail(self) -> ([i8; 14], [u8; Self::LATER]) {
        (self.1.between, self.1.later)
    }

    pub(super) fn with_detail(self, between: [i8; 14], later: [u8; Self::LATER]) -> Self {
        Self(self.0, More { between, later })
    }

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
        self.1.between[i] = 0;
        self.0[i] = if i == Self::IRIS || level == 0 {
            level.min(7)
        } else {
            let anchor = 1 + level / 4;
            anchor | ((level - 1) % 4) << 3
        };
    }

    /// From -1 to 1 between the ends of F2, half as far again past them. Later landmarks
    /// end at -1 and 1.
    pub fn offset(self, i: usize) -> f32 {
        let end = if i >= Self::FIRST_LATER {
            Self::LATER_END
        } else {
            Self::END
        };
        f32::from(self.place(i).unwrap_or(0)) / f32::from(end)
    }

    /// Only the outermost interval reaches past the portrait range. It is whole at the
    /// ends of F2 and grows with the offset from there.
    pub fn extension(self, i: usize) -> f32 {
        let x = self.offset(i);
        let far = x.abs();
        x.signum()
            * if far > 1. {
                far
            } else {
                (3. * far - 2.).max(0.)
            }
    }

    pub(super) fn sanitized(mut self) -> Self {
        for i in 0..self.0.len() {
            let (level, between) = (self.level(i), self.1.between[i]);
            if self.0[i] >= Self::STEPS {
                self.set_level(i, level);
            }
            // One way to say each place.
            let past = Self::most(i) - Self::END;
            self.1.between[i] = if level == 0 || i == Self::IRIS {
                0
            } else if level == Self::LAST {
                between.clamp(0, past)
            } else {
                between.clamp(if level == 1 { -past } else { 0 }, 1)
            };
        }
        self.1.later = self.1.later.map(|at| at.min(63));
        self
    }

    /// Both the settings file and share codes carry the same optional detail.
    pub(super) fn split(self) -> (Self, u32) {
        let mut coarse = self.coarse();
        let mut fine = 0;
        for (i, step) in coarse.0.iter_mut().enumerate() {
            fine |= u32::from(*step >> 3) << (i * 2);
            *step &= 7;
        }
        (coarse, fine)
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
