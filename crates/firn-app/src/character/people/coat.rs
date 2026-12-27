//! An insulated shell jacket: hood down, collar up. It hangs from the
//! shoulders and the chest, the belt and straps of the pack press it in, and
//! folds start where something holds or bends the cloth.

use super::body::{Form, Hold, SIDES};
use super::field::{Fold, Tube, between, blend, bump, hash, limb, mix, noise, step};
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, face, gloves, pack};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const SHELL: u8 = 0;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shell",
            like: SHELL,
        },
        Style {
            name: "Puffer",
            like: SHELL,
        },
        Style {
            name: "Anorak",
            like: SHELL,
        },
        Style {
            name: "Vest",
            like: SHELL,
        },
        Style {
            name: "Racer",
            like: SHELL,
        },
        Style {
            name: "Fleece",
            like: SHELL,
        },
    ],
    pieces: &[
        (&[Part::Jacket, Part::Pack, Part::Gloves, Part::Face], make),
        (NEEDS, hood),
    ],
    paint,
};

/// The parts that the outside of the jacket depends on.
pub const NEEDS: &[Part] = &[Part::Jacket, Part::Pack, Part::Gloves];

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Jacket);
    let shell = Material::of(choice, Weave::Shell).cloth();
    let shell = shell.folds(FOLDS).gloss(0.09);
    let shell = shell.piping(0.002).fit(form.up(0.87), form.up(1.625));
    let accent = choice.dyes[2].linear();
    vec![
        (Slot::Jacket, shell),
        (Slot::Hood, shell),
        (
            Slot::Lining,
            Material::plain(shade(RUBBER, 1.3), Weave::Shell).folds(0.),
        ),
        (
            Slot::Zip,
            Material::plain(shade(accent, 0.35), Weave::Smooth).gloss(0.2),
        ),
    ]
}

/// Depth of the small folds that the shader draws, m. The large ones are in the
/// shape of the cloth.
pub const FOLDS: f32 = 0.0014;

/// Heights of the top and the bottom of the trunk's table, and of the belt.
const TOP: f32 = 1.50;
const LOW: f32 = 0.84;
pub const BELT: f32 = 1.085;

pub struct Coat {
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

impl Coat {
    pub fn new(w: &Wearer) -> Self {
        let (form, worn_pack, gloved) = (w.form, pack::worn(w), gloves::over(w));
        Self {
            trunk: trunk(form, worn_pack),
            sleeve: [0, 1].map(|side| sleeve(form, side, gloved)),
            collar: collar(),
            yoke: [0, 1].map(|side| {
                let s = SIDES[side];
                [
                    Vec3::new(0.046 * s, 1.518, -0.030),
                    form.shoulder[side] + Vec3::new(-0.044 * s, -0.030, -0.006),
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
                // The cuff of a glove goes 9 cm up.
                let up = if gloved { 0.070 } else { 0.004 };
                (form.wrist[side] - way * up, way)
            }),
            gloved,
            worn_pack,
        }
    }

    /// The outside of the coat, filled.
    pub fn away(&self, p: Vec3) -> f32 {
        let side = usize::from(p.x < 0.);
        let mut d = self.trunk.away(p);
        if p.y > 1.30 {
            let [neck, joint] = self.yoke[side];
            d = blend(d, limb(p, neck, joint, 0.060, 0.050), 0.07);
        }
        if p.x.abs() > 0.09 {
            d = blend(d, self.sleeve[side].away(p), 0.045);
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

    /// Radius of the sleeves at a distance up from the wrist.
    pub fn wrist(&self, up: f32) -> f32 {
        let sleeve = &self.sleeve[0];
        let round = (0..8).map(|k| sleeve.radius(sleeve.length - up, k as f32 * TAU / 8.));
        round.sum::<f32>() / 8.
    }

    /// Below the hem, past a cuff or above the collar, which is folded down by
    /// `open`.
    fn beyond(&self, p: Vec3, open: f32) -> f32 {
        let hem = hem(p) - p.y;
        let neck = p.y - (1.624 - open - 0.06 * (p.z - 0.02) - 0.018 * step(0.05, -0.08, p.z));
        let side = usize::from(p.x < 0.);
        let (at, way) = self.cuff[side];
        let cuff = if p.x.abs() > 0.42 {
            (p - at).dot(way)
        } else {
            -1.
        };
        hem.max(neck).max(cuff)
    }

    fn make(&self, w: &Wearer) -> Piece {
        let form = w.form;
        // Folded down where there is a chin and no buff.
        let open = if face::free(w) { 0.032 } else { 0. };
        let (gap, target) = match w.detail {
            Detail::Close => (0.0165, 5500),
            Detail::Near => (0.0185, 3700),
            Detail::Middle => (0.026, 2600),
            Detail::Far => (0.045, 800),
        };
        // Without a pack the whole back is seen.
        let target = if self.worn_pack { target } else { target * 9 / 8 };
        let x = lines(-0.70, 0.70, |_| gap);
        let y = lines(LOW - 0.01, 1.67, |_| gap * 0.92);
        let z = lines(-0.225, 0.215, |_| gap);
        let away = |p: Vec3| self.away(p);
        let beyond = |p: Vec3| self.beyond(p, open);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &beyond);
        skin.thin(target, |p| {
            let (end, way) = self.cuff[usize::from(p.x < 0.)];
            let up = (end - p).dot(way);
            if self.gloved && p.x.abs() > 0.42 && up < 0.10 {
                // A long triangle would come through the cuff that goes over it.
                return 6.;
            }
            // The back lies under the pack.
            if self.worn_pack && p.z < -0.11 && (1.12..1.46).contains(&p.y) && p.x.abs() < 0.12 {
                0.1
            } else {
                // It bends at the shoulder and in the crease of the hip.
                let lap = bump((p.y - 0.95) / 0.13) * step(-0.08, 0., p.z);
                1. + 0.8 * step(1.36, 1.42, p.y) + 1.5 * lap
            }
        });
        skin.rest(&away);
        skin.soften(&away, gap * 0.45);
        let corner = |p: Vec3, n: Vec3, chart: usize| self.corner(form, p, n, chart);
        let round = [
            self.trunk.girth * TAU,
            self.sleeve[0].girth * TAU,
            self.sleeve[1].girth * TAU,
            self.collar.girth * TAU,
        ];
        let mut out = Piece::from_skin(&skin, |p| self.chart(form, p), &round, corner);
        // One looks deeper into the collar than into a sleeve, and in a crouch from
        // below through the whole skirt.
        for (end, deep) in [(End::Neck, 0.090), (End::Hem, 0.120), (End::Cuff, 0.045)] {
            let edge = |p: Vec3| if End::at(p) == end { beyond(p) } else { -0.02 };
            out.rim(&skin, &edge, [0.007, deep], |p, n, lining| {
                // The body of the coat gets narrower above its hem.
                let up = step(hem(p) + 0.03, hem(p) + 0.12, p.y);
                let inside = if lining && end == End::Hem { up } else { 0. };
                let p = p + n * 0.032 * inside;
                let mut c = self.corner(form, p, n, self.chart(form, p));
                if lining {
                    c.slot = Slot::Lining;
                    c.open = 0.4;
                    (c.second, c.trim) = (-0.2, -0.2);
                }
                c.seam = 0.2;
                c.loose = 0.1;
                c
            });
        }
        if w.detail.small() {
            self.fittings(form, open, &mut out);
        }
        out.sized(form)
    }

    /// Trunk, left sleeve, right sleeve or collar.
    fn chart(&self, form: &Form, p: Vec3) -> usize {
        if p.y > 1.55 && p.x.abs() < 0.14 {
            return 3;
        }
        let side = usize::from(p.x < 0.);
        if self.armhole(form, p, side) > 0. {
            1 + side
        } else {
            0
        }
    }

    /// Metres past the seam that holds the sleeve. It runs from the top of the
    /// shoulder down to the armpit, and under it between sleeve and body.
    fn armhole(&self, form: &Form, p: Vec3, side: usize) -> f32 {
        const PIT: f32 = 1.392;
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
        let hold = if p.x.abs() > 0.10 && p.y > 1.18 || p.x.abs() > 0.30 {
            form.arm_hold(p, side)
        } else if p.y < 1.18 {
            form.skirt_hold(p)
        } else {
            form.trunk_hold(p)
        };
        let mut c = Corner::new(p, n, Slot::Jacket, hold);
        // Hollows of the folds see less of the sky.
        let h = 0.032;
        let own = ((self.away(p + n * h) / h) * 1.15 - 0.10).clamp(0., 1.);
        c.open = form.open(p, n) * mix(0.35, 1., own);
        c.snow = 0.85;
        let armhole = self.armhole(form, p, side);
        c.second = (p.y - yoke(p)).min(-armhole);
        match chart {
            0 => {
                let s = self.trunk.spot(p);
                c.cloth = Vec2::new(s.angle * self.trunk.girth, p.y);
                // A seam changes its sign where it runs, and nowhere else.
                c.seam = if p.y > 1.47 && p.x.abs() < 0.105 {
                    p.y - COLLAR
                } else if p.y > 1.15 {
                    yoke(p) - p.y
                } else {
                    p.y - hem(p) - 0.022
                };
                c.loose = 0.35 + 0.65 * step(1.02, 0.90, p.y);
            }
            3 => {
                let s = self.collar.spot(p);
                c.cloth = Vec2::new(s.angle * self.collar.girth, p.y);
                c.loose = 0.15;
                c.second = 0.2;
                c.seam = if p.x.abs() < 0.105 { p.y - COLLAR } else { 0.2 };
            }
            _ => {
                let s = self.sleeve[side].spot(p);
                c.cloth = Vec2::new(s.angle * self.sleeve[side].girth, s.along);
                let cuff = self.sleeve[side].length - 0.052;
                c.seam = armhole.min(cuff - s.along);
                c.loose = 0.55;
            }
        }
        c
    }

    /// Zip, pockets, cuff tabs.
    fn fittings(&self, form: &Form, open: f32, out: &mut Piece) {
        let away = |p: Vec3| self.away(p);
        let on = |p: Vec3, n: Vec3, slot: Slot| {
            let mut c = self.corner(form, p, n, 0);
            c.slot = slot;
            (c.second, c.trim, c.seam, c.loose) = (-0.2, -0.2, 0.2, 0.05);
            c
        };
        let front = |x: f32, y: f32| Vec3::new(x, y, 0.16);
        // A flap over the zip, stitched down on one side, and the zip itself.
        // It ends under the rolled edge of the collar.
        let top = 1.606 - open;
        let stops: Vec<Vec3> = [0.90, 1.0, 1.10, 1.22, 1.34, 1.44, 1.52]
            .into_iter()
            .chain([0.5 * (1.52 + top), top])
            .map(|y| front(0.004, y))
            .collect();
        out.band(
            &away,
            &path(&stops, 30),
            |_| 0.0165,
            0.0060,
            false,
            |p, n, at| {
                let mut c = on(p, n, Slot::Jacket);
                c.cloth = Vec2::new(at.x + 0.9, at.y);
                c.seam = at.x + 0.010;
                c.second = -0.2;
                c
            },
        );
        for (side, s) in SIDES.into_iter().enumerate() {
            // Hand pockets: a slanting welt with the zip in its shadow.
            let pocket = path(
                &[
                    front(0.088 * s, 1.035),
                    front(0.105 * s, 0.985),
                    front(0.122 * s, 0.925),
                ],
                9,
            );
            out.band(
                &away,
                &pocket,
                |_| 0.0125,
                0.0045,
                false,
                |p, n, at| {
                    let mut c = on(p, n, Slot::Jacket);
                    c.cloth = Vec2::new(at.x + 0.7, at.y);
                    c.seam = at.x + 0.008;
                    c
                },
            );
            if self.gloved {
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
            |p, n, _| on(p, n, Slot::Zip),
        );
    }

    /// The hood, down: a sack of doubled cloth that lies on the shoulders and
    /// droops behind the collar, its rim rolled.
    fn hood(&self, w: &Wearer) -> Piece {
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
                let base = form.trunk_hold(p);
                let swing = step(-0.09, -0.19, p.z) * 0.8;
                let hood = Hold::one(Bone::Hood);
                let mut c = Corner::new(p, n, Slot::Hood, base.mix(hood, swing));
                let h = 0.03;
                let own = (field(p + n * h).min(self.away(p + n * h) + 0.01) / h).clamp(0., 1.);
                c.open = form.open(p, n) * mix(0.3, 1., own);
                let around = p.x.atan2(-p.z - 0.02);
                c.cloth = Vec2::new(around * 0.12, p.y * 1.2 + p.z);
                c.seam = p.x.abs() - 0.045;
                c.loose = 0.5;
                c.snow = 0.95;
                c
            },
        )
        .sized(form)
    }

    fn hood_away(&self, p: Vec3) -> f32 {
        // The sack.
        let a = p.x.atan2(-p.z);
        let sag = 0.012 * (noise(Vec2::new(a * 2.3 + 4., p.y * 9.)) - 0.5);
        let q = p - Vec3::new(0.006, 1.487, -0.150);
        let q = Vec3::new(q.x, q.y + q.z * 0.45, q.z - q.y * 0.18);
        let half = Vec3::new(0.128, 0.078, 0.058);
        let k = (q / half).length();
        let mut d = (k - 1.) * 0.056 - sag;
        // Folds that run together at the middle of the neck.
        let fan = (a * 6.5 + 1.3 * (p.y * 21.).sin()).sin();
        d -= 0.006 * fan * bump(q.x / 0.13) * step(-0.05, 0.02, q.y);
        // The rolled rim, round the collar to the front.
        let ring = Vec2::new(p.x, p.z + 0.030);
        let turn = ring.x.abs().atan2(-ring.y);
        let r = mix(0.112, 0.103, step(0.6, 2.2, turn));
        let high = 1.548 + 0.014 * turn.cos() - 0.018 * step(1.2, 2.5, turn);
        let fat = mix(0.029, 0.012, step(0.7, 2.35, turn)) + 0.003 * (turn * 5. + p.x * 9.).sin();
        let rim = Vec2::new((ring.length() - r) * 0.9, (p.y - high) * 0.8).length() - fat;
        let rim = if turn > 2.45 {
            rim.max((turn - 2.45) * 0.1)
        } else {
            rim
        };
        blend(d, rim, 0.02) * 0.85
    }
}

/// The openings of a coat.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Neck,
    Hem,
    Cuff,
}

impl End {
    fn at(p: Vec3) -> Self {
        if p.x.abs() > 0.40 {
            Self::Cuff
        } else if p.y > 1.5 {
            Self::Neck
        } else {
            Self::Hem
        }
    }
}

fn make(w: &Wearer) -> Piece {
    w.coat().make(w)
}

fn hood(w: &Wearer) -> Piece {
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
/// There is none when the jacket is tucked in.
pub fn skirt<const COLUMNS: usize, const ROWS: usize>(
    look: &Look,
) -> Option<([[Held; COLUMNS]; ROWS], [f32; 2])> {
    const ENDS: [f32; 2] = [1.10, 0.885];
    let form = Form::new(look.body);
    let worn_pack = look.part(Part::Pack).style != 0;
    let trunk = trunk(&form, worn_pack);
    let rings = std::array::from_fn(|r| {
        let y = mix(ENDS[0], ENDS[1], r as f32 / (ROWS - 1) as f32);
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
    Some((rings, ENDS))
}

/// Height of the seam between the coat and its collar.
const COLLAR: f32 = 1.562;

/// Height of the seam under the panel over the shoulders.
fn yoke(p: Vec3) -> f32 {
    1.405 + 0.018 * (p.z / 0.12).clamp(-1., 1.)
}

/// The hem drops a little behind.
fn hem(p: Vec3) -> f32 {
    let back = step(0.03, -0.12, p.z);
    let a = p.x.atan2(p.z + 0.02);
    0.893 - 0.024 * back + 0.003 * (a * 3. + 0.8).sin()
}

fn trunk(form: &Form, worn_pack: bool) -> Tube {
    const ROWS: usize = 60;
    // Cloth hangs straight down from the last place that carried it.
    let ease = 0.022 + 0.004 * form.girth;
    let height = |r: usize| mix(TOP, LOW, r as f32 / (ROWS - 1) as f32);
    let fall = (TOP - LOW) / (ROWS - 1) as f32;
    let mut cut = vec![form.trunk(TOP).grown(ease); ROWS];
    for r in 1..ROWS {
        let y = height(r);
        let last = cut[r - 1];
        let own = &mut cut[r];
        *own = form.trunk(y).grown(ease);
        own.side += 0.012 * bump((y - 1.12) / 0.22);
        own.side = own.side.max(last.side - fall * 0.07);
        own.front = own.front.max(last.front - fall * 0.10);
        // Behind it bridges the small of the back, where no belt holds it.
        let (over, steep) = if worn_pack { (0.012, 0.14) } else { (0.024, 0.03) };
        own.back += over * bump((y - 1.10) / 0.20);
        own.back = own.back.max(last.back - fall * steep);
        own.full = mix(2.2, 2.4, step(1.45, 1.30, y));
    }
    for (r, own) in cut.iter_mut().enumerate() {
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
        // Room for the seat and the legs, from which it falls straight to the hem.
        let hips = step(1.18, 0.95, y);
        let wide = 0.03 * form.girth.max(0.);
        own.side = own.side.max(mix(0., 0.216 + wide, hips));
        own.front = own.front.max(mix(0., 0.138 + wide, hips));
        own.back = own.back.max(mix(0., 0.170, hips));
        // A cord in the hem.
        let gather = 0.006 * step(0.925, 0.875, y);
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
            cut[r.min(ROWS - 1)].radius(angle)
        },
    )
    .stiff(0.13);
    tube.slack(0.006, 0.16, 21.);
    // Heights in place of distances along the table. Angles go from the front to
    // the left, 180 is behind.
    let at = |deg: f32, y: f32| (deg, TOP - y);
    let mut seed = 1;
    let mut press = |f: Fold| {
        seed += 1;
        tube.fold(&f, seed);
    };
    for (k, s) in SIDES.into_iter().enumerate() {
        let j = |i: u32| odd(3 + k as u32, i);
        // From the armpit across the chest and down to the waist.
        for (i, (deg, y, w, h)) in [
            (24., 1.285, 0.031, 0.018),
            (34., 1.185, 0.034, 0.020),
            (62., 1.120, 0.033, 0.017),
        ]
        .into_iter()
        .enumerate()
        {
            let i = i as u32;
            press(fold(
                at(s * (74. + 4. * j(i)), 1.390 - 0.038 * i as f32),
                at(s * (deg + 7. * j(i + 4)), y + 0.02 * j(i + 8)),
                s * (0.018 + 0.010 * j(i + 12)),
                (0.017, w),
                (0.012, h),
            ));
        }
        // Behind, from the armpit toward the small of the back.
        for i in 0..2u32 {
            press(fold(
                at(s * (106. + 5. * j(i + 16)), 1.375 - 0.045 * i as f32),
                at(
                    s * (146. + 7. * j(i + 18)),
                    1.245 - 0.085 * i as f32 + 0.015 * j(i + 20),
                ),
                -s * 0.016,
                (0.018, 0.034),
                (0.012, 0.014),
            ));
        }
        // Where the back is hollow, the cloth sinks into itself.
        press(fold(
            at(s * 102., 1.150 + 0.014 * j(22)),
            at(s * (194. + 8. * j(23)), 1.095 + 0.016 * j(24)),
            s * 0.012,
            (0.020, 0.026),
            (0.008, 0.011),
        ));
        // Over the seat it falls in a few soft flutes, none of them at the sides,
        // where it draws the outline.
        for (i, deg) in [28., 142.].into_iter().enumerate() {
            let i = i as u32;
            press(fold(
                at(s * (deg + 8. * j(i + 26)), if worn_pack { BELT - 0.01 } else { 1.05 }),
                at(s * (deg + 6. + 8. * j(i + 28)), 0.860),
                0.010 * j(i + 30),
                (0.020, 0.034),
                (0.008, 0.012),
            ));
        }
    }
    if worn_pack {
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

fn sleeve(form: &Form, side: usize, gloved: bool) -> Tube {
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
    let cut = [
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
            super::field::curve(&cut, a * 0.59 / long) * thick * (1. + 0.05 * co * co) + hang + bone
        },
    )
    .domed();
    tube.slack(0.005, 0.12, 3. + 9. * side as f32);
    let mut seed = 100 + 100 * side as u32;
    let base = seed;
    let mut press = |f: Fold| {
        seed += 1;
        tube.fold(&f, seed);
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
                mix(0.040, 0.047, up / 0.10) * thick,
                step(0.150, 0.105, up),
            )
        });
    }
    tube
}

fn collar() -> Tube {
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
            // Stands open a finger wide in front.
            flare + 0.010 * co.max(0.) + 0.003 * si * si + 0.003 * (angle * 3. + 0.7).sin()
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
