//! The game: window, renderer, character, camera, sound, input and menus.
//! See `SPEC.md` sections 10 to 14.

pub mod audio;
pub mod character;
pub mod haptics;
pub mod mesh;
pub mod replay;

pub use firn_sim;
pub use firn_world;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
mod controls;
mod game;
mod render;
mod ride;
mod shell;
mod ui;

#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut rest = args.as_slice();
    let drop = match rest {
        [f, tail @ ..] if f == "--test-hill" => {
            rest = tail;
            Some(6)
        }
        [f, n, tail @ ..] if f == "--drop" => {
            rest = tail;
            Some(
                n.parse::<usize>()
                    .ok()
                    .filter(|i| (1..=6).contains(i))
                    .ok_or("expected drop 1..6")?
                    - 1,
            )
        }
        _ => None,
    };
    match rest {
        [] => shell::run(None, drop),
        [flag, n] if flag == "--smoke" => shell::run(
            Some(
                n.parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.)
                    .ok_or("invalid duration")?,
            ),
            drop,
        ),
        [flag, name, rest @ ..] if flag == "--capture" => {
            pollster::block_on(capture::run(name, rest))
        }
        [flag, name, rest @ ..] if flag == "--scenario" => match name.as_str() {
            "shell" => pollster::block_on(shell::run_scenario_shell(rest)),
            other => Err(format!("unknown scenario: {other}")),
        },
        _ => Err(
            "expected --smoke seconds, --capture scene --out dir, or --scenario shell [--out dir] [--size WxH] [--scale S]"
                .into(),
        ),
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    shell::run(None, None).unwrap();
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
mod range;
mod settings;
mod timing;
