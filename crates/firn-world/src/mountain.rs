//! What a place is made from. Each one is a file in `data/mountains`, listed
//! below in the order the game shows them. `docs/mountains.md` explains the files.
use crate::course::{self, Course};
use crate::generate::{Entry, Jump, Line, Relief, Run, Stamp, curve};
use crate::park::Plan;
use crate::rails::Placed;
use crate::sample::{Sample, sample};
use crate::scenery::Scenery;
use firn_sim::math::{hypot, lerp};
use firn_sim::transition::{self, Shapes};
use serde::Deserialize;
use std::sync::{Arc, LazyLock};

/// The files of one place, read in when the game is built. Write
/// `place!("id", heights)` for ground that comes from `id.heights`.
macro_rules! place {
    ($id:literal) => {
        place!($id, &[] as &[u8])
    };
    ($id:literal, heights) => {
        place!(
            $id,
            include_bytes!(concat!("../../../data/mountains/", $id, ".heights"))
        )
    };
    ($id:literal, $heights:expr) => {{
        const TEXT: &str = include_str!(concat!("../../../data/mountains/", $id, ".ron"));
        const KEY: u64 = key(TEXT, $heights);
        Source {
            id: $id,
            text: TEXT,
            // Browsers load finished worlds and never build one.
            heights: if cfg!(target_arch = "wasm32") {
                &[]
            } else {
                $heights
            },
            key: KEY,
        }
    }};
}

/// Stable order for recordings and old settings. The home mountain is
/// selected by name, so the original Mount Firn stays at index zero.
const PLACES: [Source; 19] = [
    place!("firn"),
    place!("kiln", heights),
    place!("stormglass", heights),
    place!("paperwood", heights),
    place!("park"),
    place!("halfmoon"),
    place!("clatter"),
    place!("whalebone"),
    place!("plumbline"),
    place!("sawtooth"),
    place!("rollercoaster"),
    place!("skyline"),
    place!("timberyard"),
    place!("supernova"),
    place!("splitstone", heights),
    place!("cinderbank", heights),
    place!("sidetrack"),
    place!("nightjar", heights),
    place!("alderhorn", heights),
];

/// The mountain players share when they start a new day.
pub const HOME: &str = "alderhorn";

struct Source {
    id: &'static str,
    text: &'static str,
    heights: &'static [u8],
    key: u64,
}

/// Every place, in the order the game shows them.
pub fn mountains() -> &'static [Arc<Mountain>] {
    static ALL: LazyLock<Vec<Arc<Mountain>>> = LazyLock::new(|| {
        let read = |s: &Source| match Mountain::read(s.id, s.text, s.heights, s.key) {
            Ok(m) => Arc::new(m),
            Err(e) => panic!("data/mountains/{}.ron: {e}", s.id),
        };
        PLACES.iter().map(read).collect()
    });
    &ALL
}

pub fn mountain(id: &str) -> Option<&'static Arc<Mountain>> {
    mountains().iter().find(|m| m.id == id)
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
        include_bytes!("mountain.rs"),
        include_bytes!("maps.rs"),
        include_bytes!("sample.rs"),
        include_bytes!("cache.rs"),
        include_bytes!("../../firn-sim/src/transition.rs"),
        include_bytes!("shapes.rs"),
        include_bytes!("park/mod.rs"),
        include_bytes!("park/flight.rs"),
        include_bytes!("park/line.rs"),
        include_bytes!("park/parts.rs"),
        include_bytes!("park/pipe.rs"),
        include_bytes!("rails/mod.rs"),
        crate::TARGETS.as_bytes(),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Kind {
    Mountain,
    Park,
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
    /// Who measured the ground, for real elevation data.
    #[serde(default)]
    pub credit: String,
    pub kind: Kind,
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
    pub(crate) ground: Ground,
    /// Strength of the invented detail. Fitted to real mountains if left out.
    #[serde(default)]
    pub(crate) relief: Option<Relief>,
    /// The lanes, for a terrain park.
    #[serde(default)]
    pub drops: Vec<Descent>,
    /// Shared meeting points. Several nearby lift platforms can belong to one.
    #[serde(default)]
    pub stations: Vec<Station>,
    /// Its lines are skied over and over: a restart goes back to the top of the
    /// nearest one, however far down it the skier has got.
    #[serde(default)]
    pub laps: bool,
    /// Shaped ways without a start of their own, such as a branch that leaves a
    /// line and joins another.
    #[serde(default)]
    pub(crate) ways: Vec<Way>,
    #[serde(default)]
    pub(crate) jumps: Vec<Jump>,
    /// Heights of the layers of hard rock.
    #[serde(default)]
    pub(crate) bands: Vec<f64>,
    #[serde(default)]
    pub stamps: Vec<Stamp>,
    /// Rails, boxes and logs to slide on. The garden of a park adds its own.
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
    /// The line keeps to the `Piste` stamp between its corners.
    #[serde(default)]
    pub on_piste: bool,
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
    /// Grooming can follow a ridge's piste, a shaped entry or a cut run.
    pub fn is_groomed(&self) -> bool {
        self.on_piste
            || self.entry.as_ref().is_some_and(|e| e.groomed)
            || groomed(self.run.as_ref())
            || crate::generate::kilometre::is_drop(self)
    }

    fn simple(name: &str, note: String, at: (f64, f64), end: (f64, f64)) -> Self {
        Self {
            name: name.into(),
            note,
            at,
            facing: None,
            line: vec![end],
            on_piste: false,
            freestyle: false,
            itinerary: false,
            entry: None,
            run: None,
        }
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

/// Where the shape of the land comes from, before stamps, runs and jumps.
#[derive(Clone, Deserialize)]
pub(crate) enum Ground {
    /// A ridge along the north side and one face down to a valley in the south.
    Ridge(Ridge),
    /// A stored grid: real elevation data, or drawn by other code.
    Stored(Wear),
    /// One even hill, as (south, height) points from north to south.
    Slope(Vec<(f64, f64)>),
    /// A terrain park, all of it built.
    Lanes(Plan),
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ridge {
    pub crest: Vec<(f64, f64)>,
    pub crown: Vec<(f64, f64)>,
    pub face: Vec<(f64, f64)>,
    pub shoulder: Vec<(f64, f64)>,
    pub piste_path: Vec<(f64, f64)>,
    pub lines: Vec<Line>,
    /// Height of the valley floor, m.
    pub valley: f64,
}

/// Rounds of erosion: rain cuts gullies, slides ease slopes above 43 degrees.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wear {
    pub rain: usize,
    pub slides: usize,
}

/// Height of the valley of the first mountain, m.
pub const VALLEY: f64 = 1642.;

/// Metres between the posts of the grid that the land starts from.
pub(crate) const POST: usize = 8;

impl Mountain {
    /// What the browser build calls the built world. The name changes with the
    /// contents, so that browsers can keep it.
    pub fn web_file(&self) -> String {
        format!("{}-{:016x}.bin", self.id, self.key)
    }
    /// Reads a place that is not part of the game. `heights` is empty unless the
    /// ground is `Stored`.
    pub fn parse(id: &str, text: &str, heights: &[u8]) -> Result<Self, String> {
        let m = Self::read(id, text, heights, key(text, heights))?;
        m.check_stored()?;
        Ok(m)
    }
    fn read(id: &str, text: &str, heights: &[u8], key: u64) -> Result<Self, String> {
        let mut m: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        m.id = id.into();
        m.key = key;
        if let Ground::Lanes(plan) = &m.ground {
            plan.check(m.size as f64)?;
            let drops = plan.lanes.iter().map(|lane| {
                let [at, end] = plan.ends(lane, m.size as f64);
                Descent::simple(
                    &lane.name,
                    format!("{:?}. {}", lane.level, lane.tagline),
                    at,
                    end,
                )
            });
            m.drops = drops.collect();
        }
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
        let fits = match self.ground {
            Ground::Ridge(_) | Ground::Slope(_) | Ground::Lanes(_) => posts == 0,
            Ground::Stored(_) => side >= 2 && side * side == posts,
        };
        if fits {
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
        if let Ground::Ridge(r) = &self.ground {
            if !rising(&r.crest)
                || !rising(&r.crown)
                || !rising(&r.face)
                || !rising(&r.shoulder)
                || !falling(&r.piste_path)
                || r.lines.iter().any(|l| l.width <= 0. || !falling(&l.path))
            {
                return fail("the ridge needs curves of two points or more, in order".into());
            }
        } else if self.stamps.iter().any(|s| matches!(s, Stamp::Piste(..)))
            || self.drops.iter().any(|d| d.on_piste)
        {
            return fail("a Piste needs a Ridge. Use a groomed run instead".into());
        }
        if matches!(&self.ground, Ground::Slope(p) if !rising(p)) {
            return fail("the slope needs two points or more, from north to south".into());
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
            if d.itinerary && (d.run.is_some() || d.on_piste || d.entry.is_some()) {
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
                || d.on_piste
                    && d.line
                        .iter()
                        .zip(d.line.iter().skip(1))
                        .any(|(a, b)| a.1 >= b.1)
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

    /// How much higher the valley lies than that of the first mountain, m. The
    /// weather, the air and the far ranges are made for that one and move along,
    /// so that a low place has snow too.
    pub fn lift(&self) -> f64 {
        self.heights.0 - VALLEY
    }
    /// Height above which no tree grows, m.
    pub fn tree_line(&self) -> f64 {
        self.trees.none
    }
    /// Middle of the `Piste` stamp.
    pub fn piste_x(&self, z: f64) -> Option<f64> {
        match &self.ground {
            Ground::Ridge(r) => Some(r.piste_x(z)),
            Ground::Stored(_) | Ground::Slope(_) | Ground::Lanes(_) => None,
        }
    }
    /// Which way the groomer went past here, as a unit (x, z).
    pub fn grain(&self, x: f64, z: f64) -> (f64, f64) {
        if let Ground::Ridge(r) = &self.ground {
            let (dx, dz) = (r.piste_x(z + 1.) - r.piste_x(z - 1.), 2.);
            let length = hypot(dx, dz);
            return (dx / length, dz / length);
        }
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
    /// The groomed route follows the exact bench between its waypoints.
    pub fn route(&self, index: usize) -> impl Iterator<Item = (f64, f64)> + '_ {
        let drop = &self.drops[index];
        metres(drop.at, &drop.line).map(|(x, z)| match self.piste_x(z) {
            Some(bench) if drop.on_piste => (bench, z),
            _ => (x, z),
        })
    }
    /// Branches between named runs, in metres east and south.
    pub fn connections(&self) -> impl Iterator<Item = &[(f64, f64)]> {
        self.ways.iter().map(|way| way.path.as_slice())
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
        let length = hypot(b.0 - a.0, b.1 - a.1);
        let (dx, dz) = ((b.0 - a.0) / length, (b.1 - a.1) / length);
        ((x + dz * jump.side, z - dx * jump.side), (dx, dz))
    }
}

impl Ridge {
    pub fn piste_x(&self, z: f64) -> f64 {
        curve(&self.piste_path, z, true)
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
/// Two points or more, going south.
fn falling(p: &[(f64, f64)]) -> bool {
    p.len() >= 2 && p.windows(2).all(|w| w[0].1 < w[1].1)
}
