//! What players have on their disks. The code of each release wrote its file in
//! `saves/` itself, with the choices below: `0.1.0.ron` by the tag `v0.1.0` and
//! `preview.ron` by the tag `preview`.
use super::*;
use crate::character::{Look, look::Part};

fn pin(x: f64, z: f64) -> Spawn {
    Spawn {
        x,
        z,
        heading: glam::DVec3::Z,
        speed: 0.,
    }
}

/// The outfit that both releases rolled for a seed. Neither put a scarf in one.
fn rolled(seed: u64) -> Look {
    let mut look = Look::random(seed);
    let scarf = look.part_mut(Part::Scarf);
    (scarf.style, scarf.pattern) = (0, Default::default());
    look
}

/// The choices that both releases were given, apart from the pins.
fn chosen() -> UserSettings {
    let mut s = UserSettings::default();
    s.view.camera = CameraPreset::ALL[2];
    s.view.fov = 63.0;
    s.view.motion_blur = 0.45;
    s.view.camera_shake = 0.3;
    s.view.lens_curve = 0.6;
    s.view.lens_snow = 0.7;
    s.picture.tier = GraphicsTier::Low;
    s.picture.graphics.bloom = false;
    s.picture.resolution = Resolution::Percent(75);
    s.volumes.master = 0.35;
    s.volumes.wind = 0.15;
    s.haptics.rumble = 0.25;
    s.haptics.adaptive_triggers = 0.5;
    s.controls.invert_look_y = true;
    s.controls.look_sensitivity = 1.4;
    s.controls.stick_deadzone = 0.2;
    s.controls.ski_controls = SkiControls::Advanced;
    s.ui.hud = HudMode::Off;
    s.ui.reduced_motion = true;
    s.ui.units = Units::Metric;
    s.ui.button_hints = false;
    s.ui.flips_landed = 2;
    s.ui.spins_landed = 3;
    s.ui.show_fps = true;
    s.window.fullscreen = true;
    s.window.vsync = Some(false);
    s.window.frame_rate = FrameRate::Display;
    s.local_skiers = LocalSkiers::Racer;
    s.progress = ron::from_str("(mode: Earn)").unwrap();
    for _ in 0..7 {
        s.progress.earn();
    }
    s.ski = SkiPreset::Powder;
    s.look = s.progress.fit(rolled(9).sanitized(), Look::default());
    s.outfits = [1, 2, 3].map(|i| rolled(i).code()).to_vec().into();
    let best = game::race::Best {
        key: 0xdead_beef_dead_beef,
        time: 41.25,
        splits: vec![10.5, 27.75],
        missed: 1,
    };
    s.bests.insert("alderhorn-gs".into(), best);
    s.run.drop_index = 8;
    s.run.weather_index = 2;
    s.run.custom_weather.wind_ms = 11.5;
    s.run.time_of_day = TimeOfDay::ALL[3];
    s
}

/// Nothing that was chosen or earned on a place that exists is lost, and saving it
/// again changes nothing. Both files also have a drop and a pin of another mountain.
fn survives(text: &str, pins: &[(&str, usize, Spawn)]) {
    let storage = MemoryStorage::default();
    storage.save(SETTINGS_KEY, text).unwrap();
    let mut s = UserSettings::load(&storage);
    s.save(&storage).unwrap();
    assert_eq!(UserSettings::load(&storage), s);
    assert_eq!(s.run.pins.len(), pins.len(), "{:?}", s.run.pins);
    let chosen_run = s.run.drop_index;
    for (place, line, pin) in pins {
        s.run.drop_index = *line;
        assert_eq!(s.run_pin(place), Some(*pin), "{place} {line}");
    }
    s.run.drop_index = chosen_run;
    s.run.pins.clear();
    assert_eq!(s, chosen());
}

#[test]
fn a_profile_from_0_1_0_survives() {
    let text = include_str!("saves/0.1.0.ron");
    // Alderhorn grew since, and its pins moved with it. The one for the whole
    // place stood at the start of the sixth line.
    let moved = |x: f64, z: f64| pin(x + 1024., z + 2048.);
    survives(
        text,
        &[
            (HOME, 3, moved(1500.5, 900.25)),
            (HOME, 5, moved(2248., 331.)),
            (HOME, 8, moved(1405.5, 2049.5)),
        ],
    );
}

#[test]
fn a_profile_from_the_preview_survives() {
    survives(
        include_str!("saves/preview.ron"),
        &[
            // Left as 0.1.0 had saved it.
            (HOME, 3, pin(1500.5 + 1024., 900.25 + 2048.)),
            (HOME, 8, pin(2429.5, 4097.5)),
            (HOME, 20, pin(3000.75, 1200.5)),
        ],
    );
}
