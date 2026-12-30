//! Project commands. Run with `cargo xtask <command>` (SPEC section 4.4).

mod bench;
mod capture;
mod ci;
mod frames;
mod ignored;
mod logs;
mod scenario;
mod scenarios;
mod terrain_fit;
mod web;
mod world;

use std::process::ExitCode;

/// Runs a program and fails if it fails.
pub fn run(program: &str, args: &[&str]) -> Result<(), String> {
    println!("$ {program} {}", args.join(" "));
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} failed ({status})", args.join(" ")))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("ci") => ci::run(rest),
        Some("ignored") if rest.is_empty() => ignored::run(true),
        Some("frames") => frames::run(rest),
        Some("bench") => bench::run(rest),
        Some("capture") => capture::run(rest),
        Some("logs") => logs::run(rest),
        Some("scenario") => scenario::run(rest),
        Some("scenarios") => scenarios::run(rest),
        Some("serve") => web::serve(rest),
        Some("terrain-fit") => terrain_fit::run(rest),
        Some("web") => web::run(rest),
        Some("world") => world::run(rest),
        _ => Err(
            "commands: ci, bench, capture, frames, ignored, logs, scenario, scenarios, serve, terrain-fit, web, world"
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
