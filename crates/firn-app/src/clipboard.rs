//! The system clipboard, for the text codes of skiers. Only what the player
//! asks for with a button or key goes in or out.

/// The most that is ever read, bytes. A code has 57.
#[cfg(target_os = "macos")]
const MOST: u64 = 4096;

/// Puts `text` on the clipboard. False if there is none.
#[cfg(target_os = "macos")]
pub fn copy(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let run = || -> std::io::Result<bool> {
        let mut tool = Command::new("/usr/bin/pbcopy")
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut pipe) = tool.stdin.take() {
            pipe.write_all(text.as_bytes())?;
        }
        Ok(tool.wait()?.success())
    };
    run().unwrap_or(false)
}

/// The text on the clipboard, if any.
#[cfg(target_os = "macos")]
pub fn paste() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut tool = Command::new("/usr/bin/pbpaste")
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut text = vec![];
    if let Some(pipe) = tool.stdout.take() {
        // With the pipe closed again, the tool ends however much is left.
        pipe.take(MOST).read_to_end(&mut text).ok()?;
    }
    tool.wait().ok()?;
    let text = String::from_utf8_lossy(&text).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Browsers guard the clipboard, so the player does the last step.
#[cfg(target_arch = "wasm32")]
pub fn copy(text: &str) -> bool {
    ask("Your skier. Copy this code:", text).is_some()
}

#[cfg(target_arch = "wasm32")]
pub fn paste() -> Option<String> {
    ask("Paste the code of a skier:", "").filter(|t| !t.trim().is_empty())
}

#[cfg(target_arch = "wasm32")]
fn ask(question: &str, text: &str) -> Option<String> {
    web_sys::window()?
        .prompt_with_message_and_default(question, text)
        .ok()?
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub fn copy(_text: &str) -> bool {
    false
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub fn paste() -> Option<String> {
    None
}
