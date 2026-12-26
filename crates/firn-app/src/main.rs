#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    let done = firn_app::run();
    #[cfg(windows)]
    if let Err(why) = &done
        && std::env::args_os().len() == 1
    {
        tell(why);
    }
    done
}
#[cfg(target_arch = "wasm32")]
fn main() {}

/// Shows why the game did not start. A game started by a click has no terminal to say it in.
#[cfg(windows)]
fn tell(why: &str) {
    use std::{os::windows::process::CommandExt, process::Command};
    const NO_TERMINAL: u32 = 0x0800_0000;
    let show = "Add-Type -AssemblyName System.Windows.Forms;
        [void][System.Windows.Forms.MessageBox]::Show($env:FIRN_SAYS, 'Firn')";
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-Command", show])
        .env(
            "FIRN_SAYS",
            format!(
                "Firn could not start. It needs a graphics card with a driver for Vulkan.\n\n{why}"
            ),
        )
        .creation_flags(NO_TERMINAL)
        .status();
}
