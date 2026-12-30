//! Everything that must pass before a commit.

use crate::run as sh;

pub fn run(_args: &[String]) -> Result<(), String> {
    crate::ignored::run(false)?;
    sh("cargo", &["fmt", "--all", "--", "--check"])?;
    sh(
        "cargo",
        &[
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--features",
            "firn-app/rhythm",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    sh(
        "cargo",
        &[
            "test",
            "--locked",
            "--workspace",
            "--features",
            "firn-app/rhythm",
            "--quiet",
        ],
    )?;
    sh(
        "cargo",
        &[
            "clippy",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "firn-sim",
            "-p",
            "firn-app",
            "--lib",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    sh(
        "cargo",
        &[
            "build",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "firn-sim",
            "-p",
            "firn-app",
            "--lib",
        ],
    )?;
    let deny = ".tools/bin/cargo-deny";
    if !std::path::Path::new(deny).exists() {
        return Err(
            "cargo-deny is missing: cargo install --root .tools --locked cargo-deny".into(),
        );
    }
    sh(deny, &["--all-features", "check"])
}
