//! Offline audio renderer and numerical analyser for Firn (`SPEC.md` section 13.2).
//!
//! Drives `DemoSim` on `TestHill` through every lane plus scripted showcase scenes,
//! writes 16-bit stereo 48 kHz WAVs to `evidence/11/audio/`, analyses spectrum,
//! envelope, crest factor and modulation spectrum, and benchmarks real-time cost.
//!
//! Add `-- --foley` for six 48 kHz scenes and their spectrograms in
//! `evidence/foley/` (requires ffmpeg on PATH).
//!
//! Run with: `cargo run -p firn-app --example render_audio --release`

#[path = "render_audio/foley.rs"]
mod foley;
use std::f32::consts::TAU;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use firn_app::audio::config::DEFAULT_AUDIO_RON;
use firn_app::audio::{
    Ambience, AudioConfig, DEFAULT_SAMPLE_RATE, MixVolumes, SkiSoundState, SoundEvent, SoundState,
    Synth, UiSound,
};
use firn_sim::demo::{DemoSim, TICK};
use firn_sim::glam::DVec3;
use firn_sim::snapshot::{SimEvent, SkierMode};
use firn_sim::snow::SurfaceKind;
use firn_sim::test_hill::{LANES, Lane, TestHill};

const SAMPLE_RATE: u32 = DEFAULT_SAMPLE_RATE as u32;
const FRAMES_PER_TICK: usize = 48; // 1 ms tick @ 48 kHz

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = AudioConfig::from_ron(DEFAULT_AUDIO_RON)?;
    if std::env::args().nth(1).as_deref() == Some("--foley") {
        return Ok(foley::render(&config)?);
    }
    let out_dir = Path::new("evidence/11/audio");
    fs::create_dir_all(out_dir)?;

    let hill = TestHill::default();

    let mut rows: Vec<(String, Analysis)> = Vec::new();

    println!(
        "Rendering TestHill lanes and scripted scenarios to {}...",
        out_dir.display()
    );
    println!();

    // 1. Render every lane of TestHill driven by DemoSim.
    for &lane in &LANES {
        let name = format!("lane_{}", lane_slug(lane));
        let stereo = render_lane(&hill, lane, &config);
        write_wav_i16_stereo(&out_dir.join(format!("{name}.wav")), SAMPLE_RATE, &stereo)?;
        let metrics = analyse(&stereo, SAMPLE_RATE as f32);
        rows.push((name, metrics));
    }

    // 2. Scripted "hockey stop on ice".
    {
        let name = "scripted_hockey_stop_ice".to_string();
        let stereo = render_hockey_stop_ice(&config);
        write_wav_i16_stereo(&out_dir.join(format!("{name}.wav")), SAMPLE_RATE, &stereo)?;
        rows.push((name, analyse(&stereo, SAMPLE_RATE as f32)));
    }

    // 3. Scripted "powder landing".
    {
        let name = "scripted_powder_landing".to_string();
        let stereo = render_powder_landing(&config);
        write_wav_i16_stereo(&out_dir.join(format!("{name}.wav")), SAMPLE_RATE, &stereo)?;
        rows.push((name, analyse(&stereo, SAMPLE_RATE as f32)));
    }

    // 4. Scripted impacts + UI clicks showcase.
    {
        let name = "scripted_impacts_and_ui".to_string();
        let stereo = render_impacts_and_ui(&config);
        write_wav_i16_stereo(&out_dir.join(format!("{name}.wav")), SAMPLE_RATE, &stereo)?;
        rows.push((name, analyse(&stereo, SAMPLE_RATE as f32)));
    }

    // 5. High-altitude storm + forest ambience bed.
    {
        let name = "scripted_ambience_storm".to_string();
        let stereo = render_ambience_storm(&config);
        write_wav_i16_stereo(&out_dir.join(format!("{name}.wav")), SAMPLE_RATE, &stereo)?;
        rows.push((name, analyse(&stereo, SAMPLE_RATE as f32)));
    }

    // Print report table and save CSV.
    println!(
        "{:<26} {:>6} {:>7} {:>6} {:>7} {:>5} {:>5} {:>5} {:>5} {:>5} {:>8} {:>6}",
        "Clip",
        "Peak",
        "RMS dB",
        "Crest",
        "CentHz",
        "Sub%",
        "Low%",
        "Mid%",
        "Hi%",
        "Air%",
        "Mod15-60",
        "LRcorr"
    );
    println!("{}", "-".repeat(106));

    let mut csv = String::from(
        "clip,peak,rms_db,crest_db,centroid_hz,sub_pct,low_pct,mid_pct,high_pct,air_pct,mod_15_60_idx,mod_15_60_share,lr_corr\n",
    );
    for (name, m) in &rows {
        println!(
            "{:<26} {:>6.3} {:>7.1} {:>6.1} {:>7.0} {:>5.1} {:>5.1} {:>5.1} {:>5.1} {:>5.1} {:>8.4} {:>6.2}",
            name,
            m.peak,
            m.rms_db,
            m.crest_db,
            m.centroid_hz,
            m.bands_pct[0],
            m.bands_pct[1],
            m.bands_pct[2],
            m.bands_pct[3],
            m.bands_pct[4],
            m.mod_15_60_idx,
            m.lr_corr,
        );
        csv.push_str(&format!(
            "{name},{:.5},{:.2},{:.2},{:.1},{:.2},{:.2},{:.2},{:.2},{:.2},{:.6},{:.4},{:.4}\n",
            m.peak,
            m.rms_db,
            m.crest_db,
            m.centroid_hz,
            m.bands_pct[0],
            m.bands_pct[1],
            m.bands_pct[2],
            m.bands_pct[3],
            m.bands_pct[4],
            m.mod_15_60_idx,
            m.mod_15_60_share,
            m.lr_corr,
        ));
    }
    fs::write(out_dir.join("analysis.csv"), csv)?;

    // Also inspect sub-segments of hockey_stop_ice and powder_landing.
    println!("\nSub-segment checks:");
    {
        let stereo = render_hockey_stop_ice(&config);
        let carve = analyse(&stereo[24_000 * 2..72_000 * 2], SAMPLE_RATE as f32);
        let flutter = analyse(&stereo[72_000 * 2..110_400 * 2], SAMPLE_RATE as f32);
        let stop = analyse(&stereo[110_400 * 2..172_800 * 2], SAMPLE_RATE as f32);
        println!(
            "  hockey_stop_ice carve   (0.5..1.5s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Mod15-60 {:.4} (share {:.2})",
            carve.rms_db, carve.centroid_hz, carve.mod_15_60_idx, carve.mod_15_60_share
        );
        println!(
            "  hockey_stop_ice flutter (1.5..2.3s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Mod15-60 {:.4} (share {:.2})",
            flutter.rms_db, flutter.centroid_hz, flutter.mod_15_60_idx, flutter.mod_15_60_share
        );
        println!(
            "  hockey_stop_ice skid    (2.3..3.6s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Mod15-60 {:.4} (share {:.2})",
            stop.rms_db, stop.centroid_hz, stop.mod_15_60_idx, stop.mod_15_60_share
        );
    }
    {
        let stereo = render_powder_landing(&config);
        let approach = analyse(&stereo[14_400 * 2..57_600 * 2], SAMPLE_RATE as f32);
        let air = analyse(&stereo[62_400 * 2..105_600 * 2], SAMPLE_RATE as f32);
        let landing = analyse(&stereo[105_600 * 2..134_400 * 2], SAMPLE_RATE as f32);
        let after = analyse(&stereo[134_400 * 2..206_400 * 2], SAMPLE_RATE as f32);
        println!(
            "  powder_landing approach (0.3..1.2s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Sub {:.1}% Low {:.1}%",
            approach.rms_db, approach.centroid_hz, approach.bands_pct[0], approach.bands_pct[1]
        );
        println!(
            "  powder_landing airborne (1.3..2.2s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Sub {:.1}% Low {:.1}%",
            air.rms_db, air.centroid_hz, air.bands_pct[0], air.bands_pct[1]
        );
        println!(
            "  powder_landing impact   (2.2..2.8s): RMS {:>5.1} dB | Peak {:.3} | Crest {:>4.1} dB | Sub {:.1}% Low {:.1}%",
            landing.rms_db,
            landing.peak,
            landing.crest_db,
            landing.bands_pct[0],
            landing.bands_pct[1]
        );
        println!(
            "  powder_landing rush     (2.8..4.3s): RMS {:>5.1} dB | Cent {:>5.0} Hz | Sub {:.1}% Low {:.1}%",
            after.rms_db, after.centroid_hz, after.bands_pct[0], after.bands_pct[1]
        );
    }

    // Benchmark render cost on one core.
    benchmark_render(&config);

    Ok(())
}

fn lane_slug(lane: Lane) -> &'static str {
    match lane {
        Lane::Groomed => "groomed",
        Lane::Powder => "powder",
        Lane::Ice => "ice",
        Lane::Crust => "crust",
        Lane::Moguls => "moguls",
        Lane::Gully => "gully",
        Lane::Seams => "seams",
        Lane::Drop => "drop",
    }
}

fn render_lane(hill: &TestHill, lane: Lane, config: &AudioConfig) -> Vec<f32> {
    let (start_z, speed) = match lane {
        Lane::Groomed => (60.0, 16.0),
        Lane::Powder => (60.0, 14.0),
        Lane::Ice => (60.0, 16.0),
        Lane::Crust => (60.0, 13.0),
        Lane::Moguls => (70.0, 12.0),
        Lane::Gully => (70.0, 17.0),
        Lane::Seams => (40.0, 16.0),
        Lane::Drop => (195.0, 15.0),
    };

    let mut sim = DemoSim::new(lane.centre() - 4.0, start_z, speed);
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let ticks = 6_000usize; // 6.0 s
    let mut out = vec![0.0f32; ticks * FRAMES_PER_TICK * 2];

    let ambience = Ambience {
        wind_speed: 5.5,
        murk: 0.25,
        altitude: 0.55,
        trees_nearby: if matches!(lane, Lane::Gully | Lane::Moguls) {
            0.35
        } else {
            0.15
        },
    };

    let mut was_airborne = false;
    for tick in 0..ticks {
        sim.step(hill);
        let mut snap = sim.snapshot().clone();

        // Enrich DemoSim kinematic stand-in for specialized lane phenomena:
        match lane {
            Lane::Ice => {
                // Hard boilerplate induces higher slip & grip stress through turns.
                for ski in &mut snap.skis {
                    ski.slip_speed *= 3.8;
                    ski.grip_used = (ski.grip_used * 1.45).min(0.98);
                }
            }
            Lane::Crust => {
                if tick > 0 && tick % 420 == 0 {
                    snap.events.push(SimEvent::CrustBreak {
                        ski: (tick / 420) % 2,
                    });
                }
            }
            Lane::Moguls => {
                // Mogul trough compressions create sharp load bumps echoed by the tail 1.0 m later.
                let bump_phase = tick % 480;
                if (0..18).contains(&bump_phase) {
                    let s = (tick / 480) % 2;
                    snap.skis[s].load += 320.0;
                }
                if tick > 0 && tick % 750 == 0 {
                    snap.events.push(SimEvent::PolePush);
                }
            }
            Lane::Drop => {
                // Simulate launching off the 3 m lip around z=220..232.
                let z = snap.com.z;
                if (220.0..233.0).contains(&z) {
                    snap.mode = SkierMode::Airborne;
                    if !was_airborne {
                        snap.events.push(SimEvent::Takeoff);
                        was_airborne = true;
                    }
                } else if was_airborne {
                    was_airborne = false;
                    snap.events.push(SimEvent::Landing { speed: 8.2 });
                }
            }
            _ => {}
        }

        // Listener looks slightly into the turn.
        let head_yaw = (snap.velocity.x as f32).atan2(snap.velocity.z as f32) * 0.65;
        let state = SoundState::from_snapshot(&snap, ambience, head_yaw);
        synth.set_state(state);
        for ev in &snap.events {
            if let Some(sev) = SoundEvent::from_sim_event(ev, &snap, head_yaw, hill) {
                synth.push_event(sev);
            }
        }

        let start = tick * FRAMES_PER_TICK * 2;
        synth.render(&mut out[start..start + FRAMES_PER_TICK * 2]);
    }
    out
}

fn render_hockey_stop_ice(config: &AudioConfig) -> Vec<f32> {
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let ticks = 4_500usize; // 4.5 s
    let mut out = vec![0.0f32; ticks * FRAMES_PER_TICK * 2];
    let ambience = Ambience {
        wind_speed: 6.0,
        murk: 0.2,
        altitude: 0.65,
        trees_nearby: 0.0,
    };

    for tick in 0..ticks {
        let t = tick as f32 * TICK as f32;
        let (speed, load, side_force, slip, grip, edge) = if t < 1.5 {
            // Fast firm carve on ice, building pressure.
            let u = t / 1.5;
            (
                20.0,
                550.0 + 300.0 * u,
                420.0 + 280.0 * u,
                0.35 + 0.45 * u,
                0.45 + 0.27 * u,
                0.72,
            )
        } else if t < 2.3 {
            // Grip approaching limit: 0.75..0.96 triggers distinct edge flutter warning.
            let u = (t - 1.5) / 0.8;
            (
                20.0 - 2.0 * u,
                850.0 + 350.0 * u,
                700.0 + 350.0 * u,
                0.8 + 2.2 * u,
                0.75 + 0.22 * u,
                0.92,
            )
        } else if t < 3.8 {
            // Full hockey stop skid across boilerplate ice!
            let u = (t - 2.3) / 1.5;
            let spd = (18.0 * (1.0 - u).powf(1.25)).max(0.0);
            let slp = (7.5 * (1.0 - u).powf(1.1)).max(0.0);
            let ld = 1150.0 * (1.0 - 0.65 * u) + 320.0;
            (spd, ld, ld * 0.85, slp, 0.98 * (1.0 - 0.3 * u), 1.05)
        } else {
            // Stopped on ice.
            (0.0, 420.0, 0.0, 0.0, 0.0, 0.2)
        };

        let make_ski = |pan: f32, factor: f32| SkiSoundState {
            attached: true,
            speed,
            load: load * factor,
            side_force: side_force * factor,
            slip_speed: slip,
            slip_angle: if (2.3..3.8).contains(&t) { 1.35 } else { 0.08 },
            edge_angle: edge,
            sinkage: 0.001,
            grip_used: grip,
            spray_rate: slip * 3.0,
            hardness: 0.98,
            surface: SurfaceKind::Ice,
            pan,
            rail: None,
        };

        let state = SoundState {
            airborne: false,
            crashed: false,
            rising: false,
            speed,
            airspeed: (speed * speed + 9.0).sqrt(),
            wind_azimuth: if t >= 2.3 { 1.1 } else { 0.15 },
            head_yaw: 0.0,
            listener: Default::default(),
            skis: [make_ski(-0.42, 0.85), make_ski(0.42, 1.15)],
            ambience,
            volumes: MixVolumes::default(),
        };
        synth.set_state(state);
        if tick == 2300 {
            synth.push_event(SoundEvent::EdgeChange {
                right: true,
                load: 1100.0,
            });
        }

        let start = tick * FRAMES_PER_TICK * 2;
        synth.render(&mut out[start..start + FRAMES_PER_TICK * 2]);
    }
    out
}

fn render_powder_landing(config: &AudioConfig) -> Vec<f32> {
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let ticks = 4_500usize; // 4.5 s
    let mut out = vec![0.0f32; ticks * FRAMES_PER_TICK * 2];
    let ambience = Ambience {
        wind_speed: 4.5,
        murk: 0.3,
        altitude: 0.72,
        trees_nearby: 0.25,
    };

    for tick in 0..ticks {
        let t = tick as f32 * TICK as f32;
        let airborne = (1.2..2.2).contains(&t);
        let speed = if t < 1.2 {
            17.0 + 5.0 * (t / 1.2)
        } else if airborne {
            24.0
        } else {
            let u = (t - 2.2) / 2.3;
            18.0 - 4.0 * u
        };

        // Landing compression load peak right after t = 2.2 s triggers powder whump too.
        let load = if airborne {
            0.0
        } else if (2.2..2.55).contains(&t) {
            let u = (t - 2.2) / 0.35;
            450.0 + 1350.0 * (u * std::f32::consts::PI).sin()
        } else {
            520.0 + 180.0 * (t * 2.5).sin().abs()
        };

        let sinkage = if airborne {
            0.0
        } else if (2.2..2.7).contains(&t) {
            0.34
        } else {
            0.26
        };

        let make_ski = |pan: f32| SkiSoundState {
            attached: true,
            speed,
            load,
            side_force: load * 0.45,
            slip_speed: if airborne { 0.0 } else { 0.9 },
            slip_angle: 0.1,
            edge_angle: 0.35,
            sinkage,
            grip_used: 0.25,
            spray_rate: if airborne { 0.0 } else { 14.0 },
            hardness: 0.06,
            surface: SurfaceKind::Powder,
            pan,
            rail: None,
        };

        let state = SoundState {
            airborne,
            crashed: false,
            rising: false,
            speed,
            airspeed: (speed * speed + 4.0).sqrt(),
            wind_azimuth: 0.2 * (t * 1.4).sin(),
            head_yaw: 0.0,
            listener: firn_app::audio::Listener {
                // Metres above a flat landing for the one-second flight.
                clearance: if airborne {
                    let u = t - 1.2;
                    (4.905 * u * (1. - u) + 0.085 * 9.81 * (0.5 - u).min(0.)).max(0.)
                } else {
                    0.
                },
                ..Default::default()
            },
            skis: [make_ski(-0.38), make_ski(0.38)],
            ambience,
            volumes: MixVolumes::default(),
        };
        synth.set_state(state);

        if tick == 1200 {
            synth.push_event(SoundEvent::Takeoff);
        }
        if tick == 2200 {
            synth.push_event(SoundEvent::Landing {
                speed: 9.8,
                softness: 0.92,
            });
        }

        let start = tick * FRAMES_PER_TICK * 2;
        synth.render(&mut out[start..start + FRAMES_PER_TICK * 2]);
    }
    out
}

fn render_impacts_and_ui(config: &AudioConfig) -> Vec<f32> {
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let ticks = 6_000usize; // 6.0 s
    let mut out = vec![0.0f32; ticks * FRAMES_PER_TICK * 2];

    let base = SoundState {
        ambience: Ambience {
            wind_speed: 3.0,
            murk: 0.15,
            altitude: 0.4,
            trees_nearby: 0.2,
        },
        ..SoundState::default()
    };
    synth.set_state(base);

    let schedule: &[(usize, SoundEvent)] = &[
        (200, SoundEvent::PolePush),
        (
            550,
            SoundEvent::Landing {
                speed: 7.5,
                softness: 0.1,
            },
        ), // hardpack slap
        (1050, SoundEvent::BindingRelease { ski: 0 }),
        (
            1450,
            SoundEvent::ObstacleHit {
                speed: 14.0,
                rock: false,
                pan: -0.45,
            },
        ), // tree
        (
            2050,
            SoundEvent::ObstacleHit {
                speed: 15.0,
                rock: true,
                pan: 0.45,
            },
        ), // rock
        (2650, SoundEvent::Crash { energy: 8500.0 }),
        (
            3050,
            SoundEvent::BodyImpact {
                speed: 9.0,
                softness: 0.55,
                pan: -0.35,
            },
        ),
        (
            3450,
            SoundEvent::BodyImpact {
                speed: 6.0,
                softness: 0.65,
                pan: 0.25,
            },
        ),
        (
            3850,
            SoundEvent::BodyImpact {
                speed: 3.5,
                softness: 0.70,
                pan: 0.0,
            },
        ),
        (4300, SoundEvent::Ui(UiSound::Move)),
        (4550, SoundEvent::Ui(UiSound::Move)),
        (4800, SoundEvent::Ui(UiSound::Select)),
        (5150, SoundEvent::Ui(UiSound::Back)),
        (5450, SoundEvent::Ui(UiSound::Drop)),
    ];

    let mut next = 0usize;
    for tick in 0..ticks {
        while next < schedule.len() && schedule[next].0 == tick {
            synth.push_event(schedule[next].1);
            next += 1;
        }
        let start = tick * FRAMES_PER_TICK * 2;
        synth.render(&mut out[start..start + FRAMES_PER_TICK * 2]);
    }
    out
}

fn render_ambience_storm(config: &AudioConfig) -> Vec<f32> {
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let state = SoundState {
        ambience: Ambience {
            wind_speed: 14.0,
            murk: 0.85,
            altitude: 0.9,
            trees_nearby: 0.85,
        },
        ..SoundState::default()
    };
    synth.set_state(state);
    let mut out = vec![0.0f32; (SAMPLE_RATE as usize * 5) * 2];
    synth.render(&mut out);
    out
}

fn benchmark_render(config: &AudioConfig) {
    let trials = 30usize;
    let seconds_per_trial = 5.0f64;
    let frames = (SAMPLE_RATE as f64 * seconds_per_trial) as usize;
    let mut buf = vec![0.0f32; frames * 2];

    // Worst-case busy state: both skis on ice + wind + ambience + periodic impacts.
    let mut synth = Synth::new(SAMPLE_RATE as f32, config.clone());
    let mut snap = firn_sim::snapshot::Snapshot {
        mode: SkierMode::Skiing,
        velocity: DVec3::new(4.0, -5.0, 24.0),
        ..firn_sim::snapshot::Snapshot::default()
    };
    for i in 0..2 {
        snap.skis[i].attached = true;
        snap.skis[i].load = 780.0;
        snap.skis[i].side_force = 640.0;
        snap.skis[i].slip_speed = 2.8;
        snap.skis[i].edge_angle = 0.82;
        snap.skis[i].sinkage = 0.14;
        snap.skis[i].grip_used = 0.88;
        snap.skis[i].hardness = 0.92;
        snap.skis[i].surface = if i == 0 {
            SurfaceKind::Ice
        } else {
            SurfaceKind::Groomed
        };
    }
    let state = SoundState::from_snapshot(
        &snap,
        Ambience {
            wind_speed: 11.0,
            murk: 0.6,
            altitude: 0.8,
            trees_nearby: 0.7,
        },
        0.35,
    );
    synth.set_state(state);

    // Warm-up.
    synth.render(&mut buf);

    let mut pcts = Vec::with_capacity(trials);
    let mut checksum = 0.0f64;
    for t in 0..trials {
        synth.push_event(SoundEvent::Landing {
            speed: 8.0,
            softness: 0.4,
        });
        synth.push_event(SoundEvent::CrustBreak {
            ski: (t % 2) as u8,
            load: 700.0,
        });
        let start = Instant::now();
        synth.render(&mut buf);
        let elapsed = start.elapsed().as_secs_f64();
        pcts.push((elapsed / seconds_per_trial) * 100.0);
        checksum += f64::from(buf[frames]);
    }

    pcts.sort_by(|a, b| a.total_cmp(b));
    let mean = pcts.iter().sum::<f64>() / trials as f64;
    let p50 = pcts[trials / 2];
    let p95 = pcts[((trials as f64 * 0.95) as usize).min(trials - 1)];
    let max = pcts[trials - 1];
    let var = pcts.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / trials as f64;
    let std_dev = var.sqrt();

    println!(
        "\nRender CPU benchmark (n={trials} trials x {seconds_per_trial:.0}s @ {SAMPLE_RATE} Hz stereo, single core):"
    );
    println!(
        "  mean={mean:.3}% ± {std_dev:.3}% | p50={p50:.3}% | p95={p95:.3}% | max={max:.3}% (budget < 3.0%, chk={checksum:.4})"
    );
}

// ============================================================================
// Hand-written 16-bit stereo PCM WAV writer
// ============================================================================

fn write_wav_i16_stereo(path: &Path, sample_rate: u32, stereo: &[f32]) -> std::io::Result<()> {
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(block_align);
    let sample_count = stereo.len() - (stereo.len() % 2);
    let data_bytes = (sample_count * 2) as u32;
    let riff_size = 36 + data_bytes;

    let mut w = BufWriter::new(File::create(path)?);
    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    w.write_all(&1u16.to_le_bytes())?; // PCM format = 1
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits_per_sample.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;

    for &s in &stereo[..sample_count] {
        let clamped = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let q = (clamped * 32767.0).round() as i16;
        w.write_all(&q.to_le_bytes())?;
    }
    w.flush()
}

// ============================================================================
// Spectral, envelope, crest factor & modulation analysis
// ============================================================================

struct Analysis {
    peak: f32,
    rms_db: f32,
    crest_db: f32,
    centroid_hz: f32,
    bands_pct: [f32; 5],
    mod_15_60_idx: f32,
    mod_15_60_share: f32,
    lr_corr: f32,
}

fn analyse(stereo: &[f32], sample_rate: f32) -> Analysis {
    let frames = stereo.len() / 2;
    let mut peak = 0.0f32;
    let mut sum_sq = 0.0f64;
    let mut l2 = 0.0f64;
    let mut r2 = 0.0f64;
    let mut lr = 0.0f64;

    for f in 0..frames {
        let l = stereo[f * 2];
        let r = stereo[f * 2 + 1];
        peak = peak.max(l.abs()).max(r.abs());
        sum_sq += f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r);
        l2 += f64::from(l) * f64::from(l);
        r2 += f64::from(r) * f64::from(r);
        lr += f64::from(l) * f64::from(r);
    }

    let rms = (sum_sq / (frames.max(1) * 2) as f64).sqrt() as f32;
    let rms_db = 20.0 * rms.max(1e-7).log10();
    let peak_db = 20.0 * peak.max(1e-7).log10();
    let crest_db = peak_db - rms_db;
    let lr_corr = if l2 > 1e-12 && r2 > 1e-12 {
        (lr / (l2 * r2).sqrt()) as f32
    } else {
        1.0
    };

    // Short-time FFT spectral centroid & 5-band energy.
    let win = 2048usize;
    let hop = 1024usize;
    let mut re = vec![0.0f32; win];
    let mut im = vec![0.0f32; win];
    let mut mag_acc = vec![0.0f64; win / 2];
    let mut pwr_acc = vec![0.0f64; win / 2];
    let mut pos = 0usize;
    while pos + win <= frames {
        for i in 0..win {
            let w = 0.5 * (1.0 - (TAU * i as f32 / (win - 1) as f32).cos());
            re[i] = 0.5 * (stereo[(pos + i) * 2] + stereo[(pos + i) * 2 + 1]) * w;
            im[i] = 0.0;
        }
        radix2_fft(&mut re, &mut im);
        for k in 1..(win / 2) {
            let p = f64::from(re[k]) * f64::from(re[k]) + f64::from(im[k]) * f64::from(im[k]);
            pwr_acc[k] += p;
            mag_acc[k] += p.sqrt();
        }
        pos += hop;
    }

    let bin_hz = f64::from(sample_rate) / win as f64;
    let mut c_num = 0.0f64;
    let mut c_den = 0.0f64;
    let mut bands = [0.0f64; 5];
    let mut total_pwr = 0.0f64;
    for k in 1..(win / 2) {
        let f = k as f64 * bin_hz;
        c_num += f * mag_acc[k];
        c_den += mag_acc[k];
        let p = pwr_acc[k];
        total_pwr += p;
        let b = if f < 120.0 {
            0
        } else if f < 500.0 {
            1
        } else if f < 2000.0 {
            2
        } else if f < 6000.0 {
            3
        } else {
            4
        };
        bands[b] += p;
    }
    let centroid_hz = if c_den > 1e-12 {
        (c_num / c_den) as f32
    } else {
        0.0
    };
    let mut bands_pct = [0.0f32; 5];
    if total_pwr > 1e-12 {
        for i in 0..5 {
            bands_pct[i] = (bands[i] / total_pwr * 100.0) as f32;
        }
    }

    // 15..60 Hz envelope modulation spectrum.
    let (mod_15_60_idx, mod_15_60_share) = modulation_15_60(stereo, sample_rate);

    Analysis {
        peak,
        rms_db,
        crest_db,
        centroid_hz,
        bands_pct,
        mod_15_60_idx,
        mod_15_60_share,
        lr_corr,
    }
}

fn modulation_15_60(stereo: &[f32], sample_rate: f32) -> (f32, f32) {
    let frames = stereo.len() / 2;
    let decim = (sample_rate / 1000.0).round().max(1.0) as usize;
    let env_rate = sample_rate / decim as f32;
    let env_len = frames / decim;
    let n = (env_len.min(4096)).next_power_of_two() / 2;
    if n < 64 {
        return (0.0, 0.0);
    }
    let mut env = vec![0.0f32; n];
    for i in 0..n {
        let mut acc = 0.0f32;
        for d in 0..decim {
            let idx = (i * decim + d) * 2;
            acc += 0.5 * (stereo[idx].abs() + stereo[idx + 1].abs());
        }
        env[i] = acc / decim as f32;
    }
    let mean = env.iter().sum::<f32>() / n as f32;
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for i in 0..n {
        let w = 0.5 * (1.0 - (TAU * i as f32 / (n - 1) as f32).cos());
        re[i] = (env[i] - mean) * w;
    }
    radix2_fft(&mut re, &mut im);

    let bin_hz = env_rate / n as f32;
    let mut band_p = 0.0f32;
    let mut total_p = 0.0f32;
    for k in 1..(n / 2) {
        let f = k as f32 * bin_hz;
        let p = re[k] * re[k] + im[k] * im[k];
        total_p += p;
        if (15.0..=60.0).contains(&f) {
            band_p += p;
        }
    }
    let dc_norm = (mean * mean * (n as f32) * (n as f32)).max(1e-12);
    let idx = band_p / dc_norm;
    let share = if total_p > 1e-12 {
        band_p / total_p
    } else {
        0.0
    };
    (idx, share)
}

fn radix2_fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -TAU / len as f32;
        let wlen_r = ang.cos();
        let wlen_i = ang.sin();
        let half = len / 2;
        for i in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for k in 0..half {
                let ur = re[i + k];
                let ui = im[i + k];
                let vr = re[i + k + half] * wr - im[i + k + half] * wi;
                let vi = re[i + k + half] * wi + im[i + k + half] * wr;
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + half] = ur - vr;
                im[i + k + half] = ui - vi;
                let nwr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = nwr;
            }
        }
        len <<= 1;
    }
}
