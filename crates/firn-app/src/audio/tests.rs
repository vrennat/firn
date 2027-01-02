//! Offline DSP, voice-character, channel, and engine tests.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::thread;

use firn_sim::grind::Matter;
use firn_sim::math::Pcg32;
use firn_sim::snow::SurfaceKind;

use crate::audio::channel::{EventRing, StateTripleBuffer};
use crate::audio::config::{AudioConfig, DEFAULT_AUDIO_RON};
use crate::audio::params::{Ambience, MixVolumes, SkiSoundState, SoundEvent, SoundState, UiSound};
use crate::audio::synth::{DEFAULT_SAMPLE_RATE, Synth};

const SR: f32 = DEFAULT_SAMPLE_RATE;

#[test]
fn a_bounce_fades_the_slide_without_a_speed_change() {
    let config = AudioConfig::default();
    let mut mountain = super::voices::Mountain::new(SR, &config);
    let mut s = SoundState {
        crashed: true,
        speed: 33.,
        ..Default::default()
    };
    let mut power = |contact| {
        s.listener.body_contact = contact;
        s.listener.body_hardness = 0.8;
        let heard = StateTripleBuffer::new(s).fetch(&mut 1).unwrap();
        assert_eq!(heard.listener, s.listener);
        mountain.update(&heard, &config);
        // Let the gain ramps settle, then sample the last 50 ms.
        (0..24000)
            .map(|_| mountain.slide().powi(2))
            .skip(21600)
            .sum::<f32>()
    };
    assert_eq!(power(0.), 0.);
    let rubbing = power(1.);
    assert!(rubbing > 0.);
    assert!(power(0.) < rubbing * 0.0001);
}

/// Computes power spectrum via direct DFT over `mono` (power-of-two FFT for speed).
fn radix2_fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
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

fn rms_range(stereo: &[f32], start_frame: usize, end_frame: usize) -> f32 {
    let mut sum = 0.0f64;
    let count = (end_frame - start_frame) * 2;
    for &s in &stereo[start_frame * 2..end_frame * 2] {
        sum += f64::from(s) * f64::from(s);
    }
    (sum / count.max(1) as f64).sqrt() as f32
}

fn make_carve_state(
    surface: SurfaceKind,
    hardness: f32,
    speed: f32,
    slip_speed: f32,
    grip_used: f32,
) -> SoundState {
    let ski = |pan: f32| SkiSoundState {
        attached: true,
        speed,
        load: 650.0,
        side_force: 520.0,
        slip_speed,
        slip_angle: (slip_speed / speed.max(1.0)).atan(),
        edge_angle: 0.72,
        sinkage: if surface == SurfaceKind::Powder {
            0.25
        } else {
            0.004
        },
        grip_used,
        spray_rate: 4.0,
        hardness,
        surface,
        rail: None,
        pan,
    };
    SoundState {
        airborne: false,
        crashed: false,
        rising: false,
        speed,
        airspeed: speed,
        wind_azimuth: 0.0,
        head_yaw: 0.0,
        listener: Default::default(),
        skis: [ski(-0.4), ski(0.4)],
        ambience: Ambience::default(),
        volumes: MixVolumes {
            master: 1.0,
            snow: 1.0,
            wind: 0.0,
            ambience: 0.0,
            ui: 1.0,
            spatial: false,
            paused: false,
        },
    }
}

#[test]
fn rock_contact_rasps_in_a_straight_glide() {
    let cfg = AudioConfig::default();
    let rock = SkiSoundState {
        attached: true,
        speed: 25.,
        load: 280.,
        hardness: 1.,
        surface: SurfaceKind::Rock,
        ..Default::default()
    };
    let ice = |state: SkiSoundState| SkiSoundState {
        surface: SurfaceKind::Ice,
        ..state
    };
    let measure = |state| {
        let mut ski = super::snow::Ski::new(SR, &cfg, 21);
        ski.update(&state, &cfg);
        (0..4800).map(|_| ski.next(&cfg).0).collect::<Vec<_>>()
    };
    let grit = measure(rock)
        .iter()
        .zip(measure(ice(rock)))
        .map(|(rock, ice)| (rock - ice).abs())
        .fold(0., f32::max);
    assert!(grit > 0.001, "rock scrape peak {grit}");

    for state in [
        SkiSoundState { load: 0., ..rock },
        SkiSoundState { speed: 0., ..rock },
        SkiSoundState {
            attached: false,
            ..rock
        },
        SkiSoundState {
            rail: Some(Matter::Steel),
            ..rock
        },
    ] {
        assert_eq!(measure(state), measure(ice(state)));
    }
}

#[test]
fn config_parses_default_ron_and_partial_overrides() {
    let cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).expect("data/audio.ron must parse");

    let partial = AudioConfig::from_ron("AudioConfig(master_gain: 0.5)").expect("partial RON");
    let nested = AudioConfig::from_ron("AudioConfig(edge: EdgeConfig(carve_gain: 0.2))").unwrap();
    assert_eq!(nested.edge.carve_gain, 0.2);
    assert_eq!(nested.edge.scrape_gain, cfg.edge.scrape_gain);
    assert!((partial.master_gain - 0.5).abs() < 1e-6);
    assert!((partial.edge.carve_gain - AudioConfig::default().edge.carve_gain).abs() < 1e-6);
}

#[test]
fn random_parameters_no_nan_denormal_or_clip() {
    let cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap();
    let mut synth = Synth::new(SR, cfg);
    let mut rng = Pcg32::new(0x5EED_CAFE, 99);

    let block_frames = 480usize; // 10 ms blocks, including two rounds of invalid input
    let mut buf = vec![0.0f32; block_frames * 2];
    let mut max_peak = 0.0f32;
    let mut subnormal_count = 0usize;

    for block in 0..1000 {
        // Inject extreme and random states every 10 ms, plus occasional NaN/Inf.
        let mut st = SoundState {
            airborne: rng.unit() < 0.12,
            crashed: rng.unit() < 0.05,
            rising: false,
            speed: rng.range(0.0, 55.0) as f32,
            airspeed: rng.range(0.0, 65.0) as f32,
            wind_azimuth: rng.range(-PI as f64, PI as f64) as f32,
            head_yaw: rng.range(-PI as f64, PI as f64) as f32,
            listener: super::Listener {
                sluff: [rng.unit() as f32, rng.unit() as f32],
                glide: [rng.unit() as f32, rng.unit() as f32],
                scrape: [rng.unit() as f32, rng.unit() as f32],
                clearance: rng.range(0., 8.) as f32,
                ..Default::default()
            },
            skis: std::array::from_fn(|i| {
                let kind = SurfaceKind::ALL[(rng.next_u32() as usize) % SurfaceKind::ALL.len()];
                SkiSoundState {
                    attached: rng.unit() > 0.1,
                    speed: rng.range(0.0, 50.0) as f32,
                    load: rng.range(0.0, 3200.0) as f32,
                    side_force: rng.range(0.0, 2600.0) as f32,
                    slip_speed: rng.range(0.0, 18.0) as f32,
                    slip_angle: rng.range(0.0, 1.5) as f32,
                    edge_angle: rng.range(0.0, 1.4) as f32,
                    sinkage: rng.range(0.0, 0.5) as f32,
                    grip_used: rng.range(0.0, 1.2) as f32,
                    spray_rate: rng.range(0.0, 40.0) as f32,
                    hardness: rng.range(0.0, 1.0) as f32,
                    surface: kind,
                    rail: [
                        None,
                        Some(Matter::Steel),
                        Some(Matter::Plastic),
                        Some(Matter::Wood),
                    ][(rng.next_u32() % 4) as usize],
                    pan: if i == 0 { -0.5 } else { 0.5 },
                }
            }),
            ambience: Ambience {
                wind_speed: rng.range(0.0, 25.0) as f32,
                murk: rng.range(0.0, 1.0) as f32,
                altitude: rng.range(0.0, 1.0) as f32,
                trees_nearby: rng.range(0.0, 1.0) as f32,
            },
            volumes: MixVolumes {
                master: rng.range(0.6, 1.4) as f32,
                snow: rng.range(0.5, 1.4) as f32,
                wind: rng.range(0.5, 1.4) as f32,
                ambience: rng.range(0.5, 1.4) as f32,
                ui: 1.0,
                paused: rng.unit() < 0.03,
                spatial: false,
            },
        };
        if block % 500 == 123 {
            // Confirm sanitization handles invalid floats without ever poisoning DSP.
            st.speed = f32::NAN;
            st.skis[0].load = f32::INFINITY;
            st.wind_azimuth = f32::NEG_INFINITY;
            st.listener.sluff = [f32::NAN, f32::INFINITY];
            st.listener.clearance = f32::INFINITY;
        }
        synth.set_state(st);

        if block % 25 == 0 {
            let ev = match (block / 25) % 9 {
                0 => SoundEvent::Landing {
                    speed: 14.0,
                    softness: rng.unit() as f32,
                },
                1 => SoundEvent::PolePush,
                2 => SoundEvent::BindingRelease {
                    ski: (block % 2) as u8,
                },
                3 => SoundEvent::ObstacleHit {
                    speed: 18.0,
                    rock: (block / 25) % 2 == 0,
                    pan: 0.4,
                },
                4 => SoundEvent::Crash { energy: 12_000.0 },
                5 => SoundEvent::BodyImpact {
                    speed: 11.0,
                    softness: 0.5,
                    pan: -0.3,
                },
                6 => SoundEvent::CrustBreak {
                    ski: 0,
                    load: 1200.0,
                },
                7 => SoundEvent::EdgeChange {
                    right: true,
                    load: 900.0,
                },
                _ => SoundEvent::Ui(UiSound::Drop),
            };
            synth.push_event(ev);
        }

        synth.render(&mut buf);
        for &s in &buf {
            assert!(s.is_finite(), "non-finite sample {s} at block {block}");
            let a = s.abs();
            if a > max_peak {
                max_peak = a;
            }
            if s != 0.0 && a < f32::MIN_POSITIVE {
                subnormal_count += 1;
            }
        }
    }

    assert!(
        max_peak <= 0.98,
        "peak exceeded limiter ceiling 0.98: {max_peak}"
    );
    assert!(
        max_peak > 0.1,
        "synth output unexpectedly silent: {max_peak}"
    );
    assert_eq!(
        subnormal_count, 0,
        "detected {subnormal_count} subnormal outputs"
    );
}

#[test]
fn a_groove_sounds_on_the_side_of_the_ski_even_when_riding_switch() {
    use firn_sim::snapshot::{SimEvent, Snapshot};
    let ring = EventRing::new();
    for ski in 0..2 {
        for switch in [false, true] {
            let mut synth = Synth::new(SR, AudioConfig::default());
            let mut state = SoundState::default();
            state.volumes.wind = 0.;
            state.volumes.ambience = 0.;
            let right = (ski == 1) ^ switch;
            state.skis[ski].pan = if right { 0.52 } else { -0.52 };
            synth.set_state(state);
            let mut data = vec![0.; 14400];
            synth.render(&mut data);
            let hit = SimEvent::TrackCatch { ski, strength: 0.9 };
            let event = SoundEvent::from_sim_event(
                &hit,
                &Snapshot::default(),
                0.,
                &firn_sim::test_hill::TestHill::default(),
            )
            .unwrap();
            assert!(ring.push(event));
            assert_eq!(
                ring.pop(),
                Some(SoundEvent::TrackCatch {
                    ski: ski as u8,
                    strength: 0.9
                })
            );
            assert!(synth.push_event(event));
            synth.render(&mut data);
            let power = |i| {
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|v| v[i] * v[i])
                    .sum::<f32>()
            };
            assert!(power(usize::from(right)) > 1.5 * power(usize::from(!right)));
            assert!(rms_range(&data, 0, 960) > 0.001);
        }
    }
}

#[test]
fn gates_click_on_the_hit_side_then_the_flag_snaps() {
    use firn_sim::{glam::DVec3, snapshot::Snapshot};
    use firn_world::course::poles::Knock;
    let ring = EventRing::new();
    let snap = Snapshot::default();
    let render = |x, speed, panel| {
        let hit = Knock {
            at: snap.com + DVec3::X * x,
            speed,
            panel,
        };
        let event = SoundEvent::gate(hit, &snap, 0.);
        assert!(ring.push(event));
        let got = ring.pop().unwrap();
        assert_eq!(got, event);
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut state = SoundState::default();
        state.volumes.wind = 0.;
        state.volumes.ambience = 0.;
        synth.set_state(state);
        let mut audio = vec![0.; 2 * 12000];
        synth.render(&mut audio);
        assert!(synth.push_event(got));
        synth.render(&mut audio);
        audio
    };
    let power = |samples: &[f32], ear: usize| {
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| v[ear].powi(2))
            .sum::<f32>()
    };
    for (x, ear) in [(0.8, 0), (-0.8, 1)] {
        let wand = render(x, 19., false);
        let gate = render(x, 19., true);
        let graze = render(x, 4., true);
        assert!(power(&gate, ear) > 2. * power(&gate, 1 - ear));
        assert!(gate.iter().all(|v| v.is_finite() && v.abs() < 1.));
        assert_eq!(gate[..2 * 480], wand[..2 * 480]);
        let click = rms_range(&gate, 0, 480);
        assert!(click > 0.02 && click > 1.6 * rms_range(&graze, 0, 480));
        assert!(rms_range(&gate, 720, 1920) > 1.2 * rms_range(&wand, 720, 1920));
        assert!(rms_range(&gate, 9600, 12000) < 0.001);
    }
}

#[test]
fn each_heel_clicks_on_its_own_side() {
    use firn_sim::snapshot::{SimEvent, Snapshot};

    let snap = Snapshot::default();
    let ring = EventRing::new();
    for ski in 0..2 {
        let event = SoundEvent::from_sim_event(
            &SimEvent::BindingLatch { ski },
            &snap,
            0.,
            &firn_sim::test_hill::TestHill::default(),
        )
        .unwrap();
        assert!(ring.push(event));
        let event = ring.pop().unwrap();
        assert_eq!(event, SoundEvent::BindingLatch { ski: ski as u8 });
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut state = SoundState::default();
        state.volumes.wind = 0.;
        state.volumes.ambience = 0.;
        synth.set_state(state);
        let mut audio = [0.; 2 * 7200];
        synth.render(&mut audio);
        assert!(synth.push_event(event));
        synth.render(&mut audio);
        let stereo = audio.as_chunks::<2>().0;
        let power = |side: usize| stereo.iter().map(|v| v[side].powi(2)).sum::<f32>();
        assert!(power(ski) > power(1 - ski));
        assert!(
            rms_range(&audio, 0, 960) > 0.005,
            "heel {ski} missed its cue"
        );
        assert!(rms_range(&audio, 5760, 7200) < 0.001, "heel {ski} rang on");
    }
    assert_eq!(
        SoundEvent::from_sim_event(
            &SimEvent::BackUp,
            &snap,
            0.,
            &firn_sim::test_hill::TestHill::default()
        ),
        None
    );
}

// Time the blows in milliseconds. Keep the skier at rest to isolate the
// one-shots from the continuous sound of dragging across the snow.
const FRAMES_PER_MS: usize = SR as usize / 1000;

fn collision_rms(audio: &[f32], from_ms: usize, to_ms: usize) -> f32 {
    rms_range(audio, from_ms * FRAMES_PER_MS, to_ms * FRAMES_PER_MS)
}

fn collision(worn: f32, hits: &[(usize, SoundEvent)]) -> Vec<f32> {
    let mut synth = Synth::new(SR, AudioConfig::default());
    let mut state = SoundState {
        crashed: true,
        ..Default::default()
    };
    state.listener.worn = worn;
    for ski in &mut state.skis {
        ski.hardness = 0.82;
    }
    synth.set_state(state);
    let mut audio = vec![0.; 2 * SR as usize];
    synth.render(&mut audio[..2 * 250 * FRAMES_PER_MS]); // let the listener blend settle
    let mut start = 0;
    for &(ms, event) in hits {
        let at = ms * 2 * FRAMES_PER_MS;
        if at > start {
            synth.render(&mut audio[start..at]);
            start = at;
        }
        assert!(synth.push_event(event));
    }
    synth.render(&mut audio[start..]);
    assert!(audio.iter().all(|x| x.is_finite() && x.abs() < 0.9));
    assert!(collision_rms(&audio, 900, 1000) < 1e-6);
    audio
}

#[test]
fn collision_glance_ticks_but_only_a_square_hit_excites_the_trunk() {
    let hit = |speed, rock, worn| {
        let event = SoundEvent::ObstacleHit {
            speed,
            rock,
            pan: 0.3,
        };
        collision(worn, &[(0, event)])
    };
    let tick = hit(2., false, 1.);
    let trunk = hit(16., false, 1.);
    let rock = hit(16., true, 1.);
    let chase = hit(16., false, 0.);
    let attack = |s: &[f32]| collision_rms(s, 0, 12);
    let ring = |s: &[f32]| collision_rms(s, 80, 180);
    assert!(attack(&tick) > 0.003 && ring(&tick) < 0.0001);
    assert!(attack(&trunk) > 3. * attack(&tick));
    assert!(attack(&rock) > 0.02 && ring(&trunk) > 1.6 * ring(&rock));
    assert!(ring(&trunk) > 1.15 * ring(&chase));
}

#[test]
fn collision_after_release_uses_the_ground_under_the_skier() {
    use firn_sim::glam::DVec3;
    use firn_sim::snapshot::{SimEvent, Snapshot};
    use firn_sim::snow::{SnowPreset, SurfaceDesc};
    use firn_sim::test_hill::Plane;

    let mut s = Snapshot::default();
    for ski in &mut s.skis {
        ski.attached = false;
        ski.hardness = 1.;
        ski.pose.p.z = 350.;
    }
    let mut hill = Plane::preset(30., SnowPreset::ColdPowder);
    let hit = SimEvent::BodyImpact {
        position: DVec3::new(0.5, 0., 0.),
        speed: 5.4,
    };
    let impact = |hill: &Plane| SoundEvent::from_sim_event(&hit, &s, 0., hill).unwrap();
    assert!(matches!(impact(&hill), SoundEvent::BodyImpact { softness, .. } if softness > 0.5));
    hill.profile.surface = SurfaceDesc::of(SurfaceKind::Rock);
    hill.profile.surface.depth = 0.;
    let stone = impact(&hill);
    assert!(matches!(stone, SoundEvent::BodyOnRock { speed, pan } if speed == 5.4 && pan < 0.));
    let ring = EventRing::new();
    assert!(ring.push(stone));
    assert_eq!(ring.pop(), Some(stone));
    hill.profile.surface.depth = 0.11;
    assert!(matches!(impact(&hill), SoundEvent::BodyImpact { .. }));
}

#[test]
fn collision_on_rock_has_a_short_attack_and_leaves_headroom() {
    let rock = |speed| SoundEvent::BodyOnRock { speed, pan: 0.15 };
    let slow = collision(0., &[(0, rock(3.))]);
    let hard = collision(0., &[(0, rock(10.))]);
    let attack = |s: &[f32]| collision_rms(s, 0, 35);
    assert!(attack(&slow) > 0.01);
    assert!(
        attack(&hard) > 1.4 * attack(&slow),
        "{} vs {}",
        attack(&hard),
        attack(&slow)
    );
    assert!(collision_rms(&hard, 220, 280) < 0.001);
    let series = collision(
        1.,
        &[
            (0, rock(8.)),
            (33, rock(10.)),
            (90, rock(12.)),
            (180, rock(12.)),
        ],
    );
    let peak = series.iter().map(|s| s.abs()).fold(0., f32::max);
    assert!(peak < 0.95, "rock peak {peak}");
}

#[test]
fn collision_hears_the_heavier_blow_before_the_repeat_limit() {
    let rock = |speed| SoundEvent::BodyOnRock { speed, pan: -0.13 };
    let first = collision(0., &[(0, rock(3.))]);
    let double = collision(0., &[(0, rock(3.)), (27, rock(5.4))]);
    let echo = collision(0., &[(0, rock(3.)), (27, rock(3.))]);
    assert_eq!(first, echo);
    let at = 27 * 2 * FRAMES_PER_MS;
    assert_eq!(first[..at], double[..at]);
    let difference: Vec<_> = first.iter().zip(double).map(|(l, r)| l - r).collect();
    assert!(collision_rms(&difference, 27, 62) > 0.01);
}

#[test]
fn collision_packed_snow_has_a_thump_then_more_grit_than_powder() {
    let body = |speed, softness| {
        let event = SoundEvent::BodyImpact {
            speed,
            softness,
            pan: 0.3,
        };
        collision(1., &[(0, event)])
    };
    let packed = body(12., 0.18);
    let powder = body(12., 0.98);
    let tumble = body(3., 0.18);
    let attack = |s: &[f32]| collision_rms(s, 0, 12);
    assert!(attack(&packed) > 0.04 && attack(&packed) > 1.2 * attack(&powder));
    assert!(attack(&tumble) < 0.005 && collision_rms(&tumble, 50, 100) > 0.003);
    // Difference neighbouring frames in each ear to emphasise the scrape.
    let grit = |s: &[f32]| {
        s[2 * 40 * FRAMES_PER_MS..2 * 150 * FRAMES_PER_MS]
            .windows(3)
            .map(|w| (w[2] - w[0]).powi(2))
            .sum::<f32>()
    };
    assert!(grit(&packed) > 1.5 * grit(&powder));
}

#[test]
fn collision_releases_and_a_series_of_blows_leave_headroom() {
    use SoundEvent::*;
    let gentle = collision(1., &[(0, Crash { energy: 350. })]);
    assert!(collision_rms(&gentle, 0, 12) < 0.001);
    assert!(collision_rms(&gentle, 80, 180) > 0.005);
    let release = BindingRelease { ski: 0 };
    let boot = collision(1., &[(0, release)]);
    assert!(collision_rms(&boot, 0, 12) > 0.015);
    assert!(collision_rms(&boot, 20, 40) > 0.015);
    let tree = |speed| ObstacleHit {
        speed,
        rock: false,
        pan: 0.3,
    };
    let body = |speed| BodyImpact {
        speed,
        softness: 0.18,
        pan: 0.3,
    };
    let series = collision(
        1.,
        &[
            (0, Crash { energy: 18_000. }),
            (0, tree(16.)),
            (0, release),
            (0, BindingRelease { ski: 1 }),
            (0, body(12.)),
            (78, tree(9.)),
            (78, body(10.)),
            (173, tree(5.)),
            (173, body(6.)),
        ],
    );
    let peak = series[..2 * 250 * FRAMES_PER_MS]
        .iter()
        .map(|s| s.abs())
        .fold(0., f32::max);
    let rms = collision_rms(&series, 0, 250);
    let tail = collision_rms(&series, 400, 600);
    println!(
        "250 ms peak {peak}, RMS {rms}, crest {}, 400–600 ms RMS {tail}",
        peak / rms
    );
    assert!(peak > 0.3 && peak > 3. * rms);
    assert!(rms < 0.16 && tail < 0.4 * rms);
}

#[test]
fn lock_free_channels_roundtrip_and_multithread() {
    let tb = Arc::new(StateTripleBuffer::default());
    let ring = Arc::new(EventRing::new());

    let tb_c = Arc::clone(&tb);
    let ring_c = Arc::clone(&ring);

    let consumer = thread::spawn(move || {
        let mut read_idx = 1usize;
        let mut last_speed = -1.0f32;
        let mut states_seen = 0usize;
        let mut events_seen = 0usize;
        for _ in 0..200_000 {
            if let Some(st) = tb_c.fetch(&mut read_idx) {
                assert!(
                    st.speed >= last_speed,
                    "triple buffer returned stale state: {} < {}",
                    st.speed,
                    last_speed
                );
                last_speed = st.speed;
                states_seen += 1;
            }
            while let Some(_ev) = ring_c.pop() {
                events_seen += 1;
            }
            if last_speed >= 99.0 && events_seen >= 32 {
                break;
            }
        }
        (states_seen, events_seen)
    });

    let mut write_idx = 0usize;
    for i in 0..100 {
        let st = SoundState {
            speed: i as f32,
            ..SoundState::default()
        };
        tb.publish(&mut write_idx, &st);
        if i < 40 {
            let _ = ring.push(SoundEvent::Ui(UiSound::Move));
        }
    }

    let (states_seen, events_seen) = consumer.join().unwrap();
    assert!(states_seen >= 1);
    assert!(events_seen >= 1);
}

/// The strongest narrow tone in a straight glide: power in one bin of the
/// averaged spectrum over the median of the bins around it.
fn loudest_tone(config: AudioConfig, surface: SurfaceKind, speed: f32) -> (f32, f32) {
    let ski = |pan: f32| SkiSoundState {
        attached: true,
        speed,
        load: 450.0,
        side_force: 0.0,
        slip_speed: 0.0,
        slip_angle: 0.0,
        edge_angle: 0.0,
        sinkage: if surface == SurfaceKind::Powder {
            0.2
        } else {
            0.002
        },
        grip_used: 0.0,
        spray_rate: 0.0,
        hardness: match surface {
            SurfaceKind::Powder => 0.08,
            SurfaceKind::Ice | SurfaceKind::Rock => 1.0,
            _ => 0.55,
        },
        surface,
        rail: None,
        pan,
    };
    let mut synth = Synth::new(SR, config);
    synth.set_state(SoundState {
        airborne: false,
        crashed: false,
        rising: false,
        speed,
        airspeed: speed,
        wind_azimuth: 0.0,
        head_yaw: 0.0,
        listener: Default::default(),
        skis: [ski(-0.35), ski(0.35)],
        ambience: Ambience::default(),
        volumes: MixVolumes {
            master: 1.0,
            snow: 1.0,
            wind: 1.0,
            ambience: 0.0,
            ui: 1.0,
            spatial: false,
            paused: false,
        },
    });
    let frames = 96_000;
    let mut buf = vec![0.0f32; frames * 2];
    synth.render(&mut buf);
    let win = 8192usize;
    let mut power = vec![0.0f64; win / 2];
    let (mut re, mut im) = (vec![0.0f32; win], vec![0.0f32; win]);
    for start in (8000..frames - win).step_by(win / 2) {
        for i in 0..win {
            let w = 0.5 * (1.0 - (TAU * i as f32 / (win - 1) as f32).cos());
            re[i] = 0.5 * (buf[(start + i) * 2] + buf[(start + i) * 2 + 1]) * w;
            im[i] = 0.0;
        }
        radix2_fft(&mut re, &mut im);
        for (k, p) in power.iter_mut().enumerate() {
            *p += f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2);
        }
    }
    let mut worst = (0.0, 0.0);
    for k in 12..2048 {
        let mut near = power[k - 12..=k + 12].to_vec();
        near.sort_by(f64::total_cmp);
        let stands_out = (power[k] / near[12].max(1e-12)) as f32;
        if stands_out > worst.0 {
            worst = (stands_out, k as f32 * SR / win as f32);
        }
    }
    worst
}

#[test]
fn no_tone_rises_with_speed() {
    let config = AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap();
    for surface in SurfaceKind::ALL {
        let mut peaks = Vec::new();
        let mut worst = 0.0f32;
        for speed in [4, 10, 16, 22, 28] {
            let (ratio, hz) = loudest_tone(config.clone(), surface, speed as f32);
            worst = worst.max(ratio);
            // A persistent line at least 10 dB above its local median.
            if ratio >= 10.0 {
                peaks.push((speed, hz, ratio));
            }
        }
        println!(
            "{surface:?}: maximum narrow peak {:.2} dB",
            10. * worst.log10()
        );
        // Allow fixed recording colour. Reject a line that climbs with speed
        // over three measurements by more than two bins per step.
        assert!(
            !peaks
                .windows(3)
                .any(|w| w[1].1 > w[0].1 + 12.0 && w[2].1 > w[1].1 + 12.0),
            "{surface:?} moving tone (m/s, Hz, power ratio): {peaks:?}"
        );
    }
}

#[test]
fn pause_keeps_menu_audible_and_mutes_the_world() {
    let mut m = Synth::new(SR, AudioConfig::default());
    let mut s = make_carve_state(SurfaceKind::Ice, 1., 24., 3., 0.95);
    s.volumes.wind = 1.;
    let mut buf = vec![0.; 96000];
    m.set_state(s);
    m.render(&mut buf);
    assert!(rms_range(&buf, 40000, 48000) > 0.001);
    let at_pause = m.ski_distance_m();
    s.volumes.paused = true;
    m.set_state(s);
    m.render(&mut buf);
    assert_eq!(m.ski_distance_m(), at_pause);
    assert_eq!(rms_range(&buf, 40000, 48000), 0.);
    for sound in [UiSound::Move, UiSound::Select, UiSound::Back, UiSound::Drop] {
        m.push_event(SoundEvent::Ui(sound));
        m.render(&mut buf);
        assert!(rms_range(&buf, 0, 2400) > 0.001);
        assert_eq!(rms_range(&buf, 40000, 48000), 0.);
    }
    s.volumes.paused = false;
    m.set_state(s);
    m.render(&mut buf);
    assert!(m.ski_distance_m()[0] > at_pause[0]);
    assert!(rms_range(&buf, 40000, 48000) > 0.001);
}

#[test]
fn an_overtake_can_be_heard_behind_the_lens_and_across_a_jump() {
    use firn_sim::{
        glam::DVec3,
        snapshot::{SkierMode, Snapshot},
    };
    let own = Snapshot {
        mode: SkierMode::Airborne,
        velocity: DVec3::Z * 9.,
        ..Default::default()
    };
    let mut other = Snapshot {
        mode: SkierMode::Skiing,
        com: DVec3::new(4., 0., -2.),
        velocity: DVec3::new(4., 0., 19.),
        ..Default::default()
    };
    for k in &mut other.skis {
        k.attached = true;
        k.load = 420.;
        k.hardness = 0.82;
    }
    let hear = |other: &Snapshot, yaw| {
        let mut state = SoundState::from_snapshot(&own, Default::default(), yaw);
        state.hear_skiers(&own, [(1., other)]);
        state
    };
    let mut s = hear(&other, 0.);
    let [l, r] = s.listener.glide;
    assert!(l > 2. * r && s.listener.scrape[0] > 0.2);
    let back = hear(&other, PI);
    assert!((back.listener.glide[1] - l).abs() < 1e-5);
    let bus = StateTripleBuffer::new(s);
    assert_eq!(bus.fetch(&mut 1).unwrap().listener, s.listener);
    let mut synth = Synth::new(SR, AudioConfig::default());
    s.volumes.wind = 0.;
    s.volumes.ambience = 0.;
    let mut pcm = vec![0.; 48000];
    let mut power = |state| {
        synth.set_state(state);
        synth.render(&mut pcm);
        [0, 1].map(|ear| {
            pcm[24000 + ear..]
                .iter()
                .step_by(2)
                .map(|x| x * x)
                .sum::<f32>()
        })
    };
    let [a, b] = power(s);
    assert!(a > 2. * b && a > 0.01, "{a},{b}");
    s.volumes.snow = 0.;
    assert!(power(s).iter().all(|x| *x < 1e-6));
    other.velocity = DVec3::Z * 20.;
    assert_eq!(hear(&other, 0.).listener.scrape, [0.; 2]);
    other.com *= 7.;
    assert_eq!(hear(&other, 0.).listener.glide, [0.; 2]);
    other.com = DVec3::ZERO;
    other.mode = SkierMode::Airborne;
    assert_eq!(hear(&other, 0.).listener.glide, [0.; 2]);
}

#[test]
fn rolling_snow_crosses_the_sound_channel_and_keeps_moving_in_flight() {
    let mut s = SoundState {
        airborne: true,
        ..Default::default()
    };
    s.listener.sluff = [0.8, 0.05];
    s.listener.clearance = 1.65;
    let shared = StateTripleBuffer::new(s);
    let mut reader = 1;
    assert_eq!(shared.fetch(&mut reader).unwrap().listener, s.listener);
    let mut writer = 0;
    let mut m = Synth::new(SR, AudioConfig::default());
    let mut data = vec![0.; 96000];
    let mut measure = |state: SoundState| {
        shared.publish(&mut writer, &state);
        m.set_state(shared.fetch(&mut reader).unwrap());
        m.render(&mut data);
        [0, 1].map(|ear| {
            data[48000 + ear..]
                .iter()
                .step_by(2)
                .map(|x| x * x)
                .sum::<f32>()
        })
    };
    let [l, r] = measure(s);
    assert!(l > 0.01 && l > 12. * r);
    s.listener.sluff.reverse();
    let [l, r] = measure(s);
    assert!(r > 0.01 && r > 12. * l);
    s.volumes.snow = 0.;
    assert!(measure(s).iter().all(|v| *v < 1.0e-7));
    s.volumes.snow = 1.;
    s.volumes.paused = true;
    assert!(measure(s).iter().all(|v| *v < 1.0e-7));
    s.volumes.paused = false;
    s.listener.sluff = [0.; 2];
    assert!(measure(s).iter().all(|v| *v < 1.0e-6));
}

// Energy of changes between consecutive samples on each stereo channel.
fn treble(stereo: &[f32]) -> f32 {
    stereo.windows(3).map(|w| (w[2] - w[0]).powi(2)).sum()
}

#[test]
fn racing_wind_grows_brighter_at_similar_level_even_in_a_tuck() {
    for tuck in [0., 1.] {
        let tones = [40.75, 50., 60., 73.76].map(|airspeed| {
            let mut synth = Synth::new(SR, AudioConfig::default());
            let mut state = SoundState {
                airspeed,
                ..Default::default()
            };
            state.listener.tuck = tuck;
            synth.set_state(state);
            let mut samples = vec![0.; 96000];
            synth.render(&mut samples);
            let rms = rms_range(&samples, 12000, 48000);
            (rms, treble(&samples[24000..]) / rms.powi(2))
        });
        for &[(first, low), (second, high)] in tones.array_windows() {
            assert!((0.97..1.03).contains(&(second / first)), "{tones:?}");
            assert!(high > 1.02 * low, "{tones:?}");
        }
    }
}

#[test]
fn sustained_air_loses_brightness_while_a_skimming_hop_keeps_the_wind() {
    let sound = |gap: f32, block: usize| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut s = SoundState {
            airborne: true,
            speed: 24.,
            airspeed: 24.,
            ..Default::default()
        };
        s.listener.clearance = gap;
        synth.set_state(s);
        let mut samples = vec![0.; 96000];
        for piece in samples.chunks_mut(block * 2) {
            synth.render(piece);
        }
        samples
    };
    let close = sound(0., 512);
    assert_eq!(close, sound(0.05, 113));
    let high = sound(2., 512);
    assert!(treble(&high[24000..]) < 0.22 * treble(&close[24000..]));
    let rms = |x: &[f32]| rms_range(x, 12000, 48000);
    assert!(rms(&high) > 0.1 * rms(&close));
    assert_eq!(high, sound(2., 113));
}

#[test]
fn a_gust_in_the_trees_is_heard_on_its_side() {
    let mut m = Synth::new(SR, AudioConfig::default());
    let mut buf = vec![0.; 96000];
    let mut s = SoundState::default();
    let mut ears = |rustle| {
        s.listener.rustle = rustle;
        m.set_state(s);
        m.render(&mut buf);
        let ear = |i: usize| {
            buf[24000 + i..]
                .iter()
                .step_by(2)
                .map(|x| x * x)
                .sum::<f32>()
        };
        [ear(0), ear(1)]
    };
    assert_eq!(ears([0.; 2]), [0.; 2]);
    let [left, right] = ears([1., 0.]);
    assert!(left > 2. * right, "{left} {right}");
}

#[test]
fn skating_breaks_the_crust_more_quietly_than_a_fast_descent() {
    // Keep the load pulse identical. Silence the continuous voices to
    // isolate the shovel attack before its echo arrives.
    let attack = |speed| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut state = SoundState::default();
        state.volumes.wind = 0.;
        state.volumes.ambience = 0.;
        state.skis[0].speed = speed;
        synth.set_state(state);
        synth.push_event(SoundEvent::CrustBreak { ski: 0, load: 800. });
        let mut out = [0.; 4096];
        synth.render(&mut out);
        rms_range(&out, 0, out.len() / 2)
    };
    let fast = attack(30.);
    let push = attack(8.);
    assert!(push > 0. && push < fast * 0.6, "push {push}, fast {fast}");
    assert_eq!(fast, attack(64.));
}

#[test]
fn a_fall_into_the_lake_splashes_goes_dull_and_drips_on_the_shore() {
    let state = SoundState {
        speed: 0.,
        ..Default::default()
    };
    // Seconds of sound, with the skier set on the shore after 2.5 of them.
    let fall = |speed: Option<[f32; 4]>| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        synth.set_state(state);
        let mut audio = vec![0.; 2 * 9 * SR as usize];
        let (lake, shore) = audio.split_at_mut(2 * 2500 * FRAMES_PER_MS);
        if let Some([along, down, depth, flat]) = speed {
            assert!(synth.push_event(SoundEvent::Splash {
                along,
                down,
                depth,
                flat,
                pan: 0.
            }));
        }
        synth.render(lake);
        assert!(synth.push_event(SoundEvent::Ashore));
        synth.render(shore);
        assert!(audio.iter().all(|x| x.is_finite() && x.abs() < 0.9));
        audio
    };
    let [dry, slow, fast, flat, steep, shallow] = [
        None,
        Some([2.7, 1.2, 1., 0.4]),
        Some([23., 9., 4., 0.4]),
        Some([11., 11., 4., 1.]),
        Some([11., 11., 4., 0.]),
        Some([11., 11., 0.15, 0.]),
    ]
    .map(fall);
    let heard = |a: &[f32], from, to| {
        let own: Vec<_> = a.iter().zip(&dry).map(|(a, d)| a - d).collect();
        collision_rms(&own, from, to)
    };
    println!(
        "ms from..to, slow, fast: {:?}",
        [
            (0, 120),
            (120, 400),
            (400, 1100),
            (1150, 1500),
            (1500, 2500),
            (2500, 4500),
            (4500, 7500),
            (8000, 9000)
        ]
        .map(|(a, b)| (a, b, heard(&slow, a, b), heard(&fast, a, b)))
    );
    assert!(heard(&fast, 0, 120) > 2. * heard(&slow, 0, 120));
    assert!(heard(&slow, 0, 120) > 0.01);
    // Less treble below the surface than as the head comes up again.
    let treble = |a: &[f32], from: usize, to: usize| {
        let part = &a[2 * from * FRAMES_PER_MS..2 * to * FRAMES_PER_MS];
        let edges: f32 = part.windows(3).map(|w| (w[2] - w[0]).powi(2)).sum();
        let all: f32 = part.iter().map(|x| x * x).sum();
        edges / all.max(1e-9)
    };
    println!(
        "ms treble {:?}",
        [(0, 40), (40, 120), (650, 1150), (1350, 1500)].map(|(a, b)| treble(&fast, a, b))
    );
    assert!(3. * treble(&fast, 650, 1150) < treble(&fast, 1350, 1500));
    // The water goes on after the slap. Feet first there is less of that slap and
    // more of the thump, but not in the shallows.
    assert!(heard(&fast, 120, 400) > 0.5 * heard(&fast, 0, 120));
    assert!(heard(&flat, 0, 30) > 1.2 * heard(&steep, 0, 30));
    assert!(heard(&steep, 150, 300) > heard(&shallow, 150, 300));
    assert!(heard(&slow, 2600, 4500) > 0.001, "drips");
    assert!(heard(&fast, 8000, 9000) < 1e-5, "dry again");
}
