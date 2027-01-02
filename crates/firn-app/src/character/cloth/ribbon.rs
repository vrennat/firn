//! The loose ends of a scarf, and the front of a bandana. The chain of the scarf's bones
//! says where its ends stream; the bandana's lies down the chest. On that lies a ribbon
//! of points that flaps. Wind that runs along a ribbon pushes on
//! every slant in it, which throws the slant farther out and carries it to the end, as
//! on a flag.

use super::{Fabric, PUSH, SCARF, Swing, beyond, eddy};
use glam::{Quat, Vec3, Vec4};

/// Rows of points from the knot to the end, and the links of the chain from row to row.
pub const ROWS: usize = 8;
const APART: f32 = 0.6;
const POINTS: usize = ROWS * 2;

/// The piece of cloth that a ribbon stands for.
#[derive(Debug)]
pub(super) struct Cut {
    /// Across it on the standing skier.
    across: Vec3,
    /// Half as wide as it, m.
    half: f32,
    /// How far it can get from its chain at the start, and how much farther at the end, m.
    most: [f32; 2],
    /// How fast it goes back to its chain at the start, and how much less so at the end, 1/s.
    stiff: [f32; 2],
    /// How much each row goes along with those beside it, 1/s².
    bend: f32,
    /// How rough the air is that runs over it, against that behind a skier.
    rough: f32,
}

/// The tails of a long scarf. Across is the same as in `people/scarf.rs`, half the width
/// the same as in `cloth.wgsl`, here and below.
pub(super) const TAIL: Cut = Cut {
    across: Vec3::new(0.80, 0.42, 0.42),
    half: 0.045,
    most: [0.02, 0.15],
    stiff: [17., 12.],
    bend: 500.,
    rough: 1.,
};
/// The corner of a bandana that lies on the chest.
pub(super) const FRONT: Cut = Cut {
    across: Vec3::X,
    half: 0.06,
    most: [0.002, 0.045],
    stiff: [10., 6.5],
    bend: 160.,
    rough: 2.2,
};
/// Where the front of a bandana comes out from under the neck, and its point, on the
/// 1.80 m skier.
const FRONT_ENDS: [Vec3; 2] = [Vec3::new(0., 1.565, 0.085), Vec3::new(0., 1.435, 0.135)];

/// The chain down the front of a bandana on the standing skier.
pub(super) fn front() -> [Vec3; SCARF] {
    let [top, tip] = FRONT_ENDS;
    std::array::from_fn(|i| top.lerp(tip, i as f32 / (ROWS as f32 * APART)))
}

/// What the shader gets of it, in the frame of the hips: how far the two edges are from
/// where the bones hold them, m, and how the face of the cloth has turned.
pub type Shown = [[Vec4; ROWS]; 3];

#[derive(Clone, Debug)]
pub(super) struct Ribbon {
    cut: &'static Cut,
    swing: Swing<POINTS>,
    home: [Vec3; POINTS],
    started: bool,
}

/// What a ribbon feels during one step.
pub(super) struct Gale {
    pub flow: Vec3,
    pub rough: f32,
    pub eddies: f64,
    /// The back of the wearer, from hips to neck.
    pub back: [Vec3; 2],
    /// The way out of what the cloth lies flat on, if it does.
    pub off: Option<Vec3>,
}

impl Ribbon {
    pub fn new(cut: &'static Cut) -> Self {
        Self {
            cut,
            swing: Swing::still([Vec3::ZERO; POINTS]),
            home: [Vec3::ZERO; POINTS],
            started: false,
        }
    }

    /// The points are measured from a place that lies `by` further on.
    pub fn seen_from(&mut self, by: Vec3) {
        let points = self.swing.at.iter_mut().chain(&mut self.home);
        points.for_each(|p| *p -= by);
    }

    /// Moves on by `h` seconds. `chain` is where the bones are by then, `chest` how the
    /// chest has turned.
    pub fn step(
        &mut self,
        chain: &[Vec3; SCARF],
        chest: Quat,
        size: f32,
        h: f32,
        fabric: Fabric,
        gale: &Gale,
    ) {
        let across = chest * self.cut.across.normalize();
        let home: [Vec3; POINTS] = std::array::from_fn(|i| {
            let t = (i / 2 + 1) as f32 * APART;
            let link = (t as usize).min(SCARF - 2);
            let along = chain[link + 1] - chain[link];
            let way = along.normalize_or(Vec3::NEG_Y);
            let side = (across - way * across.dot(way)).normalize_or(way.any_orthonormal_vector());
            let edge = if i % 2 == 0 {
                -self.cut.half
            } else {
                self.cut.half
            };
            chain[link] + along * (t - link as f32) + side * (edge * size)
        });
        if !self.started {
            self.swing = Swing::still(home);
            self.home = home;
            self.started = true;
        }
        let old = self.swing.at;
        for i in 0..POINTS {
            let (r, edge) = (i / 2, i % 2);
            let free = (r + 1) as f32 / ROWS as f32;
            let most = (self.cut.most[0] + self.cut.most[1] * free) * size;
            let from = if r == 0 {
                chain[0]
            } else {
                self.swing.at[i - 2]
            };
            let down = (old[i] - from).normalize_or(Vec3::NEG_Y);
            let wide = old[r * 2 + 1] - old[r * 2];
            let face = down.cross(wide).normalize_or_zero();

            let v = self.swing.speed[i];
            let wind = gale.flow - v;
            let blows = wind.length();
            let time = gale.eddies * f64::from(fabric.flutter / 5.) * 1.6 - r as f64 * 0.45;
            let shed = eddy(time, 401) + 0.5 * eddy(time, 407 + edge as i32 * 6);
            let gust = self.cut.rough * (0.22 + 0.16 * gale.rough) * shed * blows * free;
            let mut f = face * ((wind.dot(face) + gust) * blows * (1.5 * PUSH / fabric.weight));
            let off = old[i] - home[i];
            let stiff = self.cut.stiff[0] - self.cut.stiff[1] * free;
            f -= off * (stiff * stiff * (1. + 2. * (off.length() / most).powi(2).min(4.)));
            // Bending: each row goes along with those beside it.
            let next = if r + 1 < ROWS { i + 2 } else { i };
            let before = if r == 0 {
                Vec3::ZERO
            } else {
                old[i - 2] - home[i - 2]
            };
            f += ((before + old[next] - home[next]) * 0.5 - off) * self.cut.bend;
            let carried = ((home[i] - self.home[i]) / h).clamp_length_max(30.);
            f -= (v - carried) * 2.5;

            let v = v + f * h;
            let mut at = home[i] + (old[i] + v * h - home[i]).clamp_length_max(most);
            // Cloth does not stretch.
            if r > 0 {
                let long = home[i].distance(home[i - 2]) * 1.03;
                let above = self.swing.at[i - 2];
                at = above + (at - above).clamp_length_max(long);
            }
            let [hips, neck] = gale.back;
            let axis = neck - hips;
            let k = ((at - hips).dot(axis) / axis.length_squared().max(1e-6)).clamp(0., 1.);
            let skin = (home[i] - hips - axis * k).length().min(0.19 * size);
            at = beyond(at, hips + axis * k, skin);
            if let Some(out) = gale.off {
                at += out * (home[i] - at).dot(out).max(0.);
            }
            self.swing.at[i] = at;
            self.swing.speed[i] = ((at - old[i]) / h).clamp_length_max(40.);
        }
        self.home = home;
        self.swing.keep(|i| home[i]);
    }

    pub fn shown(&self, own: Quat, t: f32) -> Shown {
        let mut out = [[Vec4::ZERO; ROWS]; 3];
        for r in 0..ROWS {
            let [a, b] = [0, 1].map(|e| self.swing.shown(r * 2 + e, t));
            out[0][r] = (own * a).extend(0.);
            out[1][r] = (own * b).extend(0.);
            // How steep it has become from the row before to the next one.
            let (up, low) = (r.saturating_sub(1), (r + 1).min(ROWS - 1));
            let middle = |row: usize| {
                (self.swing.shown(row * 2, t) + self.swing.shown(row * 2 + 1, t)) * 0.5
            };
            let home = |row: usize| (self.home[row * 2] + self.home[row * 2 + 1]) * 0.5;
            let along = home(low) - home(up);
            let long = along.length().max(1e-4);
            let way = along / long;
            let side = self.home[r * 2 + 1] - self.home[r * 2];
            let face = way.cross(side).normalize_or_zero();
            let side = side.normalize_or_zero();
            let steep = (middle(low) - middle(up)).dot(face) / long;
            let twist = (b - a).dot(face) / (2. * self.cut.half);
            out[2][r] = (own * -(way * steep + side * twist)).extend(0.);
        }
        out
    }
}
