//! cargo run --release -p firn-sim --example solver_bench
//! Pass --trace to emit the exact replay as round-trippable CSV instead.
//! Compare two trace files with cmp. RUNS overrides 30 for quick profiling.
//! FILTER selects a substring of rider/surface/line/pass.

use std::time::Instant;

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, ControlScheme, InputFrame};
use firn_sim::math::Pose;
use firn_sim::ski::{Ski, SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::skier::{Assist, Scene, Skier, SkierTuning};
use firn_sim::snow::{Marks, SnowPreset, SnowTiles, SnowTuning, Spray};
use firn_sim::test_hill::Plane;

const DT: f64 = 0.001;
const SETTLE: usize = 320;
const WARM: usize = 16;
const TICKS: usize = 160;

#[derive(Clone)]
struct Rider {
    skier: Skier,
    tiles: SnowTiles,
    spray: Spray,
    marks: Marks,
    snow: SnowTuning,
    solver: SolverTuning,
    input: InputFrame,
}

#[derive(Clone)]
enum Run {
    Sled(Box<Sled>),
    Skier(Box<Rider>),
}

impl Run {
    fn new(terrain: &Plane, skier: bool, powder: bool, line: &str) -> Self {
        let shape = SkiShape::preset(if powder {
            SkiPreset::Powder
        } else if skier {
            SkiPreset::AllMountain
        } else {
            SkiPreset::Carver
        });
        let snow = SnowTuning::default();
        let solver = SolverTuning::default();
        let (edge, steer, drift) = match line {
            "straight" => (0., 0., 0.),
            "carve" => (45., 0.65, 0.),
            "skid" => (12., 1., 1.),
            _ => unreachable!(),
        };
        let sideways = DVec3::X * (5. * drift);
        if skier {
            let mut skier = Skier::new(&shape, SkierTuning::default(), &solver);
            skier.place(terrain, 0., 0., DVec3::Z, 12.);
            skier.pelvis.velocity += sideways;
            skier.upper.velocity += sideways;
            for foot in &mut skier.feet {
                foot.velocity += sideways;
            }
            Self::Skier(Box::new(Rider {
                skier,
                tiles: SnowTiles::default(),
                spray: Spray::default(),
                marks: Marks::default(),
                snow,
                solver,
                input: InputFrame::from_axes(steer, 0., 0., drift, Buttons::default()),
            }))
        } else {
            let mut sled = Sled::new(&shape, 90., edge, snow, solver);
            sled.place(
                terrain,
                0.,
                0.,
                DVec3::Z,
                if line == "carve" { 7. } else { 12. },
            );
            sled.body.velocity += sideways;
            Self::Sled(Box::new(sled))
        }
    }

    fn tiles(&mut self) -> &mut SnowTiles {
        match self {
            Self::Sled(s) => &mut s.tiles,
            Self::Skier(s) => &mut s.tiles,
        }
    }

    fn step(&mut self, terrain: &Plane) {
        match self {
            Self::Sled(s) => {
                s.step(terrain, DT);
            }
            Self::Skier(s) => {
                let mut scene = Scene {
                    terrain,
                    tiles: &mut s.tiles,
                    spray: &mut s.spray,
                    marks: &mut s.marks,
                    snow: &s.snow,
                    solver: &s.solver,
                    wind: DVec3::ZERO,
                };
                s.skier.step(
                    &s.input,
                    ControlScheme::ExtendFlex,
                    Assist::SkilledLegs,
                    &mut scene,
                    DT,
                );
                s.spray.step(terrain, &mut s.tiles, DVec3::ZERO, DT);
            }
        }
    }

    fn skis(&self) -> &[Ski; 2] {
        match self {
            Self::Sled(s) => &s.skis,
            Self::Skier(s) => &s.skier.skis,
        }
    }

    fn trace(&self, name: &str, tick: usize) {
        let (poses, tiles, spray) = match self {
            Self::Sled(s) => (
                s.skis
                    .each_ref()
                    .map(|k| Pose::new(s.body.pose.point(k.mount.p), s.body.pose.q * k.mount.q)),
                &s.tiles,
                &s.spray,
            ),
            Self::Skier(s) => (s.skier.feet.each_ref().map(|b| b.pose), &s.tiles, &s.spray),
        };
        for (i, (pose, ski)) in poses.iter().zip(self.skis()).enumerate() {
            print!("{name},{tick},{i}");
            let r = &ski.report;
            for value in pose
                .p
                .to_array()
                .into_iter()
                .chain(pose.q.to_array())
                .chain(r.force.to_array())
                .chain(r.torque.to_array())
                .chain([
                    ski.pending_mass(),
                    tiles.net_mass(),
                    spray.airborne_mass(),
                    r.edge_angle,
                    r.slip_speed,
                    r.unbalanced,
                ])
            {
                assert!(value.is_finite(), "{name} tick {tick}");
                print!(",{value:?}");
            }
            println!(",{},{},{}", r.iterations, ski.samples(), r.crust_broke);
        }
    }
}

fn percentile(sorted: &[f64], p: usize) -> f64 {
    sorted[(p * sorted.len()).div_ceil(100) - 1]
}

fn measure(name: &str, terrain: &Plane, checkpoint: &Run, runs: usize) {
    let mut times = Vec::with_capacity(runs * TICKS);
    let mut medians = Vec::with_capacity(runs);
    let (mut passes, mut samples) = (0, 0);
    for _ in 0..runs {
        let mut run = checkpoint.clone();
        // Vec clones don't retain spare capacity. Warm that storage too.
        for _ in 0..WARM {
            run.step(terrain);
        }
        let first = times.len();
        for _ in 0..TICKS {
            let start = Instant::now();
            run.step(terrain);
            times.push(start.elapsed().as_secs_f64() * 1e6);
            for ski in run.skis() {
                passes += ski.report.iterations;
                samples += ski.samples();
            }
        }
        times[first..].sort_unstable_by(f64::total_cmp);
        medians.push(percentile(&times[first..], 50));
    }
    times.sort_unstable_by(f64::total_cmp);
    medians.sort_unstable_by(f64::total_cmp);
    let n = times.len() as f64;
    let p = |q| percentile(&times, q);
    let mean = medians.iter().sum::<f64>() / runs as f64;
    let variance = medians.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / runs as f64;
    println!(
        "{name},{runs},{TICKS},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{variance:.3}",
        p(50),
        p(95),
        p(99),
        p(100),
        passes as f64 / (2. * n),
        samples as f64 / n,
        medians[0],
        medians[runs - 1]
    );
}

fn main() {
    let trace = std::env::args().any(|s| s == "--trace");
    let filter = std::env::var("FILTER").unwrap_or_default();
    let runs = std::env::var("RUNS").map_or(30, |s| s.parse::<usize>().unwrap());
    assert!(runs > 0);
    if trace {
        println!(
            "case,tick,ski,x,y,z,qx,qy,qz,qw,fx,fy,fz,tx,ty,tz,pending_kg,tiles_kg,air_kg,edge_rad,slip_mps,residual_N,iterations,samples,crust_broke"
        );
    } else {
        println!(
            "case,runs,ticks_per_run,p50_us,p95_us,p99_us,worst_us,iterations_per_ski,samples_both,run_p50_min_us,run_p50_max_us,run_p50_variance_us2"
        );
    }
    for rider in ["sled", "skier"] {
        for (surface, preset) in [
            ("firm", SnowPreset::FirmGroomed),
            ("soft", SnowPreset::SoftGroomed),
            ("ice", SnowPreset::Ice),
            ("powder", SnowPreset::ColdPowder),
            ("crust", SnowPreset::Crust),
        ] {
            let skier = rider == "skier";
            let plane = Plane::preset(if skier { 15. } else { 0. }, preset);
            for line in ["straight", "carve", "skid"] {
                let mut tracks = SnowTiles::default();
                for pass in ["fresh", "tracked"] {
                    let name = format!("{rider}/{surface}/{line}/{pass}");
                    if !name.contains(&filter)
                        && !(pass == "fresh" && name.replace("fresh", "tracked").contains(&filter))
                    {
                        continue;
                    }
                    let mut run = Run::new(&plane, skier, preset == SnowPreset::ColdPowder, line);
                    *run.tiles() = std::mem::take(&mut tracks);
                    for tick in 1..=SETTLE + WARM + TICKS {
                        run.step(&plane);
                        if trace && name.contains(&filter) {
                            run.trace(&name, tick);
                        }
                        if !trace && tick == SETTLE && name.contains(&filter) {
                            measure(&name, &plane, &run, runs);
                        }
                    }
                    tracks = std::mem::take(run.tiles());
                }
            }
        }
    }
}
