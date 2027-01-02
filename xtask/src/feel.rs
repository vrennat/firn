//! `cargo xtask feel`: skis the reference rides and says what moved. With `--write` it makes
//! what they are now the expected ones, for a change that is meant to be felt.

use firn_world::feel::{self, Hills};

const FILE: &str = "data/feel.ron";

pub fn run(args: &[String]) -> Result<(), String> {
    let write = match args {
        [] => false,
        [flag] if flag == "--write" => true,
        _ => return Err("usage: cargo xtask feel [--write]".into()),
    };
    let scores = feel::score(&Hills::new(Default::default()));
    if write {
        let old = std::fs::read_to_string(FILE).map_err(|e| format!("{FILE}: {e}"))?;
        for line in feel::compare(&scores, &old)?.wrong {
            println!("{line}");
        }
        std::fs::write(FILE, feel::write(&scores)).map_err(|e| format!("{FILE}: {e}"))?;
        println!("wrote {FILE}");
        return Ok(());
    }
    let report = feel::compare(&scores, feel::EXPECTED)?;
    print!("{}", report.table);
    if report.wrong.is_empty() {
        println!("The game feels as {FILE} says.");
        return Ok(());
    }
    Err(format!(
        "{} numbers moved. If that is what the change is for, run `cargo xtask feel --write`.\n{}",
        report.wrong.len(),
        report.wrong.join("\n")
    ))
}
