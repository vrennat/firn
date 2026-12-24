//! Searches the skier's gains against a set of runs.
//! `cargo run --release --example tune -- [minutes] [threads]`. Prints the best
//! gains found; nothing is written back. `score` alone rates the defaults.
//! `SET="slip[0]=3 sense=0.1"` changes gains first, and `SEEDS=8` averages that
//! many nudged starts; `LIST=1` shows each. `ONLY=slip,stop` picks trials and
//! `KNOBS=pivot,swing` the gains to search.
//!
//! A small covariance-adapting evolution strategy (sep-CMA-ES, Ros and Hansen
//! 2008) over the logarithm of each gain.

mod knobs;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use firn_sim::pilot::Report;
use firn_sim::skier::SkierTuning;
use firn_sim::trials::{TRIALS, Trial};
use knobs::{KNOBS, Knob, tuned};

/// The gains to search: all, or those whose names start with a part of `KNOBS`.
fn knobs() -> &'static [&'static Knob] {
    static SOME: std::sync::OnceLock<Vec<&Knob>> = std::sync::OnceLock::new();
    SOME.get_or_init(|| {
        let some = std::env::var("KNOBS").unwrap_or_default();
        KNOBS
            .iter()
            .filter(|k| some.is_empty() || some.split(',').any(|o| k.0.starts_with(o)))
            .collect()
    })
}

/// The trials to rate: all, or those whose names contain a part of `ONLY`.
fn runs() -> &'static [&'static Trial] {
    static RUNS: std::sync::OnceLock<Vec<&Trial>> = std::sync::OnceLock::new();
    RUNS.get_or_init(|| {
        let only = std::env::var("ONLY").unwrap_or_default();
        TRIALS
            .iter()
            .filter(|t| only.is_empty() || only.split(',').any(|o| t.name.contains(o)))
            .collect()
    })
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

/// A start changed a little: degrees of slope, and share of speed.
fn nudge(dice: &mut Dice) -> [f64; 2] {
    [3.0 * dice.flat() - 1.5, 0.2 * dice.flat() - 0.1]
}

fn build(x: &[f64]) -> SkierTuning {
    let mut t = tuned();
    for ((_, at, spread), x) in knobs().iter().zip(x) {
        *at(&mut t) *= (x * spread).clamp(-1.6, 1.6).exp();
    }
    t
}

/// Rates every candidate on every run, spread over `threads`.
fn score(all: &[SkierTuning], jitter: [f64; 2], seed: u64, threads: usize) -> Vec<Vec<Report>> {
    let next = AtomicUsize::new(0);
    let jobs = all.len() * runs().len();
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
                        let (a, b) = (i / runs().len(), i % runs().len());
                        done.push((i, runs()[b].run(&all[a], jitter, seed)));
                    }
                })
            })
            .collect();
        work.into_iter()
            .map(|w| w.join().expect("worker"))
            .collect()
    });
    let mut out = vec![vec![Report::default(); runs().len()]; all.len()];
    for (i, r) in parts.into_iter().flatten() {
        out[i / runs().len()][i % runs().len()] = r;
    }
    out
}

fn total(reports: &[Report]) -> f64 {
    reports
        .iter()
        .zip(runs())
        .map(|(r, run)| run.cost(r))
        .sum::<f64>()
        / runs().len() as f64
}

fn show(reports: &[Report]) {
    println!(
        "run             stood  asked turns speed |  lag light  skid rough strain slouch | braked answer    | cost"
    );
    for (r, run) in reports.iter().zip(runs()) {
        println!(
            "{:14} {:6.2} {:6.1} {:5} {:5.1} | {:4.1} {:5.3} {:5.1} {:5.3} {:6.3} {:6.1} | {:5.1} {:4.2} {:4.2} | {:5.2}{}",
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
            r.braked,
            r.answer[0],
            r.answer[1],
            run.cost(r),
            if r.released { " released" } else { "" },
        );
    }
    println!("total {:.3}", total(reports));
}

/// The same over nudged starts, because one run is mostly luck.
fn average(tune: &SkierTuning, seeds: u64, threads: usize) {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let all: Vec<Vec<Report>> = (0..seeds)
        .map(|seed| {
            let jitter = nudge(&mut dice);
            if std::env::var("LIST").is_ok() {
                println!("seed {seed} JITTER={},{}", jitter[0], jitter[1]);
            }
            score(std::slice::from_ref(tune), jitter, seed, threads).remove(0)
        })
        .collect();
    let n = seeds as f64;
    println!("over {seeds} starts: stood, falls, turns, cost");
    for (i, run) in runs().iter().enumerate() {
        let mean = |f: &dyn Fn(&Report) -> f64| all.iter().map(|r| f(&r[i])).sum::<f64>() / n;
        println!(
            "{:14} {:6.2} {:3} {:5.1} {:6.2}",
            run.name,
            mean(&|r| r.stood / r.asked),
            all.iter().filter(|r| r[i].stood < r[i].asked).count(),
            mean(&|r| f64::from(r.turns)),
            mean(&|r| run.cost(r)),
        );
        if std::env::var("LIST").is_ok() {
            let stood: Vec<String> = all.iter().map(|r| format!("{:.1}", r[i].stood)).collect();
            println!("    {}", stood.join(" "));
        }
    }
    let totals: Vec<f64> = all.iter().map(|r| total(r)).collect();
    let mean = totals.iter().sum::<f64>() / n;
    let spread = (totals.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / n).sqrt();
    println!("average {mean:.3}, spread {spread:.3}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(8);
    let defaults = tuned();
    let clock = Instant::now();
    show(&score(std::slice::from_ref(&defaults), [0.0; 2], 2, threads)[0]);
    let seeds = std::env::var("SEEDS").map_or(0, |s| s.parse().unwrap_or(0));
    if seeds > 0 {
        average(&defaults, seeds, threads);
    }
    println!("{:.1} s", clock.elapsed().as_secs_f64());
    let Some(minutes) = args.first().and_then(|a| a.parse::<f64>().ok()) else {
        return;
    };

    let n = knobs().len();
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
        // Two different starts each, so luck counts for less.
        let mut costs = vec![0.0; all.len()];
        for k in 0..2 {
            let jitter = nudge(&mut dice);
            let reports = score(&all, jitter, 2 * generation + k, threads);
            for (cost, r) in costs.iter_mut().zip(&reports) {
                *cost += 0.5 * total(r);
            }
        }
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
        if generation.is_multiple_of(10) {
            let mut t = build(&mean);
            let line: Vec<String> = knobs()
                .iter()
                .map(|(name, at, _)| format!("{name}={:.4}", at(&mut t)))
                .collect();
            println!("{}", line.join(" "));
        }
    }
    let mut best = build(&mean);
    show(&score(std::slice::from_ref(&best), [0.0; 2], 2, threads)[0]);
    for (name, at, _) in knobs() {
        println!("{name} = {:.4}", at(&mut best));
    }
}
