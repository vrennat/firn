//! Searches the skier's gains against a set of runs.
//! `cargo run --release --example tune -- [minutes] [threads]`. Prints the best
//! gains found; nothing is written back. `score` alone rates the defaults.
//!
//! A small covariance-adapting evolution strategy (sep-CMA-ES, Ros and Hansen
//! 2008) over the logarithm of each gain.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use firn_sim::pilot::{Pilot, Plan, Report, aim, ski};
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

type Knob = (&'static str, fn(&mut SkierTuning) -> &mut f64, f64);

macro_rules! knobs {
    ($($spread:literal $name:ident $([$i:literal])?),* $(,)?) => {
        &[$((
            concat!(stringify!($name) $(, "[", $i, "]")?),
            |t: &mut SkierTuning| &mut t.$name $([$i])?,
            $spread,
        )),*]
    };
}

/// Each gain with how widely to search, as a share of its value.
const KNOBS: &[Knob] = knobs![
    0.3 balance[0], 0.3 balance[1], 0.3 lean_rate[0], 0.3 lean_rate[1], 0.3 lean_rate[2],
    0.4 counter_edge, 0.4 first_edge, 0.3 slip[0], 0.3 least_push, 0.4 tail_trim, 0.4 deep_trim, 0.4 deep_press, 0.4 deep_point, 0.4 deep_steer, 0.3 deep_lean, 0.4 press[0], 0.4 press[1], 0.3 press[2],
    0.3 edge_time, 0.2 press_reach[0], 0.2 press_reach[1], 0.3 hip_bend,
    0.3 stance[0], 0.3 stance[1], 0.3 stance_centre, 0.02 leg_long, 0.3 rise_time,
    0.2 leg_spring[0], 0.2 leg_spring[1], 0.4 leg_each,
    0.5 edge_servo[0], 0.3 edge_servo[1], 0.3 boot_roll, 0.2 knee_angulation, 0.3 yaw_servo[0], 0.3 yaw_servo[1],
    0.2 waist_servo[0], 0.2 waist_servo[1], 0.3 waist_twist[0], 0.3 waist_twist[1],
    0.2 pelvis_servo[0], 0.2 pelvis_servo[1], 0.3 pelvis_twist[0], 0.3 pelvis_twist[1],
    0.1 body_roll[0], 0.1 body_roll[1], 0.2 counter, 0.1 hold, 0.1 grip_reserve,
    0.4 edge_margin, 0.2 brake_fade, 0.1 most_side, 0.3 slip_edge[0], 0.3 slip_edge[1], 0.2 sense,
];

struct Run {
    name: &'static str,
    plan: Plan,
    slope: f64,
    snow: SnowPreset,
    speed: f64,
    seconds: f64,
    /// Start angle from the fall line, rad.
    start: f64,
}

const fn run(
    name: &'static str,
    plan: Plan,
    slope: f64,
    snow: SnowPreset,
    speed: f64,
    seconds: f64,
    start: f64,
) -> Run {
    Run {
        name,
        plan,
        slope,
        snow,
        speed,
        seconds,
        start,
    }
}

const ACROSS: f64 = std::f64::consts::FRAC_PI_2;
const RUNS: &[Run] = &{
    use Plan::{Hold, Links, Slip, Stop};
    use SnowPreset::{ColdPowder, FirmGroomed, Hardpack, Ice, SoftGroomed};
    const MID: Plan = Links {
        stick: 0.55,
        across: 0.7,
    };
    [
        run("links firm 15", MID, 15.0, FirmGroomed, 9.0, 12.0, 0.0),
        run("links soft 20", MID, 20.0, SoftGroomed, 11.0, 12.0, 0.0),
        run(
            "links gentle",
            Links {
                stick: 0.3,
                across: 0.5,
            },
            10.0,
            FirmGroomed,
            7.0,
            10.0,
            0.0,
        ),
        run(
            "links hard",
            Links {
                stick: 0.45,
                across: 0.8,
            },
            15.0,
            Hardpack,
            9.0,
            10.0,
            0.0,
        ),
        run("links powder", MID, 25.0, ColdPowder, 10.0, 10.0, 0.0),
        run(
            "links full",
            Links {
                stick: 1.0,
                across: 1.0,
            },
            18.0,
            FirmGroomed,
            11.0,
            10.0,
            0.0,
        ),
        run("turn firm", Hold(0.6), 12.0, FirmGroomed, 8.0, 7.0, 0.0),
        run("turn left", Hold(-0.9), 14.0, FirmGroomed, 12.0, 6.0, 0.0),
        run("turn ice", Hold(0.5), 12.0, Ice, 8.0, 6.0, 0.0),
        run("turn powder", Hold(0.6), 20.0, ColdPowder, 10.0, 6.0, 0.0),
        run("traverse", Plan::Glide, 25.0, FirmGroomed, 8.0, 6.0, ACROSS),
        run(
            "traverse left",
            Plan::Glide,
            20.0,
            SoftGroomed,
            9.0,
            5.0,
            -ACROSS,
        ),
        run("slip", Slip, 25.0, FirmGroomed, 3.0, 5.0, ACROSS),
        run("stop", Stop, 20.0, FirmGroomed, 14.0, 4.5, 0.0),
        run(
            "steep",
            Links {
                stick: 0.8,
                across: 1.1,
            },
            30.0,
            SoftGroomed,
            9.0,
            10.0,
            0.4,
        ),
        run("random", Plan::Random, 15.0, FirmGroomed, 8.0, 12.0, 0.0),
    ]
};

fn rate(r: &Report, plan: Plan) -> f64 {
    let fell = 1.0 - r.stood / r.asked;
    let mut cost = 6.0 * fell + if fell > 0.0 { 3.0 } else { 0.0 };
    cost += 4.0 * r.lag + 4.0 * r.light + 12.0 * r.rough + r.strain + 2.0 * r.slouch;
    // Slipping is the point of these.
    if !matches!(plan, Plan::Stop | Plan::Slip | Plan::Random) {
        cost += 4.0 * r.skid;
    }
    cost
}

/// One run with the start nudged by `jitter`.
fn try_run(run: &Run, tune: &SkierTuning, jitter: [f64; 2], seed: u64) -> Report {
    let hill = Plane::preset(run.slope + jitter[0], run.snow);
    let spawn = Spawn {
        x: 0.0,
        z: 0.0,
        heading: aim(-run.start),
        speed: run.speed * (1.0 + jitter[1]),
    };
    let setup = Setup {
        ski: if run.snow == SnowPreset::ColdPowder {
            SkiPreset::Powder
        } else {
            SkiPreset::AllMountain
        },
        ..Setup::default()
    };
    let mut sim = Sim::with_tuning(&hill, spawn, setup, tune.clone());
    ski(
        &mut sim,
        &hill,
        &mut Pilot::new(run.plan, seed),
        run.seconds,
    )
}

struct Dice(u64);
impl Dice {
    fn flat(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn bell(&mut self) -> f64 {
        (-2.0 * self.flat().max(1e-12).ln()).sqrt() * (std::f64::consts::TAU * self.flat()).cos()
    }
}

fn build(x: &[f64]) -> SkierTuning {
    let mut t = SkierTuning::default();
    for ((_, at, spread), x) in KNOBS.iter().zip(x) {
        *at(&mut t) *= (x * spread).clamp(-1.6, 1.6).exp();
    }
    t
}

/// Rates every candidate on every run, spread over `threads`.
fn score(all: &[SkierTuning], jitter: [f64; 2], seed: u64, threads: usize) -> Vec<Vec<Report>> {
    let next = AtomicUsize::new(0);
    let jobs = all.len() * RUNS.len();
    let parts: Vec<Vec<(usize, Report)>> = std::thread::scope(|scope| {
        let work: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= jobs {
                            return done;
                        }
                        let (a, b) = (i / RUNS.len(), i % RUNS.len());
                        done.push((i, try_run(&RUNS[b], &all[a], jitter, seed)));
                    }
                })
            })
            .collect();
        work.into_iter()
            .map(|w| w.join().expect("worker"))
            .collect()
    });
    let mut out = vec![vec![Report::default(); RUNS.len()]; all.len()];
    for (i, r) in parts.into_iter().flatten() {
        out[i / RUNS.len()][i % RUNS.len()] = r;
    }
    out
}

fn total(reports: &[Report]) -> f64 {
    reports
        .iter()
        .zip(RUNS)
        .map(|(r, run)| rate(r, run.plan))
        .sum::<f64>()
        / RUNS.len() as f64
}

fn show(reports: &[Report]) {
    println!(
        "run             stood  asked turns speed |  lag light  skid rough strain slouch | cost"
    );
    for (r, run) in reports.iter().zip(RUNS) {
        println!(
            "{:14} {:6.2} {:6.1} {:5} {:5.1} | {:4.1} {:5.3} {:5.1} {:5.3} {:6.3} {:6.1} | {:5.2}{}",
            run.name,
            r.stood,
            r.asked,
            r.turns,
            r.speed,
            r.lag.to_degrees(),
            r.light,
            r.skid.to_degrees(),
            r.rough,
            r.strain,
            r.slouch.to_degrees(),
            rate(r, run.plan),
            if r.released { " released" } else { "" },
        );
    }
    println!("total {:.3}", total(reports));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(8);
    let defaults = SkierTuning::default();
    let clock = Instant::now();
    show(&score(std::slice::from_ref(&defaults), [0.0; 2], 2, threads)[0]);
    println!("{:.1} s", clock.elapsed().as_secs_f64());
    let Some(minutes) = args.first().and_then(|a| a.parse::<f64>().ok()) else {
        return;
    };

    let n = KNOBS.len();
    let lambda = 4 + (3.0 * (n as f64).ln()) as usize + 5;
    let mu = lambda / 2;
    let raw: Vec<f64> = (0..mu)
        .map(|i| (mu as f64 + 0.5).ln() - (i as f64 + 1.0).ln())
        .collect();
    let sum: f64 = raw.iter().sum();
    let w: Vec<f64> = raw.iter().map(|r| r / sum).collect();
    let mueff = 1.0 / w.iter().map(|w| w * w).sum::<f64>();
    let nf = n as f64;
    let cs = (mueff + 2.0) / (nf + mueff + 5.0);
    let ds = 1.0 + cs + 2.0 * (((mueff - 1.0) / (nf + 1.0)).sqrt() - 1.0).max(0.0);
    let cc = (4.0 + mueff / nf) / (nf + 4.0 + 2.0 * mueff / nf);
    let faster = (nf + 2.0) / 3.0;
    let c1 = (faster * 2.0 / ((nf + 1.3).powi(2) + mueff)).min(0.5);
    let cmu = (faster * 2.0 * (mueff - 2.0 + 1.0 / mueff) / ((nf + 2.0).powi(2) + mueff)).min(0.5);
    let chi = nf.sqrt() * (1.0 - 1.0 / (4.0 * nf) + 1.0 / (21.0 * nf * nf));

    let mut dice = Dice(0x1234_5678_9abc_def1);
    let (mut mean, mut sigma): (Vec<f64>, f64) = (vec![0.0; n], 0.5);
    let (mut c, mut pc, mut ps): (Vec<f64>, Vec<f64>, Vec<f64>) =
        (vec![1.0; n], vec![0.0; n], vec![0.0; n]);
    let mut generation = 0u64;
    while clock.elapsed().as_secs_f64() < minutes * 60.0 {
        generation += 1;
        let jitter = [3.0 * dice.flat() - 1.5, 0.2 * dice.flat() - 0.1];
        let z: Vec<Vec<f64>> = (0..lambda)
            .map(|_| (0..n).map(|_| dice.bell()).collect())
            .collect();
        let point = |z: &[f64]| -> Vec<f64> {
            (0..n)
                .map(|i| mean[i] + sigma * c[i].sqrt() * z[i])
                .collect()
        };
        let mut all: Vec<SkierTuning> = z.iter().map(|z| build(&point(z))).collect();
        all.push(build(&mean));
        let costs: Vec<f64> = score(&all, jitter, 2 + generation % 2, threads)
            .iter()
            .map(|r| total(r))
            .collect();
        let mut order: Vec<usize> = (0..lambda).collect();
        order.sort_by(|a, b| costs[*a].total_cmp(&costs[*b]));
        let zm: Vec<f64> = (0..n)
            .map(|i| (0..mu).map(|k| w[k] * z[order[k]][i]).sum())
            .collect();
        for i in 0..n {
            mean[i] += sigma * c[i].sqrt() * zm[i];
            ps[i] = (1.0 - cs) * ps[i] + (cs * (2.0 - cs) * mueff).sqrt() * zm[i];
        }
        let size = ps.iter().map(|p| p * p).sum::<f64>().sqrt();
        let h = f64::from(
            size / (1.0 - (1.0 - cs).powf(2.0 * generation as f64)).sqrt()
                < (1.4 + 2.0 / (nf + 1.0)) * chi,
        );
        for i in 0..n {
            pc[i] = (1.0 - cc) * pc[i] + h * (cc * (2.0 - cc) * mueff).sqrt() * c[i].sqrt() * zm[i];
            let spread: f64 = (0..mu).map(|k| w[k] * c[i] * z[order[k]][i].powi(2)).sum();
            c[i] = (1.0 - c1 - cmu) * c[i] + c1 * pc[i] * pc[i] + cmu * spread;
        }
        sigma *= ((cs / ds) * (size / chi - 1.0)).exp().min(1.3);
        println!(
            "gen {generation:3} {:5.0} s best {:.3} middle {:.3} centre {:.3} sigma {sigma:.3}",
            clock.elapsed().as_secs_f64(),
            costs[order[0]],
            costs[order[lambda / 2]],
            costs[lambda],
        );
        if generation % 10 == 0 {
            let mut t = build(&mean);
            let line: Vec<String> = KNOBS
                .iter()
                .map(|(name, at, _)| format!("{name}={:.4}", at(&mut t)))
                .collect();
            println!("{}", line.join(" "));
        }
    }
    let mut best = build(&mean);
    show(&score(std::slice::from_ref(&best), [0.0; 2], 2, threads)[0]);
    for (name, at, _) in KNOBS {
        println!("{name} = {:.4}", at(&mut best));
    }
}
