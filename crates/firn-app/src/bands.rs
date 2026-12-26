//! Every line skis and poles left on the hill, for the whole session. A ski
//! prints a slice every two centimetres and ten at once in a skid. Here they
//! are joined into bands about half a metre long, small enough to keep, so an
//! old track can be printed again as sharply as a new one.
use crate::poles::FIRST as POLES;
use firn_sim::{
    math::smoothstep,
    snow::{BODY, SkiMark},
};
use glam::{DVec2, IVec2, Vec3Swizzles};
use std::collections::{HashMap, VecDeque};

/// Longest band, m.
const LONG: f64 = 0.5;
/// A band may leave the middle of its slices by this much, m.
const BEND: f64 = 0.006;
/// How far a skidding ski moves before the snow it wiped is kept, m.
const WIPE: f64 = 0.12;
/// Slices of a skid, from tail to tip.
pub const SLICES: u32 = 10;
/// Edge of a square of the map that lists its own bands, m.
const SQUARE: f64 = 6.4;
/// Bands kept before the oldest squares are forgotten, about 88 MB.
const MOST: usize = 2_000_000;
/// The same for lines of another player, of whom nobody knows what they send: in one
/// square, which is about twenty times across it, and in all, about 10 MB.
const OTHERS: [usize; 2] = [1_000, 200_000];

/// A straight piece of a track.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Band {
    /// Its middle, world X and Z.
    pub at: [f32; 2],
    /// From one end to the other.
    pub path: [f32; 2],
    pub half_width: f32,
    /// Below the untouched snow on the left and the right of `path`, m.
    pub depth: [f32; 2],
    /// How much the ski wiped the snow and did not cut it, 0 to 1. For a body,
    /// how much it slid and did not just lie there.
    pub skid: f32,
    /// Pa. A pole has [`POLE`] instead, and a fallen body [`LIMB`].
    pub pressure: f32,
    /// How hard the snow is, 0 to 1 for ice.
    pub hardness: f32,
    pub weather: f32,
}

/// The pressure of a band that a pole left.
pub const POLE: f32 = -1.;

/// The pressure of a band that a part of a fallen body left.
pub const LIMB: f32 = -2.;
/// A shallow trough swept by loose snow.
pub const RUNNEL: f32 = -3.;

/// Whether this is a tenth of a ski that slides sideways, and not the bit of
/// track that a tail leaves. The solver makes those 8 cm long at most, and the
/// shortest ski has tenths of 9 cm.
pub fn wipes(m: &SkiMark) -> bool {
    m.ski < POLES && m.length > 0.085
}

/// Below this tilt a ski starts to print its whole base, as in `flatness` in
/// grooves.wgsl.
const FLAT: f32 = 0.11;

/// The tangent of the angle between the base of a ski and the snow.
fn tilt(depth: [f32; 2], half_width: f32) -> f32 {
    (depth[0] - depth[1]).abs() / (2. * half_width)
}

/// How much snow of this hardness is ice, which skis scratch and do not press,
/// 0 to 1. Groomed snow has 0.78 at most.
pub fn ice(hardness: f32) -> f32 {
    smoothstep(0.8, 0.95, hardness.into()) as f32
}

/// How much of a movement went across the ski, 0 to 1.
pub fn aside(moved: DVec2, along: DVec2) -> f64 {
    moved
        .normalize_or_zero()
        .perp_dot(along.normalize_or_zero())
        .abs()
}

impl Band {
    /// `print` is the length of one slice as it touched the snow, m. `aside` is
    /// how much the ski moved across itself: a ski that slides down sideways at
    /// walking speed wipes the snow as well as a fast one.
    fn new([from, to]: [DVec2; 2], half_width: f64, print: f64, m: &SkiMark, aside: f64) -> Self {
        // The solver prints slices along the entire running length while
        // sliding sideways. Overlap these before the first metre per second.
        let wipe = smoothstep(0.087, 0.124, print);
        let sliding = |cut: f64, wiped: f64| cut + (wiped - cut) * wipe;
        let slip = f64::from(m.slip).abs();
        // `depth` is given for the ski's own left. Turn it to the band's.
        let path = to - from;
        let left = m.across.xz().dot(DVec2::new(path.y, -path.x)) >= 0.;
        let depth = if left {
            m.depth
        } else {
            [m.depth[1], m.depth[0]]
        };
        Self {
            at: ((from + to) * 0.5).as_vec2().to_array(),
            path: path.as_vec2().to_array(),
            half_width: half_width as f32,
            depth,
            skid: smoothstep(sliding(0.58, 0.17), sliding(1.25, 0.76), slip)
                .max(smoothstep(0.17, 0.6, aside)) as f32,
            pressure: if m.ski >= POLES { POLE } else { m.pressure },
            hardness: m.hardness,
            weather: m.weather,
        }
    }
}

/// What one ski or pole is doing now.
#[derive(Clone, Copy, Debug, Default)]
struct Pen {
    /// Slices of a clean track since the last band: where it began, how deep it
    /// was there, and the newest one.
    line: Option<(DVec2, [f32; 2], SkiMark)>,
    /// The last bit of track of the tail.
    tail: Option<DVec2>,
    ski: Option<Wipe>,
    /// The middle of the skidding ski when the last band was kept.
    wiped: Option<DVec2>,
    /// From the middle of the ski to both ends of the part in the snow, along
    /// it, m. Follows slowly, or the edges of the patch would be stairs.
    reach: Option<[f64; 2]>,
}

/// The slices of one moment of a skid so far.
#[derive(Clone, Copy, Debug, Default)]
struct Wipe {
    count: u32,
    /// The middle of the ski when all are there.
    middle: DVec2,
    last: SkiMark,
    /// The part of the ski that touches the snow, how many slices that is, and
    /// how deep they are on average.
    touch: Option<[DVec2; 2]>,
    touching: f32,
    depth: [f32; 2],
}

/// Lines of another player. The oldest go first.
#[derive(Default)]
struct Others {
    squares: HashMap<IVec2, Square>,
    /// The square of each line that came, the oldest first.
    order: VecDeque<IVec2>,
}

#[derive(Default)]
struct Square {
    bands: VecDeque<Band>,
    /// How often it is in the order. More than it has bands if some went early.
    listed: usize,
}

impl Others {
    fn store(&mut self, key: IVec2, band: Band) {
        let [here, all] = OTHERS;
        let square = self.squares.entry(key).or_default();
        square.bands.push_back(band);
        square.listed += 1;
        if square.bands.len() > here {
            square.bands.pop_front();
        }
        self.order.push_back(key);
        if self.order.len() <= all {
            return;
        }
        if let Some(old) = self.order.pop_front()
            && let Some(square) = self.squares.get_mut(&old)
        {
            square.listed -= 1;
            if square.bands.len() > square.listed {
                square.bands.pop_front();
            }
            if square.listed == 0 {
                self.squares.remove(&old);
            }
        }
    }
}

#[derive(Default)]
pub struct Bands {
    squares: HashMap<IVec2, Vec<Band>>,
    others: Others,
    count: usize,
    pens: [Pen; 4],
    /// Kept since the last [`Bands::fresh`].
    fresh: Vec<Band>,
}

impl Bands {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.count
    }

    /// The bands kept since the last call.
    pub fn fresh(&mut self) -> Vec<Band> {
        std::mem::take(&mut self.fresh)
    }

    /// Bands that reach into the rectangle.
    pub fn within(&self, lo: DVec2, hi: DVec2) -> impl Iterator<Item = &Band> {
        // The middle of a band is listed, and its end may lie elsewhere.
        let reach = LONG + 1.;
        let first = ((lo - reach) / SQUARE).floor().as_ivec2();
        let last = ((hi + reach) / SQUARE).floor().as_ivec2();
        (first.y..=last.y)
            .flat_map(move |z| (first.x..=last.x).map(move |x| IVec2::new(x, z)))
            .flat_map(|k| {
                let others = self.others.squares.get(&k).map(|s| &s.bands);
                let own = self.squares.get(&k).into_iter().flatten();
                own.chain(others.into_iter().flatten())
            })
            .filter(move |b| {
                let at = DVec2::new(b.at[0].into(), b.at[1].into());
                (at - lo).cmpge(DVec2::splat(-reach)).all()
                    && (at - hi).cmple(DVec2::splat(reach)).all()
            })
    }

    pub fn add(&mut self, marks: &[SkiMark]) {
        for m in marks {
            if m.ski >= BODY {
                self.keep(limb(m));
                continue;
            }
            let pen = usize::from(m.ski).min(3);
            if wipes(m) {
                self.skid(pen, m);
            } else {
                // A ski that drifts prints both by turns.
                self.trace(pen, m);
            }
        }
    }

    /// One more slice of a clean track.
    fn trace(&mut self, pen: usize, m: &SkiMark) {
        let tail = self.pens[pen].tail.replace(m.position.xz());
        let moved = tail.map_or(DVec2::ZERO, |t| m.position.xz() - t);
        if m.ski < POLES && moved.length() < WIPE && aside(moved, m.along.xz()) > 0.5 {
            // The whole ski wipes over this, tail and all.
            if let Some((start, _, last)) = self.pens[pen].line.take() {
                let end = last.position.xz() + last.along.xz() * f64::from(last.length) * 0.5;
                self.keep(line(start, end, &last));
            }
            return;
        }
        let half = m.along.xz() * f64::from(m.length) * 0.5;
        let (from, to) = (m.position.xz() - half, m.position.xz() + half);
        let Some((start, first, last)) = self.pens[pen].line else {
            self.pens[pen].line = Some((from, m.depth, *m));
            return;
        };
        let end = last.position.xz() + last.along.xz() * f64::from(last.length) * 0.5;
        let joined = from.distance(end) < 0.06;
        let chord = to - start;
        let off = chord.normalize_or_zero().perp_dot(end - start).abs();
        let most = if m.ski >= POLES { 0.012 } else { 0.03 };
        let deeper = (0..2).any(|i| (m.depth[i] - first[i]).abs() > most);
        let [before, now] = [first, m.depth].map(|d| tilt(d, m.half_width));
        // While a ski changes edges, its print changes with every degree.
        let rolls = m.ski < POLES && (before - now).abs() > 0.02 && before.min(now) < FLAT;
        let harder = (m.hardness - last.hardness).abs() > 0.05;
        if joined && chord.length() < LONG && off < BEND && !deeper && !rolls && !harder {
            // Keep the deepest and hardest of what the band stands for. Both
            // depths come from one slice, as they say how the ski was tilted.
            let mut m = *m;
            m.pressure = m.pressure.max(last.pressure);
            if last.depth[0].max(last.depth[1]) > m.depth[0].max(m.depth[1]) {
                m.depth = last.depth;
            }
            self.pens[pen].line = Some((start, first, m));
        } else {
            self.keep(line(start, end, &last));
            self.pens[pen].line = Some((if joined { end } else { from }, m.depth, *m));
        }
    }

    /// One more slice of a skid. Ten make up the ski.
    fn skid(&mut self, pen: usize, m: &SkiMark) {
        let pen = &mut self.pens[pen];
        let mut ski = pen.ski.take().unwrap_or_default();
        let end = ski.last.position + ski.last.along * f64::from(m.length);
        if end.distance(m.position) > 0.08 {
            ski = Wipe::default();
        }
        ski.count += 1;
        ski.middle += m.position.xz() / f64::from(SLICES);
        ski.last = *m;
        // The tip and the tail are often clear of the snow.
        if m.depth[0].max(m.depth[1]) > 0. {
            let half = m.along.xz() * f64::from(m.length) * 0.5;
            let [from, _] = ski.touch.unwrap_or([m.position.xz() - half; 2]);
            ski.touch = Some([from, m.position.xz() + half]);
            ski.touching += 1.;
            for i in 0..2 {
                ski.depth[i] += (m.depth[i] - ski.depth[i]) / ski.touching;
            }
        }
        if ski.count < SLICES {
            pen.ski = Some(ski);
            return;
        }
        let Some(before) = pen.wiped else {
            pen.wiped = Some(ski.middle);
            return;
        };
        let moved = ski.middle - before;
        if moved.length() < WIPE {
            return;
        }
        pen.wiped = Some(ski.middle);
        let Some(touch) = ski.touch.filter(|_| moved.length() < 4. * WIPE) else {
            pen.reach = None;
            return;
        };
        let edge = m.along.xz().normalize_or_zero();
        let now = touch.map(|end| (end - ski.middle).dot(edge));
        let was = pen.reach.unwrap_or(now);
        let reach = std::array::from_fn(|i| (was[i] + now[i]) * 0.5);
        pen.reach = Some(reach);
        let way = moved.normalize();
        let half = 0.5 * (reach[1] - reach[0]) * edge.perp_dot(way).abs()
            + f64::from(m.half_width) * edge.dot(way).abs();
        let at = ski.middle + edge * (reach[0] + reach[1]) * 0.5;
        let depth = ski.depth;
        let print = f64::from(m.length);
        let m = SkiMark { depth, ..*m };
        self.keep(Band::new(
            [at - moved, at],
            half,
            print,
            &m,
            aside(moved, edge),
        ));
    }

    /// Keeps a band of another player, which has been printed already.
    pub fn keep_other(&mut self, band: Band) {
        if band.depth[0].max(band.depth[1]) > 0. {
            self.others.store(square(&band), band);
        }
    }

    fn keep(&mut self, band: Band) {
        if self.store(band) {
            self.fresh.push(band);
        }
    }

    /// Tells whether there is anything of it to see.
    fn store(&mut self, band: Band) -> bool {
        if band.depth[0].max(band.depth[1]) <= 0. {
            return false;
        }
        if self.count >= MOST {
            // Forget the square with the most lines: it is all tracks anyway.
            let full = self.squares.iter().max_by_key(|(_, s)| s.len());
            if let Some(key) = full.map(|(k, _)| *k) {
                self.count -= self.squares.remove(&key).map_or(0, |s| s.len());
            }
        }
        self.squares.entry(square(&band)).or_default().push(band);
        self.count += 1;
        true
    }
}

/// The square that lists a band.
fn square(band: &Band) -> IVec2 {
    let at = DVec2::new(band.at[0].into(), band.at[1].into());
    (at / SQUARE).floor().as_ivec2()
}

/// A mark as it comes, before it is joined to others. `sweep` is the way since
/// the mark before it, where that is to be filled in. See [`aside`].
pub fn single(m: &SkiMark, sweep: DVec2, aside: f64) -> Band {
    let half = m.along.xz().normalize_or_zero() * f64::from(m.length) * 0.5;
    let at = m.position.xz();
    let wide = f64::from(m.half_width) * m.across.xz().length();
    let print = (sweep + half * 2.).length();
    Band::new([at - sweep - half, at + half], wide, print, m, aside)
}

/// A mark of a body. It goes from one end to the other already.
pub fn limb(m: &SkiMark) -> Band {
    Band {
        at: m.position.xz().as_vec2().to_array(),
        path: (m.along.xz() * f64::from(m.length)).as_vec2().to_array(),
        half_width: m.half_width,
        depth: m.depth,
        skid: smoothstep(0.2, 2., m.slip.into()) as f32,
        pressure: if m.ski >= firn_sim::snow::SLUFF {
            RUNNEL
        } else {
            LIMB
        },
        hardness: m.hardness,
        weather: m.weather,
    }
}

/// Slices of a clean track, joined. Each overlaps the one before by half.
fn line(from: DVec2, to: DVec2, m: &SkiMark) -> Band {
    let print = f64::from(m.length) * 2.;
    Band::new([from, to], m.half_width.into(), print, m, 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    fn slice(at: DVec2, along: DVec2, length: f64) -> SkiMark {
        SkiMark {
            weather: 0.,
            position: DVec3::new(at.x, 0., at.y),
            along: DVec3::new(along.x, 0., along.y),
            across: DVec3::new(along.y, 0., -along.x),
            half_width: 0.05,
            length: length as f32,
            depth: [0.004, 0.001],
            slip: 0.2,
            pressure: 60_000.,
            hardness: 0.7,
            ski: 0,
        }
    }

    /// A 15 m carve, a slice every 2.3 cm.
    fn carve() -> Vec<SkiMark> {
        (0..500)
            .map(|i| {
                let a = f64::from(i) * 0.023 / 15.;
                let at = DVec2::new(a.sin(), 1. - a.cos()) * 15.;
                slice(at, DVec2::new(a.cos(), a.sin()), 0.023)
            })
            .collect()
    }

    #[test]
    fn a_carve_becomes_few_bands_that_follow_it_without_gaps() {
        let mut bands = Bands::default();
        let marks = carve();
        bands.add(&marks);
        bands.add(&[slice(DVec2::splat(90.), DVec2::X, 0.02)]);
        assert!((20..60).contains(&bands.len()), "{}", bands.len());
        for m in &marks {
            let p = m.position.xz();
            let near = bands.within(p, p).map(|b| {
                let path = DVec2::new(b.path[0].into(), b.path[1].into());
                let at = DVec2::new(b.at[0].into(), b.at[1].into());
                let u = ((p - at).dot(path) / path.length_squared()).clamp(-0.5, 0.5);
                (p - at - path * u).length()
            });
            let off = near.fold(f64::MAX, f64::min);
            assert!(off < 0.008, "{off} at {p}");
        }
        // The loaded edge stays on its side.
        assert!(bands.fresh().iter().all(|b| b.depth[0] > b.depth[1]));
    }

    #[test]
    fn a_skid_is_as_wide_as_the_ski_is_turned() {
        let mut bands = Bands::default();
        let turned = DVec2::from_angle(0.5);
        for i in 0..40 {
            let at = DVec2::X * f64::from(i) * 0.04;
            for k in 0..10 {
                let s = (f64::from(k) - 4.5) * 0.17;
                bands.add(&[slice(at + turned * s, turned, 0.17)]);
            }
        }
        let kept = bands.fresh();
        assert!((10..=13).contains(&kept.len()), "{}", kept.len());
        let wide = 0.85 * 0.5_f64.sin() + 0.05 * 0.5_f64.cos();
        for b in &kept {
            assert!((f64::from(b.half_width) - wide).abs() < 0.01, "{b:?}");
        }
        let length: f32 = kept.iter().map(|b| b.path[0]).sum();
        assert!((1.35..1.6).contains(&length), "{length}");
    }

    #[test]
    fn a_ski_wipes_only_where_it_touches() {
        let mut bands = Bands::default();
        for i in 0..40 {
            let at = DVec2::X * f64::from(i) * 0.04;
            // Sideways, with only the middle 0.34 m in the snow, and the odd
            // slice of a clean track in between.
            for k in 0..10 {
                let mut m = slice(at + DVec2::Y * (f64::from(k) - 4.5) * 0.17, DVec2::Y, 0.17);
                if !(4..6).contains(&k) {
                    m.depth = [-0.05; 2];
                }
                bands.add(&[m]);
            }
            if i % 3 == 0 {
                bands.add(&[slice(at - DVec2::Y * 0.8, DVec2::X, 0.04)]);
            }
        }
        let wide: Vec<_> = (bands.fresh().into_iter())
            .filter(|b| b.half_width > 0.06)
            .collect();
        assert!((10..=13).contains(&wide.len()), "{wide:?}");
        for b in &wide {
            assert!(
                (b.half_width - 0.17).abs() < 0.01 && b.at[1].abs() < 0.01,
                "{b:?}"
            );
        }
    }

    #[test]
    fn a_jump_leaves_no_line_between_takeoff_and_landing() {
        let mut bands = Bands::default();
        for x in [0., 9.] {
            for i in 0..100 {
                let at = DVec2::new(x + f64::from(i) * 0.02, 3.);
                bands.add(&[slice(at, DVec2::X, 0.02)]);
            }
        }
        let gap = |b: &&Band| b.at[0] > 2.3 && b.at[0] < 8.7;
        let all = bands.within(DVec2::ZERO, DVec2::splat(12.));
        assert_eq!(all.filter(gap).count(), 0);
        assert!(bands.within(DVec2::splat(40.), DVec2::splat(50.)).count() == 0);
    }

    /// Whoever sends them, wherever they go.
    #[test]
    fn lines_of_others_never_grow_beyond_their_share() {
        let mut bands = Bands::default();
        let band = |x: f32, i: u32| Band {
            at: [x, 1.],
            path: [0.3, 0.],
            half_width: 0.05,
            depth: [0.01; 2],
            hardness: i as f32,
            ..Default::default()
        };
        let own = band(1., 7);
        bands.keep(own);
        let near = |bands: &Bands| -> Vec<Band> {
            (bands.within(DVec2::ZERO, DVec2::splat(2.)).copied()).collect()
        };
        for i in 0..5_000 {
            bands.keep_other(band(1., i));
        }
        let kept = near(&bands);
        assert!(kept.len() == 1 + OTHERS[0] && kept[0] == own);
        assert_eq!(kept.last().unwrap().hardness, 4_999.);
        // All over the place, until the first ones are forgotten.
        for i in 0..OTHERS[1] as u32 + 10 {
            bands.keep_other(band(20. + (i % 997) as f32 * 7., i));
        }
        assert_eq!(near(&bands), [own]);
        let all: usize = bands.others.squares.values().map(|s| s.bands.len()).sum();
        assert_eq!(all, OTHERS[1]);
        assert_eq!(bands.others.order.len(), OTHERS[1]);
    }
}
