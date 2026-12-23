use serde::{Deserialize, Serialize, de::DeserializeOwned};
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    pub sun: [f32; 3],
    pub direct: [f32; 3],
    pub ambient: [f32; 3],
    pub sparkle: f32,
    pub fog: f32,
    pub threshold: f32,
    pub bloom: f32,
    pub streak: f32,
    pub radius: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    pub snowfall: f32,
    pub storm: f32,
    pub spindrift: f32,
    pub wind: f32,
    pub plume: f32,
    pub volume: bool,
    pub medium: bool,
    pub particles: f32,
    pub era: bool,
    pub dynamic: bool,
    pub scale: f32,
    pub ao: f32,
    pub contact: f32,
    pub shafts: f32,
    pub flare: f32,
    pub motion_blur: f32,
}
impl Default for Settings {
    fn default() -> Self {
        let mut cfg: Self = ron::from_str(include_str!("../../../data/render.ron")).unwrap();
        if cfg!(target_arch = "wasm32") {
            cfg.medium = true;
        }
        cfg
    }
}
#[derive(Default)]
pub struct Reload {
    #[cfg(not(target_arch = "wasm32"))]
    stamp: Option<std::time::SystemTime>,
}
impl Reload {
    pub fn update<T: DeserializeOwned>(&mut self, _path: &str, _value: &mut T) {
        #[cfg(not(target_arch = "wasm32"))]
        {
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
