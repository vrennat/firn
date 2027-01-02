//! Packs: a sack that things settle in, straps that follow the coat they press
//! on, a belt and a chest strap. A [`Cut`] says how large one is and what is on it.

use super::body::{Form, Hold, SIDES};
use super::coat::{self, BELT, seams};
use super::field::{blend, block, bump, limb, mix, noise, step};
use super::material::{Material, Slot, Weave, shade};
use super::net::{Skin, lines, settle};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, trousers};
use crate::character::look::{Look, Part};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::TAU;

const NONE: u8 = 0;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "None",
            like: NONE,
        },
        Style {
            name: "Freeride",
            like: 1,
        },
        Style {
            name: "Airbag",
            like: 2,
        },
        Style {
            name: "Tour",
            like: 3,
        },
    ],
    // All that the jacket needs, on which it lies, and the bib that goes over one.
    pieces: &[(
        &[Part::Jacket, Part::Pack, Part::Gloves, Part::Trousers],
        make,
    )],
    paint,
};

struct Cut {
    middle: Vec3,
    /// Half its width, height and depth.
    half: Vec3,
    /// How much narrower it is at the foot and at the top.
    slim: [f32; 2],
    on: On,
}

/// What is on the back of it.
#[derive(Clone, Copy, PartialEq)]
enum On {
    /// A zip that goes up one side and down the other.
    Zip,
    /// The same, and the flap of an airbag with a handle on the shoulder strap.
    Airbag,
    /// A lid with straps, an ice axe and a rope.
    Lid,
}

const SMALL: Vec3 = Vec3::new(0.124, 0.198, 0.070);

const CUTS: [Cut; 3] = [
    Cut {
        middle: Vec3::new(0., 1.262, -0.212),
        half: SMALL,
        slim: [0.17, 0.10],
        on: On::Zip,
    },
    Cut {
        middle: Vec3::new(0., 1.262, -0.216),
        half: Vec3::new(0.130, 0.208, 0.076),
        slim: [0.12, 0.04],
        on: On::Airbag,
    },
    Cut {
        middle: Vec3::new(0., 1.285, -0.226),
        half: Vec3::new(0.137, 0.238, 0.090),
        slim: [0.05, 0.08],
        on: On::Lid,
    },
];

pub fn worn(w: &Wearer) -> bool {
    w.style(Part::Pack) != NONE
}

pub fn has_pack(look: &Look) -> bool {
    look.part(Part::Pack).style != NONE
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Pack);
    let web = shade(choice.dyes[1].linear(), 0.8);
    vec![
        (
            Slot::Pack,
            Material::of(choice, Weave::Shell)
                .cloth()
                .folds(0.0012)
                .gloss(0.08)
                .piping(0.0022),
        ),
        (
            Slot::PackTrim,
            Material::plain(web, Weave::Shell)
                .cloth()
                .folds(0.)
                .gloss(0.15),
        ),
    ]
}

impl Cut {
    fn of(w: &Wearer) -> &'static Self {
        &CUTS[usize::from(w.style(Part::Pack)).clamp(1, CUTS.len()) - 1]
    }

    fn away(&self, p: Vec3) -> f32 {
        let (q, half) = (p - self.middle, self.half);
        let up = q.y / half.y;
        // Things settle at the bottom, and the top leans in.
        let wide = 1. - self.slim[0] * step(0.1, -1., up) - self.slim[1] * step(0.1, 1., up);
        let deep = 1. - 0.30 * step(0.1, 1., up) - 0.12 * step(-0.5, -1., up);
        // It lies flat against the back.
        let back = q.z - half.z;
        let r = Vec3::new(q.x / wide, q.y, back / deep + half.z);
        // Rounder toward the outside.
        let bow = 0.016 * bump(r.x / (half.x * 1.25)) * step(half.z, -half.z, q.z);
        let r = r + Vec3::Z * bow;
        let mut d = block(r, half - Vec3::Z * 0.004, 0.050) * 0.94;
        if self.on == On::Lid {
            // The lid laps over, and a pocket bulges below it.
            let lid = r - Vec3::new(0., half.y - 0.045, -0.006);
            let lid = block(lid, Vec3::new(half.x + 0.004, 0.056, half.z + 0.010), 0.040);
            d = blend(d, lid * 0.94, 0.007);
            let pocket = r - Vec3::new(0., -0.075, -half.z + 0.012);
            d = blend(
                d,
                block(pocket, Vec3::new(0.098, 0.112, 0.030), 0.028),
                0.014,
            );
        }
        // Straps at the sides squeeze it, and the cloth sags between them.
        let side = step(0.62, 0.92, r.x.abs() / half.x);
        for y in self.straps() {
            d += 0.0055 * bump((q.y - y) / 0.032) * side;
        }
        let a = q.x * 9. + q.y * 4.;
        d - 0.0070 * (noise(Vec2::new(a + 3., q.y * 15. + q.z * 8.)) - 0.5)
            - 0.0030 * (noise(Vec2::new(q.y * 34. - q.x * 14., q.x * 11. + 7.)) - 0.5)
    }

    /// Heights of the straps at its sides over its middle.
    fn straps(&self) -> [f32; 2] {
        [0.28 * self.half.y, -0.34 * self.half.y]
    }

    /// Colours and seams of a place on it.
    fn corner(&self, c: &mut Corner, q: Vec3) {
        let half = self.half;
        let flat = |mid: f32, x: f32, y: f32, round: f32| {
            block(Vec3::new(q.x, q.y - mid, 0.), Vec3::new(x, y, 1.), round)
        };
        // Tough cloth at the foot, higher in the middle.
        let foot = -0.60 * half.y - 0.10 * q.x.abs() - q.y;
        c.trim = 0.2;
        match self.on {
            On::Zip | On::Airbag => {
                // An arch that stands on the foot, on the outside only. The line goes
                // all the way round: one that ends leaves a hair of colour behind.
                let arch = flat(-0.10, half.x - 0.034, half.y + 0.055, 0.088);
                let most = |a: f32, b: f32| -blend(-a, -b, 0.05);
                c.trim = most(arch, foot).max(q.z);
                c.second = foot;
                if self.on == On::Airbag {
                    // The flap goes over the top and down the sides.
                    let flap = q.y - 0.60 * half.y + 0.25 * q.x.abs();
                    c.second = foot.max(flap);
                    c.seam = flap;
                    c.trim = most(c.trim, flap);
                }
            }
            On::Lid => {
                let lid = q.y - (half.y - 0.098);
                let pocket = -flat(-0.075, 0.092, 0.106, 0.026);
                c.second = foot.max(lid);
                let pocket = if q.z < -0.03 && foot < 0. {
                    pocket
                } else {
                    -0.2
                };
                c.seam = seams(&[foot, lid, pocket]);
            }
        }
    }
}

/// Bake the short contact shadow once, before resizing. The belt and chest
/// strap follow the jacket and the padded straps follow its shoulders.
pub(super) fn shade_coat(w: &Wearer, coat: &coat::Coat, jacket: &mut Piece) {
    let cut = Cut::of(w);
    for c in &mut jacket.corners {
        let p = c.p;
        let x = p.x.abs();
        if x > 0.24 || p.y < BELT - 0.07 {
            continue;
        }
        let side = (x / 0.165).min(1.);
        let belt = BELT + 0.012 * bump(side - 1.);
        let half = 0.013 + 0.011 * step(0.45, 0.92, side);
        let mut gap = (p.y - belt).abs() - half;
        if p.z < -0.07 {
            gap = gap.min(cut.away(p));
        }
        if p.y > 1.15 {
            let strap = &coat.straps[usize::from(p.x < 0.)];
            for ends in strap.windows(2) {
                gap = gap.min(limb(p, ends[0], ends[1], 0.026, 0.026));
            }
            let end = strap[7];
            if p.z > 0.05 && x < end.x.abs() {
                let chest = end.y - 0.010 * bump(p.x / end.x);
                gap = gap.min((p.y - chest).abs() - 0.009);
            }
        }
        c.open *= mix(0.34, 1., step(-0.012, 0.033, gap));
    }
}

/// The belt keeps the foot of the pack on the small of the back and the straps its top
/// between the shoulders, so it goes with the coat behind it. Any share of a bone of its
/// own would lift the foot off a bent back.
fn carried(form: &Form, p: Vec3) -> Hold {
    form.trunk_hold(Vec3::new(0., p.y.clamp(1.13, 1.42), -0.17))
}

fn make(w: &Wearer) -> Piece {
    if !worn(w) {
        return Piece::default();
    }
    let (form, coat, cut) = (w.form, w.coat(), Cut::of(w));
    let large = cut.half.y / SMALL.y;
    let (gap, target) = match w.detail {
        Detail::Close => (0.0150, 1100),
        Detail::Near => (0.019, 560),
        Detail::Middle => (0.028, 380),
        Detail::Far => (0.05, 120),
    };
    let sack = |p: Vec3| cut.away(p);
    let (low, high) = (cut.middle - cut.half, cut.middle + cut.half);
    let x = lines(low.x - 0.05, high.x + 0.05, |_| gap);
    let y = lines(low.y - 0.05, high.y + 0.05, |_| gap);
    let z = lines(low.z - 0.05, -0.13, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &sack);
    // The back of it rests against the coat.
    let hidden = |p: Vec3| p.z + 0.146;
    skin.cut(&sack, &hidden);
    // Small triangles along the piping, which has no corners.
    skin.thin((target as f32 * large) as usize, |p| {
        let mut c = Corner::new(p, Vec3::NEG_Z, Slot::Pack, Hold::default());
        cut.corner(&mut c, p - cut.middle);
        0.7 + 3. * bump(c.trim / 0.03)
    });
    skin.rest(&sack);
    skin.soften(&sack, gap * 0.4);
    let mut out = Piece::from_skin(
        &skin,
        |_| 0,
        &[10.],
        |p, n, _| {
            let q = p - cut.middle;
            let mut c = Corner::new(p, n, Slot::Pack, carried(form, p));
            let h = 0.025;
            let own = (sack(p + n * h).min(coat.away(p + n * h) + 0.004) / h).clamp(0., 1.);
            c.open = 0.4 + 0.6 * own;
            // Keep the centre of the back continuous. Unroll only the sides.
            let side = step(0.40, 0.84, q.x.abs() / cut.half.x);
            c.cloth = Vec2::new(q.x + side * (q.z + cut.half.z) * q.x.signum(), p.y);
            cut.corner(&mut c, q);
            c.loose = 0.25;
            c.snow = 0.9;
            c
        },
    );
    let away = trousers::outside(w);
    let near = w.detail.small();
    let lying = |p: Vec3, n: Vec3, slot: Slot| {
        let mut c = Corner::new(p, n, slot, coat::hold(form, p));
        c.trim = 0.2;
        c.snow = 0.7;
        c
    };
    for (side, s) in SIDES.into_iter().enumerate() {
        let every = if near { 1 } else { 2 };
        let line: Vec<Vec3> = coat.straps[side].iter().copied().step_by(every).collect();
        out.band(
            &away,
            &line,
            |t| {
                // It ends in a round tongue.
                let end = 0.62 + 0.38 * step(0., 0.09, t);
                (0.0215 + 0.0065 * bump((t - 0.55) / 0.5)) * end
            },
            if near { 0.0140 } else { 0.022 },
            false,
            |p, n, at| {
                let mut c = lying(p, n, Slot::Pack);
                c.cloth = at;
                // Both seams cross a single face. Pass their half spacing
                // and mark the unpiped strap for the shader to fold across.
                c.trim = -0.25;
                c.seam = at.x.abs() - 0.004;
                c.loose = 0.05;
                c
            },
        );
        if !near {
            continue;
        }
        // Webbing from the end of the strap to the foot of the pack.
        let web = path(
            &[
                Vec3::new(0.127 * s, 1.235, 0.125),
                Vec3::new(0.146 * s, 1.208, 0.100),
                Vec3::new(0.172 * s, 1.178, 0.030),
                Vec3::new(0.165 * s, 1.150, -0.070),
                Vec3::new(0.110 * s, 1.134, -0.150),
            ],
            30,
        );
        out.band(
            &away,
            &web,
            |_| 0.0070,
            0.0050,
            false,
            |p, n, _| lying(p, n, Slot::PackTrim),
        );
        // Straps that squeeze the sides of the sack.
        for y in cut.straps() {
            let line: Vec<Vec3> = (0..8)
                .map(|i| {
                    let back = mix(0.85, -0.75, i as f32 / 7.) * cut.half.z;
                    cut.middle + Vec3::new(s * (cut.half.x + 0.01), y - 0.004 * i as f32, back)
                })
                .collect();
            out.band(
                &sack,
                &line,
                |_| 0.0080,
                0.0026,
                false,
                |p, n, _| {
                    let mut c = lying(p, n, Slot::PackTrim);
                    c.hold = carried(form, p);
                    c
                },
            );
        }
    }
    // The belt: webbing in front, padded at the hips.
    // Coarse cloth comes closer to it, so it lies on more.
    let (count, lift) = match w.detail {
        Detail::Close | Detail::Near => (40, 0.0055),
        Detail::Middle => (18, 0.012),
        Detail::Far => (16, 0.026),
    };
    let ring: Vec<Vec3> = (0..count)
        .map(|i| {
            let a = i as f32 / count as f32 * TAU;
            Vec3::new(
                a.sin() * 0.165,
                BELT + 0.012 * bump(a.sin().abs() - 1.),
                -0.022 + a.cos() * 0.12,
            )
        })
        .collect();
    out.band(
        &away,
        &ring,
        |t| {
            let a = (t * TAU).sin().abs();
            0.0130 + 0.0110 * step(0.45, 0.92, a)
        },
        lift,
        true,
        |p, n, at| {
            let mut c = lying(p, n, Slot::PackTrim);
            c.cloth = at;
            c
        },
    );
    // Across the chest, hanging a little.
    let ends = [0, 1].map(|side| coat.straps[side][7]);
    let chest: Vec<Vec3> = (0..9)
        .map(|i| {
            let t = i as f32 / 8.;
            ends[0].lerp(ends[1], t) - Vec3::Y * 0.010 * bump(t * 2. - 1.) + Vec3::Z * 0.02
        })
        .collect();
    let (chest_line, high) = match w.detail {
        Detail::Far => (chest.iter().copied().step_by(2).collect(), 0.026),
        _ => (chest.clone(), 0.0090),
    };
    out.band(
        &away,
        &chest_line,
        |_| 0.0090,
        high,
        false,
        |p, n, _| lying(p, n, Slot::PackTrim),
    );
    if near {
        let (p, n) = settle(&away, Vec3::new(0.002, BELT, 0.12), 0.06);
        let turn = Quat::from_rotation_arc(Vec3::Z, n);
        out.brick(
            p + n * 0.008,
            turn,
            Vec3::new(0.021, 0.0155, 0.005),
            0.0025,
            |p, n| lying(p, n, Slot::PackTrim),
        );
        let (p, n) = settle(&away, Vec3::new(0., chest[4].y, 0.12), 0.06);
        out.brick(
            p + n * 0.008,
            Quat::from_rotation_arc(Vec3::Z, n),
            Vec3::new(0.014, 0.0105, 0.004),
            0.002,
            |p, n| lying(p, n, Slot::PackTrim),
        );
        // A loop to hang it by.
        let loop_: Vec<(Vec3, f32)> = (0..9)
            .map(|i| {
                let a = i as f32 / 8. * std::f32::consts::PI;
                (
                    cut.middle
                        + Vec3::new(
                            -a.cos() * 0.028,
                            cut.half.y - 0.006 + 0.024 * a.sin(),
                            0.040,
                        ),
                    0.0042,
                )
            })
            .collect();
        out.cord(&loop_, 6, |p, n, _| {
            let mut c = lying(p, n, Slot::PackTrim);
            c.hold = carried(form, p);
            c
        });
        if cut.on == On::Airbag {
            // The handle, in the third colour, where the right hand finds it.
            let (p, n) = (coat.straps[0][6], Vec3::Z);
            let (p, n) = settle(&away, p + n * 0.02, 0.06);
            let turn = Quat::from_rotation_arc(Vec3::Z, n);
            let bright = |p: Vec3, n: Vec3| {
                let mut c = lying(p, n, Slot::Pack);
                c.trim = 0.;
                c
            };
            out.brick(
                p + n * 0.021,
                turn,
                Vec3::new(0.0125, 0.034, 0.0075),
                0.004,
                bright,
            );
        }
    }
    if cut.on == On::Lid && w.detail != Detail::Far {
        load(w, cut, &mut out);
    }
    out.sized(form)
}

/// What a mountaineer has outside: straps over the lid, a rope under it and an axe.
fn load(w: &Wearer, cut: &Cut, out: &mut Piece) {
    let form = w.form;
    // The whole load still reads at 13 m, but not the roundness of each cord.
    let (steps, cols) = match w.detail {
        Detail::Close => (12, 6),
        Detail::Near => (8, 4),
        _ => (6, 3),
    };
    let coarse = w.detail == Detail::Middle;
    let spans = if coarse { 3 } else { 8 };
    let sack = |p: Vec3| cut.away(p);
    let (mid, half) = (cut.middle, cut.half);
    let trim = |p: Vec3, n: Vec3, slot: Slot| {
        let mut c = Corner::new(p, n, slot, carried(form, p));
        c.trim = 0.2;
        c
    };
    for s in SIDES {
        let strap: Vec<Vec3> = (0..=spans)
            .map(|i| {
                mid + Vec3::new(
                    0.062 * s,
                    mix(half.y - 0.01, 0.02, i as f32 / spans as f32),
                    -half.z - 0.02,
                )
            })
            .collect();
        out.band(
            &sack,
            &strap,
            |_| 0.0080,
            0.0030,
            false,
            |p, n, _| trim(p, n, Slot::PackTrim),
        );
    }
    // A place on the sack, `out` over it.
    let on = |x: f32, y: f32, out: f32| {
        let (p, n) = settle(&sack, mid + Vec3::new(x, y, -half.z - 0.01), 0.08);
        p + n * out
    };
    // The rope lies across it in three turns under the lid, and sags a little.
    for k in 0..3 {
        let k = k as f32;
        let rope: Vec<(Vec3, f32)> = (0..=steps)
            .map(|i| {
                let a = mix(-1., 1., i as f32 / steps as f32);
                let sag = 0.012 * (1. - a * a) + 0.003 * (a * 9. + k * 2.).sin();
                let (x, z) = (a * 1.75).sin_cos();
                let side = Vec3::new(x * half.x, half.y - 0.112 - 0.0115 * k - sag, -z * half.z);
                let (p, n) = settle(&sack, mid + side * Vec3::new(1.06, 1., 1.06), 0.08);
                (p + n * 0.003, 0.0062)
            })
            .collect();
        out.cord(&rope, cols, |p, n, at| {
            let mut c = trim(p, n, Slot::Pack);
            c.trim = 0.;
            c.cloth = at;
            c
        });
    }
    // The axe: its head at the foot of the pack, the shaft up along one side.
    let foot = -half.y * 0.78;
    let ends = [on(-0.078, foot, 0.011), on(-0.086, half.y * 0.60, 0.012)];
    let middle = on(-0.082, -0.05, 0.010);
    let shaft = [ends[0], middle, ends[1]].map(|p| (p, 0.0072));
    let metal = |p: Vec3, n: Vec3| {
        let mut c = trim(p, n, Slot::Buckle);
        c.snow = 0.4;
        c
    };
    out.cord(&shaft, if coarse { 3 } else { 7 }, |p, n, _| metal(p, n));
    let head = [
        (on(-0.128, foot + 0.034, 0.006), 0.0025),
        (on(-0.108, foot + 0.004, 0.010), 0.0060),
        (on(-0.078, foot - 0.006, 0.013), 0.0080),
        (on(-0.048, foot - 0.003, 0.012), 0.0085),
        (on(-0.022, foot + 0.005, 0.011), 0.0100),
    ];
    out.cord(&head, if coarse { 3 } else { 6 }, |p, n, _| metal(p, n));
}
