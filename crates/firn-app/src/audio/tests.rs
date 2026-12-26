//! Offline DSP, voice-character, channel, and engine tests.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;
use std::thread;

use firn_sim::glam::DVec3;
use firn_sim::grind::Matter;
use firn_sim::math::Pcg32;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;

use crate::audio::channel::{EventRing, StateTripleBuffer};
use crate::audio::config::{AudioConfig, DEFAULT_AUDIO_RON};
use crate::audio::params::{Ambience, MixVolumes, SkiSoundState, SoundEvent, SoundState, UiSound};
use crate::audio::synth::{DEFAULT_SAMPLE_RATE, Synth};

const SR: f32 = DEFAULT_SAMPLE_RATE;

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

/// Average magnitude-weighted spectral centroid (Hz) over overlapping Hann windows.
fn spectral_centroid_hz(stereo: &[f32], sample_rate: f32) -> f32 {
    let frames = stereo.len() / 2;
    let win = 2048usize;
    if frames < win {
        return 0.0;
    }
    let hop = 1024usize;
    let mut re = vec![0.0f32; win];
    let mut im = vec![0.0f32; win];
    let mut mag_acc = vec![0.0f64; win / 2];
    let mut count = 0usize;

    let mut pos = 0usize;
    while pos + win <= frames {
        for i in 0..win {
            let w = 0.5 * (1.0 - (TAU * i as f32 / (win - 1) as f32).cos());
            let m = 0.5 * (stereo[(pos + i) * 2] + stereo[(pos + i) * 2 + 1]);
            re[i] = m * w;
            im[i] = 0.0;
        }
        radix2_fft(&mut re, &mut im);
        for k in 1..(win / 2) {
            mag_acc[k] += f64::from((re[k] * re[k] + im[k] * im[k]).sqrt());
        }
        count += 1;
        pos += hop;
    }
    if count == 0 {
        return 0.0;
    }
    let bin_hz = f64::from(sample_rate) / win as f64;
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for (k, &m) in mag_acc.iter().enumerate().skip(1) {
        num += (k as f64 * bin_hz) * m;
        den += m;
    }
    if den > 1e-12 { (num / den) as f32 } else { 0.0 }
}

/// Ratio of envelope modulation power in `[lo_hz, hi_hz]` to DC+AC envelope power.
fn modulation_band_energy(stereo: &[f32], sample_rate: f32, lo_hz: f32, hi_hz: f32) -> (f32, f32) {
    let frames = stereo.len() / 2;
    // Decimate rectified envelope to 1000 Hz (48-sample boxcar at 48 kHz).
    let decim = (sample_rate / 1000.0).round().max(1.0) as usize;
    let env_rate = sample_rate / decim as f32;
    let env_len = (frames / decim).min(2048);
    let n = env_len.next_power_of_two() / 2;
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
    let mut band_power = 0.0f32;
    let mut total_ac_power = 0.0f32;
    for k in 1..(n / 2) {
        let f = k as f32 * bin_hz;
        let p = re[k] * re[k] + im[k] * im[k];
        total_ac_power += p;
        if f >= lo_hz && f <= hi_hz {
            band_power += p;
        }
    }
    let dc_norm = (mean * mean * n as f32 * n as f32).max(1e-12);
    let mod_index = band_power / dc_norm;
    let band_share = if total_ac_power > 1e-12 {
        band_power / total_ac_power
    } else {
        0.0
    };
    (mod_index, band_share)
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
            paused: false,
        },
    }
}

#[test]
fn config_parses_default_ron_and_partial_overrides() {
    let cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).expect("data/audio.ron must parse");
    assert_eq!(cfg, AudioConfig::default());
    assert!(cfg.master_gain > 0.0 && cfg.master_gain <= 1.5);
    assert!(cfg.master.limiter_ceiling <= 0.98);

    let partial = AudioConfig::from_ron("AudioConfig(master_gain: 0.5)").expect("partial RON");
    let nested = AudioConfig::from_ron("AudioConfig(edge: EdgeConfig(carve_gain: 0.2))").unwrap();
    assert_eq!(nested.edge.carve_gain, 0.2);
    assert_eq!(nested.edge.scrape_gain, cfg.edge.scrape_gain);
    assert!((partial.master_gain - 0.5).abs() < 1e-6);
    assert!((partial.edge.carve_gain - AudioConfig::default().edge.carve_gain).abs() < 1e-6);
}

#[test]
fn sixty_seconds_random_parameters_no_nan_denormal_or_clip() {
    let cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap();
    let mut synth = Synth::new(SR, cfg);
    let mut rng = Pcg32::new(0x5EED_CAFE, 99);

    let block_frames = 480usize; // 10 ms blocks -> 6000 blocks = 60.0 s
    let mut buf = vec![0.0f32; block_frames * 2];
    let mut max_peak = 0.0f32;
    let mut subnormal_count = 0usize;

    for block in 0..6000 {
        // Inject extreme and random states every 10 ms, plus occasional NaN/Inf.
        let mut st = SoundState {
            airborne: rng.unit() < 0.12,
            crashed: rng.unit() < 0.05,
            rising: false,
            speed: rng.range(0.0, 55.0) as f32,
            airspeed: rng.range(0.0, 65.0) as f32,
            wind_azimuth: rng.range(-PI as f64, PI as f64) as f32,
            head_yaw: rng.range(-PI as f64, PI as f64) as f32,
            listener: Default::default(),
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
            },
        };
        if block % 500 == 123 {
            // Confirm sanitization handles invalid floats without ever poisoning DSP.
            st.speed = f32::NAN;
            st.skis[0].load = f32::INFINITY;
            st.wind_azimuth = f32::NEG_INFINITY;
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
fn extreme_overload_stays_below_configured_ceiling() {
    let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
    let mut st = make_carve_state(SurfaceKind::Ice, 1.0, 45.0, 15.0, 1.0);
    st.volumes = MixVolumes {
        master: 2.0,
        snow: 2.0,
        wind: 2.0,
        ambience: 2.0,
        ui: 2.0,
        paused: false,
    };
    synth.set_state(st);
    for _ in 0..8 {
        synth.push_event(SoundEvent::Crash { energy: 40_000.0 });
        synth.push_event(SoundEvent::Landing {
            speed: 30.0,
            softness: 0.0,
        });
        synth.push_event(SoundEvent::ObstacleHit {
            speed: 35.0,
            rock: true,
            pan: 0.0,
        });
        synth.push_event(SoundEvent::Ui(UiSound::Drop));
    }

    let mut buf = vec![0.0f32; 48_000 * 2];
    synth.render(&mut buf);
    let peak = buf.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    println!("Overload peak {peak:.6}");
    let ceiling = AudioConfig::from_ron(DEFAULT_AUDIO_RON)
        .unwrap()
        .master
        .limiter_ceiling;
    assert!(peak < ceiling, "overload peak {peak} > {ceiling}");
    assert!(peak > 0.5, "overload peak unexpectedly low: {peak}");
}

#[test]
fn parameter_steps_produce_no_discontinuity_clicks() {
    let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
    let mut buf = vec![0.0f32; 256 * 2];
    let mut prev_l = 0.0f32;
    let mut prev_r = 0.0f32;
    let mut max_jump = 0.0f32;
    let mut max_loc = (0usize, 0usize, 0usize);

    let steps = [
        SoundState::default(),
        make_carve_state(SurfaceKind::Groomed, 0.55, 22.0, 0.5, 0.6),
        make_carve_state(SurfaceKind::Ice, 1.0, 28.0, 4.5, 0.95),
        make_carve_state(SurfaceKind::Powder, 0.08, 18.0, 1.0, 0.2),
        {
            let mut s = make_carve_state(SurfaceKind::Groomed, 0.55, 25.0, 0.5, 0.5);
            s.airborne = true;
            s.volumes.wind = 1.0;
            s
        },
        {
            let mut s = make_carve_state(SurfaceKind::Groomed, 0.55, 25.0, 0.5, 0.5);
            s.volumes.paused = true;
            s
        },
        SoundState::default(),
    ];

    for (si, step) in steps.into_iter().enumerate() {
        synth.set_state(step);
        for bi in 0..8 {
            synth.render(&mut buf);
            for f in 0..256 {
                let l = buf[f * 2];
                let r = buf[f * 2 + 1];
                let dl = (l - prev_l).abs();
                let dr = (r - prev_r).abs();
                let d = dl.max(dr);
                if d > max_jump {
                    max_jump = d;
                    max_loc = (si, bi, f);
                }
                prev_l = l;
                prev_r = r;
            }
        }
    }

    assert!(
        max_jump < 0.35,
        "sample-to-sample jump {max_jump} at (step={}, block={}, frame={}) exceeded smooth bound 0.35 on parameter steps",
        max_loc.0,
        max_loc.1,
        max_loc.2
    );
}

#[test]
fn silence_decays_to_true_zero() {
    let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
    let mut loud = make_carve_state(SurfaceKind::Ice, 0.95, 24.0, 3.0, 0.9);
    loud.volumes.wind = 1.0;
    loud.volumes.ambience = 1.0;
    loud.ambience = Ambience {
        wind_speed: 12.0,
        murk: 0.8,
        altitude: 0.9,
        trees_nearby: 0.7,
    };
    synth.set_state(loud);
    synth.push_event(SoundEvent::Landing {
        speed: 10.0,
        softness: 0.5,
    });
    synth.push_event(SoundEvent::Ui(UiSound::Drop));

    let mut warmup = vec![0.0f32; 24_000 * 2];
    synth.render(&mut warmup);
    assert!(rms_range(&warmup, 0, 24_000) > 0.02);

    // Switch to complete silence and render 1.5 s.
    synth.set_state(SoundState::default());
    let mut tail = vec![0.0f32; (SR as usize * 3 / 2) * 2];
    synth.render(&mut tail);

    let check_start = tail.len() - 2048;
    let max_tail = tail[check_start..]
        .iter()
        .fold(0.0f32, |m, &x| m.max(x.abs()));
    assert_eq!(
        max_tail, 0.0,
        "silence did not decay to true zero (max residual {max_tail:e})"
    );
}

#[test]
fn spectral_centroid_rises_with_carve_speed() {
    let measure = |speed: f32| -> f32 {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = make_carve_state(SurfaceKind::Groomed, 0.6, speed, 0.2, 0.45);
        synth.set_state(st);
        let mut buf = vec![0.0f32; 48_000 * 2];
        synth.render(&mut buf);
        // Skip first 0.15 s of fade-in.
        spectral_centroid_hz(&buf[7200 * 2..], SR)
    };

    let c_slow = measure(6.0);
    let c_mid = measure(15.0);
    let c_fast = measure(26.0);
    assert!(
        c_mid > c_slow + 300.0 && c_fast > c_mid + 300.0,
        "expected spectral centroid to rise with carve speed: 6m/s={c_slow:.1}Hz, 15m/s={c_mid:.1}Hz, 26m/s={c_fast:.1}Hz"
    );
}

#[test]
fn ice_scrape_has_more_15_to_60_hz_modulation_than_groomed() {
    let render_case = |surface: SurfaceKind, hardness: f32, slip: f32, grip: f32| -> Vec<f32> {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = make_carve_state(surface, hardness, 16.0, slip, grip);
        synth.set_state(st);
        let mut buf = vec![0.0f32; (SR as usize * 2) * 2];
        synth.render(&mut buf);
        buf[12_000 * 2..].to_vec()
    };

    let ice = render_case(SurfaceKind::Ice, 0.98, 3.0, 0.9);
    let groomed = render_case(SurfaceKind::Groomed, 0.55, 0.3, 0.45);

    let (ice_mod, ice_share) = modulation_band_energy(&ice, SR, 15.0, 60.0);
    let (groomed_mod, groomed_share) = modulation_band_energy(&groomed, SR, 15.0, 60.0);

    assert!(
        ice_mod > groomed_mod * 4.0 && ice_share > groomed_share * 1.8,
        "expected ice chatter to dominate 15..60 Hz modulation: ice=({ice_mod:.4}, share={ice_share:.3}) vs groomed=({groomed_mod:.4}, share={groomed_share:.3})"
    );
}

#[test]
fn airborne_cuts_snow_within_60_ms() {
    let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
    let ground_state = make_carve_state(SurfaceKind::Groomed, 0.65, 20.0, 1.2, 0.7);
    synth.set_state(ground_state);

    let mut ground_buf = vec![0.0f32; 16_000 * 2];
    synth.render(&mut ground_buf);
    let rms_ground = rms_range(&ground_buf, 8_000, 16_000);
    assert!(rms_ground > 0.03, "ground snow RMS too low: {rms_ground}");

    // Become airborne (keeping ski fields populated to verify the gate itself cuts snow!).
    let mut air_state = ground_state;
    air_state.airborne = true;
    synth.set_state(air_state);

    let mut air_buf = vec![0.0f32; 9_600 * 2]; // 200 ms
    synth.render(&mut air_buf);

    // Measure window 60..100 ms (2880..4800 frames).
    let rms_air_60_100 = rms_range(&air_buf, 2880, 4800);
    let drop_db = 20.0 * (rms_air_60_100.max(1e-9) / rms_ground).log10();
    println!("60–100 ms after takeoff: {drop_db:.1} dB relative to ground");
    assert!(
        drop_db <= -60.0,
        "airborne snow drop was only {drop_db:.1} dB in 60..100 ms (need <= -60 dB)"
    );
}

#[test]
fn grip_warning_flutter_activates_above_0_75() {
    let render = |grip: f32| -> Vec<f32> {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = make_carve_state(SurfaceKind::Groomed, 0.6, 18.0, 0.4, grip);
        synth.set_state(st);
        let mut buf = vec![0.0f32; (SR as usize * 3 / 2) * 2];
        synth.render(&mut buf);
        buf[12_000 * 2..].to_vec()
    };

    let low_grip = render(0.5);
    let high_grip = render(0.94);
    let (m_low, _) = modulation_band_energy(&low_grip, SR, 20.0, 45.0);
    let (m_high, _) = modulation_band_energy(&high_grip, SR, 20.0, 45.0);
    assert!(
        m_high > m_low * 2.5,
        "expected edge flutter above grip 0.75: low={m_low:.5}, high={m_high:.5}"
    );
}

#[test]
fn stereo_wind_pans_with_head_azimuth() {
    let measure_lr = |azimuth: f32| -> (f32, f32) {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = SoundState {
            airborne: true,
            airspeed: 26.0,
            wind_azimuth: azimuth,
            volumes: MixVolumes {
                wind: 1.0,
                snow: 0.0,
                ambience: 0.0,
                ..MixVolumes::default()
            },
            ..SoundState::default()
        };
        synth.set_state(st);
        let mut buf = vec![0.0f32; 48_000 * 2];
        synth.render(&mut buf);
        let mut l2 = 0.0f64;
        let mut r2 = 0.0f64;
        for f in 8000..48_000 {
            l2 += f64::from(buf[f * 2]).powi(2);
            r2 += f64::from(buf[f * 2 + 1]).powi(2);
        }
        ((l2 / 40_000.0).sqrt() as f32, (r2 / 40_000.0).sqrt() as f32)
    };

    let (l_right, r_right) = measure_lr(FRAC_PI_2);
    let (l_left, r_left) = measure_lr(-FRAC_PI_2);
    assert!(
        r_right > l_right * 1.4,
        "right crosswind should be louder in right ear: L={l_right:.4} R={r_right:.4}"
    );
    assert!(
        l_left > r_left * 1.4,
        "left crosswind should be louder in left ear: L={l_left:.4} R={r_left:.4}"
    );
}

#[test]
fn powder_is_deeper_and_darker_than_groomed() {
    let render = |surface: SurfaceKind, hardness: f32| -> f32 {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = make_carve_state(surface, hardness, 16.0, 0.3, 0.5);
        synth.set_state(st);
        let mut buf = vec![0.0f32; 48_000 * 2];
        synth.render(&mut buf);
        spectral_centroid_hz(&buf[7200 * 2..], SR)
    };

    let c_powder = render(SurfaceKind::Powder, 0.05);
    let c_groomed = render(SurfaceKind::Groomed, 0.6);
    assert!(
        c_powder < c_groomed * 0.45,
        "expected powder to sound much deeper than groomed: powder={c_powder:.1}Hz vs groomed={c_groomed:.1}Hz"
    );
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
        for speed in (2..=30).step_by(2) {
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
fn distance_driven_texture_locks_to_ski_travel() {
    // Ski 10 m at 10 m/s (1.0 s) vs 10 m at 20 m/s (0.5 s): accumulated ski distance matches.
    let run_distance = |speed: f32, secs: f32| -> ([f64; 2], f32) {
        let mut synth = Synth::new(SR, AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap());
        let st = make_carve_state(SurfaceKind::Crust, 0.7, speed, 0.2, 0.3);
        synth.set_state(st);
        let frames = (SR * secs) as usize;
        let mut buf = vec![0.0f32; frames * 2];
        synth.render(&mut buf);
        (synth.ski_distance_m(), rms_range(&buf, 4800, frames))
    };

    let (d10, rms10) = run_distance(10.0, 1.0);
    let (d20, rms20) = run_distance(20.0, 0.5);
    assert!(
        (d10[0] - 10.0).abs() < 0.05,
        "expected 10 m, got {}",
        d10[0]
    );
    assert!(
        (d20[0] - 10.0).abs() < 0.05,
        "expected 10 m, got {}",
        d20[0]
    );
    assert!(rms10 > 0.01 && rms20 > 0.01);

    // Zero speed accumulates zero ski distance and fires zero crust grains.
    let (d0, _) = run_distance(0.0, 0.5);
    assert_eq!(d0[0], 0.0);
    assert_eq!(d0[1], 0.0);
}

#[test]
fn tail_echo_repeats_crust_break_after_one_meter_quieter_and_darker() {
    // Isolate crust breaks by muting glide/edge/powder/wind/ambience via config.
    let measure_tail = |speed: f32| -> (f32, f32, f32, f32, f32) {
        let mut cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap();
        cfg.edge.carve_gain = 0.0;
        cfg.edge.scrape_gain = 0.0;
        cfg.glide.base_gain = 0.0;
        cfg.powder.rush_gain = 0.0;
        cfg.powder.spray_gain = 0.0;
        cfg.tail_echo.offset_m = 1.0;

        let mut synth = Synth::new(SR, cfg);
        let mut st = make_carve_state(SurfaceKind::Groomed, 0.65, speed, 0.0, 0.0);
        st.skis[0].edge_angle = 0.0;
        st.skis[1].edge_angle = 0.0;
        synth.set_state(st);

        // Warm up smoothers cleanly so no continuous noise contaminates the impulse.
        let mut warm = vec![0.0f32; 4800 * 2];
        synth.render(&mut warm);

        // Trigger a single shovel crust break on ski 0.
        synth.push_event(SoundEvent::CrustBreak {
            ski: 0,
            load: 900.0,
        });

        let total_frames = (SR * 0.45) as usize;
        let mut buf = vec![0.0f32; total_frames * 2];
        synth.render(&mut buf);

        // Expected tail echo arrival time: 1.0 m / speed.
        let expected_ms = 1000.0 / speed;
        let win_frames = (SR * 0.045) as usize; // 45 ms analysis window
        let shovel_rms = rms_range(&buf, 0, win_frames);
        let shovel_cent = spectral_centroid_hz(&buf[..win_frames * 2], SR);

        // Find peak 10 ms RMS window after 35 ms (after shovel transient has decayed).
        let search_start = (SR * 0.035) as usize;
        let step = 240usize; // 5 ms
        let mut best_rms = 0.0f32;
        let mut best_frame = search_start;
        let mut f = search_start;
        while f + 480 < total_frames {
            let r = rms_range(&buf, f, f + 480);
            if r > best_rms {
                best_rms = r;
                best_frame = f;
            }
            f += step;
        }
        let tail_ms = best_frame as f32 * 1000.0 / SR;
        let tail_start = ((expected_ms - 5.0).max(35.0) * SR / 1000.0) as usize;
        let tail_end = (tail_start + win_frames).min(total_frames);
        let tail_rms = rms_range(&buf, tail_start, tail_end);
        let tail_cent = spectral_centroid_hz(&buf[tail_start * 2..tail_end * 2], SR);

        (
            tail_ms,
            expected_ms,
            shovel_rms,
            tail_rms,
            tail_cent / shovel_cent.max(1.0),
        )
    };

    // At 10 m/s -> tail arrives ~100 ms later; at 20 m/s -> ~50 ms later.
    let (tail_10_ms, exp_10, sh_10, tl_10, dark_10) = measure_tail(10.0);
    let (tail_20_ms, exp_20, sh_20, tl_20, dark_20) = measure_tail(20.0);

    assert!(
        (tail_10_ms - exp_10).abs() <= 18.0,
        "10 m/s tail echo arrived at {tail_10_ms:.1} ms (expected ~{exp_10:.1} ms)"
    );
    assert!(
        (tail_20_ms - exp_20).abs() <= 18.0,
        "20 m/s tail echo arrived at {tail_20_ms:.1} ms (expected ~{exp_20:.1} ms)"
    );
    assert!(
        tl_10 > 0.005 && tl_10 < sh_10 * 0.78,
        "10 m/s tail echo must be audible and quieter than shovel: shovel={sh_10:.4}, tail={tl_10:.4}"
    );
    assert!(
        tl_20 > 0.005 && tl_20 < sh_20 * 0.78,
        "20 m/s tail echo must be audible and quieter than shovel: shovel={sh_20:.4}, tail={tl_20:.4}"
    );
    assert!(
        dark_10 < 0.78 && dark_20 < 0.78,
        "tail echo must be darker than shovel: centroid ratios 10m/s={dark_10:.2}, 20m/s={dark_20:.2}"
    );
}

#[test]
fn tail_echo_repeats_load_bump_after_one_meter() {
    let mut cfg = AudioConfig::from_ron(DEFAULT_AUDIO_RON).unwrap();
    cfg.edge.carve_gain = 0.0;
    cfg.edge.scrape_gain = 0.0;
    cfg.glide.base_gain = 0.0;
    cfg.powder.rush_gain = 0.0;
    cfg.powder.spray_gain = 0.0;
    cfg.tail_echo.offset_m = 1.0;

    let mut synth = Synth::new(SR, cfg);
    let mut st = make_carve_state(SurfaceKind::Groomed, 0.7, 10.0, 0.0, 0.0);
    st.skis[0].load = 400.0;
    st.skis[1].load = 400.0;
    synth.set_state(st);
    let mut warm = vec![0.0f32; 4800 * 2];
    synth.render(&mut warm);

    // Hit a rut/load bump (+450 N) on ski 0.
    st.skis[0].load = 850.0;
    synth.set_state(st);
    let mut bump_buf = vec![0.0f32; (SR as usize / 4) * 2]; // 250 ms
    synth.render(&mut bump_buf);

    let shovel_rms = rms_range(&bump_buf, 0, 2160); // 0..45 ms
    let quiet_gap = rms_range(&bump_buf, 3120, 4320); // 65..90 ms
    let tail_rms = rms_range(&bump_buf, 4560, 6720); // 95..140 ms (~100 ms = 1.0 m @ 10 m/s)

    assert!(
        shovel_rms > 0.01,
        "shovel rut bump too quiet: {shovel_rms:.4}"
    );
    assert!(
        tail_rms > quiet_gap * 2.0 && tail_rms < shovel_rms * 0.85,
        "expected quieter tail rut echo ~100 ms later: shovel={shovel_rms:.4}, gap={quiet_gap:.4}, tail={tail_rms:.4}"
    );
}

#[test]
fn level_rises_with_speed_on_each_surface() {
    for surface in SurfaceKind::ALL {
        let mut previous = 0.;
        for speed in [2., 8., 16., 24., 30.] {
            let mut mixer = Synth::new(SR, AudioConfig::default());
            let mut st = make_carve_state(surface, 0.55, speed, 0., 0.);
            for ski in &mut st.skis {
                ski.side_force = 0.;
            }
            mixer.set_state(st);
            let mut samples = vec![0.; 96000];
            mixer.render(&mut samples);
            let level = rms_range(&samples, 8000, 48000);
            assert!(
                level > previous,
                "{surface:?} at {speed} m/s: {level} after {previous}"
            );
            previous = level;
        }
    }
}

#[test]
fn a_sustained_ice_skid_keeps_the_scrape_below_the_glide_hiss() {
    // The end of the Test Hill reaches about 20 m/s on ice. Check the
    // brightness of the scrape with the same speed, load and surface.
    let measure = |slip| {
        let mut c = AudioConfig::default();
        c.edge.carve_gain = 0.;
        let mut mixer = Synth::new(SR, c);
        mixer.set_state(make_carve_state(SurfaceKind::Ice, 1., 20., slip, 0.5));
        let mut samples = vec![0.; 192000];
        mixer.render(&mut samples);
        let tail = &samples[24000..];
        (
            spectral_centroid_hz(tail, SR),
            rms_range(tail, 0, tail.len() / 2),
        )
    };
    let (glide, base) = measure(0.);
    let (skid, level) = measure(4.);
    println!("ice glide {glide:.0} Hz at {base:.3}, skid {skid:.0} Hz at {level:.3}");
    assert!(level > base);
    assert!(
        skid < 0.8 * glide,
        "expected a distinct lower scrape under the ice hiss, {skid} vs {glide} Hz"
    );
}

#[test]
fn isolated_skid_is_rougher_than_a_holding_edge() {
    let measure = |slip| {
        let mut c = AudioConfig::default();
        c.glide.base_gain = 0.;
        let mut mixer = Synth::new(SR, c);
        mixer.set_state(make_carve_state(SurfaceKind::Ice, 1., 22., slip, 0.5));
        let mut samples = vec![0.; 192000];
        mixer.render(&mut samples);
        modulation_band_energy(&samples[24000..], SR, 15., 60.).0
    };
    let carve = measure(0.);
    let skid = measure(4.);
    println!("Skid / carve modulation ratio {:.2}", skid / carve);
    assert!(
        carve > 0. && skid > carve * 2.,
        "skid {skid}, carve {carve}"
    );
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
fn trees_air_and_slide_are_independent() {
    let mut m = Synth::new(SR, AudioConfig::default());
    let mut buf = vec![0.; 96000];
    let mut s = SoundState::default();
    let mut measure = |s| {
        m.set_state(s);
        m.render(&mut buf);
        rms_range(&buf, 24000, 48000)
    };
    assert_eq!(measure(s), 0.);
    s.ambience.trees_nearby = 1.;
    assert!(measure(s) > 0.001);
    s.ambience = Ambience {
        altitude: 1.,
        ..Default::default()
    };
    assert!(measure(s) > 0.001);
    s.volumes.ambience = 0.;
    s.speed = 20.;
    s.crashed = true;
    assert!(measure(s) > 0.01);
    s.airborne = true;
    assert_eq!(measure(s), 0.);
    s.airspeed = 20.;
    assert!(measure(s) > 0.01);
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
fn edge_follows_the_loaded_ski() {
    for i in 0..2 {
        let mut m = Synth::new(SR, AudioConfig::default());
        let mut s = make_carve_state(SurfaceKind::Groomed, 0.6, 23., 0., 0.45);
        s.skis[1 - i].attached = false;
        m.set_state(s);
        let mut buf = vec![0.; 96000];
        m.render(&mut buf);
        let power = |ear: usize| {
            buf.as_chunks::<2>()
                .0
                .iter()
                .map(|pair| pair[ear] * pair[ear])
                .sum::<f32>()
        };
        assert!(power(i) > power(1 - i) * 2.);
    }
}

/// Level of a skier on a rail, or on groomed snow.
fn on_a_rail(rail: Option<Matter>, speed: f32) -> (Vec<f32>, f32) {
    let mut m = Synth::new(SR, AudioConfig::default());
    let mut s = make_carve_state(SurfaceKind::Groomed, 0.55, speed, 0., 0.);
    s.airspeed = 0.;
    for ski in &mut s.skis {
        ski.side_force = 0.;
        ski.spray_rate = 0.;
        ski.load = 420.;
        ski.rail = rail;
    }
    m.set_state(s);
    let mut buf = vec![0.; 96000];
    m.render(&mut buf);
    let level = rms_range(&buf, 16000, 48000);
    (buf, level)
}

#[test]
fn steel_plastic_and_wood_each_sound_their_own() {
    let snow = on_a_rail(None, 11.).0;
    let all = [Matter::Steel, Matter::Plastic, Matter::Wood].map(|m| on_a_rail(Some(m), 11.));
    let bright = all.each_ref().map(|(buf, _)| spectral_centroid_hz(buf, SR));
    // Steel rings brightest and wood rumbles.
    assert!(bright[0] > 1.3 * bright[1], "{bright:?}");
    assert!(bright[1] > 1.1 * bright[2], "{bright:?}");
    for (matter, (buf, level)) in [Matter::Steel, Matter::Plastic, Matter::Wood]
        .iter()
        .zip(&all)
    {
        assert!((0.03..0.3).contains(level), "{matter:?}: {level}");
        assert!(*buf != snow);
        let slow = on_a_rail(Some(*matter), 4.).1;
        assert!(
            slow < 0.8 * level,
            "{matter:?}: {slow} at 4 m/s, {level} at 11"
        );
    }
}

#[test]
fn snow_goes_quiet_on_a_rail() {
    let config = AudioConfig {
        rail: crate::audio::config::RailConfig {
            slide: [0.; 3],
            ..AudioConfig::default().rail
        },
        ..AudioConfig::default()
    };
    let mut m = Synth::new(SR, config);
    let mut s = make_carve_state(SurfaceKind::Groomed, 0.55, 12., 0., 0.);
    s.airspeed = 0.;
    for ski in &mut s.skis {
        ski.rail = Some(Matter::Steel);
    }
    m.set_state(s);
    let mut buf = vec![0.; 48000];
    m.render(&mut buf);
    assert_eq!(rms_range(&buf, 12000, 24000), 0.);
}

#[test]
fn a_rail_in_the_game_is_heard_and_getting_on_knocks() {
    let mut snap = Snapshot {
        mode: SkierMode::Skiing,
        ..Snapshot::default()
    };
    snap.velocity = DVec3::Z * 11.;
    for ski in &mut snap.skis {
        ski.attached = true;
    }
    snap.grind.on = true;
    snap.grind.matter = Matter::Plastic;
    snap.grind.load = [400., 300.];
    let state = SoundState::from_snapshot(&snap, Ambience::default(), 0.0);
    for (ski, load) in state.skis.iter().zip([400., 300.]) {
        assert_eq!((ski.rail, ski.load), (Some(Matter::Plastic), load));
    }
    let thump = SimEvent::Landing { speed: 2. };
    assert_eq!(SoundEvent::from_sim_event(&thump, &snap, 0.), None);
    let knock = |event: SimEvent| {
        let mut m = Synth::new(SR, AudioConfig::default());
        m.push_event(SoundEvent::from_sim_event(&event, &snap, 0.).unwrap());
        let mut buf = vec![0.; 24000];
        m.render(&mut buf);
        rms_range(&buf, 0, 6000)
    };
    let matter = Matter::Steel;
    let hard = knock(SimEvent::RailOn { matter, speed: 3. });
    let soft = knock(SimEvent::RailOn { matter, speed: 0.4 });
    let off = knock(SimEvent::RailOff {
        matter,
        exit: firn_sim::grind::Exit::End,
    });
    assert!(hard > soft && soft > 0.002, "{hard} {soft}");
    assert!(off > 0.002 && off < hard, "{off} against {hard}");
}

#[test]
fn listener_survives_transport_with_invalid_controls_clamped() {
    let tb = StateTripleBuffer::default();
    let mut state = SoundState {
        rising: true,
        listener: super::Listener {
            worn: 0.73,
            tuck: 0.54,
            passing: [0.25, 0.6],
            rustle: [0.1, 0.9],
            support: true,
        },
        ..Default::default()
    };
    let (mut write, mut read) = (0, 1);
    tb.publish(&mut write, &state);
    assert_eq!(tb.fetch(&mut read), Some(state));
    state.listener.tuck = f32::NAN;
    state.listener.worn = 26.;
    state.listener.passing = [-1., f32::INFINITY];
    tb.publish(&mut write, &state);
    let received = tb.fetch(&mut read).unwrap().listener;
    assert_eq!(received.tuck, 0.);
    assert_eq!(received.worn, 1.);
    assert_eq!(received.passing, [0.; 2]);
}

#[test]
fn shell_moves_once_per_recovery_and_only_at_the_mic_for_a_tuck() {
    let mut synth = Synth::new(SR, AudioConfig::default());
    let mut render = |rising, tuck, worn| {
        let mut state = SoundState {
            crashed: rising,
            rising,
            ..Default::default()
        };
        state.listener.tuck = tuck;
        state.listener.worn = worn;
        let mut buf = vec![0.; 96000];
        for chunk in buf.chunks_mut(1600) {
            synth.set_state(state);
            synth.render(chunk);
        }
        rms_range(&buf, 0, 48000)
    };
    let moving = render(true, 0., 0.);
    assert!(moving > 0.001);
    assert!(render(true, 0., 0.) < moving * 0.001);
    assert!(render(false, 1., 0.) < moving * 0.001);
    render(false, 0., 1.);
    assert!(render(false, 1., 1.) > 0.001);
    // Oscillating about the threshold is still one tuck.
    render(false, 0.5, 1.);
    assert!(render(false, 0.8, 1.) < moving * 0.001);
}

#[test]
fn a_weightless_touch_and_unloaded_edges_cannot_make_a_knock() {
    let render = |speed| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut out = vec![0.; 48000];
        synth.push_event(SoundEvent::Landing {
            speed,
            softness: 0.9,
        });
        synth.push_event(SoundEvent::EdgeChange {
            right: true,
            load: 800.,
        });
        synth.render(&mut out);
        rms_range(&out, 0, 24000)
    };
    let landed = render(6.);
    assert!(landed > 0.008);
    assert!(render(0.) < landed * 0.001);
}

#[test]
fn tucking_shelters_the_mic_and_air_exposes_it() {
    let level = |worn, tuck, airborne| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut state = SoundState {
            airspeed: 32.,
            airborne,
            ..Default::default()
        };
        state.listener.worn = worn;
        state.listener.tuck = tuck;
        synth.set_state(state);
        let mut buf = vec![0.; 96000];
        synth.render(&mut buf);
        rms_range(&buf, 8000, 48000)
    };
    let open = level(1., 0., false);
    let covered = level(1., 1., false);
    assert!(covered > 0.005 && covered < open * 0.8);
    assert!(open > level(0., 0., false) * 1.1);
    assert!(level(1., 1., true) > open);
}

#[test]
fn close_passes_are_directional_and_depend_on_speed() {
    let hear = |speed, passing| {
        let mut synth = Synth::new(SR, AudioConfig::default());
        let mut state = SoundState {
            speed,
            ..Default::default()
        };
        state.listener.passing = passing;
        synth.set_state(state);
        let mut buf = [0.; 9600];
        synth.render(&mut buf);
        [0, 1].map(|i| {
            buf.as_chunks::<2>()
                .0
                .iter()
                .map(|s| s[i] * s[i])
                .sum::<f32>()
        })
    };
    let left = hear(26., [0.75, 0.]);
    let right = hear(26., [0., 0.75]);
    assert!(left[0] > 3. * left[1] && right[1] > 3. * right[0]);
    assert!(left[0] > 1.);
    assert_eq!(hear(0., [0.75, 0.]), [0.; 2]);
}

#[test]
fn a_rail_never_advances_a_snow_echo_or_repeats_a_support() {
    let mut state = make_carve_state(SurfaceKind::Crust, 0.8, 16., 0., 0.);
    for ski in &mut state.skis {
        ski.rail = Some(Matter::Steel);
    }
    let mut plain = Synth::new(SR, AudioConfig::default());
    let mut posts = Synth::new(SR, AudioConfig::default());
    plain.set_state(state);
    state.listener.support = true;
    posts.set_state(state);
    let mut a = vec![0.; 96000];
    let mut b = a.clone();
    plain.render(&mut a);
    posts.render(&mut b);
    assert_ne!(&a[..9600], &b[..9600]);
    assert_eq!(posts.ski_distance_m(), [0.; 2]);
    // Once the strike has died away, holding the same support under
    // the skis cannot start another.
    let peak = a[90000..]
        .iter()
        .zip(&b[90000..])
        .map(|(l, r)| (l - r).abs())
        .fold(0_f32, f32::max);
    assert!(peak < 0.001, "unexpected extra support, {peak}");
}

#[test]
fn banking_moves_both_skis_without_losing_their_separation() {
    let mut s = Snapshot::default();
    for (i, ski) in s.skis.iter_mut().enumerate() {
        ski.attached = true;
        ski.pose.p = s.com + DVec3::X * [0.74, 0.42][i];
    }
    let pan = |yaw| {
        SoundState::from_snapshot(&s, Ambience::default(), yaw)
            .skis
            .map(|k| k.pan)
    };
    let [l, r] = pan(0.);
    assert!(r - l > 0.5 && l > -0.75);
    let [a, b] = pan(PI);
    assert!((a + l).abs() < 0.001 && (b + r).abs() < 0.001);
}
