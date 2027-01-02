//! Jackets. All hang from the shoulders and the chest, the belt and straps of a
//! pack press them in, and folds start where something holds or bends the cloth.
//! A [`Cut`] says how long and wide one is and what is sewn on.

use super::body::{Form, Hold, SIDES};
use super::field::{Fold, Spot, Tube, between, blend, bump, hash, limb, mix, noise, step};
use super::material::{Material, Slot, Weave, shade};
use super::net::{Skin, lines, slope};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, face, gloves, hats, pack, trousers};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The fleece is the one that a bib is worn over.
pub const FLEECE: u8 = 5;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shell",
            like: 0,
        },
        Style {
            name: "Puffer",
            like: 1,
        },
        Style {
            name: "Anorak",
            like: 2,
        },
        Style {
            name: "Vest",
            like: 3,
        },
        Style {
            name: "Racer",
            like: 4,
        },
        Style {
            name: "Fleece",
            like: FLEECE,
        },
    ],
    pieces: &[
        (
            &[
                Part::Jacket,
                Part::Pack,
                Part::Gloves,
                Part::Face,
                Part::Trousers,
            ],
            make,
        ),
        (HOOD_NEEDS, hood),
    ],
    paint,
};

/// The parts that the outside of the jacket depends on.
pub const NEEDS: &[Part] = &[Part::Jacket, Part::Pack, Part::Gloves];
const HOOD_NEEDS: &[Part] = &[Part::Jacket, Part::Pack, Part::Gloves, Part::Headwear];

/// Heights are those of the 1.80 m skier: crotch 0.80, belt 1.085, armpits 1.39.
struct Cut {
    /// Lower edge in front, and how much further down it hangs behind.
    hem: [f32; 2],
    /// Room around the body, and around the arms against those of a shell.
    room: f32,
    arms: f32,
    /// Least half widths over the hips: to the side, in front, behind.
    hips: [f32; 3],
    /// How much narrower it gets toward the waist, for each metre down.
    waist: f32,
    /// How far a cord or a knitted band draws the hem in, and how high it is.
    cord: [f32; 2],
    /// Depth of the folds against those of a shell.
    folds: f32,
    /// Height of a tube of down and how far it swells.
    quilt: Option<[f32; 2]>,
    hood: bool,
    /// The top of the collar.
    collar: f32,
    /// Lower end of the zip. A jacket that opens only at the top goes over the
    /// head, and has a pouch in front.
    zip: f32,
    /// A flap covers the zip.
    flap: bool,
    /// A panel over the shoulders is sewn on.
    yoke: bool,
    /// The second colour goes on over the seam of the sleeve.
    over: bool,
    /// Sleeves of a layer below show: a vest.
    vest: bool,
    weave: Weave,
    gloss: f32,
    /// Half the width of a line in the third colour.
    piping: f32,
    /// The middle of a band across the body, and down each sleeve, if it has one.
    band: Option<[f32; 2]>,
    /// Metres into the second colour, and from the line in the third.
    panels: fn(&Place) -> (f32, f32),
}

/// A place on a jacket, for its panels.
struct Place {
    p: Vec3,
    /// Down and round the sleeve, or the body.
    at: Spot,
    /// How far down the sleeve its end is. 0 on the body.
    sleeve: f32,
    girth: f32,
}

const SHELL: Cut = Cut {
    hem: [0.893, 0.024],
    room: 0.022,
    arms: 0.,
    hips: [0.216, 0.138, 0.170],
    waist: 0.07,
    cord: [0.006, 0.022],
    folds: 1.,
    quilt: None,
    hood: true,
    collar: 1.624,
    zip: 0.90,
    flap: true,
    yoke: true,
    over: true,
    vest: false,
    weave: Weave::Shell,
    gloss: 0.09,
    piping: 0.0032,
    band: None,
    panels: |s| {
        // A panel over the shoulders and the top of the arms, longer outside, with a line
        // under its seam.
        let up = if s.sleeve > 0. {
            0.112 + 0.036 * s.at.angle.sin() - s.at.along
        } else {
            s.p.y - yoke(s.p)
        };
        (up, up + 0.006)
    },
};

const PUFFER: Cut = Cut {
    hem: [0.925, 0.008],
    room: 0.030,
    arms: 0.010,
    hips: [0.216, 0.142, 0.180],
    waist: 0.07,
    cord: [0.013, 0.026],
    folds: 0.45,
    quilt: Some([PUFFER_TUBE, 0.017]),
    hood: true,
    collar: 1.632,
    zip: 0.93,
    flap: false,
    yoke: true,
    over: true,
    vest: false,
    weave: Weave::Shell,
    gloss: 0.14,
    piping: 0.,
    band: None,
    panels: |s| {
        // The same, down to the second seam of the sleeve.
        let up = if s.sleeve > 0. {
            2. * PUFFER_TUBE - s.at.along
        } else {
            s.p.y - yoke(s.p)
        };
        (up, 0.2)
    },
};

/// The middle of the band of an anorak: its height, and how far down the sleeve.
const BAND: [f32; 2] = [1.325, 0.168];

const ANORAK: Cut = Cut {
    hem: [0.904, 0.030],
    room: 0.030,
    arms: 0.007,
    hips: [0.216, 0.142, 0.176],
    waist: 0.015,
    cord: [0.004, 0.024],
    folds: 1.25,
    quilt: None,
    hood: true,
    collar: 1.626,
    zip: 1.30,
    flap: true,
    yoke: false,
    over: false,
    vest: false,
    weave: Weave::Shell,
    gloss: 0.06,
    piping: 0.0035,
    band: Some(BAND),
    // The classic: a broad band across chest and arms.
    panels: |s| {
        let off = if s.sleeve > 0. {
            s.at.along - BAND[1]
        } else {
            s.p.y - BAND[0]
        }
        .abs();
        (0.052 - off, off - 0.066)
    },
};

const VEST: Cut = Cut {
    hem: [0.925, 0.010],
    room: 0.027,
    arms: -0.013,
    hips: [0.212, 0.138, 0.178],
    waist: 0.07,
    cord: [0.012, 0.024],
    folds: 0.4,
    quilt: Some([0.104, 0.019]),
    hood: false,
    collar: 1.622,
    zip: 0.93,
    flap: false,
    yoke: true,
    over: false,
    vest: true,
    weave: Weave::Shell,
    gloss: 0.14,
    piping: 0.0022,
    band: None,
    panels: |s| {
        // A narrow stretch panel under each arm runs into the shoulder yoke.
        let edge = blend(vest_yoke(s.p) - s.p.y, vest_side(s.p), 0.035);
        (-edge, edge - 0.006)
    },
};

const RACER: Cut = Cut {
    hem: [0.920, 0.014],
    room: 0.010,
    arms: -0.009,
    hips: [0.202, 0.130, 0.174],
    waist: 0.07,
    cord: [0.008, 0.034],
    folds: 0.85,
    quilt: None,
    hood: false,
    collar: 1.618,
    zip: 0.925,
    flap: false,
    yoke: false,
    over: false,
    vest: false,
    weave: Weave::Shell,
    gloss: 0.16,
    piping: 0.0050,
    band: None,
    // Dark sides up to the armpit, a dark panel over the shoulder blades that comes to a
    // point on the spine, and a stripe down the outside of the arm. Each has one line all
    // along its edge.
    panels: |s| {
        let into = if s.sleeve > 0. {
            0.019 - between(s.at.angle, FRAC_PI_2).abs() * s.girth
        } else {
            let side = FRAC_PI_2 * s.p.x.signum();
            let wide = mix(0.082, 0.050, step(1.02, 1.30, s.p.y));
            let flank = wide - between(s.at.angle, side).abs() * s.girth;
            let flank = blend(flank, 1.385 - s.p.y, 0.05);
            let up = s.p.y - 1.285 - 0.46 * s.p.x.hypot(0.022);
            // It ends at the seam along the top of the shoulder, and takes in the collar.
            (flank.max((0.91 * up).min(-0.020 - s.p.z))).max(s.p.y - COLLAR - 0.004)
        };
        (into, into + 0.010)
    },
};

const PILE: Cut = Cut {
    hem: [0.915, 0.006],
    room: 0.016,
    arms: -0.004,
    hips: [0.206, 0.132, 0.176],
    waist: 0.07,
    cord: [0.010, 0.030],
    folds: 0.8,
    quilt: None,
    hood: false,
    collar: 1.622,
    zip: 1.30,
    flap: false,
    yoke: true,
    over: false,
    vest: false,
    weave: Weave::Fleece,
    gloss: 0.012,
    piping: 0.0035,
    band: None,
    panels: |s| {
        let end = s.sleeve - 0.055;
        let up = if s.sleeve > 0. {
            s.at.along - end
        } else {
            s.p.y - yoke(s.p)
        };
        (up, up + 0.009)
    },
};

const CUTS: [&Cut; 6] = [&SHELL, &PUFFER, &ANORAK, &VEST, &RACER, &PILE];

fn cut(style: u8) -> &'static Cut {
    CUTS[usize::from(style).min(CUTS.len() - 1)]
}

/// How far the sleeve stands out from a shell at the elbow.
pub(in crate::character) fn sleeve_room(style: u8) -> f64 {
    let cut = cut(style);
    // A glove sliding along the sleeve has to clear the crest of each tube.
    let loft = match (cut.quilt, cut.vest) {
        (Some([_, puff]), false) => sleeve_loft(puff, 0.5),
        _ => 0.,
    };
    f64::from(cut.arms + loft)
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Jacket);
    let cut = cut(choice.style);
    let folds = if cut.weave == Weave::Fleece {
        0.0025
    } else {
        FOLDS
    };
    let cloth = Material::of(choice, cut.weave).cloth();
    let cloth = cloth.folds(folds).gloss(cut.gloss).piping(cut.piping);
    let cloth = cloth.fit(form.up(cut.hem[0]), form.up(1.625));
    // The zip has the third colour, or a dark shade of it where it would not be seen.
    let [main, second, third] = choice.dyes.map(|d| d.linear());
    let apart = (0..3).map(|i| (main[i] - third[i]).abs()).sum::<f32>();
    let whole = (0..3).map(|i| main[i] + third[i]).sum::<f32>();
    let zip = shade(third, mix(0.35, 0.9, step(0.10, 0.35, apart / whole)));
    let lining = if cut.vest {
        // A knitted sweater, whose sleeves show.
        Material::plain(shade(second, 0.9), Weave::Knit).cloth()
    } else {
        // Of the second colour. Little light gets in there.
        Material::plain(shade(second, 0.75), Weave::Shell)
            .cloth()
            .folds(0.)
    };
    // The raised hood has a separate cord and a bound inner edge. When
    // folded, the binding shows as a narrow line along the top of the roll.
    let binding = if look.part(Part::Headwear).style == hats::HOOD {
        -1.
    } else {
        0.0045
    };
    vec![
        (Slot::Jacket, cloth),
        (Slot::Hood, cloth.piping(binding)),
        (Slot::Lining, lining),
        (Slot::Zip, Material::plain(zip, Weave::Smooth).gloss(0.2)),
    ]
}

/// Depth of the small folds that the shader draws, m. The large ones are in the
/// shape of the cloth.
pub const FOLDS: f32 = 0.0014;

/// Heights of the top and the bottom of the trunk's table, and of the belt.
const TOP: f32 = 1.50;
const LOW: f32 = 0.80;
pub const BELT: f32 = 1.085;
/// Where a fleece ends that is tucked into a bib.
const TUCKED: f32 = 1.13;

pub struct Coat {
    cut: &'static Cut,
    trunk: Tube,
    sleeve: [Tube; 2],
    collar: Tube,
    yoke: [[Vec3; 2]; 2],
    /// Middle lines of the pack's shoulder straps, front to back.
    pub straps: [Vec<Vec3>; 2],
    /// Where the sleeves end, and the way down the arm there.
    cuff: [(Vec3, Vec3); 2],
    /// Whether they end under the cuffs of the gloves.
    gloved: bool,
    worn_pack: bool,
    /// Tucked into a bib, which holds it close to the body.
    tucked: bool,
}

fn fold(from: (f32, f32), to: (f32, f32), bow: f32, wide: (f32, f32), high: (f32, f32)) -> Fold {
    Fold {
        from,
        to,
        bow,
        wide,
        high,
    }
}

/// A number from -1 to 1 of its own for every fold.
fn odd(seed: u32, k: u32) -> f32 {
    hash(seed.wrapping_mul(131) + k) * 2. - 1.
}

/// The bones that move a coat and whatever lies close on it or under it.
pub fn hold(form: &Form, p: Vec3) -> Hold {
    if p.x.abs() > 0.10 && p.y > 1.18 || p.x.abs() > 0.30 {
        form.arm_hold(p, usize::from(p.x < 0.))
    } else if p.y < 1.18 {
        form.skirt_hold(p)
    } else {
        form.trunk_hold(p)
    }
}

/// Distance to the nearest of several seams. Its sign changes at each of them and
/// nowhere else: the shader draws a seam wherever it does.
pub fn seams(all: &[f32]) -> f32 {
    let near = all.iter().fold(f32::MAX, |n, d| n.min(d.abs()));
    all.iter().fold(near, |n, d| n * d.signum())
}

/// How a tube of down swells between two seams, 0 to 1.
fn swell(t: f32) -> f32 {
    1. - (2. * t.rem_euclid(1.) - 1.).abs().powf(2.6)
}

fn sleeve_loft(puff: f32, t: f32) -> f32 {
    0.85 * puff * (swell(t) - 0.45)
}

/// Distance to the seams of a quilt, `high` apart.
fn quilted(h: f32, high: f32) -> f32 {
    seam(h, high, (h / high).round())
}

/// Distance to seam `k` of a quilt.
fn seam(h: f32, high: f32, k: f32) -> f32 {
    let d = h - k * high;
    if k.rem_euclid(2.) < 0.5 { d } else { -d }
}

impl Cut {
    /// Height of the lower edge.
    fn hem(&self, p: Vec3) -> f32 {
        // Longest over the middle of the seat, and round from there to the sides.
        let back = step(0.03, -0.19, p.z);
        let a = p.x.atan2(p.z + 0.02);
        self.hem[0] - self.hem[1] * back + 0.003 * (a * 3. + 0.8).sin()
    }

    /// It goes over the head.
    fn pulled_on(&self) -> bool {
        self.zip > 1.1
    }
}

/// How far the collar is folded down: where there is a chin and no buff.
fn folded(w: &Wearer) -> f32 {
    if face::free(w) { 0.032 } else { 0. }
}

impl Coat {
    pub fn new(w: &Wearer) -> Self {
        Self::worn(w, false)
    }

    /// As it lies under a bib.
    pub fn tucked(w: &Wearer) -> Self {
        Self::worn(w, true)
    }

    fn worn(w: &Wearer, tucked: bool) -> Self {
        let (form, worn_pack, gloved) = (w.form, pack::worn(w), gloves::over(w));
        let cut = cut(w.style(Part::Jacket));
        Self {
            cut,
            trunk: trunk(form, [worn_pack, tucked], cut),
            sleeve: [0, 1].map(|side| sleeve(form, side, gloved, cut)),
            collar: collar(form, cut),
            yoke: [0, 1].map(|side| {
                let s = SIDES[side];
                // A vest reaches out over the shoulder, the head of a sleeve is round.
                let out = if cut.vest { 0.018 } else { 0.044 };
                [
                    Vec3::new(0.046 * s, 1.518, -0.030),
                    form.shoulder[side] + Vec3::new(-out * s, -0.030, -0.006),
                ]
            }),
            straps: SIDES.map(|s| {
                path(
                    &[
                        Vec3::new(0.128 * s, 1.215, 0.13),
                        Vec3::new(0.112 * s, 1.30, 0.13),
                        Vec3::new(0.108 * s, 1.41, 0.11),
                        Vec3::new(0.120 * s, 1.505, 0.055),
                        Vec3::new(0.124 * s, 1.550, -0.025),
                        Vec3::new(0.108 * s, 1.50, -0.105),
                        Vec3::new(0.080 * s, 1.43, -0.150),
                    ],
                    22,
                )
            }),
            cuff: [0, 1].map(|side| {
                let way = (form.wrist[side] - form.elbow[side]).normalize();
                // The cuff of a long glove goes 9 cm up. A short one goes inside, but the
                // strap of the pole lies on it round the wrist and needs its place.
                let up = if gloved { 0.070 } else { 0.018 };
                (form.wrist[side] - way * up, way)
            }),
            gloved,
            worn_pack,
            tucked,
        }
    }

    /// The outside of the coat, filled.
    pub fn away(&self, p: Vec3) -> f32 {
        if self.cut.vest {
            self.shell(p, false).min(self.arms(p))
        } else {
            self.shell(p, true)
        }
    }

    fn arms(&self, p: Vec3) -> f32 {
        let side = usize::from(p.x < 0.);
        let d = self.sleeve[side].away(p);
        if !self.cut.vest {
            return d;
        }
        // The shoulder of what is worn under it fills the armhole.
        let [_, joint] = self.yoke[side];
        let round = joint + Vec3::new(0.004 * SIDES[side], -0.008, 0.);
        let inner = joint - Vec3::new(0.070 * SIDES[side], 0.036, 0.);
        blend(d, limb(p, inner, round, 0.060, 0.044), 0.03)
    }

    /// Without the sleeves.
    pub fn body(&self, p: Vec3) -> f32 {
        self.shell(p, false)
    }

    /// Height of the lower edge. The arms hang lower than a hem that is tucked in, and
    /// have none.
    fn hem(&self, p: Vec3) -> f32 {
        match self.tucked {
            _ if p.x.abs() > 0.30 => -1.,
            true => TUCKED,
            false => self.cut.hem(p),
        }
    }

    /// The outer cloth, with or without its sleeves.
    fn shell(&self, p: Vec3, sleeves: bool) -> f32 {
        let side = usize::from(p.x < 0.);
        let mut d = self.trunk.away(p);
        if p.y > 1.30 {
            let [neck, joint] = self.yoke[side];
            let more = 0.5 * (self.cut.room - SHELL.room);
            d = blend(d, limb(p, neck, joint, 0.060 + more, 0.050 + more), 0.07);
        }
        if sleeves && p.x.abs() > 0.09 {
            d = blend(d, self.arms(p), 0.045);
        }
        if p.y > 1.42 && p.x.abs() < 0.16 {
            d = blend(d, self.collar.away(p), 0.035);
        }
        if self.worn_pack && p.y > 1.18 && p.x.abs() < 0.24 && d.abs() < 0.05 {
            let strap = &self.straps[side];
            let mut near = f32::MAX;
            for w in strap.chunks(3) {
                near = near.min(w[w.len() / 2].distance_squared(p));
            }
            if near < 0.012 {
                let to = strap.windows(2).map(|w| limb(p, w[0], w[1], 0., 0.));
                let to = to.fold(f32::MAX, f32::min);
                // Padding sinks in, and the cloth beside it swells.
                d += 0.0065 * bump(to / 0.055) - 0.004 * bump((to - 0.062) / 0.03);
            }
        }
        d
    }

    /// Radius of the sleeves at a distance up from the wrist, for the cuff of a glove. One
    /// that goes inside has to clear the narrowest side, however the wrist bends.
    pub fn wrist(&self, up: f32) -> f32 {
        let sleeve = &self.sleeve[0];
        let round = (0..8).map(|k| sleeve.radius(sleeve.length - up, k as f32 * TAU / 8.));
        if self.gloved {
            round.sum::<f32>() / 8.
        } else {
            round.fold(f32::MAX, f32::min) - 0.004
        }
    }

    /// Below the hem or above the collar, which is folded down by `open`.
    fn beyond(&self, p: Vec3, open: f32) -> f32 {
        let hem = self.hem(p) - p.y;
        let top = self.cut.collar - open;
        let neck = p.y - (top - 0.06 * (p.z - 0.02) - 0.018 * step(0.05, -0.08, p.z));
        hem.max(neck)
    }

    /// Past a cuff.
    fn cuffed(&self, p: Vec3) -> f32 {
        let (at, way) = self.cuff[usize::from(p.x < 0.)];
        if p.x.abs() > 0.42 {
            (p - at).dot(way)
        } else {
            -1.
        }
    }

    /// The outside of what is sewn as one.
    fn cloth(&self, parts: Parts, p: Vec3) -> f32 {
        match parts {
            Parts::Body => self.shell(p, false),
            Parts::Arms => self.arms(p),
            Parts::Both => self.away(p),
        }
    }

    /// Past one of its openings.
    fn past(&self, form: &Form, parts: Parts, open: f32, p: Vec3) -> f32 {
        match parts {
            Parts::Body => (self.beyond(p, open)).max(self.armhole(form, p) - VEST_ARM),
            Parts::Arms => self.cuffed(p).max(-self.armhole(form, p) - 0.065),
            Parts::Both => self.beyond(p, open).max(self.cuffed(p)),
        }
    }

    /// What it is sewn of.
    pub fn parts(&self) -> &'static [Parts] {
        if self.cut.vest {
            &[Parts::Body, Parts::Arms]
        } else {
            &[Parts::Both]
        }
    }

    pub fn skin(&self, w: &Wearer, parts: Parts) -> Skin {
        let form = w.form;
        let (gap, target) = match w.detail {
            Detail::Close => (0.0165, 5400),
            Detail::Near => (0.0185, 3600),
            Detail::Middle => (0.026, 2600),
            Detail::Far => (0.045, 790),
        };
        // Without a pack the whole back is seen.
        let target = if self.worn_pack {
            target
        } else {
            target * 9 / 8
        };
        let target = if self.cut.quilt.is_some() {
            target * 9 / 8
        } else {
            target
        };
        let weight = |p: Vec3| {
            let (end, way) = self.cuff[usize::from(p.x < 0.)];
            let up = (end - p).dot(way);
            if self.gloved && p.x.abs() > 0.40 && up < 0.14 {
                // A long triangle would come through the cuff that goes over it.
                return 9.;
            }
            if !self.gloved && p.x.abs() > 0.40 && up < 0.05 {
                return 5.;
            }
            // The back lies under the pack.
            if self.worn_pack && p.z < -0.11 && (1.12..1.46).contains(&p.y) && p.x.abs() < 0.12 {
                0.1
            } else {
                // It bends at the shoulder and in the crease of the hip.
                let lap = bump((p.y - 0.95) / 0.13) * step(-0.08, 0., p.z);
                1. + 0.8 * step(1.36, 1.42, p.y) + 1.5 * lap
            }
        };
        let (wide, target) = match parts {
            Parts::Body => (0.27, target * 3 / 4),
            Parts::Arms => (0.70, target * 3 / 10),
            Parts::Both => (0.70, target),
        };
        let open = folded(w);
        let away = |p: Vec3| self.cloth(parts, p);
        let x = lines(-wide, wide, |_| gap);
        let y = lines(LOW - 0.01, 1.67, |_| gap * 0.92);
        let z = lines(-0.235, 0.225, |_| gap);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &|p| self.past(form, parts, open, p));
        skin.thin(target, weight);
        skin.rest(&away);
        skin.soften_by(
            &away,
            0.5,
            if self.cut.quilt.is_some() {
                0.008
            } else {
                0.014
            },
        );
        if self.gloved && w.detail == Detail::Far {
            // So few corners would come through the cuff of the glove in spikes.
            for p in &mut skin.p {
                let (end, way) = self.cuff[usize::from(p.x < 0.)];
                let up = (end - *p).dot(way);
                if p.x.abs() > 0.40 && up < 0.10 {
                    *p = p.lerp(end - way * up, 0.35 * step(0.10, 0.05, up));
                }
            }
        }
        self.crease(form, &mut skin);
        skin
    }

    /// The distance to the middle of a band turns round there. Without an edge
    /// along it, a long triangle from one side of the band to the other would
    /// leave a gap in it.
    fn crease(&self, form: &Form, skin: &mut Skin) {
        let Some([height, along]) = self.cut.band else {
            return;
        };
        skin.crease(&|p| {
            if self.armhole(form, p) < 0. {
                p.y - height
            } else {
                1.
            }
        });
        skin.crease(&|p| {
            if self.armhole(form, p) > 0. {
                self.sleeve[usize::from(p.x < 0.)].spot(p).along - along
            } else {
                -1.
            }
        });
    }

    fn make(&self, w: &Wearer) -> Piece {
        let (form, open) = (w.form, folded(w));
        let mut out = Piece::default();
        for &parts in self.parts() {
            let skin = self.skin(w, parts);
            let round = [
                self.trunk.girth * TAU,
                self.sleeve[0].girth * TAU,
                self.sleeve[1].girth * TAU,
                self.collar.girth * TAU,
            ];
            let chart = |p: Vec3| self.chart(form, p, parts);
            let corner = |p: Vec3, n: Vec3, chart: usize| {
                let mut c = self.corner(form, p, n, chart);
                if chart == 3 && self.cut.quilt.is_some() {
                    // The first seam is at its foot. One right under the edge would only
                    // show here and there.
                    let (h, up) = (p.y - COLLAR, -self.beyond(p, open) - 0.012);
                    let last = ((h + up) / COLLAR_TUBE).floor();
                    let k = (h / COLLAR_TUBE).round().min(last).max(0.);
                    c.seam = seam(h, COLLAR_TUBE, k);
                }
                c
            };
            out.add(Piece::from_skin(&skin, chart, &round, corner));
            // One looks deeper into the collar than into a sleeve, and in a crouch
            // from below through the whole skirt, to where a snow skirt closes it.
            for (end, [thick, deep]) in [
                (End::Neck, [0.007, 0.074]),
                (End::Hem, [0.007, 0.120]),
                (End::Cuff, [0.007, 0.045]),
                (End::Arm, [0.012, 0.045]),
            ] {
                let edge = |p: Vec3| {
                    if End::at(p) == end {
                        self.past(form, parts, open, p)
                    } else {
                        -0.02
                    }
                };
                let sewn = |p: Vec3, n: Vec3, lining: bool| {
                    // The body of the coat gets narrower above its hem, and the
                    // shoulders slope away from the collar.
                    let hem = self.hem(p);
                    let inside = match end {
                        End::Hem => 0.032 * step(hem + 0.03, hem + 0.12, p.y),
                        End::Neck => {
                            // Not where a heavy neck fills the collar, aslant ahead. A buff
                            // hides the lining there, and it goes in farther.
                            let side = p.x.abs() / p.x.hypot(p.z).max(1e-3);
                            let aslant =
                                |at, wide| bump((side - at) / wide) * step(-0.01, 0.03, p.z);
                            let most = if open > 0. {
                                0.019 * (1. - aslant(0.71, 0.2))
                            } else {
                                0.019 + 0.012 * aslant(0.80, 0.26)
                            };
                            most * step(1.60, 1.56, p.y)
                        }
                        _ => 0.,
                    };
                    let mut p = if lining { p + n * inside } else { p };
                    if lining && end == End::Neck && self.cut.quilt.is_some() {
                        // Nor does it come out again through the hollows of a quilt.
                        let (d, out, _) = slope(&|p| self.cloth(parts, p), p, 0.003);
                        p -= out * (d + 0.009).max(0.);
                    }
                    let mut c = self.corner(form, p, n, chart(p));
                    if lining {
                        c.slot = Slot::Lining;
                        c.open = 0.6;
                    }
                    c.seam = 0.2;
                    c.loose = 0.1;
                    c
                };
                out.rim(&skin, &edge, [thick, deep], sewn);
                // A sleeve too, where no cuff of a glove goes over it.
                if end == End::Hem || end == End::Cuff && !self.gloved {
                    // In a sleeve it stays inside of the hollows of folds.
                    let off = if end == End::Cuff { 0.006 } else { 0. };
                    let way = |p: Vec3| match end {
                        End::Cuff => self.cuff[usize::from(p.x < 0.)].1,
                        _ => Vec3::NEG_Y,
                    };
                    out.close(&skin, &edge, [thick, deep, off], way, sewn);
                }
            }
        }
        self.zip(form, open, w.detail, &mut out);
        if w.detail.small() {
            self.fittings(form, &mut out);
        }
        if self.worn_pack {
            pack::shade_coat(w, self, &mut out);
        }
        out.sized(form)
    }

    /// Trunk, left sleeve, right sleeve or collar.
    fn chart(&self, form: &Form, p: Vec3, parts: Parts) -> usize {
        let sleeve = 1 + usize::from(p.x < 0.);
        if parts == Parts::Arms {
            sleeve
        } else if p.y > 1.55 && p.x.abs() < 0.14 {
            3
        } else if parts == Parts::Both && self.armhole(form, p) > 0. {
            sleeve
        } else {
            0
        }
    }

    /// Metres past the seam that holds the sleeve. It runs from the top of the
    /// shoulder down to the armpit, and under it between sleeve and body.
    pub fn armhole(&self, form: &Form, p: Vec3) -> f32 {
        const PIT: f32 = 1.392;
        let side = usize::from(p.x < 0.);
        let s = SIDES[side];
        let deep = step(0.02, 0.10, (p.z + 0.018).abs());
        let wide = self.trunk.radius(TOP - PIT, s * FRAC_PI_2);
        let top = form.shoulder[side].x * s - 0.016 - wide;
        let way = Vec2::new(1., -top / 0.135).normalize();
        let way = way.lerp(Vec2::new(0.92, 0.39), step(0., -0.05, p.y - PIT));
        let q = Vec2::new(p.x * s - wide + 0.016 * deep, p.y - PIT);
        q.dot(way)
    }

    fn corner(&self, form: &Form, p: Vec3, n: Vec3, chart: usize) -> Corner {
        let side = usize::from(p.x < 0.);
        let mut c = Corner::new(p, n, Slot::Jacket, hold(form, p));
        let armhole = self.armhole(form, p);
        // Hollows of the folds see less of the sky. What a sleeve hides from the body
        // beside it changes with the pose: the shader does that.
        let h = 0.032;
        let q = p + n * h;
        let own = match step(-0.03, 0.03, armhole) {
            t if t <= 0. => self.body(q),
            t if t >= 1. => self.arms(q),
            t => mix(self.body(q), self.arms(q), t),
        };
        c.open = mix(0.42, 1., ((own / h) * 1.15 - 0.10).clamp(0., 1.));
        c.snow = 0.85;
        let cut = self.cut;
        let tube = match chart {
            0 => &self.trunk,
            3 => &self.collar,
            _ => &self.sleeve[side],
        };
        let at = tube.spot(p);
        let panels = |tube: &Tube, sleeve: bool| {
            (cut.panels)(&Place {
                p,
                at: tube.spot(p),
                sleeve: if sleeve { tube.length } else { 0. },
                girth: tube.girth,
            })
        };
        let (second, trim) = if chart == 3 || cut.vest {
            panels(tube, false)
        } else if armhole.abs() > 0.07 {
            panels(tube, chart != 0)
        } else {
            // A triangle on the seam shows a little of both sides of it.
            let (body, line) = panels(&self.trunk, false);
            let (arm, other) = panels(&self.sleeve[side], true);
            let near = if armhole > 0. { other } else { line };
            let past = 4. * armhole;
            if cut.over {
                let t = step(-0.03, 0.03, armhole);
                (mix(body, arm, t), mix(line, other, t))
            } else {
                (body.min(-past).max(arm.min(past)), near)
            }
        };
        c.cloth = Vec2::new(at.angle * tube.girth, p.y);
        c.trim = trim;
        match chart {
            0 => {
                c.second = second;
                let hem = p.y - self.hem(p) - cut.cord[1];
                let neck = if p.x.abs() < 0.105 { COLLAR - p.y } else { 0.2 };
                let own = match cut.quilt {
                    // The band has none.
                    Some([high, _]) => quilted(yoke(p) - (p.y - hem.min(0.)), high),
                    // A line in the third colour runs beside the edge of a panel.
                    None if cut.yoke => yoke(p) - p.y,
                    None => second,
                };
                // On a vest the stitching follows the bound edge, not the
                // hidden joint of the knitted sleeve underneath.
                let arm = if cut.vest {
                    armhole - VEST_ARM + 0.010
                } else {
                    armhole
                };
                c.seam = seams(&[hem, neck, own, arm]);
                c.loose = 0.35 + 0.65 * step(1.02, 0.90, p.y);
                if cut.quilt.is_some() {
                    c.loose *= 0.4;
                }
            }
            3 => {
                c.loose = 0.15;
                c.second = second;
                c.seam = if p.x.abs() < 0.105 { COLLAR - p.y } else { 0.2 };
            }
            _ if cut.vest => {
                c.slot = Slot::Lining;
                c.cloth.y = at.along;
                c.trim = -0.2;
                c.loose = 0.3;
            }
            _ => {
                c.cloth.y = at.along;
                c.second = second;
                let cuff = tube.length - 0.052 - at.along;
                let own = match cut.quilt {
                    // None runs into the seam of the cuff.
                    Some([high, _]) if (at.along / high).round() * high < tube.length - 0.08 => {
                        quilted(at.along, high)
                    }
                    None if cut.yoke && cut.over => second,
                    _ => 0.2,
                };
                c.seam = seams(&[armhole, cuff, own]);
                c.loose = if cut.quilt.is_some() { 0.2 } else { 0.55 };
            }
        }
        c
    }

    /// A corner of something small that is sewn on.
    fn fitted(&self, form: &Form, p: Vec3, n: Vec3, slot: Slot) -> Corner {
        let mut c = self.corner(form, p, n, 0);
        c.slot = slot;
        (c.second, c.trim, c.seam, c.loose) = (-0.2, -0.2, 0.2, 0.05);
        c
    }

    // Across the tape and along the chain. Cuff tabs share the material
    // but have no centre seam.
    fn zip_tape(&self, form: &Form, p: Vec3, n: Vec3, at: Vec2) -> Corner {
        let mut c = self.fitted(form, p, n, Slot::Zip);
        c.cloth = at;
        c.seam = at.x;
        c
    }

    /// The zip down the front.
    fn zip(&self, form: &Form, open: f32, detail: Detail, out: &mut Piece) {
        let away = |p: Vec3| self.away(p);
        let on = |p: Vec3, n: Vec3, slot: Slot| self.fitted(form, p, n, slot);
        let front = |x: f32, y: f32| self.front(x, y);
        let cut = self.cut;
        // The zip ends under the rolled edge of the collar.
        let top = cut.collar - 0.018 - open;
        let mut stops: Vec<Vec3> = [0.90, 1.0, 1.10, 1.22, 1.34, 1.44, 1.52]
            .into_iter()
            .filter(|y| *y > cut.zip + 0.03)
            .chain([0.5 * (1.52 + top), top])
            .map(|y| front(0.004, y))
            .collect();
        stops.insert(0, front(0.004, cut.zip));
        let count = if cut.pulled_on() { 14 } else { 30 };
        // Coarse cloth lies less close to it.
        let (count, more) = match detail {
            Detail::Close | Detail::Near => (count, 0.),
            Detail::Middle => (count / 3, 0.004),
            Detail::Far => (count / 3, 0.007),
        };
        let stops: Vec<Vec3> = path(&stops, count)
            .into_iter()
            .map(|p| front(0.004, p.y))
            .collect();
        if cut.flap {
            // It lies under a flap that is stitched down on one side.
            out.band(
                &away,
                &stops,
                |_| 0.0145,
                0.0060 + more,
                false,
                |p, n, at| {
                    let mut c = on(p, n, Slot::Jacket);
                    c.cloth = Vec2::new(at.x + 0.9, at.y);
                    if cut.yoke {
                        c.second = p.y - yoke(p);
                    }
                    c.seam = at.x + 0.009;
                    // A line in the third colour along its free edge.
                    c.trim = at.x - 0.0105;
                    c
                },
            );
        } else {
            out.band(
                &away,
                &stops,
                |_| 0.0070 + 0.5 * more,
                0.0045 + more,
                false,
                |p, n, at| self.zip_tape(form, p, n, at),
            );
        }
    }

    /// Pockets and cuff tabs.
    fn fittings(&self, form: &Form, out: &mut Piece) {
        let away = |p: Vec3| self.away(p);
        let on = |p: Vec3, n: Vec3, slot: Slot| self.fitted(form, p, n, slot);
        let front = |x: f32, y: f32| self.front(x, y);
        let cut = self.cut;
        if cut.pulled_on() && !self.tucked {
            self.pouch(&on, out);
        }
        for (side, s) in SIDES.into_iter().enumerate() {
            if cut.vest {
                // Follow the same slant down the quilt even when the belt
                // of a pack covers the upper end of the zip.
                let top = if self.worn_pack { BELT } else { 1.145 };
                let bottom = 0.98;
                let at = |y| front((0.14 - 0.44 * (y - bottom)) * s, y);
                let pocket = path(&[at(top), at((top + bottom) * 0.5), at(bottom)], 9);
                out.band(
                    &away,
                    &pocket,
                    |_| 0.006,
                    0.0055,
                    false,
                    |p, n, at| self.zip_tape(form, p, n, at),
                );
            } else if !cut.pulled_on() {
                // Hand pockets: a slanting welt with the zip in its shadow.
                let low = cut.hem[0] - SHELL.hem[0];
                let pocket = path(
                    &[
                        front(0.088 * s, 1.035 + low),
                        front(0.105 * s, 0.985 + low),
                        front(0.122 * s, 0.925 + low),
                    ],
                    9,
                );
                out.band(
                    &away,
                    &pocket,
                    |t| 0.0115 - 0.004 * step(0.32, 0., t.min(1. - t)),
                    0.0045,
                    false,
                    |p, n, at| {
                        let mut c = on(p, n, Slot::Jacket);
                        c.cloth = Vec2::new(at.x + 0.7, at.y);
                        c.seam = at.x + 0.006;
                        c
                    },
                );
            }
            if self.gloved || !cut.flap {
                continue;
            }
            // A tab round the cuff.
            let way = self.cuff[side].1;
            let at = self.cuff[side].0 - way * 0.024;
            let back = Vec3::new(s * 0.7, 0.7, 0.);
            let tab: Vec<Vec3> = (0..8)
                .map(|i| {
                    let a = mix(-0.5, 1.25, i as f32 / 7.);
                    at + (back * a.cos() + Vec3::Z * a.sin()) * 0.05
                })
                .collect();
            out.band(
                &away,
                &tab,
                |t| if t > 0.95 { 0.009 } else { 0.0125 },
                0.0045,
                false,
                |p, n, _| {
                    let mut c = on(p, n, Slot::Zip);
                    c.hold = form.arm_hold(p, side);
                    c
                },
            );
        }
        if !cut.flap || cut.pulled_on() {
            return;
        }
        // One pocket on the left of the chest, as jackets have.
        let chest = path(
            &[front(0.055, 1.355), front(0.058, 1.30), front(0.061, 1.245)],
            7,
        );
        out.band(
            &away,
            &chest,
            |_| 0.0055,
            0.0050,
            false,
            |p, n, at| self.zip_tape(form, p, n, at),
        );
    }

    /// The place on the front of the jacket straight before a point. A line of them
    /// stays straight, whatever folds it crosses.
    pub fn front(&self, x: f32, y: f32) -> Vec3 {
        let mut p = Vec3::new(x, y, 0.24);
        for _ in 0..24 {
            p.z -= 0.8 * self.away(p);
        }
        p
    }

    /// What a jacket without a zip has in front: a fleece a small pocket on the
    /// chest under a flap, an anorak a pouch for both hands.
    fn pouch(&self, on: &impl Fn(Vec3, Vec3, Slot) -> Corner, out: &mut Piece) {
        let away = |p: Vec3| self.away(p);
        let mut patch = |[x, y]: [f32; 2], [wide, half, lift]: [f32; 3], seam: f32, trim: f32| {
            let line: Vec<Vec3> = (0..=10)
                .map(|i| self.front(x + wide * (i as f32 / 5. - 1.), y))
                .collect();
            out.band(
                &away,
                &line,
                |_| half,
                lift,
                false,
                |p, n, _| {
                    let mut c = on(p, n, Slot::Jacket);
                    c.cloth = Vec2::new(p.x + 0.7, p.y);
                    c.seam = (p.y - y) + seam;
                    (c.second, c.trim) = (if self.cut.flap { -0.2 } else { 0.2 }, trim);
                    c
                },
            );
        };
        if self.cut.flap {
            // Over the belt of a pack, not under it.
            let y = if self.worn_pack { 1.185 } else { 1.115 };
            let half = if self.worn_pack { 0.052 } else { 0.070 };
            patch([0., y], [0.118, half, 0.006], -half + 0.016, 0.2);
        } else {
            patch([0.080, 1.270], [0.044, 0.046, 0.004], 0.2, 0.2);
            patch([0.080, 1.308], [0.047, 0.014, 0.007], 0.2, 0.);
        }
    }

    /// The hood, down: a sack of doubled cloth that lies on the shoulders and
    /// droops behind the collar, its rim rolled.
    fn hood(&self, w: &Wearer) -> Piece {
        if !self.cut.hood {
            return Piece::default();
        }
        let form = w.form;
        let (gap, target) = match w.detail {
            Detail::Close => (0.0135, 1000),
            Detail::Near => (0.016, 600),
            Detail::Middle => (0.024, 420),
            Detail::Far => (0.04, 160),
        };
        let field = |p: Vec3| self.hood_away(p);
        let x = lines(-0.19, 0.19, |_| gap);
        let y = lines(1.36, 1.66, |_| gap);
        let z = lines(-0.27, 0.09, |_| gap);
        let mut skin = Skin::net([&x, &y, &z], &field);
        // What lies inside the coat is not seen.
        let hidden = |p: Vec3| -self.away(p) - 0.005;
        skin.cut(&field, &hidden);
        skin.thin(target, |_| 1.);
        skin.rest(&field);
        skin.soften(&field, gap * 0.7);
        Piece::from_skin(
            &skin,
            |_| 0,
            &[10.],
            |p, n, _| {
                let mut c = Corner::new(p, n, Slot::Hood, hood_hold(form, p));
                let h = 0.03;
                let own = (field(p + n * h).min(self.away(p + n * h) + 0.01) / h).clamp(0., 1.);
                c.open = mix(0.35, 1., own);
                let around = p.x.atan2(-p.z - 0.02);
                c.cloth = Vec2::new(around * 0.12, p.y * 1.2 + p.z);
                // The inside turns over the crest of the roll. Keep the
                // binding and its row of stitching together as it dips.
                let (roll, _) = hood_roll(p);
                let edge = 0.92 * roll.x - 0.39 * roll.y;
                c.second = -edge;
                c.trim = edge;
                let panel = match self.cut.quilt {
                    Some(_) => quilted(p.y - HOOD.y, HOOD_TUBE),
                    None => p.x.abs() - mix(0.031, 0.049, step(1.42, 1.56, p.y)),
                };
                c.seam = seams(&[panel, edge - 0.011]);
                c.loose = 0.5;
                c.snow = 0.95;
                c
            },
        )
        .sized(form)
    }

    /// The jacket with its hood down, if it has one, for hair that falls over both.
    pub fn back(&self, p: Vec3) -> f32 {
        let away = self.away(p);
        if self.cut.hood {
            away.min(self.hood_away(p))
        } else {
            away
        }
    }

    /// The middle and the half widths of the hood when it is down, if it has one, with 20 mm
    /// of room on it.
    pub fn folded_hood(&self, form: &Form) -> Option<[Vec3; 2]> {
        let half = HOOD_HALF + Vec3::splat(0.020);
        self.cut.hood.then(|| [form.sized(HOOD), half * form.scale])
    }

    fn hood_away(&self, p: Vec3) -> f32 {
        // The sack.
        let a = p.x.atan2(-p.z);
        let sag = 0.012 * (noise(Vec2::new(a * 2.3 + 4., p.y * 9.)) - 0.5);
        let down = self.cut.quilt.is_some();
        let q = p - HOOD;
        let q = Vec3::new(q.x, q.y + q.z * 0.45, q.z - q.y * 0.18);
        let k = (q / HOOD_HALF).length();
        let mut d = (k - 1.) * 0.056 - sag;
        if down {
            d -= 0.004 + 0.007 * (swell((p.y - HOOD.y) / HOOD_TUBE) - 0.4);
        }
        // Folds that run together at the middle of the neck.
        let fan = (a * 6.5 + 1.3 * (p.y * 21.).sin()).sin();
        d -= 0.006 * fan * bump(q.x / 0.13) * step(-0.05, 0.02, q.y);
        let (roll, turn) = hood_roll(p);
        let fat = mix(0.029, 0.010, step(0.7, 2.20, turn)) + 0.003 * (turn * 5. + p.x * 9.).sin();
        let fat = if down { fat * 1.2 } else { fat };
        let rim = (roll * Vec2::new(0.9, 0.8)).length() - fat;
        let rim = if turn > 2.45 {
            rim.max((turn - 2.45) * 0.1)
        } else {
            rim
        };
        blend(d, rim, 0.02) * 0.85
    }
}

/// Out and up from the centre of the rolled edge. Keep the support for
/// long hair at the nape, then tuck the ends into the sloping shoulders.
fn hood_roll(p: Vec3) -> (Vec2, f32) {
    let ring = Vec2::new(p.x, p.z + 0.030);
    let turn = ring.x.abs().atan2(-ring.y);
    let r = mix(0.112, 0.100, step(0.6, 2.2, turn));
    let high = 1.548 + 0.014 * turn.cos() - 0.024 * step(0.8, 2.3, turn);
    (Vec2::new(ring.length() - r, p.y - high), turn)
}

/// What moves the hood when it is down: the shoulders, and it swings behind them.
fn hood_hold(form: &Form, p: Vec3) -> Hold {
    let swing = step(-0.09, -0.19, p.z) * 0.8;
    form.trunk_hold(p).mix(Hold::one(Bone::Hood), swing)
}

/// Middle of the hood when it is down.
const HOOD: Vec3 = Vec3::new(0.006, 1.487, -0.150);
const HOOD_HALF: Vec3 = Vec3::new(0.128, 0.078, 0.058);
/// Heights of the tubes of down in a puffer, its hood and its collar.
const PUFFER_TUBE: f32 = 0.080;
const HOOD_TUBE: f32 = 0.056;
const COLLAR_TUBE: f32 = 0.036;

/// How far the edge of a vest reaches past the seam of a sleeve.
const VEST_ARM: f32 = 0.034;

/// What of a coat is sewn in one.
#[derive(Clone, Copy, PartialEq)]
pub enum Parts {
    Body,
    Arms,
    Both,
}

/// The openings of a coat.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Neck,
    Hem,
    Cuff,
    /// Of a vest.
    Arm,
}

impl End {
    fn at(p: Vec3) -> Self {
        if p.x.abs() > 0.40 {
            Self::Cuff
        } else if p.y > 1.5 && p.x.abs() < 0.13 {
            Self::Neck
        } else if p.y > 1.2 {
            Self::Arm
        } else {
            Self::Hem
        }
    }
}

fn make(w: &Wearer) -> Piece {
    if trousers::bibbed(w) {
        Coat::tucked(w).make(w)
    } else {
        w.coat().make(w)
    }
}

fn hood(w: &Wearer) -> Piece {
    if w.style(Part::Headwear) == hats::HOOD {
        // It is on the head.
        return Piece::default();
    }
    w.coat().hood(w)
}

/// A place on the jacket: where it is on the standing skier, the way out of the
/// body, and what holds it.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub p: Vec3,
    pub out: Vec3,
    pub hold: Hold,
}

/// The jacket below the belt: rings of places from the top to the hem, each from
/// the front to the left and around, and the heights of both on the 1.80 m skier.
/// There is none under a bib.
pub fn skirt<const COLUMNS: usize, const ROWS: usize>(
    look: &Look,
) -> Option<([[Held; COLUMNS]; ROWS], [f32; 2])> {
    let jacket = look.part(Part::Jacket).style;
    if trousers::bib_over(look.part(Part::Trousers).style, jacket) {
        return None;
    }
    let cut = cut(jacket);
    let ends = [1.10, cut.hem[0] - 0.008];
    let form = Form::new(look.body);
    let worn_pack = look.part(Part::Pack).style != 0;
    let trunk = trunk(&form, [worn_pack, false], cut);
    let rings = std::array::from_fn(|r| {
        let y = mix(ends[0], ends[1], r as f32 / (ROWS - 1) as f32);
        std::array::from_fn(|c| {
            // The mean of a place and its neighbours, without the folds.
            let at = |a: f32| {
                let near = (-2..=2).map(|i| trunk.point(TOP - y, a + i as f32 * 0.15));
                near.sum::<Vec3>() / 5.
            };
            // The shader goes by the direction from 3 cm behind the hips.
            let to = c as f32 / COLUMNS as f32 * TAU;
            let mut a = to;
            for _ in 0..8 {
                let p = at(a);
                a += between(to, p.x.atan2(p.z + 0.03));
            }
            let p = at(a);
            Held {
                p: form.sized(p),
                out: Vec3::new(to.sin(), 0., to.cos()),
                hold: form.skirt_hold(p),
            }
        })
    });
    Some((rings, ends))
}

/// Height of the seam between the coat and its collar.
const COLLAR: f32 = 1.562;

/// Height of the seam under the panel over the shoulders.
fn yoke(p: Vec3) -> f32 {
    1.405 + 0.018 * (p.z / 0.12).clamp(-1., 1.)
}

fn vest_yoke(p: Vec3) -> f32 {
    yoke(p) - 0.028 * step(0., 0.18, p.x.abs())
}

/// Distance out of the stretch panel, widest at the waist.
fn vest_side(p: Vec3) -> f32 {
    (p.z + 0.022).abs() - 0.052 - 0.022 * bump((p.y - 1.16) / 0.21)
}

fn trunk(form: &Form, [worn_pack, tucked]: [bool; 2], cut: &Cut) -> Tube {
    const ROWS: usize = 64;
    // Cloth hangs straight down from the last place that carried it.
    let ease = cut.room + 0.004 * form.girth;
    let height = |r: usize| mix(TOP, LOW, r as f32 / (ROWS - 1) as f32);
    let fall = (TOP - LOW) / (ROWS - 1) as f32;
    let mut rows = vec![form.trunk(TOP).grown(ease); ROWS];
    for r in 1..ROWS {
        let y = height(r);
        let last = rows[r - 1];
        let own = &mut rows[r];
        *own = form.trunk(y).grown(ease);
        own.side += 0.012 * bump((y - 1.12) / 0.22);
        own.side = own.side.max(last.side - fall * cut.waist);
        own.front = own.front.max(last.front - fall * 0.10);
        // Behind it bridges the small of the back, where no belt holds it.
        let (over, steep) = if worn_pack {
            (0.012, 0.14)
        } else {
            (0.024, 0.03)
        };
        own.back += over * bump((y - 1.10) / 0.20);
        own.back = own.back.max(last.back - fall * steep);
        own.full = mix(2.2, 2.4, step(1.45, 1.30, y));
    }
    for (r, own) in rows.iter_mut().enumerate() {
        let y = height(r);
        if worn_pack {
            // The belt draws it to the body, and it swells a little over it.
            let tight = form.trunk(y).grown(0.016);
            let pull = bump((y - BELT) / if y > BELT { 0.085 } else { 0.13 });
            let over = 0.008 * bump((y - BELT - 0.075) / 0.07);
            own.side = mix(own.side, tight.side, pull) + over;
            own.front = mix(own.front, tight.front, pull) + over;
            own.back = mix(own.back, tight.back, pull);
        }
        if tucked {
            // The bib shows the waist, and spans the small of the back a little.
            let mut close = form.trunk(y).grown(0.014);
            close.back += 0.012 * bump((y - 1.12) / 0.12);
            let most = step(1.37, 1.24, y);
            own.side = mix(own.side, close.side, most);
            own.front = mix(own.front, close.front, most);
            own.back = mix(own.back, close.back, most);
            continue;
        }
        // Room for the seat and the legs, from which it falls straight to the hem.
        let hips = step(1.18, 0.95, y);
        let wide = 0.03 * form.girth.max(0.);
        own.side = own.side.max(mix(0., cut.hips[0] + wide, hips));
        own.front = own.front.max(mix(0., cut.hips[1] + wide, hips));
        own.back = own.back.max(mix(0., cut.hips[2] + 0.6 * wide, hips));
        // A cord or a band in the hem.
        let [tight, high] = cut.cord;
        let gather = tight * step(1.7 * high, 0.2 * high, y - cut.hem[0]);
        own.side -= gather;
        own.front -= gather;
        own.back -= gather;
    }
    let mut tube = Tube::new(
        [Vec3::new(0., TOP, -0.022), Vec3::new(0., LOW, -0.022)],
        [Vec3::Z, Vec3::X],
        ROWS,
        |_| Vec2::ZERO,
        |along, angle| {
            let r = (along / (TOP - LOW) * (ROWS - 1) as f32).round() as usize;
            rows[r.min(ROWS - 1)].radius(angle)
        },
    )
    .stiff(0.13);
    tube.slack(0.006, 0.16, 21.);
    if !worn_pack && cut.quilt.is_none() {
        // Shoulder blades, and the hollow of the spine between them down to the waist. From
        // behind, a back without them is a board.
        tube.shape(|along, angle, r| {
            let (y, behind) = (TOP - along, between(angle, PI).abs());
            let blade = bump((behind - 0.62) / 0.50) * bump((y - 1.365) / 0.115);
            let spine = bump(behind / 0.30) * step(1.01, 1.12, y) * step(1.47, 1.38, y);
            r + 0.009 * blade - 0.008 * spine
        });
    }
    if let Some([high, puff]) = cut.quilt {
        tube.shape(|along, angle, r| {
            let y = TOP - along;
            let from = yoke(Vec3::Z * (angle.cos() * r - 0.022)) - y;
            let low = cut.hem[0] + cut.cord[1];
            let mut swell = swell(from / high) * step(low, low + 0.012, y);
            // The zip lies in a flat strip.
            let zip = step(0.24, 0.05, between(angle, 0.).abs());
            swell = mix(swell, 0.5, zip);
            if worn_pack {
                // Flat behind the pack, and pressed all round under the belt.
                swell *= 1. - 0.7 * step(1.9, 2.4, between(angle, 0.).abs());
                swell = mix(swell, 0.1, step(0.075, 0.036, (y - BELT).abs()));
            }
            r + puff * (swell - 0.45)
        });
    }
    // Heights in place of distances along the table. Angles go from the front to
    // the left, 180 is behind.
    let at = |deg: f32, y: f32| (deg, TOP - y);
    let mut seed = 1;
    let mut press = |f: Fold| {
        seed += 1;
        tube.fold(&f.by(cut.folds), seed);
    };
    for (k, s) in SIDES.into_iter().enumerate() {
        let j = |i: u32| odd(3 + k as u32, i);
        // The arm draws the cloth from the armpit across the chest to the waist, and
        // behind down to the small of the back. Few and long: many short ones look like
        // paper that was crumpled.
        for (i, (deg, y, w, h)) in [(26., 1.265, 0.046, 0.013), (50., 1.130, 0.050, 0.013)]
            .into_iter()
            .enumerate()
        {
            let i = i as u32;
            press(fold(
                at(s * (76. + 4. * j(i)), 1.392 - 0.044 * i as f32),
                at(s * (deg + 7. * j(i + 4)), y + 0.02 * j(i + 8)),
                s * (0.020 + 0.010 * j(i + 12)),
                (0.024, w),
                (0.011, h),
            ));
        }
        let deep = if worn_pack { 0.011 } else { 0.015 };
        for (i, (deg, y, w)) in [(158., 1.170, 0.052), (122., 1.110, 0.046)]
            .into_iter()
            .enumerate()
        {
            let i = i as u32;
            press(fold(
                at(s * (105. + 4. * j(i + 16)), 1.388 - 0.050 * i as f32),
                at(s * (deg + 8. * j(i + 18)), y + 0.02 * j(i + 20)),
                -s * (0.022 + 0.008 * j(i + 22)),
                (0.024, w),
                (deep, deep),
            ));
        }
        if tucked {
            // The bib is drawn in at the waist, from the hip to the seat and to the lap.
            for (i, (from, to)) in [((96., 1.135), (154., 1.050)), ((72., 1.075), (26., 1.010))]
                .into_iter()
                .enumerate()
            {
                let i = i as u32;
                press(fold(
                    at(s * (from.0 + 5. * j(i + 34)), from.1 + 0.012 * j(i + 36)),
                    at(s * (to.0 + 7. * j(i + 38)), to.1 + 0.014 * j(i + 40)),
                    s * 0.012,
                    (0.022, 0.036),
                    (0.010, 0.012),
                ));
            }
            continue;
        }
        // Where the back is hollow, the cloth sinks into itself.
        press(fold(
            at(s * (100. + 5. * j(24)), 1.135 + 0.012 * j(25)),
            at(s * (166. + 8. * j(26)), 1.085 + 0.014 * j(27)),
            s * 0.014,
            (0.026, 0.036),
            (0.007, 0.008),
        ));
        // Over the seat it falls in a few soft flutes, none of them at the sides,
        // where it draws the outline.
        for (i, deg) in [28., 142.].into_iter().enumerate() {
            let i = i as u32;
            press(fold(
                at(
                    s * (deg + 8. * j(i + 28)),
                    if worn_pack { BELT - 0.01 } else { 1.05 },
                ),
                at(s * (deg + 6. + 8. * j(i + 30)), 0.860),
                0.010 * j(i + 32),
                (0.026, 0.050),
                (0.006, 0.012),
            ));
        }
    }
    if worn_pack && !tucked {
        // Gathers over the belt.
        for k in 0..13u32 {
            let (j, l) = (odd(k, 5), odd(k, 6));
            let deg = k as f32 * 360. / 13. + 9. * j;
            let side = 1. - 0.6 * bump(((deg % 180.) - 90.) / 40.);
            press(fold(
                at(deg, BELT + 0.012),
                at(deg + 9. * l, BELT + 0.095 + 0.035 * j),
                0.012 * l,
                (0.015, 0.028),
                (0.009 * side, (0.011 + 0.004 * l) * side),
            ));
        }
    }
    tube
}

fn sleeve(form: &Form, side: usize, gloved: bool, cut: &Cut) -> Tube {
    let s = SIDES[side];
    let (from, to) = (form.shoulder[side], form.wrist[side]);
    let long = (to - from).length();
    let way = (to - from) / long;
    let bend = form.elbow[side] - from;
    let along = bend.dot(way);
    let off = bend - way * along;
    let outer = Vec3::new(-way.y * s, way.x.abs(), 0.).normalize();
    let shift = Vec2::new(off.z, off.dot(outer));
    let thick = form.limb;
    // The round of the shoulder is low and small: the line from the neck runs
    // down into it.
    let line = [
        (0.0, 0.047),
        (0.05, 0.062),
        (0.11, 0.071),
        (0.18, 0.071),
        (0.25, 0.068),
        (0.31, 0.066),
        (0.40, 0.063),
        (0.49, 0.061),
        (0.535, 0.057),
        (0.555, 0.045),
        (0.59, 0.043),
    ];
    let mut tube = Tube::new(
        [from, to],
        [Vec3::Z, outer],
        48,
        |a| {
            let t = if a < along {
                a / along
            } else {
                (long - a) / (long - along)
            };
            shift * step(0., 1., t) - Vec2::Y * 0.024 * step(0.22, 0.0, a)
        },
        |a, angle| {
            let (si, co) = angle.sin_cos();
            // Cloth lies on top of the arm and hangs below it.
            let hang = 0.008 * step(0.02, 0.2, a) * step(0.56, 0.45, a) * -si;
            // Deltoid outside, elbow behind.
            let bone = 0.005 * bump((a - 0.09) / 0.09) * si.max(0.)
                + 0.006 * bump((a - 0.31) / 0.07) * (-co).max(0.);
            let wide = super::field::curve(&line, a * 0.59 / long) * thick;
            // As much wider at the shoulder as the body is.
            let more = cut.arms * step(0., 0.08, a) * step(0., 0.05, long - a);
            wide * (1. + 0.05 * co * co) + more + hang + bone
        },
    )
    .domed();
    tube.slack(0.005, 0.12, 3. + 9. * side as f32);
    if let (Some([high, puff]), false) = (cut.quilt, cut.vest) {
        tube.shape(|a, _, r| {
            let ends = step(0., 0.10, a) * step(0.045, 0.065, long - a);
            r + sleeve_loft(puff, a / high) * ends
        });
    }
    let mut seed = 100 + 100 * side as u32;
    let base = seed;
    let mut press = |f: Fold| {
        seed += 1;
        tube.fold(&f.by(cut.folds), seed);
    };
    // From the armpit over the front and the back of the upper arm.
    for (k, (deg, a)) in [(-14., 0.085), (-34., 0.19), (196., 0.09), (214., 0.20)]
        .into_iter()
        .enumerate()
    {
        let j = odd(base, k as u32);
        press(fold(
            (270. - if deg < 100. { 360. } else { 0. }, 0.035 + 0.012 * j),
            (deg + 8. * j, a + 0.012 * j),
            0.012 * j,
            (0.016, 0.029),
            (0.012, 0.012),
        ));
    }
    // Pushed together in the crook of the elbow, drawn tight over its point.
    for k in 0..3u32 {
        let j = odd(base + 7, k);
        let a = 0.262 + 0.043 * k as f32 + 0.006 * j;
        press(fold(
            (-76. + 14. * j, a + 0.012 * j),
            (
                72. + 14. * odd(base, 20 + k),
                a - 0.010 + 0.020 * odd(base, 30 + k),
            ),
            0.014 * odd(base, 40 + k),
            (0.017, 0.020),
            (0.014, 0.012),
        ));
    }
    for k in 0..2u32 {
        let j = odd(base + 9, k);
        let up = if k & 1 == 0 { -1. } else { 1. };
        press(fold(
            (182. + 14. * j, 0.31 + 0.020 * up),
            (
                if k == 0 { 100. } else { 262. } + 12. * j,
                0.31 + up * (0.080 + 0.02 * j),
            ),
            0.010 * j,
            (0.016, 0.028),
            (0.010, 0.012),
        ));
    }
    // Round the forearm in long slants, then stacked over the cuff.
    for k in 0..2u32 {
        let j = odd(base + 11, k);
        let deg = 60. + 180. * k as f32 + 35. * j;
        press(fold(
            (deg, 0.375 + 0.015 * j),
            (deg + 100., 0.455 + 0.015 * j),
            0.012 * j,
            (0.017, 0.024),
            (0.011, 0.010),
        ));
    }
    for k in 0..4u32 {
        let j = odd(base + 13, k);
        let deg = 137. * k as f32 + 20. * j;
        let a = 0.470 + 0.021 * k as f32;
        press(fold(
            (deg, a - 0.006 * j),
            (deg + 165. + 25. * j, a + 0.012 * j),
            0.008 * j,
            (0.014, 0.017),
            (0.011, 0.010),
        ));
    }
    if gloved {
        // Drawn in and smooth where the cuff of a glove goes over it.
        tube.shape(|a, _, r| {
            let up = long - a;
            mix(
                r,
                mix(0.038, 0.045, up / 0.10) * thick,
                step(0.165, 0.120, up),
            )
        });
    } else {
        // An open cuff is round and stiff: the heel of the hand moves in it.
        tube.shape(|a, _, r| {
            let up = long - a;
            mix(r, r.max(0.0560 * thick), step(0.080, 0.030, up))
        });
    }
    tube
}

fn collar(form: &Form, cut: &Cut) -> Tube {
    // It runs into the chest and does not stand out over a slim one.
    let chest = form.trunk(1.47).grown(cut.room - 0.012).front;
    let mut tube = Tube::new(
        [Vec3::new(0., 1.48, -0.020), Vec3::new(0., 1.66, 0.000)],
        [Vec3::Z, Vec3::X],
        20,
        |_| Vec2::ZERO,
        |a, angle| {
            let (si, co) = angle.sin_cos();
            let flare = super::field::curve(
                &[(0., 0.110), (0.05, 0.096), (0.11, 0.088), (0.18, 0.090)],
                a,
            );
            let ahead = co.max(0.) * co.max(0.) * step(0.09, 0.02, a);
            let flare = mix(flare, flare.min(chest), ahead);
            // Stands open a finger wide in front.
            let puff = match cut.quilt {
                Some(_) => {
                    0.004
                        + 0.008
                            * (swell((1.48 + a - COLLAR) / COLLAR_TUBE) - 0.4)
                            * step(0.06, 0.09, a)
                }
                None => 0.,
            };
            flare + puff + 0.010 * co.max(0.) + 0.003 * si * si + 0.003 * (angle * 3. + 0.7).sin()
        },
    );
    for k in 0..7u32 {
        let j = odd(77, k);
        let deg = PI.to_degrees() * 2. / 7. * k as f32 + 14. * j;
        tube.fold(
            &fold(
                (deg, 0.055),
                (deg + 24. * j, 0.125),
                0.008 * j,
                (0.012, 0.013),
                (0.005, 0.004),
            ),
            700 + k,
        );
    }
    tube
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{
        look::{Body, Look},
        skeleton::Skeleton,
    };
    use firn_sim::ski::{SkiPreset, SkiShape};
    use std::sync::OnceLock;

    /// How far inside of the second colour the mesh still shows the first
    /// between two corners, m, at worst, and where.
    fn gap(style: u8, detail: Detail, body: Body) -> (f32, Vec3) {
        let ski = SkiShape::preset(SkiPreset::AllMountain);
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
        let form = Form::new(body);
        let sewn = OnceLock::new();
        let mut look = Look::default();
        look.part_mut(Part::Jacket).style = style;
        look.part_mut(Part::Pack).style = 0;
        let w = Wearer {
            form: &form,
            detail,
            skeleton: &skeleton,
            ski: &ski,
            coat: &sewn,
            styles: look.drawn().parts.map(|choice| choice.style),
            needs: &Part::ALL,
        };
        let coat = w.coat();
        let mut worst = (0., Vec3::ZERO);
        for &parts in coat.parts() {
            let skin = coat.skin(&w, parts);
            let second = |p: Vec3, chart: usize| coat.corner(&form, p, Vec3::Y, chart).second;
            for t in &skin.tris {
                let p = t.map(|i| skin.p[i as usize]);
                let middle = (p[0] + p[1] + p[2]) / 3.;
                let chart = coat.chart(&form, middle, parts);
                // Both sides of a seam show in the triangles along it.
                if chart == 3 || p.iter().any(|&p| coat.armhole(&form, p).abs() < 0.07) {
                    continue;
                }
                for k in 0..3 {
                    let (a, b) = (p[k], p[(k + 1) % 3]);
                    for i in 1..16 {
                        let part = i as f32 / 16.;
                        let at = a.lerp(b, part);
                        let wanted = second(at, chart);
                        let drawn = second(a, chart) * (1. - part) + second(b, chart) * part;
                        if drawn < 0. && wanted > worst.0 {
                            worst = (wanted, at);
                        }
                    }
                }
            }
        }
        worst
    }

    #[test]
    fn the_band_of_an_anorak_has_no_gaps_between_the_corners_of_the_mesh() {
        let style = (0..6).find(|&style| cut(style).band.is_some()).unwrap();
        for (detail, build) in [
            (Detail::Close, 11),
            (Detail::Near, 3),
            (Detail::Near, 10),
            (Detail::Middle, 7),
        ] {
            let body = Body {
                build,
                ..Body::default()
            };
            let (deep, at) = gap(style, detail, body);
            assert!(deep < 0.002, "{detail:?} {build}: {deep:.3} m at {at:.3}");
        }
    }
}
