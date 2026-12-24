//! Simulation performance protocol (`cargo xtask bench`, SPEC section 15).
//!
//! Measures per-tick p50, p95, p99, worst tick, 60 fps frame-equivalent budget
//! (16.67 ticks/frame), and run-to-run spread across firm snow, deep powder,
//! boilerplate ice, repeated tracks, and tile-boundary crossings with sample sizes.
//!
//! `--spikes --runs 5` also replays robot-mountain-links from cache/world.bin.
//! Compare p50 and max for the same input in evidence/bench/*_ticks.csv.
//! Frames are zero-based and negative during capture warm-up. Run the standard
//! benchmark separately for aggregate timings without diagnostic bookkeeping.

use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::pilot::{Pilot, Plan};
use firn_sim::sim::{Recording, Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowPreset;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::Plane;
use firn_sim::trials::Trial;
use firn_world::{Mountain, World};
use glam::DVec3;

const DEFAULT_RUNS: usize = 30;
const WARMUP_RUNS: usize = 3;
const TICKS_PER_RUN: usize = 1000;
const TICKS_PER_FRAME_60: f64 = 1000.0 / 60.0;

struct BenchCase {
    name: &'static str,
    snow: SnowPreset,
    ski: SkiPreset,
    slope_deg: f64,
    speed: f64,
    plan: Plan,
    /// When true, the skier runs a second pass along the first pass's track.
    second_pass: bool,
}

const CASES: &[BenchCase] = &[
    BenchCase {
        name: "firm_carve",
        snow: SnowPreset::FirmGroomed,
        ski: SkiPreset::AllMountain,
        slope_deg: 18.0,
        speed: 14.0,
        plan: Plan::Links {
            stick: 0.6,
            across: 0.7,
        },
        second_pass: false,
    },
    BenchCase {
        name: "deep_powder",
        snow: SnowPreset::ColdPowder,
        ski: SkiPreset::Powder,
        slope_deg: 25.0,
        speed: 11.0,
        plan: Plan::Links {
            stick: 0.55,
            across: 0.7,
        },
        second_pass: false,
    },
    BenchCase {
        name: "boilerplate_ice",
        snow: SnowPreset::Ice,
        ski: SkiPreset::Carver,
        slope_deg: 14.0,
        speed: 10.0,
        plan: Plan::Hold(0.45),
        second_pass: false,
    },
    BenchCase {
        name: "repeated_tracks",
        snow: SnowPreset::SoftGroomed,
        ski: SkiPreset::AllMountain,
        slope_deg: 18.0,
        speed: 12.0,
        plan: Plan::Links {
            stick: 0.5,
            across: 0.6,
        },
        second_pass: true,
    },
    BenchCase {
        name: "tile_boundaries",
        snow: SnowPreset::FirmGroomed,
        ski: SkiPreset::AllMountain,
        slope_deg: 24.0,
        speed: 22.0,
        plan: Plan::Glide,
        second_pass: false,
    },
];

pub fn run(args: &[String]) -> Result<(), String> {
    let mut spikes = false;
    let mut runs = DEFAULT_RUNS;
    let mut ticks = TICKS_PER_RUN;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--spikes" => {
                spikes = true;
                i += 1;
            }
            "--runs" if i + 1 < args.len() => {
                runs = args[i + 1]
                    .parse::<usize>()
                    .map_err(|_| "expected integer for --runs")?
                    .max(1);
                i += 2;
            }
            "--ticks" if i + 1 < args.len() => {
                ticks = args[i + 1]
                    .parse::<usize>()
                    .map_err(|_| "expected integer for --ticks")?
                    .max(100);
                i += 2;
            }
            other => return Err(format!("unknown bench flag: {other}")),
        }
    }

    let out_dir = Path::new("evidence/bench");
    fs::create_dir_all(out_dir).map_err(|e| format!("create evidence/bench: {e}"))?;
    if spikes {
        mountain_trace(runs, out_dir)?;
    }

    println!(
        "Firn simulation benchmark (release protocol: {WARMUP_RUNS} warmup + {runs} runs x {ticks} ticks = {} ticks/case)\n",
        runs * ticks
    );
    println!(
        "{:<16} {:>7} {:>5} | {:>8} {:>8} {:>8} {:>9} | {:>8} {:>8} | {:>10}",
        "case",
        "n_ticks",
        "runs",
        "p50 us",
        "p95 us",
        "p99 us",
        "worst us",
        "fr p50ms",
        "fr p95ms",
        "run spread"
    );
    println!("{}", "-".repeat(106));

    let mut csv = String::from(
        "case,n_ticks,n_runs,tick_p50_us,tick_p95_us,tick_p99_us,tick_max_us,frame60_p50_ms,frame60_p95_ms,frame60_p99_ms,run_mean_us,run_sd_us,run_min_us,run_max_us\n",
    );

    for case in CASES {
        let hill = Plane::preset(case.slope_deg, case.snow);
        let spawn = Spawn {
            x: 0.0,
            z: 0.0,
            heading: DVec3::Z,
            speed: case.speed,
        };
        let setup = Setup {
            ski: case.ski,
            seed: 42,
            ..Setup::default()
        };

        // Pre-record inputs so timing measures pure `Sim::step` without pilot cost.
        let rec = record_case(&hill, spawn, setup, case.plan, ticks);
        let inputs: Vec<InputFrame> = rec.ticks().collect();

        // Warm-up runs.
        for _ in 0..WARMUP_RUNS {
            let mut sim = Sim::new(&hill, spawn, setup);
            if case.second_pass {
                for inp in &inputs {
                    sim.step(&hill, inp);
                }
                sim.restart(&hill, spawn);
            }
            for inp in &inputs {
                sim.step(&hill, inp);
            }
            black_box(sim.snapshot().com);
        }

        let mut trace = spikes.then(|| TickTrace::new(ticks, runs));
        let mut tick_us = Vec::with_capacity(runs * ticks);
        let mut run_means = Vec::with_capacity(runs);

        for _ in 0..runs {
            let mut sim = Sim::new(&hill, spawn, setup);
            if case.second_pass {
                // Carve the first pass so the measured second pass skis over existing tracks.
                for inp in &inputs {
                    sim.step(&hill, inp);
                }
                sim.restart(&hill, spawn);
            }
            let run_start = Instant::now();
            for (i, inp) in inputs.iter().enumerate() {
                let t0 = Instant::now();
                sim.step(&hill, black_box(inp));
                let us = t0.elapsed().as_nanos() as f64 * 1e-3;
                tick_us.push(us);
                if let Some(trace) = &mut trace {
                    trace.record(i, us, &sim);
                }
            }
            let mean_us = run_start.elapsed().as_secs_f64() * 1e6 / inputs.len() as f64;
            run_means.push(mean_us);
            black_box(sim.snapshot().com);
        }

        if let Some(trace) = trace {
            trace.write(out_dir, case.name, 0)?;
        }
        tick_us.sort_by(f64::total_cmp);
        let p50 = percentile(&tick_us, 0.50);
        let p95 = percentile(&tick_us, 0.95);
        let p99 = percentile(&tick_us, 0.99);
        let worst = *tick_us.last().unwrap_or(&0.0);

        let fr_p50 = p50 * TICKS_PER_FRAME_60 * 1e-3;
        let fr_p95 = p95 * TICKS_PER_FRAME_60 * 1e-3;
        let fr_p99 = p99 * TICKS_PER_FRAME_60 * 1e-3;

        let (run_mean, run_sd, run_min, run_max) = mean_sd_range(&run_means);

        println!(
            "{:<16} {:>7} {:>5} | {:>8.2} {:>8.2} {:>8.2} {:>9.2} | {:>8.3} {:>8.3} | {:>4.1}±{:.1}us",
            case.name,
            tick_us.len(),
            runs,
            p50,
            p95,
            p99,
            worst,
            fr_p50,
            fr_p95,
            run_mean,
            run_sd
        );

        let _ = writeln!(
            csv,
            "{},{},{},{:.3},{:.3},{:.3},{:.3},{:.4},{:.4},{:.4},{:.3},{:.3},{:.3},{:.3}",
            case.name,
            tick_us.len(),
            runs,
            p50,
            p95,
            p99,
            worst,
            fr_p50,
            fr_p95,
            fr_p99,
            run_mean,
            run_sd,
            run_min,
            run_max,
        );
    }

    let csv_path = out_dir.join("sim_bench.csv");
    fs::write(&csv_path, csv).map_err(|e| format!("write {}: {e}", csv_path.display()))?;
    println!("\nWrote {}", csv_path.display());
    Ok(())
}

fn record_case(hill: &Plane, spawn: Spawn, setup: Setup, plan: Plan, ticks: usize) -> Recording {
    let mut sim = Sim::new(hill, spawn, setup);
    let mut pilot = Pilot::new(plan, setup.seed);
    let mut rec = Recording::new(spawn, setup);
    for _ in 0..ticks {
        let inp = if sim.fall().is_some() {
            InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::default())
        } else {
            pilot.drive(&sim, hill)
        };
        rec.push(inp);
        sim.step(hill, &inp);
    }
    rec
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn mean_sd_range(vals: &[f64]) -> (f64, f64, f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let n = vals.len() as f64;
    let mean = vals.iter().sum::<f64>() / n;
    let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (mean, var.sqrt(), min, max)
}

#[derive(Debug, PartialEq)]
struct TickWork {
    iterations: [usize; 2],
    samples: usize,
    tiles: usize,
    parcels: usize,
    com: DVec3,
}

/// `bench --spikes` groups repeated timings by input tick, so a scheduler
/// interruption can be distinguished from work that recurs on every descent.
/// Keep clocks and formatting out of the simulation and CSV I/O out of the run.
struct TickTrace {
    times: Vec<Vec<f64>>,
    work: Vec<TickWork>,
}

impl TickTrace {
    fn new(ticks: usize, runs: usize) -> Self {
        Self {
            times: (0..ticks).map(|_| Vec::with_capacity(runs)).collect(),
            work: Vec::with_capacity(ticks),
        }
    }

    fn record(&mut self, i: usize, us: f64, sim: &Sim) {
        let skis = sim.skier.skis.each_ref();
        let work = TickWork {
            iterations: skis.map(|k| k.report.iterations),
            samples: skis.iter().map(|k| k.samples()).sum(),
            tiles: sim.tiles.len(),
            parcels: sim.spray.parcels.len(),
            com: sim.snapshot().com,
        };
        if self.times[i].is_empty() {
            self.work.push(work);
        } else {
            assert_eq!(work, self.work[i], "replay diverged at tick {}", i + 1);
        }
        self.times[i].push(us);
    }

    fn write(self, dir: &Path, name: &str, warm_frames: usize) -> Result<(), String> {
        let mut csv = String::from(
            "tick,frame,p50_us,max_us,left_iters,right_iters,samples,tiles,parcels,x,y,z\n",
        );
        for (i, (mut times, work)) in self.times.into_iter().zip(self.work).enumerate() {
            let TickWork {
                iterations: [l, r],
                samples,
                tiles,
                parcels,
                com: p,
            } = work;
            times.sort_unstable_by(f64::total_cmp);
            let tick = i + 1;
            let frame = capture_frame(tick, warm_frames);
            writeln!(
                csv,
                "{tick},{frame},{:.3},{:.3},{l},{r},{samples},{tiles},{parcels},{},{},{}",
                percentile(&times, 0.5),
                percentile(&times, 1.),
                p.x,
                p.y,
                p.z
            )
            .unwrap();
        }
        fs::write(dir.join(format!("{name}_ticks.csv")), csv).map_err(|e| e.to_string())
    }
}

// Tick numbers start at one. At 60 Hz, frames take 16, 17, 17 ticks.
fn capture_frame(tick: usize, warm_frames: usize) -> isize {
    (tick * 60).div_ceil(1000) as isize - 1 - warm_frames as isize
}

/// Match capture/robot.rs's robot-mountain-links start and 60 Hz drains.
fn mountain_trace(runs: usize, dir: &Path) -> Result<(), String> {
    const WARM: usize = 45 + 30;
    const FRAMES: usize = WARM + 600;
    let trial = Trial::named("links-firm").unwrap();
    let preset = &firn_sim::weather::presets()[0];
    let bytes = fs::read("cache/world.bin")
        .map_err(|e| format!("bench --spikes needs cache/world.bin: {e}"))?;
    let mut world = World::from_bytes(&bytes)?;
    drop(bytes);
    world.apply_conditions(preset, &Default::default());
    let z = 2800.;
    let x = Mountain::parse(firn_world::MOUNTAIN)?.piste_x(z);
    let n = world.surface(x, z).normal();
    let down = DVec3::new(n.x, 0., n.z).normalize_or(DVec3::Z);
    let spawn = Spawn {
        x,
        z,
        heading: glam::DQuat::from_rotation_y(trial.start) * down,
        speed: trial.speed,
    };
    let wind = preset.hours.last().map_or(DVec3::ZERO, |h| {
        let speed = h.wind.max(0.);
        DVec3::new(-h.wind_from.sin() * speed, 0., h.wind_from.cos() * speed)
    });
    let setup = Setup {
        ski: SkiPreset::AllMountain,
        seed: preset.seed,
        wind,
        ..Setup::default()
    };
    let mut trace = TickTrace::new(FRAMES * 1000 / 60, runs);
    for _ in 0..runs {
        let mut sim = Sim::new(&world, spawn, setup);
        let mut pilot = Pilot::new(trial.plan, 42);
        for frame in 0..FRAMES {
            for i in frame * 1000 / 60..(frame + 1) * 1000 / 60 {
                let start = Instant::now();
                let input = pilot.drive(&sim, &world);
                sim.step(&world, &input);
                trace.record(i, start.elapsed().as_secs_f64() * 1e6, &sim);
            }
            sim.marks.drain();
            sim.spray.drain_new();
            sim.tiles.drain_dirty();
        }
    }
    trace.write(dir, "mountain_links", WARM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_match_the_capture_frame_after_warmup() {
        for frame in 0..675 {
            for tick in frame * 1000 / 60 + 1..=(frame + 1) * 1000 / 60 {
                assert_eq!(capture_frame(tick, 75), frame as isize - 75);
            }
        }
        assert_eq!(capture_frame(10_968, 75), 583);
    }
}
