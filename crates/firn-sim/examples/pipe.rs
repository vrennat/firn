//! Rides pipes and walls on a plain slope and prints what each time up a wall was
//! like.
//!
//! `cargo run --release -p firn-sim --example pipe`. Keys and speeds can be set:
//! `KEYS='turn=0.8 pop=1.5' SPEED=9 ANGLE=60 TRACE=20 PITCH=17 SNOW=1`.

use firn_sim::math::PI;
use firn_sim::sim::{Setup, Spawn};
use firn_sim::snow::SnowPreset;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::{Plane, Shaped};
use firn_sim::transition::{Form, Plan, Shapes, Wall};
use firn_sim::walls::{Keys, line, ride};

#[allow(dead_code)]
mod knobs;

fn number(name: &str, usual: f64) -> f64 {
    std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
}

fn keys() -> Keys {
    let mut k = Keys::default();
    for change in std::env::var("KEYS").unwrap_or_default().split_whitespace() {
        let (name, value) = change.split_once('=').expect("name=value");
        let value = value.parse().expect("a number");
        match name {
            "turn" => k.turn = value,
            "from" => k.from = value,
            "hold" => k.hold = value,
            "pop" => k.pop = value,
            "first" => k.first = value,
            _ => panic!("no key called {name}"),
        }
    }
    k
}

/// Many rides with hurried, late and half-pressed keys, summed up.
fn sweep(hill: &Shaped, only: f64) {
    let mut rides = Vec::new();
    for speed in [7.0, 9.0, 11.0, 13.0, 15.0] {
        for angle in [35.0, 50.0, 65.0] {
            for (turn, from) in [(1.0, 0.8), (0.7, 0.4), (1.0, 2.0), (0.85, 1.3)] {
                if only == 0.0 || only == speed {
                    let turn = turn * keys().turn;
                    rides.push((
                        speed,
                        angle,
                        Keys {
                            turn,
                            from,
                            ..keys()
                        },
                    ));
                }
            }
        }
    }
    let (n, tune) = (rides.len(), knobs::tuned());
    let clock = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..5 {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&(speed, angle, keys)) = rides.get(i) else {
                        break;
                    };
                    let a: f64 = angle * PI / 180.0;
                    let spawn = Spawn {
                        x: -1.5,
                        z: 24.0,
                        heading: firn_sim::glam::DVec3::new(a.sin(), 0.0, a.cos()),
                        speed,
                    };
                    let r = ride(
                        hill,
                        spawn,
                        Setup::default(),
                        tune.clone(),
                        keys,
                        45.0,
                        |_, _| {},
                    );
                    done.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    let seconds: f64 = done.iter().map(|d| d.1.time).sum();
    for (i, r) in &done {
        if let Some((t, why)) = &r.fall {
            let (speed, angle, k) = &rides[*i];
            println!(
                "  FELL {speed} m/s {angle} deg, stick {} from {}: {t:.2} s, {:.0} m, {} hits, {why}",
                k.turn,
                k.from,
                r.reached,
                r.hits.len()
            );
        }
    }
    let hits = || done.iter().flat_map(|d| d.1.hits.iter());
    let say = |name: &str, v: Vec<f64>| {
        let (m, s) = firn_sim::walls::spread(v.iter().copied());
        let low = v.iter().copied().fold(f64::INFINITY, f64::min);
        let high = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        println!("  {name:<28} {m:6.2} +- {s:5.2}   {low:6.2} to {high:6.2}");
    };
    println!(
        "{n} rides, {} falls, {} hits, {:.1}x real time",
        done.iter().filter(|d| d.1.fall.is_some()).count(),
        hits().count(),
        seconds / clock.elapsed().as_secs_f64() / 5.0
    );
    say(
        "hits a ride",
        done.iter().map(|d| d.1.hits.len() as f64).collect(),
    );
    say("over the lip, m", hits().map(|h| h.over).collect());
    say("in the air, s", hits().map(|h| h.air).collect());
    say(
        "foot of the wall, m/s",
        hits().map(|h| h.speed[0]).collect(),
    );
    say(
        "back at the foot, m/s",
        hits().map(|h| h.speed[2]).collect(),
    );
    say(
        "lands under the lip, m",
        hits().filter(|h| h.air > 0.0).map(|h| h.landing).collect(),
    );
    say("into the snow, m/s", hits().map(|h| h.impact).collect());
    say(
        "skis off their way, deg",
        hits().map(|h| h.astray.abs().to_degrees()).collect(),
    );
}

fn main() {
    let pitch = number("PITCH", 17.0);
    let small = std::env::var("SMALL").is_ok();
    let wall = if small {
        Wall {
            height: 3.7,
            radius: 3.9,
            steep: 76.0,
            ease: 1.0,
            lip: 0.2,
        }
    } else {
        Wall {
            height: 6.7,
            radius: 6.6,
            steep: 82.0,
            ease: 1.2,
            lip: 0.16,
        }
    };
    let plan = Plan {
        name: "pipe".into(),
        at: (0.0, 0.0, 0.0),
        bearing: 180.0,
        pitch,
        form: Form::Pipe {
            floor: 5.2,
            length: 190.0,
            wander: None,
            twin: None,
        },
        wall,
        deck: 8.0,
        ends: (18.0, 14.0),
    };
    let snow = [
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
        SnowPreset::SoftGroomed,
    ][number("SNOW", 0.0) as usize];
    let hill = Shaped {
        plane: Plane::preset(pitch, snow),
        shapes: Shapes::new(&[plan]).unwrap(),
    };
    if std::env::var("SWEEP").is_ok() {
        return sweep(&hill, number("SPEED", 0.0));
    }
    let every = number("TRACE", 0.0) as u64;
    let speeds = match std::env::var("SPEED") {
        Ok(v) => vec![v.parse().unwrap()],
        Err(_) => vec![5.0, 7.0, 9.0, 11.0, 13.0, 15.0],
    };
    let angles = match std::env::var("ANGLE") {
        Ok(v) => vec![v.parse().unwrap()],
        Err(_) => vec![40.0, 55.0, 70.0],
    };
    for &speed in &speeds {
        for &angle in &angles {
            let a: f64 = angle * PI / 180.0;
            let spawn = Spawn {
                x: -1.5 * a.signum(),
                z: 24.0,
                heading: firn_sim::glam::DVec3::new(a.sin(), 0.0, a.cos()),
                speed,
            };
            let mut n = 0;
            let r = ride(
                &hill,
                spawn,
                Setup::default(),
                knobs::tuned(),
                keys(),
                40.0,
                |sim, i| {
                    n += 1;
                    if every == 0 || n % every != 0 || (n as f64) < number("FROM", 0.0) * 1000.0 {
                        return;
                    }
                    if let Some(line) = line(sim, i, &hill) {
                        println!("{line}");
                    }
                },
            );
            println!(
                "speed {speed:4.1} angle {angle:3.0}: {} hits, {:5.1} m in {:4.1} s, ends at {:4.1} m/s{}",
                r.hits.len(),
                r.reached,
                r.time,
                r.speed,
                r.fall
                    .as_ref()
                    .map_or(String::new(), |(t, w)| format!(", FELL at {t:.2} s: {w}"))
            );
            for h in &r.hits {
                println!("   {h}");
            }
        }
    }
}
