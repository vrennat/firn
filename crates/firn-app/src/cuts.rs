//! What skis cut into the snow, small enough to send to another game and to write
//! down with a run: where each ski was twenty times a second and how deep the snow
//! under it ended up.
//!
//! [`Recorder`] makes [`Cut`]s of a run. Two in a row make a [`Strip`], which
//! presses the same track into other snow. A strip only makes snow deeper, so the
//! order in which strips and one's own skis press does not matter for the depth.
//! All numbers are whole steps: a strip that was sent, or written down and read
//! again, is the same to the last bit.

use std::{
    cell::RefCell,
    collections::VecDeque,
    hash::{BuildHasher, RandomState},
};

use firn_sim::{
    math::{Pose, lerp, smoothstep},
    sim::Sim,
    ski::{SkiPreset, SkiShape},
    snapshot::{SKI_NODES, SkiNode, SkierMode, Snapshot},
    snow::{CELL, ContactProfile, SnowTiles},
    terrain::{Bounds, Terrain},
};
use glam::{DVec2, DVec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};

use crate::{bands::Band, ride::Ride};

/// Ticks from one cut to the next, ms.
const EVERY: u64 = 50;
/// The rest of the ski has passed when it moved this far, m, or after this long, ms.
const PASSED: f64 = 1.1;
const SETTLED: u64 = 150;
/// Cuts kept until the other side has them: ten seconds of skiing.
const KEPT: usize = 200;
/// The deepest groove of all, m.
const DEEPEST: f64 = 1.2;
/// Longest step between two cuts, m. Nobody is faster than 80 m/s.
const LONGEST: f64 = 5.;
/// Farthest that the two skis are apart, m, and most they turn between two cuts, rad.
const APART: f64 = 2.5;
const TURN: f64 = 1.6;
/// Depth in steps of 0.1 mm, slip in 0.1 m/s, pressure in 500 Pa.
const FINE: f64 = 1e-4;
const SLIP: f64 = 0.1;
const PRESS: f64 = 500.;
/// From the boot to where the depth of the front and the back is taken, m.
const END: f64 = 0.55;
/// Between points pressed along a ski, across it, and as it slides sideways, m.
const ALONG: f64 = 0.04;
const ACROSS: f64 = 0.025;
const ASIDE: f64 = 0.03;
/// Snow does not change this close to the player's own skis, m, or where they are
/// in so many seconds.
const CLEAR: f64 = 2.2;
const AHEAD: f64 = 0.15;

/// One ski in the snow at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Groove {
    /// Under the boot, world X and Z, mm.
    at: [i32; 2],
    /// Where the ski points, 65,536 steps to a turn.
    heading: u16,
    /// Of the left and right edge under the boot below the untouched snow.
    /// Negative when that edge is clear of it.
    edges: [i16; 2],
    /// How deep the snow is pressed in the end: left, middle and right of the
    /// boot, and behind and ahead of it.
    pressed: [u16; 5],
    slip: i8,
    pressure: u8,
    hardness: u8,
    /// A crust broke.
    broken: bool,
}

/// Both skis at one moment, or none in the air or in a fall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// Does not go on from the one before.
    pub fresh: bool,
    pub skis: [Option<Groove>; 2],
}

/// The way of one ski from one moment to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strip {
    pub skis: SkiPreset,
    from: Groove,
    to: Groove,
}

/// Bytes of a groove.
const GROOVE: usize = 27;

impl Groove {
    fn put(&self, out: &mut Vec<u8>) {
        self.at.iter().for_each(|v| out.extend(v.to_le_bytes()));
        out.extend(self.heading.to_le_bytes());
        self.edges.iter().for_each(|v| out.extend(v.to_le_bytes()));
        (self.pressed.iter()).for_each(|v| out.extend(v.to_le_bytes()));
        out.extend([self.slip as u8, self.pressure, self.hardness]);
    }

    fn take(from: &mut &[u8], broken: bool) -> Option<Self> {
        let (all, rest) = from.split_first_chunk::<GROOVE>()?;
        *from = rest;
        let two = |i: usize| [all[i], all[i + 1]];
        let four = |i: usize| [all[i], all[i + 1], all[i + 2], all[i + 3]];
        Some(Self {
            at: [i32::from_le_bytes(four(0)), i32::from_le_bytes(four(4))],
            heading: u16::from_le_bytes(two(8)),
            edges: [10, 12].map(|i| i16::from_le_bytes(two(i))),
            pressed: [14, 16, 18, 20, 22].map(|i| u16::from_le_bytes(two(i))),
            slip: all[24] as i8,
            pressure: all[25],
            hardness: all[26],
            broken,
        })
    }

    pub fn at(&self) -> DVec2 {
        DVec2::new(self.at[0].into(), self.at[1].into()) * 1e-3
    }

    fn heading(&self) -> f64 {
        f64::from(self.heading) / 65_536. * std::f64::consts::TAU
    }

    /// The snow here gives way to a ski only so far.
    fn hold(&mut self, hill: &dyn Terrain) {
        let most = (deepest(hill, self.at()) / FINE) as u16;
        self.pressed = self.pressed.map(|v| v.min(most));
        self.edges = self.edges.map(|v| v.min(most.min(i16::MAX as u16) as i16));
    }
}

/// The deepest that a ski gets in the cells around a track. Asking the hill takes far
/// longer than pressing a cell, and most are met again.
struct Limits<'a> {
    hill: &'a dyn Terrain,
    map: Bounds,
    known: Vec<(i32, i32, f64)>,
}

impl<'a> Limits<'a> {
    /// Cells known at once, along each side: more than a ski is long.
    const SIDE: i32 = 64;

    fn new(hill: &'a dyn Terrain) -> Self {
        let none = (i32::MIN, i32::MIN, 0.);
        Self {
            hill,
            map: hill.bounds(),
            known: vec![none; (Self::SIDE * Self::SIDE) as usize],
        }
    }

    /// Whether the cell around `p` is on the map, by its middle.
    fn inside(&self, p: DVec2) -> bool {
        let middle = ((p / CELL).floor() + 0.5) * CELL;
        self.map.contains(middle.x, middle.y)
    }

    /// For the cell around `p`, in its middle.
    fn at(&mut self, p: DVec2) -> f64 {
        let cell = (p / CELL).floor();
        let (x, z) = (cell.x as i32, cell.y as i32);
        let i = z.rem_euclid(Self::SIDE) * Self::SIDE + x.rem_euclid(Self::SIDE);
        let known = &mut self.known[i as usize];
        if (known.0, known.1) != (x, z) {
            *known = (x, z, deepest(self.hill, (cell + 0.5) * CELL));
        }
        known.2
    }
}

/// The deepest that a ski gets here, m: twice as deep as under a skier who stands
/// on the edge of one ski in a hard turn, and never to the ground.
fn deepest(hill: &dyn Terrain, at: DVec2) -> f64 {
    // A new one takes far longer to make than to fill.
    thread_local! {
        static SNOW: RefCell<ContactProfile> = RefCell::default();
    }
    SNOW.with_borrow_mut(|snow| {
        hill.profile(at.x, at.y, snow);
        (2. * snow.depth_at(HARDEST) + 0.02)
            .min(snow.depth)
            .min(DEEPEST)
    })
}
const HARDEST: f64 = 60_000.;

impl Cut {
    /// Most bytes it takes.
    pub const MOST: usize = 1 + 2 * GROOVE;

    pub fn put(&self, out: &mut Vec<u8>) {
        let bit = |i: usize| self.skis[i].map_or(0, |g| 1 << i | u8::from(g.broken) << (2 + i));
        out.push(bit(0) | bit(1) | u8::from(self.fresh) << 4);
        self.skis.iter().flatten().for_each(|g| g.put(out));
    }

    /// Reads the next one and moves on.
    pub fn take(from: &mut &[u8]) -> Option<Self> {
        let (&bits, rest) = from.split_first()?;
        *from = rest;
        if bits >> 5 != 0 {
            return None;
        }
        let mut skis = [None; 2];
        for (i, ski) in skis.iter_mut().enumerate() {
            if bits >> i & 1 == 1 {
                *ski = Some(Groove::take(from, bits >> (2 + i) & 1 == 1)?);
            }
        }
        let fresh = bits >> 4 & 1 == 1;
        Some(Self { fresh, skis })
    }

    /// Where it is, if anywhere.
    #[cfg(test)]
    pub fn at(&self) -> Option<DVec2> {
        self.skis.iter().flatten().next().map(Groove::at)
    }

    /// Leaves out skis outside of the map, and the second one if it is not beside the
    /// first.
    pub fn fit(&mut self, map: &Bounds) {
        for ski in &mut self.skis {
            *ski = ski.filter(|g| map.contains(g.at().x, g.at().y));
        }
        if let [Some(a), Some(b)] = self.skis
            && a.at().distance(b.at()) > APART
        {
            self.skis[1] = None;
        }
    }

    /// Makes what came from elsewhere into something that skis can do on this hill.
    pub fn hold(&mut self, hill: &dyn Terrain) {
        self.fit(&hill.bounds());
        self.skis.iter_mut().flatten().for_each(|g| g.hold(hill));
    }

    /// The way of both skis since the cut `before`. A ski that was not in the snow
    /// then, or could not have come so far, starts where it is.
    pub fn since(self, before: Option<Self>, skis: SkiPreset) -> impl Iterator<Item = Strip> {
        let before = before.filter(|_| !self.fresh);
        (0..2).filter_map(move |i| {
            let to = self.skis[i]?;
            let from = before.and_then(|b| b.skis[i]);
            let strip = |from| Strip { skis, from, to };
            Some(from.map(strip).filter(Strip::goes).unwrap_or(strip(to)))
        })
    }
}

/// A turn by `by` from X to Z.
fn turned(v: DVec2, by: f64) -> DVec2 {
    DVec2::from_angle(by).rotate(v)
}

impl Strip {
    /// As text, for a run log.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn code(&self) -> String {
        let mut bytes =
            vec![self.skis as u8 | u8::from(self.from.broken) << 4 | u8::from(self.to.broken) << 5];
        self.from.put(&mut bytes);
        self.to.put(&mut bytes);
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn from_code(code: &str) -> Option<Self> {
        if code.len() != 2 * (1 + 2 * GROOVE) || !code.is_ascii() {
            return None;
        }
        let bytes = (0..code.len() / 2).map(|i| u8::from_str_radix(&code[2 * i..2 * i + 2], 16));
        let bytes: Vec<u8> = bytes.collect::<Result<_, _>>().ok()?;
        let (bits, mut rest) = (bytes[0], &bytes[1..]);
        let strip = Self {
            skis: *SkiPreset::ALL.get(usize::from(bits & 15))?,
            from: Groove::take(&mut rest, bits >> 4 & 1 == 1)?,
            to: Groove::take(&mut rest, bits >> 5 & 1 == 1)?,
        };
        strip.sound().then_some(strip)
    }

    /// Whether a ski can go from one end to the other between two cuts.
    fn goes(&self) -> bool {
        self.from.at().distance(self.to.at()) < LONGEST && self.turn().abs() < TURN
    }

    /// Whether this can come from [`Cut::since`]. What was read from a file may not.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn sound(&self) -> bool {
        let most = (DEEPEST / FINE) as u16;
        let held = |g: &Groove| {
            g.pressed.iter().all(|v| *v <= most) && g.edges.iter().all(|v| *v <= most as i16)
        };
        self.goes() && held(&self.from) && held(&self.to)
    }

    /// Turn of the ski on the way, radians.
    fn turn(&self) -> f64 {
        f64::from(self.to.heading.wrapping_sub(self.from.heading) as i16) / 65_536.
            * std::f64::consts::TAU
    }

    /// Where the middle of the ski is and where it points, `t` of the way along.
    fn along(&self, t: f64) -> (DVec2, f64) {
        let (a, b, turn) = (self.from.at(), self.to.at(), self.turn());
        let way = b - a;
        // A ski that runs goes where it points, so its way bends as it turns.
        let forward = DVec2::from_angle(self.from.heading() + 0.5 * turn);
        let runs = forward.dot(way.normalize_or_zero()).powi(4);
        let bend = 0.5 * turn.clamp(-1., 1.) * runs;
        let (from, to) = (turned(way, -bend), turned(way, bend));
        let (t2, t3) = (t * t, t * t * t);
        let at = a + way * (3. * t2 - 2. * t3) + from * (t3 - 2. * t2 + t) + to * (t3 - t2);
        (at, self.from.heading() + turn * t)
    }

    /// How far the ski moved sideways at its worst end, m.
    fn aside(&self) -> f64 {
        let way = self.to.at() - self.from.at();
        let turn = self.turn();
        let forward = DVec2::from_angle(self.from.heading() + 0.5 * turn);
        // A carving ski turns too, but its ends follow in the same groove.
        let carved = (way.dot(forward) * turn * 0.5).abs().min(0.05);
        (forward.perp_dot(way).abs() + 0.6 * turn.abs() - carved).max(0.)
    }

    /// Whether snow would change under a skier at `at` who moves at `velocity`.
    pub fn under(&self, at: DVec3, velocity: DVec3) -> bool {
        let (a, b) = (self.from.at(), self.to.at());
        let (p, q) = (at.xz(), (at + velocity * AHEAD).xz());
        // The nearest of a few points is near enough for a margin of a metre.
        (0..=4).any(|i| {
            let own = p.lerp(q, f64::from(i) / 4.);
            let way = b - a;
            let t = (own - a).dot(way) / way.length_squared().max(1e-9);
            own.distance(a + way * t.clamp(0., 1.)) < CLEAR
        })
    }

    /// How often the whole ski is pressed on the way. The work grows with it.
    pub fn steps(&self) -> u32 {
        let way = self.to.at().distance(self.from.at());
        (self.aside() / ASIDE).max(way / 0.5).ceil().max(1.) as u32
    }

    /// Presses the track into the snow of `hill`: only on the map, and nowhere
    /// deeper than skis get there. Both count for each cell.
    pub fn press(&self, tiles: &mut SnowTiles, hill: &dyn Terrain) {
        let mut limits = Limits::new(hill);
        let shape = SkiShape::preset(self.skis);
        let (back, front) = (-shape.tail(), shape.tip());
        let way = self.to.at().distance(self.from.at());
        let steps = self.steps();
        let points = ((back + front) / ALONG).ceil() as u32;
        // How much the groove of a carving ski bends away from a straight line.
        let bend = if self.aside() < 0.05 && way > 0.1 {
            (self.turn() / way).clamp(-0.2, 0.2)
        } else {
            0.
        };
        let scraped = |g: &Groove| (f64::from(g.slip).abs() * SLIP * 0.25 + 0.15).min(1.);
        let broken = self.from.broken || self.to.broken;
        for step in 0..=steps {
            let t = f64::from(step) / f64::from(steps);
            let (at, heading) = self.along(t);
            let forward = DVec2::from_angle(heading);
            let left = DVec2::new(forward.y, -forward.x);
            let mix = |f: &dyn Fn(&Groove) -> f64| f(&self.from) * (1. - t) + f(&self.to) * t;
            let depth: [f64; 5] = std::array::from_fn(|i| mix(&|g| f64::from(g.pressed[i]) * FINE));
            let scraped = mix(&scraped) as f32;
            for i in 0..=points {
                let s = -back + (back + front) * f64::from(i) / f64::from(points);
                let half = shape.half_width(s);
                let middle = at + forward * s - left * (0.5 * bend * s * s);
                let end = depth[if s < 0. { 3 } else { 4 }];
                // Deep snow also feels the ends of the ski, which curve up.
                let from = if s < 0. {
                    -shape.rise_from_tail
                } else {
                    shape.rise_from_tip
                };
                let rise = if s.abs() > from.abs() {
                    shape.base(s) - shape.base(from)
                } else {
                    0.
                };
                let out = (s.abs() / END).min(1.);
                let level = depth[1] + (end - depth[1]) * out - rise;
                // The round end of a tail has no width.
                let across = (2. * half / ACROSS).ceil().max(1.) as u32;
                for j in 0..=across {
                    let u = 1. - 2. * f64::from(j) / f64::from(across);
                    let tilt = if u > 0. { depth[0] } else { depth[2] } - depth[1];
                    let deep = (level + tilt * u.abs()) as f32;
                    let p = middle + left * (half * u);
                    if deep <= 0. || !limits.inside(p) {
                        continue;
                    }
                    tiles.edit(p.x, p.y, |c| {
                        // Snow that is as deep already does not get deeper.
                        let deep = if deep > c.packed {
                            deep.min(limits.at(p) as f32)
                        } else {
                            deep
                        };
                        if deep <= 0. {
                            return;
                        }
                        c.packed = c.packed.max(deep);
                        c.loose = c.loose.min((c.packed - deep).max(0.));
                        c.scraped = c.scraped.max(scraped);
                        c.broken |= broken;
                    });
                }
            }
        }
    }

    /// The same track as lines for the fine maps of the renderer.
    pub fn bands(&self) -> impl Iterator<Item = Band> {
        let shape = SkiShape::preset(self.skis);
        let half = shape.half_width(0.);
        let reach = 0.5 * (shape.rise_from_tail + shape.rise_from_tip);
        let middle = 0.5 * (shape.rise_from_tip - shape.rise_from_tail);
        let strip = *self;
        let way = self.to.at().distance(self.from.at());
        // A whole 50 ms sample of a turn can cover a metre. Its chord
        // alone would widen the print in one square step. Each end tells
        // us the actual lateral speed. Interpolate it through the turn,
        // adding more slices only where the width changes quickly.
        let ratio = SLIP * (EVERY as f64 / 1000.) / way.max(0.12);
        let slip = [self.from, self.to].map(|g| (f64::from(g.slip) * ratio).clamp(-1., 1.));
        let change = (slip[1] - slip[0]).abs() * reach;
        // The load sits on the lower edge. If the sides trade places,
        // interpolating their heights independently can lift BOTH edges
        // into the air. Carry the depth and roll separately.
        let roll =
            [self.from, self.to].map(|g| (f64::from(g.edges[0]) - f64::from(g.edges[1])) * FINE);
        let transfer = f64::from(crate::bands::FLAT) * (2. * half);
        let rolling = roll[0].min(roll[1]) < transfer && roll[0].max(roll[1]) > -transfer;
        let sweep = if rolling {
            (roll[1] - roll[0]).abs() / (2. * half * 0.012)
        } else {
            0.
        };
        let pieces = if way < 0.01 {
            0
        } else {
            (way / 0.3)
                .max(self.turn().abs() / 0.15)
                .max(change / 0.027)
                .max(sweep)
                .ceil()
                .min(24.) as u32
        };
        (0..pieces).map(move |i| {
            let t = |i: u32| f64::from(i) / f64::from(pieces);
            let (a, from) = strip.along(t(i));
            let (b, to) = strip.along(t(i + 1));
            let forward = DVec2::from_angle(0.5 * (from + to));
            let path = b - a;
            let share = t(i) + 0.5 / f64::from(pieces);
            // Bound the estimate with the observed movement. A late or
            // missing network cut must still show a slide, and a ski
            // turning in place cannot lay a full-width stripe.
            let geom = forward.perp_dot(path.normalize_or_zero()).abs();
            let measured = lerp(slip[0], slip[1], share).abs();
            let aside = measured.clamp((geom - 0.24).max(0.), (geom + 0.24).min(1.));
            let skid = smoothstep(0.035, 0.205, aside);
            let half = half + (reach - half).max(0.) * aside * skid;
            let shift = forward * (middle * skid);
            let mix = |f: &dyn Fn(&Groove) -> f64| {
                (f(&strip.from) * (1. - share) + f(&strip.to) * share) as f32
            };
            // Depths are for the left of the ski, and the band has a left of its own.
            let deep = mix(&|g| f64::from(g.edges[0].max(g.edges[1])) * FINE);
            let mut tilt = lerp(roll[0], roll[1], share) as f32;
            if path.dot(forward) < 0. {
                tilt = -tilt;
            }
            let depth = [deep + tilt.min(0.), deep - tilt.max(0.)];
            Band {
                weather: 0.,
                at: ((a + b) * 0.5 + shift).as_vec2().to_array(),
                path: path.as_vec2().to_array(),
                half_width: half as f32,
                depth,
                skid: skid as f32,
                pressure: mix(&|g| f64::from(g.pressure) * PRESS),
                hardness: mix(&|g| f64::from(g.hardness) / 255.),
            }
        })
    }
}

/// A cut that waits until the ski has passed, to see how deep the snow is then.
struct Draft {
    tick: u64,
    cut: Cut,
    /// Deepest that this ski itself pressed, m. What is deeper is an older track.
    own: [f64; 2],
}

/// Writes down what the player's own skis cut, since the snow was last fresh.
#[derive(Default)]
pub struct Recorder {
    /// Another number whenever it starts anew, unlike that of any other game.
    /// Never 0.
    pub log: u32,
    pub cuts: VecDeque<Cut>,
    /// How many came before those and are forgotten.
    pub gone: u32,
    drafts: VecDeque<Draft>,
    snow: Option<u64>,
    start: u64,
    last: Option<(u64, Cut)>,
    /// Until the skis are somewhere again.
    fresh: bool,
}

impl Recorder {
    /// How many there were in all.
    pub fn end(&self) -> u32 {
        self.gone + self.cuts.len() as u32
    }

    /// Call after every frame of a run. `jumped` tells that the skier was put
    /// somewhere else in it.
    pub fn look(&mut self, ride: &Ride, jumped: bool) {
        let Some(sim) = ride.sim() else { return };
        self.observe(sim, &*ride.hill, ride.start().0, ride.snow_age(), jumped);
    }

    /// Both an offline skier and a network peer leave the cut their
    /// physics solver actually made, once the tail has cleared it.
    pub(crate) fn observe(
        &mut self,
        sim: &Sim,
        hill: &dyn Terrain,
        start: u64,
        snow: u64,
        jumped: bool,
    ) {
        let s = sim.snapshot();
        if self.snow != Some(snow) {
            *self = Self {
                log: (RandomState::new().hash_one(self.log) as u32).max(1),
                snow: Some(snow),
                start,
                fresh: true,
                ..Self::default()
            };
        }
        let back = self.last.is_some_and(|(tick, _)| tick > s.tick);
        if start != self.start || jumped || back {
            self.start = start;
            self.fresh = true;
            self.last = None;
            self.settle(&sim.tiles, u64::MAX, None, sim.setup.ski);
        }
        self.settle(&sim.tiles, s.tick, Some(s), sim.setup.ski);
        if self.last.is_some_and(|(tick, _)| s.tick < tick + EVERY) {
            return;
        }
        let (skis, own) = draw(sim, hill);
        let mut cut = Cut {
            fresh: self.fresh,
            skis,
        };
        let nothing = [None; 2];
        let same = |(_, old): &(u64, Cut)| {
            (0..2).all(|i| match (&old.skis[i], &cut.skis[i]) {
                (Some(a), Some(b)) => {
                    let turn = a.heading.wrapping_sub(b.heading) as i16;
                    a.at().distance(b.at()) < 0.02 && turn.unsigned_abs() < 180
                }
                (a, b) => a.is_none() && b.is_none(),
            })
        };
        if self.last.as_ref().is_some_and(same) || self.last.is_none() && skis == nothing {
            return;
        }
        // Something that lasts, not a line from where the skis hopped off.
        if self.last.is_none() {
            cut.fresh = true;
        }
        self.fresh = false;
        self.last = Some((s.tick, cut));
        let tick = s.tick;
        self.drafts.push_back(Draft { tick, cut, own });
    }

    fn settle(&mut self, tiles: &SnowTiles, now: u64, s: Option<&Snapshot>, skis: SkiPreset) {
        while let Some(draft) = self.drafts.front() {
            let left = |i: usize| {
                let Some(groove) = &draft.cut.skis[i] else {
                    return true;
                };
                s.is_none_or(|s| s.skis[i].pose.p.xz().distance(groove.at()) > PASSED)
            };
            if now < draft.tick.saturating_add(SETTLED) && !(left(0) && left(1)) {
                return;
            }
            let mut cut = draft.cut;
            for (groove, own) in cut.skis.iter_mut().zip(draft.own) {
                if let Some(groove) = groove {
                    read(groove, tiles, own, skis);
                }
            }
            self.drafts.pop_front();
            if self.cuts.len() >= KEPT {
                self.cuts.pop_front();
                self.gone += 1;
            }
            self.cuts.push_back(cut);
        }
    }
}

/// Where the skis are now, and how deep each is.
fn draw(sim: &Sim, hill: &dyn Terrain) -> ([Option<Groove>; 2], [f64; 2]) {
    let s = sim.snapshot();
    let mut out = ([None; 2], [0.; 2]);
    if s.mode == SkierMode::Crashed {
        return out;
    }
    let shape = SkiShape::preset(sim.setup.ski);
    for (i, ski) in s.skis.iter().enumerate().filter(|(_, k)| k.attached) {
        let real = ski.pose;
        let SkiNode { height, twist, .. } = ski.nodes[SKI_NODES / 2];
        let edge = |pose: &Pose, side: f64| {
            let half = shape.half_width(0.);
            let across = DVec3::new(1., twist, 0.).normalize();
            let p = pose.point(DVec3::Y * height + across * (side * half));
            let (at, normal) = hill.touch(p);
            (at - p).dot(normal)
        };
        let edges = [edge(&real, 1.), edge(&real, -1.)];
        let deep = edges[0].max(edges[1]);
        if deep <= 0. && ski.load <= 0. {
            continue;
        }
        let forward = real.forward().xz();
        let turn = forward.y.atan2(forward.x) / std::f64::consts::TAU;
        let at = real.point(DVec3::Y * height).xz() * 1e3;
        out.1[i] = deep.max(ski.sinkage).max(0.);
        out.0[i] = Some(Groove {
            at: [at.x.round() as i32, at.y.round() as i32],
            heading: ((turn * 65_536.).round() as i64 & 0xffff) as u16,
            edges: edges.map(|v| (v / FINE).round() as i16),
            pressed: [0; 5],
            slip: (ski.slip_speed / SLIP).round() as i8,
            pressure: (ski.load / (shape.area() * 0.7) / PRESS).round() as u8,
            hardness: (ski.hardness * 255.).round() as u8,
            broken: false,
        });
    }
    out
}

/// Reads how deep the snow was left.
fn read(groove: &mut Groove, tiles: &SnowTiles, own: f64, skis: SkiPreset) {
    let half = SkiShape::preset(skis).half_width(0.);
    let forward = DVec2::from_angle(groove.heading());
    let left = DVec2::new(forward.y, -forward.x);
    // Deeper than this and it is an older track that crosses here. The other game
    // has that one already.
    let most = (own * 1.15 + 0.004) as f32;
    let points = [
        left * half,
        DVec2::ZERO,
        -left * half,
        forward * -END,
        forward * END,
    ];
    let at = groove.at();
    for (pressed, by) in groove.pressed.iter_mut().zip(points) {
        let p = at + by;
        let cell = tiles.cell(p.x, p.y);
        // On ice a loaded edge can barely score the surface. Reserve zero
        // for untouched cells so these marks survive quantization.
        let depth = f64::from(cell.packed.min(most));
        *pressed = if depth > 0. {
            (depth / FINE).round().max(1.) as u16
        } else {
            0
        };
        groove.broken |= cell.broken;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod tests;
