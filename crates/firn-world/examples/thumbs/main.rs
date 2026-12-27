//! How small errors of the thumb change what becomes of a trick:
//! `cargo run --release -p firn-world --example thumbs`.
//!
//! On a few jumps a robot lets go of the stick at every moment of the flight and holds
//! it over by more or less. Each letter is one flight: `C` clean, `s` sketchy, `x` a
//! fall, `.` stood after some other trick. What counts is the last number: how often a
//! player stands whose thumb is 80 ms off either way around the best moment.
//!
//! `ONLY=360` picks a trick, `SITE=big` a jump by a part of its name, `THREADS` as many
//! at once. `TUNE='(tricks:(hop:0.6))'` tries other gains without a new build.
//! `DETAIL=1` prints how each came down and `TRACE=1,0,0.85,0.5` one flight step by step:
//! the stick to the right and forward, how far it goes over, and when it is let go.
//! `PUSH=0.8` pushes the stick only that long after the lip, s.
//! `SIZE=102` is the skier's weight, kg, and `PLACE=skyline` takes all jumps of that
//! mountain or park instead, in the weather `WEATHER` and at `SPEED`, m/s, off a natural one.
//! `LOG=file` skis approaches with recorded input instead, and with `TRACE=1` those that
//! `SITE` picks step by step. `AGAIN=2` skis each also 1 and 2 % slower and faster, as one
//! flight at the edge of a fall says little. `KEYS=1` is a player with a keyboard, see [`keys`].

mod keys;

use std::sync::Arc;

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::{Landed, SkierTuning, Trick};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::presets;
use firn_world::park::line::Sort;
use firn_world::park::trial::share;
use firn_world::{Mountain, World, mountain};
use glam::DVec3;

/// How far a thumb is off, s.
const THUMB: f64 = 0.08;
/// Between two moments to let go, s.
const STEP: f64 = 0.05;

struct Site {
    name: String,
    world: Arc<World>,
    setup: Setup,
    size: f64,
    spawn: Spawn,
    /// When the skis leave the snow with hands off, s.
    lip: f64,
    air: f64,
}

fn number(name: &str, usual: f64) -> f64 {
    std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
}

/// Ground that was built before is kept in the target folder.
fn world(place: &Arc<Mountain>, weather: usize) -> Arc<World> {
    let file = format!("target/worlds/{}.bin", place.id);
    let saved = std::fs::read(&file).ok();
    let saved = saved.and_then(|bytes| World::from_bytes(place, &bytes).ok());
    let mut world = saved.unwrap_or_else(|| {
        let world = World::build(place).expect("a mountain");
        let _ = std::fs::create_dir_all("target/worlds");
        let _ = std::fs::write(&file, world.to_bytes());
        world
    });
    world.apply_conditions(&presets()[weather], &SnowTuning::default());
    Arc::new(world)
}

/// The gains of the game with those of `TUNE` laid over them. Read by themselves some that
/// are left out would be off, as they were in the oldest run logs.
fn gains() -> SkierTuning {
    fn lay(over: ron::Value, all: &mut ron::Value) {
        match (over, all) {
            (ron::Value::Map(over), ron::Value::Map(all)) => {
                for (key, value) in over {
                    lay(value, all.get_mut(&key).expect("a gain of that name"));
                }
            }
            (over, all) => *all = over,
        }
    }
    let usual = SkierTuning::default();
    let Ok(text) = std::env::var("TUNE") else {
        return usual;
    };
    let usual = ron::to_string(&usual).expect("gains");
    let mut all = ron::from_str(&usual).expect("gains");
    lay(ron::from_str(&text).expect("TUNE"), &mut all);
    all.into_rust().expect("TUNE")
}

fn start(world: &World, spawn: Spawn, setup: Setup, size: f64) -> Sim {
    let tune = SkierTuning {
        size: size.into(),
        ..gains()
    };
    Sim::with_tuning(world, spawn, setup, tune)
}

/// A part of a terrain park, 1.6 s before its lip, for a skier who glides or has tucked.
fn part(world: &World, name: &str, tuck: bool) -> Spawn {
    let tracks = world.park().expect("a park").tracks();
    let mut all = tracks
        .iter()
        .flat_map(|t| t.features().iter().enumerate().map(move |(i, f)| (t, i, f)));
    let (track, i, feature) = all.find(|(_, _, f)| f.name == name).expect(name);
    let pace = |z: f64| if tuck { track.fast(z) } else { track.pace(z) };
    let z = feature.at - 1.6 * pace(feature.at);
    Spawn {
        x: track.way(z),
        z,
        heading: track.run_in(i).heading,
        speed: pace(z),
    }
}

/// A jump on a mountain, 1.6 s before its lip.
fn hit(place: &Mountain, line: usize, at: usize, speed: f64) -> Spawn {
    let mut jumps = place.jumps().iter();
    let jump = jumps
        .find(|j| (j.line, j.at) == (line, at))
        .expect("a jump");
    let ((x, z), (dx, dz)) = place.lip(jump);
    Spawn {
        x: x - dx * 1.6 * speed,
        z: z - dz * 1.6 * speed,
        heading: DVec3::new(dx, 0.0, dz),
        speed,
    }
}

/// Skis it once with hands off, to see where the lip is and how long the flight.
fn site(name: &str, world: &Arc<World>, spawn: Spawn) -> Site {
    let mut site = Site {
        name: name.into(),
        world: world.clone(),
        setup: Setup::default(),
        size: number("SIZE", 87.0),
        spawn,
        lip: 0.0,
        air: 0.0,
    };
    let mut sim = start(&site.world, spawn, site.setup, site.size);
    let mut up = None;
    for tick in 0..12_000 {
        let input = Try::glide(1.0).press(f64::from(tick) * TICK, 1.0e9);
        sim.step(&*site.world, &input);
        let now = f64::from(tick) * TICK;
        let flying = sim.skier.skis.iter().all(|k| k.report.load <= 0.0);
        match up {
            None if flying => up = Some(now),
            Some(from) if !flying && now - from < 0.35 => up = None,
            Some(from) if !flying => {
                (site.lip, site.air) = (from, now - from);
                break;
            }
            _ => {}
        }
    }
    println!("{name}: lip at {:.2} s, {:.2} s of air", site.lip, site.air);
    site
}

/// The jumps that go by these names, or all of the `PLACE`, of those `SITE` asks for.
/// "Large table, tuck" is the same jump at the speed of a skier in a tuck.
fn sites(names: &[&str]) -> Vec<Site> {
    let only = std::env::var("SITE").unwrap_or_default().to_lowercase();
    let asked = |name: &str| name.to_lowercase().contains(&only);
    if let Ok(id) = std::env::var("PLACE") {
        let place = mountain(&id).expect("a place");
        let world = world(place, number("WEATHER", 0.0) as usize);
        let natural = place.jumps().iter().map(|j| {
            let name = format!("line {} at {}", j.line, j.at);
            (name, hit(place, j.line, j.at, number("SPEED", 19.0)))
        });
        let tracks = world.park().map(|park| park.tracks());
        let built = (tracks.iter().flat_map(|t| t.iter()))
            .flat_map(|t| t.features())
            .filter(|f| matches!(f.sort, Sort::Jump(_)))
            .map(|f| (f.name.to_string(), part(&world, &f.name, false)));
        return (natural.chain(built))
            .filter(|(name, _)| asked(name))
            .map(|(name, spawn)| site(&name, &world, spawn))
            .collect();
    }
    let mut worlds: Vec<(&str, Arc<World>)> = Vec::new();
    let mut sites = Vec::new();
    for &name in names {
        if !asked(name) {
            continue;
        }
        let (jump, tuck) = match name.strip_suffix(", tuck") {
            Some(jump) => (jump, true),
            None => (name, false),
        };
        let id = match jump {
            "Big Bang" => "supernova",
            "Flywheel, second hit" | "Flywheel, step down" => "cinderbank",
            "Firn, natural lip" => "firn",
            "The Cannonball" => "skyline",
            _ => "park",
        };
        let place = mountain(id).expect("a place");
        if !worlds.iter().any(|(k, _)| *k == id) {
            worlds.push((id, world(place, usize::from(id == "cinderbank"))));
        }
        let world = &worlds.iter().find(|(k, _)| *k == id).unwrap().1;
        let spawn = match jump {
            "Flywheel, second hit" => hit(place, 1, 704, 19.0),
            "Flywheel, step down" => hit(place, 1, 988, 19.0),
            // Where the player took off on 25 December.
            "Firn, natural lip" => Spawn {
                x: 1229.0,
                z: 1615.8,
                heading: DVec3::new(-0.030, 0.0, 1.0),
                speed: 25.7,
            },
            _ => part(world, jump, tuck),
        };
        sites.push(site(name, world, spawn));
    }
    sites
}

/// One try: thumbs in seconds from the lip.
#[derive(Clone, Copy, Debug)]
struct Try {
    /// To the right and forward, and how far the stick goes over.
    way: [f64; 2],
    far: f64,
    push: f64,
    until: f64,
    pop: bool,
    /// Lets go this long after the game says so instead.
    told: Option<f64>,
}

impl Try {
    fn glide(far: f64) -> Self {
        Self {
            way: [0.0; 2],
            far,
            // Over already at the lip, as the player has it in nearly every log.
            push: number("PUSH", -0.12),
            until: 0.0,
            pop: false,
            told: None,
        }
    }

    fn press(&self, now: f64, lip: f64) -> InputFrame {
        let since = now - lip;
        let on = since > self.push && since < self.until;
        let stick = self.way.map(|w| if on { w * self.far } else { 0.0 });
        let body = match since {
            _ if !self.pop => 0.0,
            -0.55..-0.08 => -1.0,
            -0.05..0.06 => 1.0,
            _ => 0.0,
        };
        InputFrame::from_axes(stick[0], stick[1], 0.0, 0.0, Buttons::default()).with_body(body, 0.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Told {
    trick: Option<(Trick, Landed)>,
    fell: bool,
    /// When the game said to let go, and when the skis came down, s from the lip.
    due: Option<f64>,
    down: Option<f64>,
    turned: [f64; 2],
    rate: [f64; 2],
    into: f64,
    /// How far they were over forward or back at most, rad.
    tipped: f64,
}

/// Skis it. `press` gives the input of each tick and `lip` is when the flight begins.
fn fly(
    site: &Site,
    lip: f64,
    seconds: f64,
    mut press: impl FnMut(&Sim, usize, &Told) -> InputFrame,
) -> Told {
    let mut sim = start(&site.world, site.spawn, site.setup, site.size);
    let mut told = Told::default();
    for tick in 0..(seconds / TICK) as usize {
        let input = press(&sim, tick, &told);
        sim.step(&*site.world, &input);
        let (s, now) = (sim.snapshot(), tick as f64 * TICK - lip);
        if s.trick.on && now > 0.0 && told.down.is_none() {
            (told.turned, told.rate) = (s.trick.turned, s.trick.rate);
            told.tipped = told.tipped.max(s.trick.turned[1].abs());
            if s.trick.due {
                told.due.get_or_insert(now);
            }
        }
        for e in &s.events {
            match *e {
                SimEvent::Trick { trick, landed } if now > 0.0 && told.trick.is_none() => {
                    told.trick = Some((trick, landed));
                }
                SimEvent::Landing { speed } if now > 0.3 && told.down.is_none() => {
                    (told.down, told.into) = (Some(now), speed);
                }
                _ => {}
            }
        }
        if s.mode == SkierMode::Crashed {
            told.fell = true;
            told.down.get_or_insert(now);
            break;
        }
        if told.down.is_some_and(|down| now > down + 1.6) {
            break;
        }
    }
    told
}

fn attempt(site: &Site, a: &Try) -> Told {
    fly(
        site,
        site.lip,
        site.lip + site.air + 4.0,
        |_, tick, told| {
            let mut a = *a;
            if let Some(late) = a.told {
                a.until = told.due.map_or(99.0, |due| due + late);
            }
            a.press(tick as f64 * TICK, site.lip)
        },
    )
}

/// Prints how the skier stands now, closer together around the landing.
fn show(site: &Site, sim: &Sim, told: &Told, now: f64, seen: &mut f64) {
    let near = told.down.is_some() || sim.skier.control.flight.left < 0.15;
    if now - *seen < if near { 0.0195 } else { 0.0595 } {
        return;
    }
    *seen = now;
    let (s, f) = (sim.snapshot(), &sim.skier.control.sense);
    let d = f64::to_degrees;
    let n = site.world.surface(s.com.x, s.com.z).normal();
    let path = s.velocity.reject_from(n);
    let skis = s.boots[0].forward().reject_from(n);
    let skew = skis.cross(path).dot(n).atan2(skis.dot(path));
    let skis = skis.normalize();
    let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
    let from = s.pelvis.p - feet;
    let side = skis.cross(n);
    println!(
        "{now:5.2} {:?} turned {:4.0} {:4.0} | skis off {:4.0} | chest {:5.2} hips {:5.2} | hips over boots: ahead {:5.2} side {:5.2} up {:4.2} | snow {:5.2} | lean {:4.0} | legs {:.2?} load {:5.0} {:5.0} | {:4.1} m/s, into {:4.1}",
        s.mode,
        d(s.trick.turned[0]),
        d(s.trick.turned[1]),
        d(skew),
        s.upper.up().dot(n),
        s.pelvis.up().dot(n),
        from.dot(skis),
        from.dot(side),
        from.dot(n),
        (s.pelvis.p.y - site.world.height(s.pelvis.p.x, s.pelvis.p.z)) * n.y,
        d(f.lean),
        s.control.leg_extension,
        s.skis[0].load,
        s.skis[1].load,
        s.velocity.length(),
        -s.velocity.dot(n),
    );
}

/// Prints one flight step by step.
fn trace(site: &Site, text: &str) {
    let n: Vec<f64> = text.split(',').map(|v| v.parse().unwrap()).collect();
    let a = Try {
        way: [n[0], n[1]],
        far: n[2],
        until: n[3],
        pop: true,
        ..Try::glide(1.0)
    };
    let mut seen = -9.0;
    let told = fly(
        site,
        site.lip,
        site.lip + site.air + 4.0,
        |sim, tick, told| {
            let now = tick as f64 * TICK - site.lip;
            if now > -0.2 && now < 1.5 {
                show(site, sim, told, now, &mut seen);
            }
            a.press(tick as f64 * TICK, site.lip)
        },
    );
    println!("{told:?}");
}

fn main() {
    if let Ok(file) = std::env::var("LOG") {
        return logged(&file);
    }
    if let Ok(kind) = std::env::var("KEYS") {
        return keys::run(&kind);
    }
    let sites = sites(&[
        "The Cannonball, tuck",
        "Big Bang, tuck",
        "Big Bang",
        "Flywheel, second hit",
        "Flywheel, step down",
        "Large table, tuck",
        "Large table",
        "Medium table, tuck",
        "Medium table",
        "Small table, tuck",
        "Firn, natural lip",
    ]);
    let only = std::env::var("ONLY").ok();
    if let Ok(text) = std::env::var("TRACE") {
        return trace(&sites[0], &text);
    }
    let [mut all, mut told_all] = [[0.0; 2]; 2];
    for (name, way, asked) in [
        ("360", [1.0, 0.0], (2, 0)),
        ("backflip", [0.0, -1.0], (0, -1)),
        ("frontflip", [0.0, 1.0], (0, 1)),
    ] {
        if only.as_ref().is_some_and(|only| only != name) {
            continue;
        }
        for site in &sites {
            println!("\n{name} off {}, air {:.2} s", site.name, site.air);
            let last = (site.air + 0.35) / STEP;
            let mut tries = Vec::new();
            for far in [1.0, 0.85, 0.7] {
                for k in 3..last as usize {
                    tries.push(Try {
                        way,
                        far,
                        until: k as f64 * STEP,
                        pop: true,
                        ..Try::glide(1.0)
                    });
                }
            }
            let row = tries.len() / 3;
            for late in [0.0, 0.1, 0.2, 0.3, 0.4] {
                tries.push(Try {
                    told: Some(late),
                    ..tries[0]
                });
            }
            let told = share(&tries, |a| attempt(site, a));
            // Turning on by whole rounds is as good, and half ones of a spin too.
            let stands = |t: &Told| !t.fell && t.trick.is_some();
            let same = |t: &Told| t.trick.is_some_and(|(k, _)| (k.spins, k.flips) == asked);
            let letter = |t: &Told| match t.trick {
                _ if t.fell => 'x',
                None => '-',
                Some((_, Landed::Clean)) if same(t) => 'C',
                Some((_, Landed::Sketchy)) if same(t) => 's',
                Some((_, Landed::Clean)) => 'c',
                _ => '.',
            };
            let (told, hints) = told.split_at(3 * row);
            for (n, far) in [1.0, 0.85, 0.7].into_iter().enumerate() {
                let told = &told[n * row..(n + 1) * row];
                let text: String = told.iter().map(letter).collect();
                let chance = |good: &dyn Fn(&Told) -> bool| {
                    let one = |at: usize| {
                        let weigh = |k: usize| {
                            let off = (k as f64 - at as f64) * STEP / THUMB;
                            (-0.5 * off * off).exp()
                        };
                        let sum: f64 = (0..row).map(weigh).sum();
                        let hit: f64 = (0..row).filter(|k| good(&told[*k])).map(weigh).sum();
                        hit / sum
                    };
                    (0..row)
                        .map(|k| (one(k), k))
                        .max_by(|a, b| a.0.total_cmp(&b.0))
                        .unwrap()
                };
                let (right, at) = chance(&|t| stands(t) && same(t));
                let (any, _) = chance(&stands);
                if far > 0.9 {
                    all = [all[0] + right, all[1] + 1.0];
                }
                println!(
                    "  {far:4.2} {text}  best {:.2} s: {:3.0} % the trick, {:3.0} % any",
                    (at + 3) as f64 * STEP,
                    100.0 * right,
                    100.0 * any
                );
            }
            if std::env::var("DETAIL").is_ok() {
                for (a, t) in tries.iter().zip(told) {
                    let axis = usize::from(way[1] != 0.0);
                    println!(
                        "    {:.2} let go {:.2}: came down turned {:4.0} at {:4.0} °/s, {:.1} m/s into it, {}",
                        a.far,
                        a.until,
                        t.turned[axis].to_degrees(),
                        t.rate[axis].to_degrees(),
                        t.into,
                        letter(t)
                    );
                }
            }
            let text: String = hints.iter().map(letter).collect();
            let due = hints[0].due;
            println!("  told at {due:.2?} s, let go 0 to 0.4 s later: {text}");
            if due.is_some() {
                let good = hints.iter().filter(|t| stands(t) && same(t)).count();
                told_all = [told_all[0] + good as f64, told_all[1] + 5.0];
            }
        }
    }
    println!(
        "\nstands with the trick at full stick, mean: {:.0} %, by the hint: {:.0} %",
        100.0 * all[0] / all[1],
        100.0 * told_all[0] / f64::max(told_all[1], 1.0)
    );
}

/// Skis flights of real run logs again on this build. Each has two lines in `file`: what
/// it was, where it started from and how it ended then, and the input of every tick.
fn logged(file: &str) {
    let text = std::fs::read_to_string(file).expect("the flights");
    let lines: Vec<&str> = text.lines().collect();
    let mut worlds: Vec<((String, usize), Arc<World>)> = Vec::new();
    let mut jobs = Vec::new();
    let only = std::env::var("SITE").unwrap_or_default();
    for pair in lines.chunks(2) {
        let w: Vec<&str> = pair[0].split(' ').collect();
        let n = |i: usize| w[i].parse::<f64>().expect("a number");
        if !w[0].contains(&only) && !w[1].contains(&only) {
            continue;
        }
        let Some(place) = mountain(w[1]) else {
            println!("{} on {}: left out", w[0], w[1]);
            continue;
        };
        let key = (w[1].to_string(), n(2) as usize);
        if !worlds.iter().any(|(k, _)| *k == key) {
            let world = world(place, key.1);
            worlds.push((key.clone(), world));
        }
        let world = worlds.iter().find(|(k, _)| *k == key).unwrap().1.clone();
        let ski = match w[3] {
            "Carver" => SkiPreset::Carver,
            "Float" => SkiPreset::Float,
            "Compact" => SkiPreset::Compact,
            _ => SkiPreset::AllMountain,
        };
        let mut inputs = Vec::new();
        for part in pair[1].split(' ') {
            let (many, rest) = part.split_once('*').expect("input");
            let v: Vec<i64> = rest.split('/').map(|v| v.parse().unwrap()).collect();
            let frame = InputFrame::from_log(&v).expect("input");
            inputs.extend(std::iter::repeat_n(frame, many.parse().unwrap()));
        }
        let more = number("AGAIN", 0.0) as i32;
        for percent in -more..=more {
            let site = Site {
                name: String::new(),
                world: world.clone(),
                setup: Setup {
                    ski,
                    wind: DVec3::new(n(5), 0.0, n(6)),
                    ..Setup::default()
                },
                size: number("SIZE", n(4)),
                spawn: Spawn {
                    x: n(7),
                    z: n(8),
                    heading: DVec3::new(n(9), 0.0, n(10)),
                    speed: n(11) * (1.0 + 0.01 * f64::from(percent)),
                },
                lip: n(12),
                air: n(14),
            };
            let name = match percent {
                0 => w[0].to_string(),
                _ => format!("{}{percent:+}", w[0]),
            };
            jobs.push((
                name,
                w[1].to_string(),
                n(13),
                w[15].to_string(),
                site,
                inputs.clone(),
            ));
        }
    }
    println!(
        "flight              place       | then                     | now: lip    speed air  | stick: from lip, held s, most | let go: left s, angle, rate | end: angle, rate, into m/s, tipped | wobble | result"
    );
    let trace = std::env::var("TRACE").is_ok();
    let rows = share(&jobs, |(name, place, speed, then, site, inputs)| {
        // Real flight, not a hop over a roll before it.
        let (mut up, mut lip, mut fast) = (0.0, None, 0.0);
        let mut push: Option<(f64, usize)> = None;
        let (mut held, mut most) = (0.0, 0.0_f64);
        let mut open: Option<(f64, f64, f64)> = None;
        let (mut presses, mut pressed) = (0, false);
        // How far they went over sideways or round on a way nobody pressed.
        let (mut asked, mut wobble) = ([false; 2], [0.0_f64; 2]);
        let mut air = 0.0;
        let mut landed: Option<([f64; 2], [f64; 2])> = None;
        let mut popped = -9.0;
        let mut down = -9.0;
        let mut pop = false;
        let from = site.lip - 0.45;
        let mut seen = -9.0;
        let told = fly(site, from, inputs.len() as f64 * TICK, |sim, tick, told| {
            let i = inputs[tick.min(inputs.len() - 1)];
            let (s, now) = (sim.snapshot(), tick as f64 * TICK);
            if trace && now > from {
                show(site, sim, told, now - site.lip, &mut seen);
            }
            if i.body() < -0.5 {
                down = now;
            }
            if i.body() > 0.4 && now - down < 0.3 {
                popped = now;
            }
            let flying = sim.skier.skis.iter().all(|k| k.report.load <= 0.0);
            if flying {
                up += TICK;
                if up > 0.3 && lip.is_none() && now > site.lip - 0.45 {
                    lip = Some(now - up);
                    fast = s.velocity.length();
                    pop = now - popped < 0.9;
                }
                if lip.is_some() && landed.is_none() {
                    air = up;
                }
            } else {
                up = 0.0;
                if lip.is_some() && landed.is_none() {
                    landed = Some((told_turn(s), s.trick.rate));
                }
            }
            if s.trick.on && landed.is_none() {
                let axis = usize::from(s.trick.turned[1].abs() > s.trick.turned[0].abs());
                let stick = [i.steer(), i.stance()];
                for k in 0..2 {
                    asked[k] |= stick[k].abs() > 0.35;
                    wobble[k] = wobble[k].max(s.trick.turned[k].abs());
                }
                let axis = push.map_or(axis, |p| p.1);
                if stick[axis].abs() > 0.35 {
                    push.get_or_insert((now - lip.unwrap_or(now), axis));
                    held += TICK;
                    most = most.max(stick[axis].abs());
                    presses += i32::from(!pressed);
                    pressed = true;
                } else {
                    pressed = false;
                }
                if !pressed && push.is_some() && open.is_none() {
                    let left = sim.skier.control.flight.left;
                    open = Some((left, s.trick.turned[axis], s.trick.rate[axis]));
                }
            }
            i
        });
        let d = f64::to_degrees;
        let axis = push.map_or(0, |p| p.1);
        let lip_now = lip.unwrap_or(0.0);
        format!(
            "{name:19} {place:11} | {then:18} {speed:4.1} {:4.2} | {lip_now:4.2} {fast:4.1} {air:4.2} {} | {} {:+5.2} {held:4.2} {most:4.2} x{presses} | {} | {:5.0} {:5.0} {:4.1} {:4.0} | {:3} | {}",
            site.air,
            if pop { "pop" } else { "   " },
            ["spin", "flip"][axis],
            push.map_or(f64::NAN, |p| p.0),
            open.map_or("held to the snow ".into(), |(left, a, r)| format!(
                "{left:4.2} {:5.0} {:5.0}",
                d(a),
                d(r)
            )),
            d(told.turned[axis]),
            d(told.rate[axis]),
            told.into,
            d(told.tipped),
            (0..2)
                .filter(|k| !asked[*k])
                .map(|k| d(wobble[k]))
                .fold(0.0, f64::max) as i32,
            match told.trick {
                Some((trick, how)) => format!(
                    "{} {how:?}{}",
                    trick.name(),
                    if told.fell { ", fell" } else { "" }
                ),
                None if told.fell => "fell without a trick".into(),
                None => "stood, no trick".into(),
            }
        )
    });
    for row in rows {
        println!("{row}");
    }
}

fn told_turn(s: &Snapshot) -> [f64; 2] {
    s.trick.turned
}
