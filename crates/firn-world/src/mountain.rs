//! What the mountain is made from: a file in `data/mountains`. `docs/mountains.md`
//! explains it.
use crate::course::{self, Course};
use crate::generate::{Entry, Jump, Relief, Run, Stamp};
use crate::rails::Placed;
use crate::sample::{Sample, sample};
use crate::scenery::Scenery;
use firn_sim::math::{hypot, lerp};
use firn_sim::transition::{self, Shapes};
use serde::Deserialize;
use std::sync::{Arc, LazyLock};

/// The mountain of the game. Its files in `data/mountains` have this name.
pub const HOME: &str = "alderhorn";
const TEXT: &str = include_str!("../../../data/mountains/alderhorn.ron");
const HEIGHTS: &[u8] = include_bytes!("../../../data/mountains/alderhorn.heights");
const KEY: u64 = key(TEXT, HEIGHTS);

pub fn home() -> &'static Arc<Mountain> {
    static HILL: LazyLock<Arc<Mountain>> = LazyLock::new(|| {
        // Browsers load finished worlds and never build one.
        let heights = if cfg!(target_arch = "wasm32") {
            &[]
        } else {
            HEIGHTS
        };
        match Mountain::read(HOME, TEXT, heights, KEY) {
            Ok(m) => Arc::new(m),
            Err(e) => panic!("data/mountains/{HOME}.ron: {e}"),
        }
    });
    &HILL
}

/// The mountain with this id. The Test Hill has none.
pub fn mountain(id: &str) -> Option<&'static Arc<Mountain>> {
    (id == HOME).then(home)
}

/// Stands for everything a built world depends on, so that a saved copy made from
/// older data or by an older builder is not used. It covers the source of the
/// builder: nobody has to remember to raise a version.
const fn key(text: &str, heights: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    let parts: &[&[u8]] = &[
        include_bytes!("generate.rs"),
        include_bytes!("generate/freefall.rs"),
        include_bytes!("generate/kilometre.rs"),
        include_bytes!("generate/wishbone.rs"),
        include_bytes!("generate/switchyard.rs"),
        include_bytes!("mountain.rs"),
        include_bytes!("maps.rs"),
        include_bytes!("sample.rs"),
        include_bytes!("cache.rs"),
        include_bytes!("../../firn-sim/src/transition.rs"),
        include_bytes!("shapes.rs"),
        include_bytes!("scenery/granite.rs"),
        include_bytes!("scenery/outcrop.rs"),
        include_bytes!("scenery/rocks.rs"),
        include_bytes!("rails/mod.rs"),
        text.as_bytes(),
        heights,
    ];
    let mut i = 0;
    while i < parts.len() {
        // Eight bytes at a time, as the compiler runs this.
        let (words, rest) = parts[i].as_chunks::<8>();
        let mut k = 0;
        while k < words.len() {
            hash = mix(hash, u64::from_le_bytes(words[k]));
            k += 1;
        }
        k = 0;
        while k < rest.len() {
            hash = mix(hash, rest[k] as u64);
            k += 1;
        }
        i += 1;
    }
    hash
}
const fn mix(hash: u64, word: u64) -> u64 {
    let hash = (hash ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    hash ^ hash >> 32
}

/// One place to ski, as its file describes it. Positions are metres east and
/// south of the north-west corner, heights are metres above the sea.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mountain {
    /// Name of its files. Settings and run logs know the place by this.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// One line about its character.
    pub about: String,
    /// Length of each side of the square, m.
    pub size: usize,
    /// Lowest and highest ground.
    pub heights: (f64, f64),
    pub seed: u64,
    /// Degrees added to the compass bearing of the sun, all day long. With 0 it
    /// stands over the south at noon, with 180 it shines from behind the ridge.
    #[serde(default)]
    pub sun: f64,
    pub(crate) trees: Trees,
    /// Strength of the invented detail.
    pub(crate) relief: Relief,
    pub drops: Vec<Descent>,
    /// Shared meeting points. Several nearby lift platforms can belong to one.
    #[serde(default)]
    pub stations: Vec<Station>,
    /// Shaped ways without a start of their own, such as a branch that leaves a
    /// line and joins another.
    #[serde(default)]
    pub(crate) ways: Vec<Way>,
    #[serde(default)]
    pub(crate) jumps: Vec<Jump>,
    #[serde(default)]
    pub stamps: Vec<Stamp>,
    /// Rails, boxes and logs to slide on.
    #[serde(default)]
    pub rails: Vec<Placed>,
    /// Pipes, bowls, quarterpipes and hips: curved walls that are too steep and
    /// too crisp for the grid. They are laid over it.
    #[serde(default)]
    pub(crate) shapes: Vec<transition::Plan>,
    #[serde(skip)]
    pub(crate) curved: Shapes,
    /// Race courses. They stand on the finished ground and do not change it.
    #[serde(default, rename = "courses")]
    pub(crate) plans: Vec<course::Plan>,
    #[serde(skip)]
    pub courses: Vec<Course>,
    /// What stands on it besides the forest and loose rocks.
    #[serde(default)]
    pub scenery: Scenery,
    #[serde(skip)]
    pub(crate) stored: Vec<f32>,
    #[serde(skip)]
    pub(crate) key: u64,
}

/// Where skiers can meet, and which runs they can reach by boarding here.
/// The physical ropes still decide whether a skier can actually board.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub name: String,
    pub at: (f64, f64),
    pub departures: Vec<usize>,
}

/// Somewhere to start from and the way down from there.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Descent {
    pub name: String,
    /// One line about it.
    pub note: String,
    pub at: (f64, f64),
    /// Compass bearing the skier looks in at the start, degrees. Straight down the
    /// hill if left out.
    #[serde(default)]
    pub facing: Option<f64>,
    /// Corners of the suggested line after the start, in any direction.
    pub line: Vec<(f64, f64)>,
    /// The terrain park can be one part of a larger mountain.
    #[serde(default)]
    pub freestyle: bool,
    /// Suggested line through existing terrain, with no new clearing or grading.
    #[serde(default)]
    pub(crate) itinerary: bool,
    #[serde(default)]
    pub(crate) entry: Option<Entry>,
    #[serde(default)]
    pub(crate) run: Option<Run>,
}

impl Descent {
    /// Grooming can follow a shaped entry or a cut run.
    pub fn is_groomed(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.groomed)
            || groomed(self.run.as_ref())
            || crate::generate::kilometre::is_drop(self)
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Way {
    pub path: Vec<(f64, f64)>,
    pub run: Run,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trees {
    /// Forest is full below this height, and there is none above the other, m.
    pub full: f64,
    pub none: f64,
    #[serde(default = "one")]
    pub density: f64,
    /// Going south the forest thins out between these, m.
    #[serde(default)]
    pub south: Option<(f64, f64)>,
}
fn one() -> f64 {
    1.
}

/// Height of the valley that the weather, the air and the far ranges are made for, m.
pub const VALLEY: f64 = 1642.;

/// Metres between the posts of the grid that the land starts from.
pub(crate) const POST: usize = 8;

impl Mountain {
    /// What the browser build calls the built world. The name changes with the
    /// contents, so that browsers can keep it.
    pub fn web_file(&self) -> String {
        format!("{}-{:016x}.bin", self.id, self.key)
    }
    /// Reads a place that is not part of the game. `heights` is a square of posts,
    /// little-endian `u16` between the lowest and the highest ground.
    pub fn parse(id: &str, text: &str, heights: &[u8]) -> Result<Self, String> {
        let m = Self::read(id, text, heights, key(text, heights))?;
        m.check_stored()?;
        Ok(m)
    }
    fn read(id: &str, text: &str, heights: &[u8], key: u64) -> Result<Self, String> {
        let mut m: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        m.id = id.into();
        m.key = key;
        m.check()?;
        m.curved = Shapes::new(&m.shapes)?;
        m.courses = course::build(&m)?;
        let (low, high) = m.heights;
        let posts = heights.as_chunks::<2>().0.iter();
        let height = |b: &[u8; 2]| lerp(low, high, f64::from(u16::from_le_bytes(*b)) / 65535.);
        m.stored = posts.map(|b| height(b) as f32).collect();
        Ok(m)
    }
    /// Only where worlds are built: a browser has no stored heights.
    pub(crate) fn check_stored(&self) -> Result<(), String> {
        let posts = self.stored.len();
        let side = posts.isqrt();
        if side >= 2 && side * side == posts {
            return Ok(());
        }
        Err(format!(
            "{}.heights has {posts} posts, which is not a square of them",
            self.id
        ))
    }
    /// The stored heights at `side` posts along each side, whatever their number
    /// in the file.
    pub(crate) fn stored(&self, side: usize) -> Vec<f32> {
        let given = self.stored.len().isqrt();
        if given == side {
            return self.stored.clone();
        }
        let grid: Vec<_> = (self.stored.iter())
            .map(|&y| Sample { y, amplitude: 0. })
            .collect();
        // `sample` counts in posts 2 m apart.
        let step = 2. * (given - 1) as f64 / (side - 1) as f64;
        (0..side * side)
            .map(|k| {
                let (x, z) = ((k % side) as f64 * step, (k / side) as f64 * step);
                sample(&grid, given, x, z).height as f32
            })
            .collect()
    }
    fn check(&self) -> Result<(), String> {
        let side = self.size as f64;
        let inside = |&(x, z): &(f64, f64)| (0. ..=side).contains(&x) && (0. ..=side).contains(&z);
        let fail = |what: String| Err(what);
        // The land drawn around a place leaves room for no more than this.
        if !(320..=5376).contains(&self.size) || !self.size.is_multiple_of(32) {
            return fail("size must be a multiple of 32 between 320 and 5376".into());
        }
        let (low, high) = self.heights;
        if !(-400.0..high).contains(&low) || high > 8900. {
            return fail("heights must be (lowest, highest)".into());
        }
        if self.name.is_empty() || self.about.is_empty() || !self.sun.is_finite() {
            return fail("needs a name, a line about it and a sun".into());
        }
        if self.trees.full >= self.trees.none || !(0. ..=2.).contains(&self.trees.density) {
            return fail("trees must be full below the height where there are none".into());
        }
        if self.drops.is_empty() {
            return fail("needs a drop".into());
        }
        let mut served = vec![false; self.drops.len()];
        for station in &self.stations {
            if station.name.trim().is_empty()
                || !inside(&station.at)
                || station.departures.is_empty()
            {
                return fail("a lift station needs a name, a location and departures".into());
            }
            for &i in &station.departures {
                if i >= served.len() || served[i] {
                    return fail(format!(
                        "invalid or duplicate departure {i} at {}",
                        station.name
                    ));
                }
                served[i] = true;
            }
        }
        for d in &self.drops {
            if d.itinerary && (d.run.is_some() || d.entry.is_some()) {
                return fail(format!("itinerary \"{}\" cannot reshape the hill", d.name));
            }
            let mut line = std::iter::once(&d.at).chain(&d.line);
            let ends = d.line.iter().zip(line.clone());
            let bad = |e: &Entry| {
                e.width <= 0.
                    || !rising(&e.profile)
                    || e.profile[0].0 >= 0.
                    || e.profile[e.profile.len() - 2].0 <= 0.
            };
            if d.name.is_empty()
                || d.line.is_empty()
                || !line.all(inside)
                || ends.into_iter().any(|(a, b)| a == b)
                || d.entry.as_ref().is_some_and(bad)
                || d.run.is_some_and(|r| !r.fits())
            {
                return fail(format!(
                    "drop \"{}\" is not a way down inside the map",
                    d.name
                ));
            }
        }
        for way in &self.ways {
            let joined = way.path.windows(2).all(|p| p[0] != p[1]);
            if way.path.len() < 2 || !way.path.iter().all(inside) || !joined || !way.run.fits() {
                return fail(format!("way {:?} leaves the map", way.path));
            }
        }
        for r in &self.rails {
            if !inside(&r.at) || !crate::rails::sound(&r.rail) {
                return fail(format!("rail \"{}\" does not fit", r.rail.name));
            }
        }
        for j in &self.jumps {
            let sizes = [j.width, j.height, j.ramp];
            if j.line >= self.drops.len()
                || j.at + 2 >= self.route(j.line).count()
                || sizes.iter().any(|v| *v <= 0. || !v.is_finite())
                || !j.side.is_finite()
            {
                return fail(format!("{j:?} is not beside a line"));
            }
        }
        let lengths: Vec<_> = (0..self.drops.len())
            .map(|i| self.route(i).count())
            .collect();
        self.scenery.check(&lengths, side)
    }

    /// How much higher the valley lies than `VALLEY`, m. The weather, the air and
    /// the far ranges move along with it.
    pub fn lift(&self) -> f64 {
        self.heights.0 - VALLEY
    }
    /// Height above which no tree grows, m.
    pub fn tree_line(&self) -> f64 {
        self.trees.none
    }
    /// Which way the groomer went past here, as a unit (x, z).
    pub fn grain(&self, x: f64, z: f64) -> (f64, f64) {
        let mut best = (f64::MAX, (0., 1.));
        let drops = self.drops.iter().filter(|d| d.is_groomed());
        let ways = self.ways.iter().filter(|w| groomed(Some(&w.run)));
        let first = drops.clone().map(|d| (d.at, d.line[0]));
        let lines = drops.map(|d| &d.line).chain(ways.map(|w| &w.path));
        for (a, b) in first.chain(lines.flat_map(|l| l.windows(2).map(|p| (p[0], p[1])))) {
            let (dx, dz) = (b.0 - a.0, b.1 - a.1);
            let length = hypot(dx, dz);
            let t = ((x - a.0) * dx + (z - a.1) * dz) / (length * length);
            let t = t.clamp(0., 1.);
            let off = hypot(a.0 + t * dx - x, a.1 + t * dz - z);
            if off < best.0 {
                best = (off, (dx / length, dz / length));
            }
        }
        best.1
    }
    /// The line from a drop at roughly metre intervals, without the start.
    pub fn route(&self, index: usize) -> impl Iterator<Item = (f64, f64)> + '_ {
        let drop = &self.drops[index];
        metres(drop.at, &drop.line)
    }
    /// Branches between named runs, in metres east and south.
    pub fn connections(&self) -> impl Iterator<Item = &[(f64, f64)]> {
        let ways = self.ways.iter().map(|way| way.path.as_slice());
        #[cfg(not(target_arch = "wasm32"))]
        let ways = ways.chain(
            (self.id == crate::horseshoe::ID && self.drops.iter().any(|d| d.name == "The Flats"))
                .then_some([
                    crate::horseshoe::link::LINE,
                    crate::horseshoe::west::CROWBAR,
                ])
                .into_iter()
                .flatten(),
        );
        ways
    }

    pub fn jumps(&self) -> &[Jump] {
        &self.jumps
    }
    /// The middle of the lip and the direction a skier takes it in, as (x, z).
    pub fn lip(&self, jump: &Jump) -> ((f64, f64), (f64, f64)) {
        let from = jump.at.saturating_sub(20);
        let part: Vec<_> = self.route(jump.line).skip(from).take(41).collect();
        let (a, b) = (part[0], part[part.len() - 1]);
        let (x, z) = part[jump.at - from];
        // The lanes bend between features. On the park bench the survey,
        // flags and dye share the east-facing rows of the two-metre grid.
        if self.id == "horseshoe" && self.drops[jump.line].name.starts_with("Switchyard ") {
            let post = |p: f64| (p * 0.5).round() * 2.;
            return ((post(x), post(z - jump.side)), (1., 0.));
        }
        let length = hypot(b.0 - a.0, b.1 - a.1);
        let (dx, dz) = ((b.0 - a.0) / length, (b.1 - a.1) / length);
        ((x + dz * jump.side, z - dx * jump.side), (dx, dz))
    }
}

fn groomed(run: Option<&Run>) -> bool {
    run.is_some_and(|r| r.groomed)
}

/// Steps of about a metre from `at` along the corners of `line`, without `at`.
pub(crate) fn metres(at: (f64, f64), line: &[(f64, f64)]) -> impl Iterator<Item = (f64, f64)> + '_ {
    let mut prev = at;
    line.iter().flat_map(move |&(x, z)| {
        let (a, b) = prev;
        prev = (x, z);
        let steps = hypot(x - a, z - b).ceil() as usize;
        (1..=steps).map(move |k| {
            let t = k as f64 / steps as f64;
            (lerp(a, x, t), lerp(b, z, t))
        })
    })
}

/// Two points or more, going east.
fn rising(p: &[(f64, f64)]) -> bool {
    p.len() >= 2 && p.windows(2).all(|w| w[0].0 < w[1].0)
}
