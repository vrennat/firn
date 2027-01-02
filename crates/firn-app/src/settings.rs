//! What the player has chosen (`UserSettings`), put together from the parts of the game
//! that own the choices, and reading edited data files again (SPEC 5.1, 14).

mod pins;
mod saved;
#[cfg(test)]
mod saves;
mod storage;

use firn_sim::{sim::Spawn, ski::SkiPreset};
use firn_world::{HOME, Mountain};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::sync::Arc;

pub use crate::{
    audio::Volumes,
    camera::CameraPreset,
    controls::SkiControls,
    net::local::LocalSkiers,
    pace::FrameRate,
    render::{GraphicsTier, Hour, Resolution, Settings, TimeOfDay},
    ui::{HudMode, TRICKS_LEARNT, UiSize, Units},
};
use crate::{camera, controls, game, haptics, pace, render, ui};
#[cfg(not(target_arch = "wasm32"))]
pub use storage::FileStorage;
#[cfg(test)]
pub use storage::MemoryStorage;
pub use storage::{Storage, default_storage};

/// Default user settings baked from `data/settings.ron`.
pub const DEFAULT_SETTINGS_RON: &str = include_str!("../../../data/settings.ron");
/// Storage key used for user settings across native and browser backends.
pub const SETTINGS_KEY: &str = "settings.ron";

/// `value` between `min` and `max`, or `usual` if it is no number.
pub(crate) fn within<T: Copy + PartialOrd + Into<f64>>(value: T, usual: T, min: T, max: T) -> T {
    if !value.into().is_finite() {
        usual
    } else if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Checks `data/<path>` for edits once a second on native builds.
#[derive(Default)]
pub struct Reload {
    #[cfg(not(target_arch = "wasm32"))]
    stamp: Option<std::time::SystemTime>,
}

/// Whether this game still lies where cargo built it. A copy someone plays keeps the
/// data it was built with, whatever is tried out in the sources meanwhile.
#[cfg(not(target_arch = "wasm32"))]
fn at_the_workbench() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(|| {
        std::env::current_exe().is_ok_and(|exe| exe.components().any(|c| c.as_os_str() == "target"))
    })
}

impl Reload {
    pub fn update<T: DeserializeOwned>(&mut self, _path: &str, _value: &mut T) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Only a packaged game for Windows or Linux knows its commit.
            if option_env!("FIRN_COMMIT").is_some() || !at_the_workbench() {
                return;
            }
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data")
                .join(_path);
            let Ok(time) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                return;
            };
            if self.stamp == Some(time) {
                return;
            }
            self.stamp = Some(time);
            if let Ok(data) = std::fs::read_to_string(path) {
                match ron::from_str(&data) {
                    Ok(v) => *_value = v,
                    Err(e) => eprintln!("{_path}: {e}"),
                }
            }
        }
    }
}

/// Everything the player has chosen or earned, as it is saved (SPEC 14).
///
/// Each part of the game owns its choices and what they may be. In the file all their
/// keys stand side by side, see [`saved`], so no two parts may use the same one. Write it
/// with [`Self::to_ron`]: serde by itself sees only the keys that belong to no part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub schema_version: u32,
    pub volumes: Volumes,
    pub local_skiers: LocalSkiers,
    pub ski: SkiPreset,
    pub progress: crate::progression::Progress,
    /// The best run down every race course.
    pub bests: crate::game::race::Bests,
    /// Body, clothes and gear of the skier.
    pub look: crate::character::Look,
    /// Complete looks saved when the skier rolls a new outfit.
    pub outfits: crate::game::wardrobe::Outfits,
    /// A playtest lasts until quit, even when other settings are saved.
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    #[serde(skip)]
    pub(crate) feel: crate::panel::feel::Feel,
    #[serde(skip)]
    pub view: camera::Prefs,
    #[serde(skip)]
    pub picture: render::Prefs,
    #[serde(skip)]
    pub window: pace::Prefs,
    #[serde(skip)]
    pub controls: controls::Prefs,
    #[serde(skip)]
    pub haptics: haptics::Prefs,
    #[serde(skip)]
    pub ui: ui::Prefs,
    #[serde(skip)]
    pub run: game::Prefs,
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip)]
    pub reports: crate::reports::Prefs,
}

/// Stands for the Test Hill where others have the id of a mountain.
pub const TEST_HILL: &str = "test-hill";

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            volumes: Volumes::default(),
            local_skiers: LocalSkiers::at_first(),
            ski: SkiPreset::AllMountain,
            progress: Default::default(),
            bests: Default::default(),
            look: Default::default(),
            outfits: Default::default(),
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            feel: Default::default(),
            view: Default::default(),
            picture: Default::default(),
            window: Default::default(),
            controls: Default::default(),
            haptics: Default::default(),
            ui: Default::default(),
            run: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            reports: Default::default(),
        }
        .sanitized()
    }
}

impl UserSettings {
    /// Share of the camera's motion blur to show.
    pub fn blur(&self) -> f64 {
        if self.ui.reduced_motion {
            0.0
        } else {
            f64::from(self.view.motion_blur)
        }
    }

    /// The mountain or park to ski, or none for the Test Hill.
    pub fn mountain(&self) -> Option<&'static Arc<Mountain>> {
        firn_world::mountain(&self.run.place)
    }

    /// Goes to another place, at the drop chosen last there.
    pub fn choose_place(&mut self, id: &str) {
        let left = std::mem::replace(&mut self.run.place, id.into());
        self.run.drops.insert(left, self.run.drop_index);
        self.run.drop_index = self.run.drops.remove(id).unwrap_or(0);
        self.settle_place();
    }

    /// Makes sure there is such a place and such a drop. From a place that does not
    /// exist the player goes to the drop chosen last on the mountain.
    fn settle_place(&mut self) {
        if self.run.place.is_empty() {
            self.run.place = HOME.into();
        }
        let exists = |place: &str| place == TEST_HILL || firn_world::mountain(place).is_some();
        if !exists(&self.run.place) {
            log::warn!("there is no place {:?}", self.run.place);
            self.run.place = HOME.into();
            self.run.drop_index = self.run.drops.remove(HOME).unwrap_or(0);
        }
        self.run.drops.retain(|place, _| exists(place));
        let drops = self.mountain().map_or(1, |m| m.drops.len());
        self.run.drop_index = self.run.drop_index.min(drops - 1);
    }

    /// Brings every number and every place into the range there is.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = self.schema_version.max(1);
        self.volumes = self.volumes.sanitized();
        self.view = self.view.sanitized();
        self.picture = self.picture.sanitized();
        self.controls = self.controls.sanitized();
        self.haptics = self.haptics.sanitized();
        self.run = self.run.sanitized();
        self.settle_place();
        if !self.progress.ski(self.ski) {
            self.ski = SkiPreset::default();
        }
        self.look = self.progress.fit(self.look.sanitized(), Default::default());
        self
    }

    /// Reads a saved file. A key that is damaged or from another version gets its
    /// default, all others are kept.
    pub fn from_ron_recover(src: &str) -> Self {
        let own = saved::read::<Self>(src).unwrap_or_else(|| {
            // The codes of outfits stand in quotes, and each has a check of its own. So they
            // are found whatever has become of the list around them.
            let codes: Vec<_> = (src.split('"'))
                .filter(|text| crate::character::Look::from_code(text).is_ok())
                .collect();
            let outfits = (!codes.is_empty()).then(|| ("outfits", format!("{codes:?}")));
            saved::recover(src, outfits)
        });
        let mut own = Self {
            view: saved::section(src),
            picture: saved::section(src),
            window: saved::section(src),
            controls: saved::section(src),
            haptics: saved::section(src),
            ui: saved::section(src),
            run: saved::section(src),
            #[cfg(not(target_arch = "wasm32"))]
            reports: Default::default(),
            ..own
        };
        pins::convert(&mut own.run.pins);
        own.sanitized()
    }

    pub fn to_ron(&self) -> Result<String, String> {
        // A file cut short loses its end. So the version, which keeps an older game from
        // saving over a newer file, comes first, and the long list of clothes last.
        let own = saved::keys(self)?;
        let (version, own) = own.split_once('\n').ok_or("no settings")?;
        saved::join(&[
            version.to_owned(),
            saved::keys(&self.view)?,
            saved::keys(&self.picture)?,
            saved::keys(&self.window)?,
            saved::keys(&self.controls)?,
            saved::keys(&self.haptics)?,
            saved::keys(&self.ui)?,
            saved::keys(&self.run)?,
            own.to_owned(),
        ])
    }

    #[cfg(test)]
    pub fn load(storage: &dyn Storage) -> Self {
        Self::load_with_tier(storage, render::Prefs::default().tier)
    }

    pub fn load_with_tier(storage: &dyn Storage, initial: GraphicsTier) -> Self {
        match storage.load(SETTINGS_KEY) {
            Some(text) => Self::from_ron_recover(&text),
            None => {
                let mut s = Self::from_ron_recover(DEFAULT_SETTINGS_RON);
                s.picture.tier = initial;
                s
            }
        }
    }

    pub fn save(&self, storage: &dyn Storage) -> Result<(), String> {
        if self.schema_version > 1 {
            return Err(format!(
                "Settings version {} is newer than this build",
                self.schema_version
            ));
        }
        let data = self.to_ron()?;
        storage.save(SETTINGS_KEY, &data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::weather::{CustomWeather, PRESETS};

    #[test]
    fn damaged_file_preserves_the_version_guard() {
        for key in [
            "r#schema_version",
            "/* keep */ schema_version",
            "// keep\nschema_version",
            "/* a, b: ( */ schema_version /* 19 */",
        ] {
            let text = format!("({key}: 19, volumes: bad)");
            let s = UserSettings::from_ron_recover(&text);
            assert_eq!(s.schema_version, 19, "{text}");
            assert!(s.save(&MemoryStorage::default()).is_err());
        }
    }

    #[test]
    fn a_file_without_or_with_a_damaged_skier_name_is_readable() {
        let unnamed = UserSettings::from_ron_recover("(button_hints:false,)");
        assert!(!unnamed.ui.button_hints);
        assert!(unnamed.run.skier_name.is_empty());
        let broken = UserSettings::from_ron_recover("(skier_name:42,button_hints:false,)");
        assert_eq!(unnamed, broken);
        let named = UserSettings::from_ron_recover(
            r#"(skier_name:" Éva    Ӂ123456789012345678",button_hints:false,)"#,
        );
        assert_eq!(named.run.skier_name, "Éva Ӂ12345678901");
        assert_eq!(
            UserSettings::from_ron_recover(&named.to_ron().unwrap()),
            named
        );
    }

    #[test]
    fn every_key_of_the_file_belongs_to_one_part_and_is_read_again() {
        let text = UserSettings::default().to_ron().unwrap();
        let mut keys: Vec<_> = (text.lines())
            .filter(|l| l.starts_with("    ") && !l.starts_with("     "))
            .filter_map(|l| l.trim().split_once(':'))
            .map(|(key, _)| key)
            .collect();
        assert_eq!(
            (keys[0], keys[keys.len() - 1]),
            ("schema_version", "outfits")
        );
        assert!(keys.len() > 40, "{keys:?}");
        keys.sort_unstable();
        let all = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), all);
        let mut s = UserSettings::default();
        s.view.fov = 71.0;
        s.picture.resolution = Resolution::Percent(75);
        s.window.fullscreen = true;
        s.controls.invert_look_y = true;
        s.haptics.rumble = 0.25;
        s.ui.units = Units::Metric;
        s.run.weather_index = 2;
        s.local_skiers = LocalSkiers::Racer;
        assert_eq!(UserSettings::from_ron_recover(&s.to_ron().unwrap()), s);
    }

    #[test]
    fn new_settings_use_miles_and_feet_and_saved_metric_stays_metric() {
        for units in [
            Units::default(),
            UserSettings::default().ui.units,
            UserSettings::from_ron_recover("(camera: Chase)").ui.units,
        ] {
            assert_eq!(units.speed_text(10.), "22 mph");
            assert_eq!(units.height_text(100.), "328 ft");
        }
        let saved = UserSettings::from_ron_recover("(units: Metric)");
        assert_eq!(saved.ui.units.speed_text(10.), "36 km/h");
        assert_eq!(saved.ui.units.height_text(100.), "100 m");
    }

    #[test]
    fn removed_keys_are_ignored_without_resetting_remaining_settings() {
        let src = r#"(
            schema_version: 1,
            camera: Chase,
            camera_set: 1,
            fov: 64.0,
            units: Imperial,
            pause_on_focus_loss: true,
            tracks: Felt,
            motion_blur: 0.35,
            camera_shake: 7.0,
            lens_snow: 1.0,
            show_fps: true,
            fullscreen: true,
            place: "test-hill",
            drop_index: 0,
            drops: { "alderhorn": 4 },
            ski: Carver,
            skier_size: 102.0,
            weather_index: 1,
            time_of_day: Morning,
            pins: { "alderhorn-5376/4": (x: 1148.25, z: 674.5, heading: (0.0, 0.0, 1.0), speed: 0.0) },
        )"#;
        let s = UserSettings::from_ron_recover(src);
        assert_eq!(s.view.camera, CameraPreset::Chase);
        assert_eq!(s.view.fov, 64.0);
        assert_eq!(s.ui.units, Units::Imperial);
        assert_eq!(s.view.motion_blur, 0.35);
        assert_eq!(s.view.camera_shake, 1.0);
        assert!(s.ui.show_fps && s.window.fullscreen);
        assert_eq!(s.run.place, TEST_HILL);
        assert_eq!(s.run.drops.get(HOME), Some(&4));
        assert_eq!(s.ski, SkiPreset::Carver);
        assert_eq!(s.run.weather_index, 1);
        assert_eq!(s.run.time_of_day, TimeOfDay::Morning);
        assert_eq!(s.run.pins.len(), 1);
        assert_eq!(s.run.pins.values().next().unwrap().x, 1148.25);
    }

    #[test]
    fn existing_profiles_keep_their_lenses_and_scale_when_graphics_options_are_added() {
        for camera in CameraPreset::ALL {
            for resolution in [
                Resolution::Automatic,
                Resolution::Percent(100),
                Resolution::Percent(85),
                Resolution::Percent(75),
                Resolution::Percent(67),
            ] {
                let old = format!("(camera: {camera:?}, resolution: {resolution:?}, fov: 63.0)");
                let read = UserSettings::from_ron_recover(&old);
                assert_eq!(
                    (read.view.camera, read.picture.resolution, read.view.fov),
                    (camera, resolution, 63.)
                );
                assert_eq!(
                    read.picture.graphics,
                    render::prefs::GraphicsOptions::default()
                );
            }
        }
        let partial = UserSettings::from_ron_recover(
            "(camera: Chest, graphics: (bloom: false, shading: broken, particles: 0.1, sharpening: 2.0))",
        );
        assert_eq!(partial.view.camera, CameraPreset::First);
        let saved = partial.to_ron().unwrap();
        assert!(saved.contains("camera: First"));
        assert_eq!(UserSettings::from_ron_recover(&saved), partial);
        assert_eq!(
            partial.picture.graphics,
            render::prefs::GraphicsOptions {
                bloom: false,
                particles: 0.25,
                ..Default::default()
            }
        );
        assert_eq!(
            UserSettings::from_ron_recover(&partial.to_ron().unwrap()),
            partial
        );
    }

    #[test]
    fn vsync_is_on_until_the_player_turns_it_off() {
        let load = |text: &str| UserSettings::from_ron_recover(text);
        assert_eq!(load("()").window.vsync, Some(true));
        let off = load("(vsync: Some(false), frame_rate: Unlimited)");
        assert_eq!(off.window.vsync, Some(false));
        assert_eq!(off.window.frame_rate, FrameRate::Display);
        assert_eq!(load(&off.to_ron().unwrap()), off);
    }

    #[test]
    fn truncated_settings_keep_complete_fields_and_version() {
        for (text, fov) in [
            (
                "(schema_version: 19, volumes: (wind: 0.1, wind: 0.5, snow: bad), fov: 75.0)",
                75.,
            ),
            ("(schema_version: 19, fov: 78.0, rumble: ", 78.),
        ] {
            let s = UserSettings::from_ron_recover(text);
            assert_eq!((s.schema_version, s.view.fov), (19, fov), "{text}");
            assert!(s.save(&MemoryStorage::default()).is_err(), "{text}");
            if text.contains("wind") {
                assert_eq!(s.volumes.wind, 0.5);
            }
        }
        let s =
            UserSettings::from_ron_recover("(fov: 70.0, hud: invalid, rumble: 0.25, fov: 79.0)");
        assert_eq!((s.haptics.rumble, s.view.fov), (0.25, 79.));
    }

    #[test]
    fn partial_corruption_keeps_all_other_valid_fields() {
        // `fov` has a bad type, `unknown_legacy_key` is old, `volumes.wind` is corrupt,
        // `assist` has gone, while `rumble`, `invert_look_y`, and `volumes.master` are valid.
        let broken = r#"(
            schema_version: 0,
            unknown_legacy_key: 999,
            assist: TrainingWheels,
            fov: "not_a_number",
            rumble: 0.42,
            invert_look_y: true,
            volumes: (
                master: 0.33,
                wind: "broken",
            ),
        )"#;
        let recovered = UserSettings::from_ron_recover(broken);
        let def = UserSettings::default();
        assert!((recovered.haptics.rumble - 0.42).abs() < 1e-6);
        assert!(recovered.controls.invert_look_y);
        assert!((recovered.volumes.master - 0.33).abs() < 1e-6);
        // Corrupt fields fall back cleanly to defaults.
        assert_eq!(recovered.view.fov, def.view.fov);
        assert_eq!(recovered.volumes.wind, def.volumes.wind);

        let recovered = UserSettings::from_ron_recover("{{{not valid ron at all!!!");
        assert_eq!(recovered, UserSettings::default());

        let settings = UserSettings::from_ron_recover(
            "(custom_weather:(wind_ms: 12.0, sun: NaN), rumble: 0.4)",
        );
        assert_eq!(settings.run.custom_weather.wind_ms, 12.0);
        assert_eq!(
            settings.run.custom_weather.sun,
            CustomWeather::default().sun
        );
        assert_eq!(settings.haptics.rumble, 0.4);
        let mut bad = UserSettings::default();
        bad.run.custom_weather.wind_ms = f64::NAN;
        assert!(bad.sanitized().run.custom_weather.wind_ms.is_finite());
    }

    #[test]
    fn a_look_is_saved_and_files_without_or_with_a_broken_one_still_open() {
        use crate::character::Look;
        let mut settings = UserSettings {
            view: crate::camera::Prefs {
                fov: 63.,
                ..Default::default()
            },
            ..Default::default()
        };
        // The stock settings leave the look out.
        assert!(!DEFAULT_SETTINGS_RON.contains(" look:"));
        let old = UserSettings::from_ron_recover(DEFAULT_SETTINGS_RON);
        assert_eq!(old.look, Look::default());
        settings.look = Look::random(9);
        let store = MemoryStorage::default();
        settings.ski = SkiPreset::Powder;
        settings.save(&store).unwrap();
        assert_eq!(UserSettings::load(&store), settings);
        let text = store.load(SETTINGS_KEY).unwrap();
        // A hand that slipped, or a part that a later version has renamed.
        let start = text.find(" look:").unwrap() + 1;
        for broken in [
            "look: 7,\n)",
            "look: (skin: 9999),\n)",
            "look: (jacket: (sty",
        ] {
            let text = format!("{}{broken}", &text[..start]);
            let read = UserSettings::from_ron_recover(&text);
            assert_eq!(read.view.fov, 63., "{broken}");
            assert_eq!(read.look, read.look.sanitized(), "{broken}");
        }
    }

    #[test]
    fn out_of_range_and_nan_values_are_sanitized() {
        let s = UserSettings {
            volumes: Volumes {
                master: -3.0,
                music: f32::NAN,
                ..Default::default()
            },
            view: crate::camera::Prefs {
                fov: f32::NAN,
                ..Default::default()
            },
            haptics: crate::haptics::Prefs {
                rumble: 9.0,
                ..Default::default()
            },
            run: crate::game::Prefs {
                drop_index: 999,
                drops: [(TEST_HILL.into(), 999)].into(),
                weather_index: 42,
                ..Default::default()
            },
            ..Default::default()
        };
        let clean = s.sanitized();
        assert!((clean.view.fov - 57.0).abs() < 1e-6);
        assert_eq!(clean.haptics.rumble, 1.0);
        assert_eq!(clean.volumes.master, 0.0);
        assert_eq!(clean.volumes.music, 1.0);
        let last = firn_world::mountain(HOME).unwrap().drops.len() - 1;
        assert_eq!(clean.run.drop_index, last);
        assert_eq!(clean.run.weather_index, PRESETS);
    }

    #[test]
    fn every_place_remembers_its_drop() {
        let mut s = UserSettings {
            run: crate::game::Prefs {
                place: HOME.into(),
                drop_index: 5,
                ..Default::default()
            },
            ..UserSettings::default()
        };
        s.choose_place(TEST_HILL);
        assert_eq!(s.run.drop_index, 0);
        let mut s = UserSettings::from_ron_recover(&s.to_ron().unwrap());
        s.choose_place(HOME);
        assert_eq!((s.run.place.as_str(), s.run.drop_index), (HOME, 5));
        // A place that is gone, or not here yet.
        let s = UserSettings::from_ron_recover("(place: \"atlantis\", drop_index: 4)");
        assert_eq!((s.run.place.as_str(), s.run.drop_index), (HOME, 0));
    }

    #[test]
    fn removed_place_and_pins_are_ignored_cleanly() {
        let pin = "(x: 1500.0, z: 900.0, heading: (0.0, 0.0, 1.0), speed: 0.0)";
        let saved = format!(
            "(schema_version: 1, place: \"sunbowl\", drop_index: 3, \
             drops: {{\"timberwolf\": 2, \"alderhorn\": 9}}, \
             pins: {{\"bigtop\": {pin}, \"firn/2\": {pin}, \"alderhorn-5376/9\": {pin}}})"
        );
        let s = UserSettings::from_ron_recover(&saved);
        assert_eq!((s.run.place.as_str(), s.run.drop_index), (HOME, 9));
        assert!(s.mountain().is_some() && s.run.drops.is_empty());
        assert_eq!(s.run_pin(HOME).unwrap().x, 1500.0);
        assert_eq!(s.run.pins.len(), 1);
    }

    #[test]
    fn first_launch_uses_the_graphics_device_and_preserves_saved_choices() {
        use GraphicsTier::{High, Low, Medium};
        use wgpu::{Backend::*, DeviceType::*};

        let storage = MemoryStorage::default();
        for (backend, kind, tier) in [
            (Vulkan, DiscreteGpu, High),
            (Dx12, IntegratedGpu, Medium),
            (Metal, IntegratedGpu, High),
            (Vulkan, VirtualGpu, Medium),
            (BrowserWebGpu, Other, Medium),
            (BrowserWebGpu, Cpu, Low),
            (Vulkan, Cpu, Low),
        ] {
            let choice = GraphicsTier::for_device(backend, kind);
            let fresh = UserSettings::load_with_tier(&storage, choice);
            assert_eq!(fresh.picture.tier, tier, "{backend:?} {kind:?}");
            assert_eq!(fresh.picture.resolution, Resolution::Automatic);
            assert!(storage.load(SETTINGS_KEY).is_none());
        }
        for (saved, detected) in [(High, Low), (Medium, High), (Low, High)] {
            let mut existing = UserSettings::default();
            existing.picture.tier = saved;
            existing.picture.resolution = Resolution::Percent(75);
            existing.save(&storage).unwrap();
            let read = UserSettings::load_with_tier(&storage, detected);
            assert_eq!(read.picture, existing.picture);
        }
        // A recoverable profile is still an existing profile.
        storage
            .save(SETTINGS_KEY, "(tier: Low, fov: false)")
            .unwrap();
        assert_eq!(
            UserSettings::load_with_tier(&storage, High).picture.tier,
            Low
        );
    }

    #[test]
    fn future_settings_are_not_overwritten_by_this_build() {
        let storage = MemoryStorage::default();
        let future = "(schema_version: 55, fov: 63.0, future_mode: true)";
        storage.save(SETTINGS_KEY, future).unwrap();
        let s = UserSettings::load(&storage);
        assert_eq!(s.view.fov, 63.0);
        assert!(s.save(&storage).is_err());
        assert_eq!(storage.load(SETTINGS_KEY).as_deref(), Some(future));
    }
}
