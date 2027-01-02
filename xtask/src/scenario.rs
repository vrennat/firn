//! Scripted headless scenarios (`cargo xtask scenario shell`, SPEC Stage 11).

const EXPECTED_SHELL_CAPTURES: &[&str] = &[
    "01-title.png",
    "02-overview.png",
    "03-conditions.png",
    "04-drop.png",
    "05-ski.png",
    "06-crash.png",
    "07-restart.png",
    "08-pin.png",
    "09a-hold-ring.png",
    "09-return.png",
    "10-replay.png",
    "11-map.png",
    "12-pause.png",
    "13-settings-interface.png",
    "13-settings-controls.png",
    "13-settings-camera.png",
    "13-settings-display.png",
    "13-settings-graphics.png",
    "13-settings-audio.png",
    "13a-controls.png",
    "14-quit.png",
];

pub fn run(args: &[String]) -> Result<(), String> {
    let (name, options) = args
        .split_first()
        .ok_or("expected a scenario (e.g. shell)")?;
    if name != "shell" {
        return Err(format!("unknown scenario '{name}' (available: shell)"));
    }

    let mut out_dir = String::from("evidence/11");
    let mut i = 0;
    while i < options.len() {
        if options[i] == "--out" && i + 1 < options.len() {
            out_dir = options[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }

    let mut command = vec![
        "run",
        "--release",
        "-p",
        "firn-app",
        "--",
        "--scenario",
        "shell",
    ];
    if !options.iter().any(|a| a == "--out") {
        command.extend(["--out", "evidence/11"]);
    }
    command.extend(options.iter().map(String::as_str));
    crate::run("cargo", &command)?;

    // Verify every capture exists and is a non-empty PNG.
    let dir = std::path::Path::new(&out_dir);
    for file in EXPECTED_SHELL_CAPTURES {
        let p = dir.join(file);
        let meta = std::fs::metadata(&p)
            .map_err(|_| format!("missing expected capture {}", p.display()))?;
        if meta.len() < 1024 {
            return Err(format!(
                "capture {} is unexpectedly small ({} bytes)",
                p.display(),
                meta.len()
            ));
        }
    }
    Ok(())
}
