//! Six deterministic listening checks at the game mix, without normalisation.
use super::{SAMPLE_RATE, analyse, write_wav_i16_stereo};
use firn_app::audio::{Ambience, AudioConfig, SkiSoundState, SoundEvent, SoundState, Synth};
use firn_sim::snow::SurfaceKind;
use std::{f32::consts::PI, fs, io, path::Path, process::Command};

#[derive(Clone, Copy)]
enum Run {
    Straight,
    Turns,
    Stop,
    Powder,
    Jump,
    Fall,
}

pub(super) fn render(config: &AudioConfig) -> io::Result<()> {
    let dir = Path::new("evidence/foley");
    fs::create_dir_all(dir)?;
    for (run, name, seconds) in [
        (Run::Straight, "straight", 20),
        (Run::Turns, "turns", 12),
        (Run::Stop, "stop", 7),
        (Run::Powder, "powder", 12),
        (Run::Jump, "jump", 8),
        (Run::Fall, "fall", 9),
    ] {
        let mut mixer = Synth::new(SAMPLE_RATE as f32, config.clone());
        let mut out = vec![0.; seconds * SAMPLE_RATE as usize * 2];
        for (tick, buf) in out
            .as_chunks_mut::<{ 2 * SAMPLE_RATE as usize / 100 }>()
            .0
            .iter_mut()
            .enumerate()
        {
            drive(&mut mixer, run, tick);
            mixer.render(buf);
        }
        // Short edit fades at the file boundaries only.
        let frames = out.len() / 2;
        for (frame, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let gain = (frame.min(frames - 1 - frame) as f32 / 960.).min(1.);
            for x in pair {
                *x *= gain;
            }
        }
        let stats = analyse(&out, SAMPLE_RATE as f32);
        println!(
            "{name}: {seconds}s, peak {:.3}, RMS {:.1} dBFS",
            stats.peak, stats.rms_db
        );
        let wav = dir.join(format!("{name}.wav"));
        write_wav_i16_stereo(&wav, SAMPLE_RATE, &out)?;
        let status = Command::new("ffmpeg")
            .args(["-nostdin", "-loglevel", "error", "-y", "-i"])
            .arg(&wav)
            .args([
                "-lavfi",
                "showspectrumpic=s=1200x480:color=magma:scale=log:fscale=log:drange=80:limit=-20",
                "-frames:v",
                "1",
            ])
            .arg(dir.join(format!("{name}.png")))
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("spectrogram failed for {name}")));
        }
    }
    Ok(())
}

fn drive(m: &mut Synth, run: Run, tick: usize) {
    let t = tick as f32 / 100.;
    let speed;
    let mut surface = SurfaceKind::Groomed;
    let mut hardness = 0.58;
    let mut turn = 0.;
    let mut slip = 0.;
    let mut depth = 0.003;
    let mut state = SoundState {
        ambience: Ambience {
            wind_speed: 3.,
            murk: 0.1,
            altitude: 0.64,
            trees_nearby: 0.,
        },
        ..Default::default()
    };
    match run {
        Run::Straight => speed = 28. * t / 20.,
        Run::Turns | Run::Powder => {
            turn = (PI * t / 2.).sin();
            speed = 19. - 3. * turn.abs();
            slip = 0.22 * turn.abs();
            state.wind_azimuth = turn * 0.48;
            if tick > 0 && tick.is_multiple_of(200) {
                m.push_event(SoundEvent::EdgeChange {
                    right: tick.is_multiple_of(400),
                    load: 590.,
                });
            }
            if matches!(run, Run::Powder) {
                surface = SurfaceKind::Powder;
                hardness = 0.09;
                depth = 0.095 + 0.15 * turn.abs();
                state.ambience.trees_nearby = 0.7;
            }
        }
        Run::Stop => {
            surface = SurfaceKind::Ice;
            hardness = 0.99;
            turn = ((t - 1.8) / 1.2).clamp(0., 1.);
            speed = 22. * (1. - (t - 2.65) / 2.5).clamp(0., 1.);
            slip = (6. * turn.powi(4)).min(speed);
        }
        Run::Jump => {
            state.airborne = (260..435).contains(&tick);
            speed = 24.;
            if tick == 260 {
                m.push_event(SoundEvent::Takeoff);
            }
            if tick == 435 {
                m.push_event(SoundEvent::Landing {
                    speed: 6.7,
                    softness: 0.3,
                });
            }
        }
        Run::Fall => {
            state.ambience.trees_nearby = (t / 3.).min(1.);
            turn = ((t - 1.8) / 1.1).clamp(0., 1.);
            slip = turn.powi(3) * 4.;
            state.crashed = tick >= 305;
            speed = 21. * (1. - (t - 3.05) / 4.5).clamp(0., 1.);
            match tick {
                305 => {
                    m.push_event(SoundEvent::Crash { energy: 4800. });
                }
                319 => {
                    m.push_event(SoundEvent::BindingRelease { ski: 1 });
                }
                365 | 422 | 503 => {
                    m.push_event(SoundEvent::BodyImpact {
                        speed: speed * 0.58,
                        softness: 0.42,
                        pan: if tick == 422 { -0.42 } else { 0.38 },
                    });
                }
                _ => {}
            }
        }
    }
    state.speed = speed;
    state.airspeed = speed;
    state.skis = [-1., 1.].map(|side| {
        let weight = 1. + side * turn * 0.76;
        SkiSoundState {
            attached: !state.crashed,
            speed,
            surface,
            hardness,
            pan: side * 0.46,
            load: if state.airborne || state.crashed {
                0.
            } else {
                430. * weight
            },
            side_force: 420. * weight * turn.abs(),
            grip_used: turn.abs()
                * if matches!(run, Run::Stop | Run::Fall) {
                    1.15
                } else {
                    0.71
                },
            slip_speed: slip,
            sinkage: depth,
            spray_rate: turn.abs() * 9.,
            edge_angle: turn.abs() * 0.84,
            ..Default::default()
        }
    });
    m.set_state(state);
}
