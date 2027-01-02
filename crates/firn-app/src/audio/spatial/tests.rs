use crate::audio::{AudioConfig, SoundState, Synth, channel::StateTripleBuffer};
use firn_sim::{
    glam::DVec3,
    snapshot::{SkierMode, Snapshot},
};

// Two passes with the same speed, range, closing rate and stereo pan.
// One comes from behind the player. Camera yaw zero looks along +Z.
fn neighbour(x: f64, z: f64, yaw: f32) -> SoundState {
    let own = Snapshot {
        mode: SkierMode::Airborne,
        ..Default::default()
    };
    let mut skier = Snapshot {
        mode: SkierMode::Skiing,
        com: DVec3::new(x, 0., z),
        velocity: -DVec3::Z * 20. * z.signum(),
        ..Default::default()
    };
    for k in &mut skier.skis {
        k.attached = true;
        k.load = 400.;
        k.hardness = 0.8;
    }
    let mut s = SoundState::from_snapshot(&own, Default::default(), yaw);
    s.hear_skiers(&own, [(1., &skier)]);
    s.volumes.ambience = 0.;
    s.volumes.wind = 0.;
    StateTripleBuffer::new(s).fetch(&mut 1).unwrap()
}

fn difference(a: &[f32], b: &[f32]) -> f64 {
    let mut sum = 0.;
    let mut reference = 0.;
    for (&l, &r) in a.iter().zip(b) {
        sum += f64::from(l - r).powi(2);
        reference += f64::from(l).powi(2);
    }
    assert!(reference > 0.01);
    (sum / reference).sqrt()
}

#[test]
fn headphones_distinguish_a_skier_approaching_from_behind() {
    let render = |mut state: SoundState| {
        let mut phones = connected(48000);
        state.volumes.spatial = true;
        let mut synth = synth(48000, state);
        let mut out = vec![0.; 24000];
        for part in out.chunks_mut(512) {
            phones.render(&mut synth, part);
        }
        assert!(!phones.failed && phones.blend == 1.);
        out
    };
    let front = render(neighbour(2., 4., 0.));
    let behind = render(neighbour(2., -4., 0.));
    let moved = render(neighbour(-2., -4., 0.));
    let diff = difference(&front, &behind);
    let turned = render(neighbour(-2., -4., std::f32::consts::PI));
    assert!(difference(&front, &turned) < 0.005);
    assert!(difference(&behind, &moved) > 0.2);
    assert!(diff > 0.1, "no depth cue at the same pan: {diff}");
}

use crate::audio::{SoundEvent, UiSound};

use std::sync::atomic::Ordering;

fn job(setup: &super::Setup) -> super::Prepare {
    setup.request.lock().unwrap().stereo.clone().unwrap()
}

impl super::Setup {
    fn stream(&self, rate: u32, channels: usize) -> super::Output {
        let (out, connection) = self.allocate(rate, channels);
        connection.opened();
        out
    }
}

fn connected(rate: u32) -> super::Output {
    let setup = super::Setup::default();
    let phones = setup.stream(rate, 2);
    job(&setup).run(setup.route.load(Ordering::Acquire), || true);
    phones
}

fn synth(rate: u32, state: SoundState) -> Synth {
    let mut synth = Synth::new(rate as f32, AudioConfig::default());
    synth.set_state(state);
    synth
}

#[test]
fn headphones_keep_the_menu_dry_and_the_world_silent_in_pause() {
    let mut phones = connected(48000);
    let mut s = neighbour(2., -4., 0.);
    s.volumes.spatial = true;
    let mut live = synth(48000, s);
    let mut slice = [0.; 512];
    for _ in 0..40 {
        phones.render(&mut live, &mut slice);
    }
    assert!(slice.iter().any(|v| v.abs() > 0.0001));
    s.volumes.paused = true;
    live.set_state(s);
    for _ in 0..200 {
        phones.render(&mut live, &mut slice);
    }
    assert_eq!(slice, [0.; 512]);
    assert!(!phones.failed);
    // Compare fresh menus so a previous limiter envelope cannot skew the test.
    let mut dry = synth(48000, s);
    let mut wet = synth(48000, s);
    let mut reference = [0.; 512];
    for _ in 0..200 {
        phones.render(&mut wet, &mut slice);
        dry.render(&mut reference);
    }
    for sound in [UiSound::Move, UiSound::Select, UiSound::Back] {
        assert!(wet.push_event(SoundEvent::Ui(sound)));
        assert!(dry.push_event(SoundEvent::Ui(sound)));
        let mut high = 0_f32;
        for _ in 0..40 {
            phones.render(&mut wet, &mut slice);
            dry.render(&mut reference);
            assert_eq!(slice, reference);
            high = slice.iter().fold(high, |a, b| a.max(b.abs()));
        }
        assert!(high > 0.001);
    }
}

#[test]
fn a_route_change_keeps_stereo_while_a_new_headphone_unit_loads() {
    let setup = super::Setup::default();
    let mut old = setup.stream(44100, 2);
    let first = job(&setup);
    let mut second = setup.stream(48000, 2);
    first.run(0, || true);
    let mut s = neighbour(-2., 4., 0.);
    s.volumes.spatial = true;
    let mut old_mix = synth(44100, s);
    let mut new_mix = synth(48000, s);
    let mut stereo = synth(48000, s);
    let mut dry = [0.; 512];
    let mut out = [0.; 512];
    for _ in 0..16 {
        old.render(&mut old_mix, &mut out);
        second.render(&mut new_mix, &mut out);
        stereo.render(&mut dry);
        assert_eq!(out, dry);
    }
    assert_eq!(old.blend, 1.);
    assert_eq!(second.blend, 0.);
    assert!(out.iter().any(|v| v.abs() > 0.0001));
    job(&setup).run(setup.route.load(Ordering::Acquire), || true);
    for _ in 0..30 {
        second.render(&mut new_mix, &mut out);
        stereo.render(&mut dry);
    }
    assert_eq!(second.blend, 1.);
    assert_ne!(out, dry);
    s.volumes.spatial = false;
    new_mix.set_state(s);
    for _ in 0..5 {
        second.render(&mut new_mix, &mut out);
    }
    assert_eq!(second.blend, 0.);
    s.volumes.spatial = true;
    for channels in [1, 6] {
        let mut other = setup.stream(48000, channels);
        setup.update(true, true);
        let mut unprocessed = synth(48000, s);
        let mut reference = synth(48000, s);
        for _ in 0..20 {
            other.render(&mut unprocessed, &mut out);
            reference.render(&mut dry);
            assert_eq!(out, dry);
        }
        assert!(setup.request.lock().unwrap().stereo.is_none());
    }
}

#[test]
fn a_damaged_or_old_mix_keeps_the_other_sliders_and_spatial_is_opt_in() {
    use crate::settings::UserSettings;
    let mut s = UserSettings::from_ron_recover("(volumes:(snow:0.29, music:0.4, wind:0.91))");
    assert!(!s.volumes.spatial);
    assert_eq!(s.volumes.snow, 0.29);
    assert!(!s.to_ron().unwrap().contains("spatial:"));
    let music = s.volumes.music;
    s.volumes.spatial = true;
    let reload = UserSettings::from_ron_recover(&s.to_ron().unwrap());
    assert_eq!(reload.volumes, s.volumes);
    assert_eq!(reload.volumes.music, music);
    let state = SoundState {
        volumes: reload.volumes.to_mix(false),
        ..neighbour(2., 4., 0.)
    };
    assert_eq!(
        StateTripleBuffer::new(state).fetch(&mut 1).unwrap().volumes,
        state.volumes
    );
    let bad =
        UserSettings::from_ron_recover("(volumes:(snow:0.29, spatial:bad, music:0.4, wind:0.91))");
    assert!(!bad.volumes.spatial);
    assert_eq!(
        (bad.volumes.snow, bad.volumes.music, bad.volumes.wind),
        (0.29, 0.4, 0.91)
    );
}

#[test]
fn the_sluff_does_not_follow_an_unrelated_skiers_bearing() {
    let render = |ahead, spatial| {
        let mut state = SoundState {
            airborne: true,
            ..SoundState::default()
        };
        state.volumes.spatial = spatial;
        state.volumes.ambience = 0.;
        state.volumes.wind = 0.;
        state.listener.sluff = [0.8, 0.05];
        state.listener.ahead = [ahead, ahead];
        let mut output = connected(48000);
        let mut snow = synth(48000, state);
        let mut heard = vec![0.; 24000];
        for part in heard.chunks_mut(512) {
            output.render(&mut snow, part);
        }
        heard
    };
    let front = render(1., true);
    let back = render(-1., true);
    let dry = render(1., false);
    assert!(
        difference(&front, &back) < 0.0001,
        "the sluff moved with a skier"
    );
    assert!(difference(&front, &dry) < 0.0001, "changed the sluff pan");
}

#[test]
fn in_place_reroutes_and_retries_never_send_the_old_mix_to_speakers() {
    let setup = super::Setup::default();
    // Saved choice is on. The default changes to speakers during build,
    // before the system starts delivering route changes.
    assert!(setup.change(true, true).is_none());
    let (mut out, connection) = setup.allocate(48000, 2);
    assert!(setup.request.lock().unwrap().stereo.is_none());
    let mut state = neighbour(2., -4., 0.);
    state.volumes.spatial = true;
    let mut live = synth(48000, state);
    let mut reference = synth(48000, state);
    let mut samples = [0.; 512];
    let mut dry = [0.; 512];

    let mut check = |output: &mut super::Output, stereo| {
        for _ in 0..8 {
            // Compare the two mixes before the lookahead and DC blocker,
            // which would have different histories after the first wet block.
            output.mix(&mut live, &mut samples);
            reference.sources(&mut dry, None);
            if stereo {
                assert!(
                    samples == dry,
                    "stereo diverged on route {} at blend {}",
                    output.last,
                    output.blend
                );
            }
        }
        assert_eq!(output.blend, if stereo { 0. } else { 1. });
        assert_eq!(samples == dry, stereo);
    };

    let (job, rev) = connection.attach().unwrap();
    job.run(rev, || false);
    assert!(setup.change(true, false).is_none());
    check(&mut out, true);
    setup.rerouted();
    let (job, rev) = setup.change(true, false).unwrap();
    job.run(rev, || true);
    check(&mut out, false);

    // Speakers get stereo from the next callback, even before the probe.
    setup.rerouted();
    check(&mut out, true);
    let (job, rev) = setup.change(true, false).unwrap();
    job.run(rev, || false);
    check(&mut out, true);
    // Lose the route in the middle of a slow headphone open.
    setup.rerouted();
    let (job, rev) = setup.change(true, false).unwrap();
    job.run(rev, || {
        setup.rerouted();
        true
    });
    check(&mut out, true);
    // A failed creation or render doesn't consume the right to retry.
    let (mut bad, rev) = setup.change(true, false).unwrap();
    bad.rate = 0;
    bad.run(rev, || true);
    check(&mut out, true);
    setup.rerouted();
    let (job, rev) = setup.change(true, false).unwrap();
    job.run(rev, || true);
    check(&mut out, false);
    out.failed = true;
    out.blend = 0.;
    check(&mut out, true);
    assert!(setup.change(false, true).is_none());
    let (job, rev) = setup.change(true, true).unwrap();
    job.run(rev, || true);
    check(&mut out, false);
}
