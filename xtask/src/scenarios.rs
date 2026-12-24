//! Parallel headless physics scenario runner (`cargo xtask scenarios [name|all|soak]`).
//!
//! Runs `firn_sim::trials::TRIALS` across several seeds and start nudges in
//! parallel, prints a summary table, writes a CSV to `evidence/scenarios/`, and
//! exits non-zero if any run falls.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use firn_sim::pilot::{Pilot, Plan, Report};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;
use firn_sim::trials::{TRIALS, Trial};
use glam::DVec3;

/// Default `(slope_deg_delta, speed_frac_delta, seed)` variations per trial.
const DEFAULT_VARIANTS: &[([f64; 2], u64)] =
    &[([0.0, 0.0], 1), ([0.5, 0.04], 2), ([-0.5, -0.04], 3)];

/// Wider variation set used during `soak`.
const SOAK_VARIANTS: &[([f64; 2], u64)] = &[
    ([0.0, 0.0], 1),
    ([0.5, 0.04], 2),
    ([-0.5, -0.04], 3),
    ([1.0, 0.08], 4),
    ([-1.0, -0.08], 5),
];

#[derive(Clone, Copy)]
struct Job {
    trial: &'static Trial,
    jitter: [f64; 2],
    seed: u64,
}

struct Row {
    job: Job,
    report: Report,
    cost: f64,
    fell: bool,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mode = args.first().map(String::as_str).unwrap_or("all");
    if mode == "shell" {
        return crate::scenario::run(args);
    }

    match mode {
        "all" => run_trials(TRIALS, DEFAULT_VARIANTS, "all"),
        "soak" => {
            let seconds = parse_seconds(&args[1..]).unwrap_or(60.0);
            run_trials(TRIALS, SOAK_VARIANTS, "soak_trials")?;
            run_random_soak(20, seconds)
        }
        name => {
            let trial = Trial::named(name).ok_or_else(|| {
                let names: Vec<&str> = TRIALS.iter().map(|t| t.name).collect();
                format!(
                    "unknown scenario '{name}' (available: all, soak, shell, {})",
                    names.join(", ")
                )
            })?;
            run_trials(std::slice::from_ref(trial), DEFAULT_VARIANTS, name)
        }
    }
}

fn parse_seconds(args: &[String]) -> Option<f64> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--seconds" && i + 1 < args.len() {
            return args[i + 1].parse().ok();
        }
        i += 1;
    }
    None
}

fn run_trials(
    trials: &'static [Trial],
    variants: &[([f64; 2], u64)],
    label: &str,
) -> Result<(), String> {
    let start = Instant::now();
    let mut jobs = Vec::with_capacity(trials.len() * variants.len());
    for trial in trials {
        for &(jitter, seed) in variants {
            jobs.push(Job {
                trial,
                jitter,
                seed,
            });
        }
    }

    let tune = SkierTuning::default();
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(jobs.len().max(1));
    let next = AtomicUsize::new(0);

    let results: Vec<Vec<(usize, Row)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let jobs = &jobs;
                let tune = &tune;
                let next = &next;
                scope.spawn(move || {
                    let mut done = Vec::new();
                    loop {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= jobs.len() {
                            return done;
                        }
                        let job = jobs[idx];
                        let report = job.trial.run(tune, job.jitter, job.seed);
                        let cost = job.trial.cost(&report);
                        let fell = report.stood + 1e-6 < report.asked;
                        done.push((
                            idx,
                            Row {
                                job,
                                report,
                                cost,
                                fell,
                            },
                        ));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("scenario worker panicked"))
            .collect()
    });

    let mut ordered: Vec<Option<Row>> = (0..jobs.len()).map(|_| None).collect();
    for (idx, row) in results.into_iter().flatten() {
        ordered[idx] = Some(row);
    }

    println!(
        "{:<14} {:>4} {:>6} {:>6} | {:>6} {:>5} {:>5} {:>5} {:>5} | {:>5} {:>5} {:>5} | {:>5} {:<4}",
        "trial",
        "seed",
        "ddeg",
        "dv%",
        "stood",
        "asked",
        "turns",
        "v_end",
        "v_top",
        "lag",
        "skid",
        "rough",
        "cost",
        "res"
    );
    println!("{}", "-".repeat(104));

    let mut csv = String::from(
        "trial,seed,slope_delta_deg,speed_delta_frac,stood_s,asked_s,turns,end_speed_ms,top_speed_ms,lag_deg,light_frac,skid_deg,rough,strain,slouch_deg,braked_m,cost,fell,released\n",
    );

    let mut falls = 0usize;
    let mut cost_sum = 0.0f64;
    let total_runs = ordered.len();

    for row in ordered.into_iter().flatten() {
        let r = &row.report;
        cost_sum += row.cost;
        if row.fell {
            falls += 1;
        }
        let status = if row.fell {
            if r.released { "REL!" } else { "FALL" }
        } else {
            "ok"
        };
        println!(
            "{:<14} {:>4} {:>+6.1} {:>+6.1} | {:>6.2} {:>5.1} {:>5} {:>5.1} {:>5.1} | {:>5.1} {:>5.1} {:>5.3} | {:>5.2} {:<4}",
            row.job.trial.name,
            row.job.seed,
            row.job.jitter[0],
            row.job.jitter[1] * 100.0,
            r.stood,
            r.asked,
            r.turns,
            r.speed,
            r.top_speed,
            r.lag.to_degrees(),
            r.skid.to_degrees(),
            r.rough,
            row.cost,
            status
        );
        let _ = writeln!(
            csv,
            "{},{},{:.3},{:.4},{:.4},{:.4},{},{:.4},{:.4},{:.4},{:.5},{:.4},{:.5},{:.5},{:.4},{:.4},{:.4},{},{}",
            row.job.trial.name,
            row.job.seed,
            row.job.jitter[0],
            row.job.jitter[1],
            r.stood,
            r.asked,
            r.turns,
            r.speed,
            r.top_speed,
            r.lag.to_degrees(),
            r.light,
            r.skid.to_degrees(),
            r.rough,
            r.strain,
            r.slouch.to_degrees(),
            r.braked,
            row.cost,
            row.fell,
            r.released,
        );
    }

    let out_dir = Path::new("evidence/scenarios");
    fs::create_dir_all(out_dir).map_err(|e| format!("create evidence/scenarios: {e}"))?;
    let csv_path = out_dir.join(format!("{label}.csv"));
    fs::write(&csv_path, csv).map_err(|e| format!("write {}: {e}", csv_path.display()))?;

    let mean_cost = cost_sum / total_runs.max(1) as f64;
    println!(
        "\n{total_runs} runs ({} trials x {} variants) on {threads} threads in {:.2} s: mean cost {mean_cost:.2}, falls {falls}. CSV: {}",
        trials.len(),
        variants.len(),
        start.elapsed().as_secs_f64(),
        csv_path.display()
    );

    if falls > 0 {
        return Err(format!(
            "{falls} of {total_runs} scenario runs fell (see {})",
            csv_path.display()
        ));
    }
    Ok(())
}

/// Runs `seeds` parallel random-input soak runs for `seconds` each, verifying
/// finite state and speed < 80 m/s (SPEC Stage 4 soak).
fn run_random_soak(seeds: usize, seconds: f64) -> Result<(), String> {
    let start = Instant::now();
    let ticks = (seconds / TICK).ceil() as usize;
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(seeds.max(1));
    let next = AtomicUsize::new(0);

    #[derive(Clone, Copy)]
    struct SoakRow {
        seed: u64,
        ticks: usize,
        top_speed: f64,
        crashes: u32,
        non_finite: bool,
    }

    let rows: Vec<SoakRow> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let next = &next;
                scope.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= seeds {
                            return out;
                        }
                        let seed = (i as u64) + 1;
                        let snow = match i % 3 {
                            0 => SnowPreset::FirmGroomed,
                            1 => SnowPreset::ColdPowder,
                            _ => SnowPreset::SoftGroomed,
                        };
                        let hill = Plane::preset(18.0 + (i % 5) as f64 * 2.0, snow);
                        let spawn = Spawn {
                            x: 0.0,
                            z: 0.0,
                            heading: DVec3::Z,
                            speed: 8.0,
                        };
                        let setup = Setup {
                            ski: if snow == SnowPreset::ColdPowder {
                                SkiPreset::Powder
                            } else {
                                SkiPreset::AllMountain
                            },
                            seed,
                            ..Setup::default()
                        };
                        let mut sim = Sim::new(&hill, spawn, setup);
                        let mut pilot = Pilot::new(Plan::Random, seed);
                        let mut top_speed = 0.0f64;
                        let mut crashes = 0u32;
                        let mut non_finite = false;
                        let mut crash_ticks = 0usize;

                        for _ in 0..ticks {
                            let input = pilot.drive(&sim, &hill);
                            sim.step(&hill, &input);
                            let s = sim.snapshot();
                            let v = s.velocity.length();
                            if !s.com.is_finite()
                                || !s.velocity.is_finite()
                                || !s.pelvis.p.is_finite()
                            {
                                non_finite = true;
                                break;
                            }
                            if v > top_speed {
                                top_speed = v;
                            }
                            if sim.fall().is_some() {
                                if crash_ticks == 0 {
                                    crashes += 1;
                                }
                                crash_ticks += 1;
                                if crash_ticks >= 1500 {
                                    sim.restart(&hill, spawn);
                                    crash_ticks = 0;
                                }
                            } else {
                                crash_ticks = 0;
                            }
                        }
                        out.push(SoakRow {
                            seed,
                            ticks,
                            top_speed,
                            crashes,
                            non_finite,
                        });
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("soak worker panicked"))
            .collect()
    });

    let mut sorted = rows;
    sorted.sort_by_key(|r| r.seed);

    let mut csv = String::from("seed,ticks,top_speed_ms,crashes,non_finite\n");
    let mut bad = Vec::new();
    let mut worst_speed = 0.0f64;
    for r in &sorted {
        worst_speed = worst_speed.max(r.top_speed);
        let _ = writeln!(
            csv,
            "{},{},{:.4},{},{}",
            r.seed, r.ticks, r.top_speed, r.crashes, r.non_finite
        );
        if r.non_finite || r.top_speed >= 80.0 {
            bad.push(format!(
                "seed {} (non_finite={}, top_speed={:.2} m/s)",
                r.seed, r.non_finite, r.top_speed
            ));
        }
    }

    let out_dir = Path::new("evidence/scenarios");
    fs::create_dir_all(out_dir).map_err(|e| format!("create evidence/scenarios: {e}"))?;
    let csv_path = out_dir.join("soak_random.csv");
    fs::write(&csv_path, csv).map_err(|e| format!("write {}: {e}", csv_path.display()))?;

    println!(
        "soak: {seeds} seeds x {seconds:.0} s ({} ticks each) in {:.2} s, max speed {worst_speed:.2} m/s. CSV: {}",
        ticks,
        start.elapsed().as_secs_f64(),
        csv_path.display()
    );
    if !bad.is_empty() {
        return Err(format!("soak failures: {}", bad.join("; ")));
    }
    Ok(())
}
