//! What a player hears when the game does not start or breaks off. A game started by a
//! click has no terminal to say it in.
use crate::{logbook, settings::FileStorage};
use std::{io::IsTerminal, panic, path::PathBuf, process::Command};

/// Whether nobody would see what the game prints.
fn clicked() -> bool {
    std::env::args_os().len() == 1 && !std::io::stderr().is_terminal()
}

/// The folder with the logs. Before there is a session, what went wrong goes into a file
/// of its own there.
fn logs() -> PathBuf {
    FileStorage::platform_default().root().join("sessions")
}

/// Writes down what went wrong while there was no session to log it.
pub fn keep(what: &str) {
    if !clicked() {
        eprintln!("{what}");
        return;
    }
    let _ = std::fs::create_dir_all(logs());
    let text = format!("{}\n{what}\n", logbook::host().trim());
    let _ = std::fs::write(logs().join("failed-start.log"), text);
}

/// Runs the game, and shows a message if it does not start or breaks off.
pub fn told(game: fn() -> Result<(), String>) -> Result<(), String> {
    if !clicked() {
        return game();
    }
    let done = panic::catch_unwind(game);
    let said = match &done {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(why)) => {
            keep(why);
            // After the first empty line it is only for programmers.
            let why = why.split("\n\n").next().unwrap_or_default();
            format!("Firn could not start. {why}")
        }
        Err(_) => "Firn had to stop because of a mistake in the program.".into(),
    };
    show(&format!(
        "{said}\n\nThe newest file in this folder says more:\n{}",
        logs().display()
    ));
    done.unwrap_or_else(|fault| panic::resume_unwind(fault))
}

#[cfg(windows)]
fn show(what: &str) {
    use std::os::windows::process::CommandExt;
    const NO_TERMINAL: u32 = 0x0800_0000;
    let show = "Add-Type -AssemblyName System.Windows.Forms;
        [void][System.Windows.Forms.MessageBox]::Show($env:FIRN_SAYS, 'Firn')";
    let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
        return;
    };
    if !root.is_absolute() {
        return;
    }
    let shell = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let _ = Command::new(shell)
        .args(["-NoProfile", "-Command", show])
        .env("FIRN_SAYS", what)
        .creation_flags(NO_TERMINAL)
        .status();
}

/// With the first of these programs that is there. A desktop has at least one of them.
#[cfg(not(windows))]
fn show(what: &str) {
    let ways: [(&str, &[&str]); 3] = [
        (
            "zenity",
            &["--error", "--no-markup", "--title=Firn", "--text"],
        ),
        ("kdialog", &["--title", "Firn", "--error"]),
        ("notify-send", &["Firn"]),
    ];
    for (program, options) in ways {
        if Command::new(program)
            .args(options)
            .arg(what)
            .status()
            .is_ok()
        {
            return;
        }
    }
}
