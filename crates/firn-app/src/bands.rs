//! Every line skis and poles left on the hill, for the whole session. A ski
//! prints a slice every two centimetres, and all of its edge at once in a skid.
//! Here they are joined into bands about half a metre long, small enough to keep, so an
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
/// How much further a ski may move before that when it only drifts, m.
const DRIFT: f64 = 0.3;
/// How far a skidding ski moves while the kept width of its patch goes half the way to
/// what is in the snow now, m. A ski that chatters changes that many times in a metre.
const EVEN: f64 = 0.5;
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
    /// How much the ski wiped the snow and did not cut it, 0 to 1, over the whole
    /// width. Below 0, down to -1, only its edge did, and the next print of that
    /// edge lies beside this one. For a body, how much it slid and did not just
    /// lie there.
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

/// Whether this is the whole edge of a ski that slides sideways, and not the bit
/// of track that a tail leaves. The simulation makes those 8 cm long at most.
pub fn wipes(m: &SkiMark) -> bool {
    m.ski < POLES && m.length > 0.085
}

/// Below this tilt a ski starts to print its whole base, as in `flatness` in
/// grooves.wgsl.
pub(crate) const FLAT: f32 = 0.17;

/// The tangent of the angle between the base of a ski and the snow.
fn tilt(depth: [f32; 2], half_width: f32) -> f32 {
    (depth[0] - depth[1]) / (2. * half_width)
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
    fn new([from, to]: [DVec2; 2], half_width: f64, skid: f64, m: &SkiMark) -> Self {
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
            skid: skid as f32,
            pressure: if m.ski >= POLES { POLE } else { m.pressure },
            hardness: m.hardness,
            weather: m.weather,
        }
    }
}

/// How much the tail that left this drifted and did not cut, 0 to 1.
fn drift(m: &SkiMark) -> f64 {
    smoothstep(0.58, 1.25, f64::from(m.slip).abs())
}

/// What one ski or pole is doing now.
#[derive(Clone, Copy, Debug, Default)]
struct Pen {
    /// Slices of a clean track since the last band: where it began, and the first
    /// and the newest one.
    line: Option<(DVec2, SkiMark, SkiMark)>,
    /// The last bit of track of the tail.
    tail: Option<DVec2>,
    /// Where the tail was when the last band of a skid was kept.
    wiped: Option<DVec2>,
    /// Unfinished sweep since `wiped`, for a redraw before the next band.
    sweep: Option<Band>,
    /// From the tail to both ends of the part in the snow, along the ski, m.
    /// Follows slowly, or the edges of the patch would be stairs.
    reach: Option<[f64; 2]>,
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
    pub storm: crate::trails::Storm,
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

    /// A map refresh also needs the strokes still too short to archive.
    /// Leave the pens open so the next frame can continue them.
    pub fn unfinished(&self) -> impl Iterator<Item = Band> {
        self.pens.iter().flat_map(|pen| {
            let tail = pen.line.map(|(start, _, last)| {
                let end = last.position.xz() + last.along.xz() * f64::from(last.length) * 0.5;
                line(start, end, &last)
            });
            tail.into_iter().chain(pen.sweep)
        })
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
        if moved.length() >= WIPE {
            // A landing or a change of direction starts a new contact.
            self.pens[pen].wiped = None;
            self.pens[pen].sweep = None;
        } else if m.ski < POLES && aside(moved, m.along.xz()) > 0.5 {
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
            self.pens[pen].line = Some((from, *m, *m));
            return;
        };
        let end = last.position.xz() + last.along.xz() * f64::from(last.length) * 0.5;
        let joined = from.distance(end) < 0.06;
        let chord = to - start;
        let off = chord.normalize_or_zero().perp_dot(end - start).abs();
        let most = if m.ski >= POLES { 0.012 } else { 0.03 };
        let deeper = (0..2).any(|i| (m.depth[i] - first.depth[i]).abs() > most);
        let [before, now] = [first.depth, m.depth].map(|d| tilt(d, m.half_width));
        // While a ski changes edges, its print changes with every degree.
        let rolls = m.ski < POLES
            && (before - now).abs() > 0.009
            && before.min(now) < FLAT
            && before.max(now) > -FLAT;
        let harder = (m.hardness - last.hardness).abs() > 0.05;
        let drifts = m.ski < POLES && (drift(m) - drift(&first)).abs() > 0.25;
        // The archive keeps the heaviest load in a band. Split during
        // release, or a light tail reappears as half a metre of dark edge.
        // The imprint shader reaches full contrast at 1450 Pa.
        let lifts =
            m.ski < POLES && (m.pressure.min(1450.) - first.pressure.min(1450.)).abs() > 220.;
        let other = deeper || rolls || harder || drifts || lifts;
        if joined && chord.length() < LONG && off < BEND && !other {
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
            self.pens[pen].line = Some((if joined { end } else { from }, *m, *m));
        }
    }

    /// One more print of the edge of a skidding ski.
    fn skid(&mut self, pen: usize, m: &SkiMark) {
        let pen = &mut self.pens[pen];
        let Some(tail) = pen.tail else {
            return;
        };
        let edge = m.along.xz().normalize_or_zero();
        let middle = (m.position.xz() - tail).dot(edge);
        let half = 0.5 * f64::from(m.length) * m.along.xz().length();
        let now = [middle - half, middle + half];
        let before = pen.wiped.replace(tail).filter(|b| tail.distance(*b) < 1.);
        let Some(before) = before else {
            pen.reach = Some(now);
            pen.sweep = Some(single(m, DVec2::ZERO));
            return;
        };
        let moved = tail - before;
        if moved == DVec2::ZERO {
            pen.sweep = Some(single(m, DVec2::ZERO));
            return;
        }
        let aside = aside(moved, edge);
        let was = pen.reach.unwrap_or(now);
        let follow = moved.length() / (moved.length() + EVEN);
        let reach: [f64; 2] = std::array::from_fn(|i| was[i] + (now[i] - was[i]) * follow);
        // Only the loaded edge of a tilted ski wipes, and all of a flat one.
        let wide = f64::from(m.half_width);
        let tilted = smoothstep(0., FLAT.into(), tilt(m.depth, m.half_width).abs().into());
        let left = m.across.xz() * if m.depth[0] > m.depth[1] { wide } else { -wide };
        let half = 0.5 * (reach[1] - reach[0]) * aside
            + wide * (1. - tilted) * edge.dot(moved.normalize_or_zero()).abs();
        let at = tail + edge * (reach[0] + reach[1]) * 0.5 + left * tilted;
        let band = Band::new([at - moved, at], half, 1., m);
        if moved.length() < WIPE + DRIFT * (1. - smoothstep(0.02, 0.4, aside)) {
            pen.wiped = Some(before);
            pen.sweep = Some(band);
            return;
        }
        pen.sweep = None;
        pen.reach = Some(reach);
        self.keep(band);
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
/// the mark before it, where that is to be filled in.
pub fn single(m: &SkiMark, sweep: DVec2) -> Band {
    let half = m.along.xz() * f64::from(m.length) * 0.5;
    let at = m.position.xz();
    let wide = f64::from(m.half_width) * m.across.xz().length();
    // Each side-slip stamp prints only the edge. Adjacent stamps fill
    // the wiped area, represented by a single broad band in the archive.
    let skid = if wipes(m) { -1. } else { drift(m) };
    Band::new([at - sweep - half, at + half], wide, skid, m)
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

/// Slices of a clean track, joined.
fn line(from: DVec2, to: DVec2, m: &SkiMark) -> Band {
    Band::new([from, to], m.half_width.into(), drift(m), m)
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

    /// The length of ski in the snow jumps with every print of a chattering skid.
    #[test]
    fn a_chattering_skid_keeps_an_even_width() {
        let mut bands = Bands::default();
        let mut marks = Vec::new();
        for i in 0..400 {
            let tail = DVec2::new(0., f64::from(i) * 0.025);
            let long = if i / 6 % 2 == 0 { 1.7 } else { 0.7 };
            marks.push(slice(tail, DVec2::X, 0.02));
            marks.push(slice(tail + DVec2::X * long * 0.5, DVec2::X, long));
        }
        bands.add(&marks);
        let wide: Vec<f32> = (bands.fresh().iter().filter(|b| b.skid == 1.))
            .map(|b| b.half_width)
            .collect();
        assert!(wide.len() > 50, "{}", wide.len());
        for pair in wide[5..].windows(2) {
            assert!((pair[0] - pair[1]).abs() < 0.12, "{pair:?}");
        }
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
            let flat = |s: f64, length| SkiMark {
                depth: [0.004; 2],
                slip: 1.5,
                ..slice(at + turned * s, turned, length)
            };
            bands.add(&[flat(-0.85, 0.04), flat(0., 1.7)]);
        }
        // Only the full-width bands, separate from the tail.
        let kept: Vec<_> = bands
            .fresh()
            .into_iter()
            .filter(|b| b.half_width > 0.06)
            .collect();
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
            // The actual contact runs for only 34 cm at the waist of the ski.
            let mark = |s: f64, length| SkiMark {
                depth: [0.004; 2],
                ..slice(at + DVec2::Y * s, DVec2::Y, length)
            };
            bands.add(&[mark(-0.8, 0.04), mark(0., 0.34)]);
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
    fn a_fast_carve_and_a_side_slip_print_different_widths() {
        // An 11 cm span including the distance since the previous mark
        // used to turn a clean cut into a broad skid.
        let m = slice(DVec2::ZERO, DVec2::X, 0.055);
        let tail = single(&m, DVec2::X * 0.055);
        assert_eq!(tail.skid, 0.);
        let skid = single(&SkiMark { slip: 2., ..m }, DVec2::X * 0.055);
        assert_eq!(skid.skid, 1.);
        let sweep = single(&SkiMark { length: 1.4, ..m }, DVec2::ZERO);
        assert_eq!(sweep.skid, -1.);
    }

    #[test]
    fn a_short_hop_between_two_skids_leaves_a_gap_in_the_archive() {
        let mut bands = Bands::default();
        for start in [0., 1.] {
            for i in 0..12 {
                let at = DVec2::X * (start + 0.04 * f64::from(i));
                bands.add(&[
                    slice(at - DVec2::Y * 0.7, DVec2::Y, 0.04),
                    slice(at, DVec2::Y, 1.4),
                ]);
            }
        }
        let wide: Vec<_> = bands
            .fresh()
            .into_iter()
            .filter(|b| b.half_width > 0.5)
            .collect();
        assert!(wide.iter().any(|b| b.at[0] < 0.45));
        assert!(wide.iter().any(|b| b.at[0] > 1.));
        for b in wide {
            assert!(
                b.at[0] + 0.5 * b.path[0] <= 0.45 || b.at[0] - 0.5 * b.path[0] >= 0.99,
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
