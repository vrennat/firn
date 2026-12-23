//! The game: window, renderer, character, camera, sound, input and menus.
//! See `SPEC.md` sections 10 to 14.

pub mod audio;
pub mod character;
pub mod mesh;

pub use firn_sim;
pub use firn_world;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
mod controls;
mod render;
mod ride;
mod shell;
#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => shell::run(None),
        [flag, n] if flag == "--smoke" => shell::run(Some(
            n.parse()
                .ok()
                .filter(|s: &f64| s.is_finite() && *s > 0.)
                .ok_or("invalid duration")?,
        )),
        [flag, name, rest @ ..] if flag == "--capture" => {
            pollster::block_on(capture::run(name, rest))
        }
        _ => Err("expected --smoke seconds or --capture scene --out dir [--size WxH]".into()),
    }
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    shell::run(None).unwrap();
}
mod clip;
mod grooves;
mod impostors;
pub mod light;
mod models;
mod objects;
#[cfg(not(target_arch = "wasm32"))]
mod panel;
mod particles;
mod post;
mod powder;
mod settings;
mod timing;
