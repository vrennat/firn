//! Lift terminals with a folded roof over the drive and a waiting room
//! behind the platforms. All measurements are local to the rope end.
use super::{Solid, dock};
use glam::DVec3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Roof {
    Twin,
    Vault,
    Lantern,
}

pub struct Station {
    pub roof: Roof,
    /// Underside of the sheet from left to right. Heights above snow.
    pub profile: &'static [(f64, f64)],
    pub snow: f64,
    pub room: Option<Room>,
}
pub struct Room {
    pub room_width: f64,
    pub room_depth: f64,
    pub eave: f64,
    pub pitch: f64,
    pub room_snow: f64,
}

// The wind hut is a separate place on its own bench.
pub const CROWBAR: Station = Station {
    roof: Roof::Vault,
    profile: &[(-5.66, 7.45), (-3.98, 8.91), (3.98, 8.91), (5.66, 7.45)],
    snow: 0.08,
    room: None,
};

pub const SUGARHOUSE: Station = Station {
    roof: Roof::Lantern,
    profile: &[
        (-5.66, 7.34),
        (-1.7, 9.15),
        (-1.63, 11.27),
        (0., 11.65),
        (1.63, 11.27),
        (1.7, 9.15),
        (5.66, 7.34),
    ],
    snow: 0.27,
    room: Some(Room {
        room_width: 7.,
        room_depth: 4.,
        eave: 2.75,
        pitch: 0.17,
        room_snow: 0.36,
    }),
};

pub const ICEHOUSE: Station = Station {
    roof: Roof::Vault,
    profile: &[
        (-5.66, 7.42),
        (-4.55, 10.5),
        (-2.2, 12.56),
        (2.2, 12.56),
        (4.55, 10.5),
        (5.66, 7.42),
    ],
    snow: 0.54,
    room: Some(Room {
        room_width: 9.40,
        room_depth: 5.60,
        eave: 3.40,
        pitch: 0.075,
        room_snow: 0.48,
    }),
};

pub const EAST_DOCK: Station = Station {
    roof: Roof::Twin,
    profile: &[
        (-5.66, 7.35),
        (-2.92, 12.45),
        (0.47, 7.88),
        (3.08, 10.96),
        (5.66, 7.35),
    ],
    snow: 0.20,
    room: Some(Room {
        room_width: 10.,
        room_depth: 4.50,
        eave: 2.65,
        pitch: 0.125,
        room_snow: 0.26,
    }),
};

pub(super) const POSTS: [Solid; 4] = [
    Solid::Post(-5.15, -3.25, 0.18, 7.10),
    Solid::Post(5.15, -3.25, 0.18, 7.10),
    Solid::Post(-5.15, 0.80, 0.18, 7.10),
    Solid::Post(5.15, 0.80, 0.18, 7.10),
];

impl Room {
    pub fn walk(&self, x: f64) -> f64 {
        let edge = self.room_edge() + 0.45;
        let t = (x - 5.15).max(0.) / (edge - 5.15);
        7.02 + t * (self.room_roof(edge) - 7.02)
    }
    pub fn room_edge(&self) -> f64 {
        2.6 + self.room_width
    }
    pub fn room_roof(&self, x: f64) -> f64 {
        self.eave + self.pitch * (self.room_edge() - x)
    }
}
impl Station {
    pub fn depth(&self, x: f64) -> f64 {
        if self.roof != Roof::Twin {
            return self.snow;
        }
        let valley = (1. - (x - 0.47).abs() / 1.35).max(0.);
        self.snow + 0.51 * valley + 0.17 * ((x.abs() - 4.) / 1.66).max(0.)
    }
    pub(super) fn foot(&self) -> (f64, f64) {
        self.room
            .as_ref()
            .map_or((5.8, 4.), |r| (r.room_edge() + 0.45, r.room_depth + 6.45))
    }
    pub(super) fn pad(&self) -> f64 {
        let (x, z) = self.foot();
        firn_sim::math::hypot(x, z)
    }

    pub(super) fn contacts(&self, mut add: impl FnMut(DVec3, DVec3, f64)) {
        let p = DVec3::new;
        dock::boarding(&mut add, 7.10);
        for x in [-5.15, 5.15] {
            for z in [-3.25, 0.8] {
                add(p(x, 0., z), p(x, 0.33, z), 0.31);
            }
        }
        // Fit both faces and the cap to each fold. Sampling by developed
        // length keeps even a nearly vertical upstand solid.
        for &[(x, y), (u, v)] in self.profile.array_windows() {
            if self.roof == Roof::Lantern && u - x < 0.1 {
                // Both glass cheeks, between the main roof and the cap.
                for i in 0..=9 {
                    let h = 9.25 + 0.22 * f64::from(i);
                    let x = x.signum() * 1.56;
                    add(p(x, h, -3.61), p(x, h, 1.10), 0.14);
                }
                continue;
            }
            let n = (firn_sim::math::hypot(u - x, v - y) / 0.24).ceil() as i32;
            for i in 0..=n {
                let t = f64::from(i) / f64::from(n);
                let x = x + (u - x) * t;
                let h = y + (v - y) * t;
                let r = (self.depth(x) + 0.22) * 0.5;
                add(p(x, h + r, -4. + r), p(x, h + r, 1.5 - r), r);
                if self.roof != Roof::Twin {
                    for z in [-3.59, 0.86] {
                        add(p(x, 7.20, z), p(x, h, z), 0.16);
                    }
                } else if h > 8.52 {
                    add(p(x, 8.56, -3.61), p(x, h, -3.61), 0.15);
                }
            }
        }
        for x in [-5.66, 5.66] {
            let h = self.profile[0].1 + self.depth(x) + 0.22;
            let rows = ((h - 7.1) / 0.25).ceil() as i32;
            for i in 0..=rows {
                let y = 7.25 + (h - 7.25) * f64::from(i) / f64::from(rows);
                add(p(x, y, -3.85), p(x, y, 1.35), 0.14);
            }
        }
        for z in [-3.25, 0.80] {
            add(p(-5.15, 6.91, z), p(5.15, 6.91, z), 0.20);
        }
        if self.roof == Roof::Twin {
            for (x, peak, h) in [(-5.15, -2.92, 12.45), (5.15, 3.08, 10.96)] {
                add(p(x, 6.52, 0.80), p(0.47, 7.70, 0.80), 0.18);
                add(p(x, 7.15, 0.80), p(peak, h - 0.28, 0.80), 0.16);
                add(p(peak, h - 0.28, 0.80), p(0.47, 7.69, 0.80), 0.16);
                add(p(peak, 7.14, 0.80), p(peak, h - 0.28, 0.80), 0.15);
            }
            for x in [-2.92, 3.08] {
                add(p(x, 6.94, -3.25), p(x, 8.65, -3.53), 0.14);
            }
        }
        if self.roof != Roof::Twin {
            for x in [-1., 1.] {
                add(p(5.15 * x, 6.55, 0.80), p(4.05 * x, 6.95, 0.80), 0.16);
                add(p(5.15 * x, 7.16, -3.25), p(5.15 * x, 7.16, 0.8), 0.17);
            }
        }
        add(p(0., 6.91, -3.25), p(0., 6.91, 0.80), 0.20);
        if let Some(room) = &self.room {
            room.contacts(self.roof == Roof::Twin, add);
        }
    }
}

impl Room {
    fn contacts(&self, covered: bool, mut add: impl FnMut(DVec3, DVec3, f64)) {
        let p = DVec3::new;
        let edge = self.room_edge();
        let back = -6. - self.room_depth;
        if covered {
            let n = ((edge + 0.45 - 2.15) / 0.22).ceil() as i32;
            for i in 0..=n {
                let x = 2.35 + (edge + 0.25 - 2.35) * f64::from(i) / f64::from(n);
                let y = self.walk(x);
                let front = if x < 5.15 { -3.90 } else { -2.71 };
                add(p(x, y + 0.20, -5.35), p(x, y + 0.20, front), 0.20);
                add(p(x, self.room_roof(x), -5.55), p(x, y, -5.55), 0.15);
            }
            add(
                p(edge - 0.1, 0., -2.95),
                p(edge - 0.1, self.walk(edge - 0.1), -2.95),
                0.13,
            );
        }
        // A ski with a 4 cm contact radius must meet the outside face
        // even halfway between strips, including on the closed door.
        let n = (self.room_width / 0.23).ceil() as i32;
        for i in 0..=n {
            let x = 2.76 + (edge - 2.92) * f64::from(i) / f64::from(n);
            for z in [back + 0.16, -6.16] {
                add(p(x, 0., z), p(x, self.room_roof(x), z), 0.16);
            }
        }
        let n = (self.room_depth / 0.23).ceil() as i32;
        for i in 0..=n {
            let z = back + 0.16 + (self.room_depth - 0.32) * f64::from(i) / f64::from(n);
            for x in [2.76, edge - 0.16] {
                add(p(x, 0., z), p(x, self.room_roof(x), z), 0.16);
            }
        }
        let r = (self.room_snow + 0.22) * 0.5;
        let n = ((self.room_width + 0.90) / (1.8 * r)).ceil() as i32;
        for i in 0..=n {
            let x = 2.15 + r + (self.room_width + 0.90 - 2. * r) * f64::from(i) / f64::from(n);
            let y = self.room_roof(x) + r;
            add(p(x, y, back - 0.45 + r), p(x, y, -5.55 - r), r);
        }
        for z in [-5.73, -5.58, -5.43] {
            add(p(5.18, 0.45, z), p(edge - 0.73, 0.45, z), 0.08);
            for x in [5.18, edge - 0.73] {
                add(p(x, 0., z), p(x, 0.40, z), 0.08);
            }
        }
        add(p(edge - 0.34, 0., -5.6), p(edge - 0.34, 1.73, -5.9), 0.12);
    }
}
