//! Lets the skier fall and says what is wrong with the falls.
//!
//!     cargo run --release -p firn-sim --example crash
//!     cargo run --release -p firn-sim --example crash -- list
//!     cargo run --release -p firn-sim --example crash -- draw DIR Edge-Ice Tree
//!
//! The first prints one line for each cause of a fall and one for all of them, the
//! second one line for every fall. The third draws the falls whose names begin so,
//! from the side, as `DIR/name.ppm`, `STEP` seconds apart (0.2), `COUNT` of them (12).
mod draw;

use firn_sim::{
    crash::trial::{Case, Cause, Seen, cases},
    glam::DVec3,
    input::InputFrame,
    sim::{Setup, Sim, Spawn, TICK},
    snapshot::{SkierMode, Snapshot},
};
use std::time::Instant;

/// Longest a fall is watched, s.
const LONGEST: f64 = 14.;

/// Lets the skier fall. `each` sees every tick.
fn fall(case: &Case, mut each: impl FnMut(&Sim, f64)) -> (Seen, f64) {
    let ground = case.ground();
    let spawn = Spawn {
        x: 40.,
        z: 0.,
        heading: DVec3::X,
        speed: 0.,
    };
    let mut sim = Sim::new(&ground, spawn, Setup::default());
    sim.topple(&case.start);
    let mut seen = Seen::default();
    let mut still = 0.;
    let (mut spent, mut ticks) = (0., 0);
    while ticks as f64 * TICK < LONGEST && still < 0.7 {
        let now = Instant::now();
        sim.step(&ground, &InputFrame::default());
        spent += now.elapsed().as_secs_f64();
        ticks += 1;
        let s = sim.snapshot();
        each(&sim, ticks as f64 * TICK);
        if ticks % 8 == 0 {
            seen.note(s, &ground, &sim.tiles);
        }
        if s.mode != SkierMode::Crashed {
            break;
        }
        still = if s.velocity.length() < 0.02 {
            still + TICK
        } else {
            0.
        };
    }
    (seen, spent * 1e6 / ticks as f64)
}

fn heading() {
    println!(
        "{:32} {:>5} {:>5} {:>5} {:>6} {:>5} {:>11} {:>11} {:>11} {:>5} {:>5} {:>5} {:>5} {:>4} {:>4} {:>5}",
        "fall",
        "up",
        "stop",
        "m/s",
        "slide",
        "bent",
        "inside cm,%",
        "pierced",
        "buried",
        "turns",
        "spin",
        "high",
        "whip",
        "gain",
        "lost",
        "us"
    );
}

fn row(name: &str, all: &[(Seen, f64)]) {
    let n = all.len() as f64;
    let mean = |f: &dyn Fn(&Seen) -> f64| all.iter().map(|s| f(&s.0)).sum::<f64>() / n;
    let most = |f: &dyn Fn(&Seen) -> f64| all.iter().map(|s| f(&s.0)).fold(0., f64::max);
    println!(
        "{name:32} {:5.2} {:5.2} {:5.1} {:6.1} {:5.1} {:5.1} {:5.1} {:5.1} {:5.1} {:5.1} {:5.1} {:5.2} {:5.1} {:5.2} {:5.1} {:4.1} {:4.1} {:5.1}",
        mean(&|s| s.time),
        mean(&|s| s.stopped.unwrap_or(s.time)),
        mean(&|s| s.entry),
        mean(&|s| s.slide),
        most(&|s| s.bent),
        most(&|s| s.inside) * 100.,
        mean(&|s| s.inside_share) * 100.,
        most(&|s| s.pierced) * 100.,
        mean(&|s| s.pierced_share) * 100.,
        most(&|s| s.buried) * 100.,
        mean(&|s| s.buried_share) * 100.,
        mean(&|s| s.turns),
        most(&|s| s.spin),
        most(&|s| s.height),
        most(&|s| s.whip),
        most(&|s| s.gain),
        mean(&|s| s.lost as f64),
        all.iter().map(|s| s.1).sum::<f64>() / n,
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = cases();
    match args.first().map(String::as_str) {
        Some("draw") => {
            let number =
                |name: &str, plain: f64| std::env::var(name).map_or(plain, |v| v.parse().unwrap());
            let (step, count) = (number("STEP", 0.2), number("COUNT", 12.) as usize);
            for case in &all {
                if args[2..].iter().any(|a| case.name.starts_with(a.as_str())) {
                    let ground = case.ground();
                    let mut cells = Vec::new();
                    let mut last = 0.;
                    let mut shoot = |s: &Snapshot, sim: &Sim| {
                        let at = s.com - DVec3::Y * 0.1;
                        let eye = at + DVec3::new(4.6, 1.5, 2.2);
                        cells.push(draw::picture(s, &ground, &sim.tiles, eye, at));
                        cells.len()
                    };
                    let (seen, _) = fall(case, |sim, t| {
                        if t > last + 1e-9 {
                            let n = shoot(sim.snapshot(), sim);
                            last = if n < count { n as f64 * step } else { f64::MAX };
                        }
                    });
                    draw::save(&format!("{}/{}.ppm", args[1], case.name), &cells, 6);
                    row(&case.name, &[(seen, 0.)]);
                }
            }
        }
        Some("list") => {
            heading();
            for case in &all {
                let one = fall(case, |_, _| {});
                row(&case.name, &[one]);
                if one.0.bent > 5. {
                    println!("    {:?}", one.0.worst);
                }
            }
        }
        _ => {
            heading();
            let mut every = Vec::new();
            for cause in Cause::ALL {
                let some: Vec<_> = (all.iter().filter(|c| c.cause == cause))
                    .map(|c| fall(c, |_, _| {}))
                    .collect();
                row(&format!("{cause:?}"), &some);
                every.extend(some);
            }
            row(&format!("all {}", every.len()), &every);
        }
    }
}
