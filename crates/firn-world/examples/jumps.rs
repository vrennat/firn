//! Skis every jump of every place four ways, gliding and in a tuck, without and with a
//! pop, and tells how hard it came down: `cargo run --release -p firn-world --example jumps`.
//! `PLACE=skyline,park` picks places by the names of their files, `WEATHER` a preset,
//! `SKI=carver` other skis and `BAD=1` prints only the jumps that somebody does not stand.
//!
//! Each way shows the speed at the lip, m/s, the time in the air, s, how far that carries,
//! m, the speed straight into the snow, m/s, and its share of what a skier stands, in
//! percent. `FELL` is a crash.
//!
//! `LOG=file` skis flights of a real player over the biggest jump again: for each one line
//! with a name, metres left of the lip and before it, speed, m/s, how far to the left they
//! point, time in the air, and how it ended, and one line with the input of every tick from
//! there on. Then twice more: letting go of the keys that turn them half a second before
//! they would be down, and without those keys. `EARLY` is that half second.

use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::weather::presets;
use firn_world::leaps::{Leap, Told, WAYS, leap, leaps, ride};
use firn_world::park::trial::share;
use firn_world::{World, mountains};
use glam::DVec3;

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let only = set("PLACE");
    let places: Vec<_> = (mountains().iter())
        .filter(|m| (only.as_ref()).is_none_or(|o| o.split(',').any(|id| id == m.id)))
        .collect();
    let weather: usize = set("WEATHER").and_then(|w| w.parse().ok()).unwrap_or(1);
    let ski = match set("SKI").as_deref() {
        Some("carver") => SkiPreset::Carver,
        Some("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let bad = set("BAD").is_some();
    let worlds = share(&places, |place| {
        let mut world = World::build(place).expect("a world");
        world.apply_conditions(&presets()[weather], &SnowTuning::default());
        let jumps = leaps(&world);
        (world, jumps)
    });
    if let Some(file) = set("LOG") {
        return again(&file, &worlds);
    }
    let mut jobs: Vec<(usize, &Leap)> = Vec::new();
    for (i, (_, jumps)) in worlds.iter().enumerate() {
        jobs.extend(jumps.iter().map(|jump| (i, jump)));
    }
    let told: Vec<[Told; 4]> = share(&jobs, |(i, jump)| {
        WAYS.map(|way| leap(&worlds[*i].0, jump, jump.from, way, ski))
    });
    println!(
        "{:37} {}",
        presets()[weather].name,
        ["glide", "tuck", "glide and pop", "tuck and pop"]
            .map(|w| format!("| {w:33}"))
            .concat()
    );
    let mut fell = [0; 4];
    let mut tight = [0; 4];
    let mut last = usize::MAX;
    for ((i, jump), told) in jobs.iter().zip(&told) {
        if *i != last {
            println!("{}", places[*i].name);
            last = *i;
        }
        for (k, t) in told.iter().enumerate() {
            fell[k] += usize::from(t.fell);
            tight[k] += usize::from(!t.fell && t.share > 0.85);
        }
        if !bad || told.iter().any(|t| t.fell || t.share > 0.85) {
            println!(
                "  {:2} {:32} {}",
                jump.line + 1,
                jump.name,
                told.map(|t| format!("| {}", one(&t))).concat()
            );
        }
    }
    println!(
        "{} jumps. Fell {fell:?}, stood with less than 15 % to spare {tight:?}",
        jobs.len()
    );
}

fn one(t: &Told) -> String {
    format!(
        "{:4.1} {:4.2} s {:3.0} m {:4.1} {:3.0} % {}",
        t.speed,
        t.air,
        t.far,
        t.into,
        100.0 * t.share,
        if t.fell { "FELL " } else { "     " }
    )
}

/// Skis the flights of a log again over the jump called `JUMP`, or the Cannonball.
/// `PACE` scales the speed, for a run-in that is faster than the one of the log.
fn again(file: &str, worlds: &[(World, Vec<Leap>)]) {
    let set = |name: &str| std::env::var(name).ok();
    let name = set("JUMP").unwrap_or("Cannonball".into());
    let pace = set("PACE").and_then(|p| p.parse().ok()).unwrap_or(1.0);
    let mut all = worlds
        .iter()
        .flat_map(|(w, l)| l.iter().map(move |l| (w, l)));
    let (world, jump) = all.find(|(_, l)| l.name.contains(&name)).expect("the jump");
    let text = std::fs::read_to_string(file).expect("the flights");
    let lines: Vec<&str> = text.lines().collect();
    let early = set("EARLY").and_then(|p| p.parse().ok()).unwrap_or(0.5);
    let pairs: Vec<&[&str]> = lines.chunks(2).collect();
    let told = share(&pairs, |pair| {
        let words: Vec<&str> = pair[0].split(' ').collect();
        let n = |i: usize| words[i].parse::<f64>().expect("a number");
        let mut inputs = Vec::new();
        for part in pair[1].split(' ') {
            let (many, rest) = part.split_once('*').expect("input");
            let v: Vec<i64> = rest.split('/').map(|v| v.parse().unwrap()).collect();
            let frame = InputFrame::from_log(&v).expect("input");
            inputs.extend(std::iter::repeat_n(frame, many.parse().unwrap()));
        }
        let from = Spawn {
            x: jump.lip.x + n(1),
            z: jump.lip.z - n(2),
            heading: DVec3::new(n(4), 0.0, (1.0 - n(4) * n(4)).sqrt()),
            speed: pace * n(3),
        };
        let setup = Setup {
            ski: SkiPreset::Carver,
            wind: DVec3::new(2.05, 0.0, -2.55),
            seed: 2002,
            ..Setup::default()
        };
        let tune = SkierTuning {
            size: 102.0.into(),
            ..SkierTuning::default()
        };
        // Turns until so long after the lip, s.
        let fly = |until: f64| {
            let mut sim = Sim::with_tuning(world, from, setup, tune.clone());
            let (mut inputs, mut since) = (inputs.iter(), 0.0);
            ride(world, jump, &mut sim, |_, past| {
                let mut input = inputs.next().copied().unwrap_or_default();
                since += if past > 0.0 { TICK } else { 0.0 };
                if since > until {
                    (input.steer, input.stance) = (0, 0);
                }
                // A flip may begin before the lip, but not without the keys for it.
                if until == 0.0 {
                    input.stance = 0;
                }
                input
            })
        };
        let plain = fly(0.0);
        [fly(f64::INFINITY), fly(plain.air - early), plain]
    });
    let mut stood = [0; 3];
    println!(
        "{:51}| {:33}  turned   | {:33}  turned   | without turning",
        "flight    then: lip  air  end", "now with the same keys", "and letting go in time"
    );
    for (pair, tries) in pairs.iter().zip(&told) {
        let w: Vec<&str> = pair[0].split(' ').collect();
        let mut row = format!(
            "{:>7} s {:>9} {:>4} {:5} {:18}",
            w[0], w[8], w[5], w[6], w[7]
        );
        for (n, t) in stood.iter_mut().zip(tries) {
            *n += usize::from(!t.fell);
            row += &format!("| {} {:5.0} {:5.0} ", one(t), t.turned[0], t.turned[1]);
        }
        println!("{row}");
    }
    println!("{} flights, stood {stood:?}", told.len());
}
