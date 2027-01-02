//! The numbers of what went wrong, as `fault` rows give them: a category
//! and a reason. The words of an error never leave the log.
use std::sync::Mutex;

/// The session before never closed: the game crashed or was stopped.
pub(crate) const UNCLEAN: u8 = 9;

/// A broken device can fail every frame. A report needs no more than this.
const MOST: usize = 32;
static SEEN: Mutex<Vec<(u8, u8)>> = Mutex::new(Vec::new());

fn number(source: &str) -> (u8, u8) {
    let word = source.split(' ').next().unwrap_or_default();
    match word {
        "surface_suboptimal" => (1, 1),
        "surface_lost" => (1, 2),
        "surface_outdated" => (1, 3),
        "surface_timeout" => (1, 4),
        "surface_validation" => (1, 5),
        "wgpu_oom" => (2, 1),
        "wgpu_validation" => (2, 2),
        "wgpu_internal" => (2, 3),
        "wgpu_device_lost" => (2, 4),
        "loader" => (4, 1),
        _ if word.starts_with("audio") => (3, u8::from(word == "audio_thread")),
        _ => (0, 0),
    }
}

/// Remembers a logged error until the next frame takes it.
pub(crate) fn note(source: &str) {
    if let Ok(mut seen) = SEEN.lock()
        && seen.len() < MOST
    {
        seen.push(number(source));
    }
}

/// What was logged since the last frame. Taken whether or not it is shared,
/// so that nothing from before a yes is counted after it.
pub(super) fn take() -> Vec<(u8, u8)> {
    SEEN.lock()
        .map(|mut seen| std::mem::take(&mut *seen))
        .unwrap_or_default()
}

#[test]
fn errors_become_numbers_whatever_words_follow() {
    assert_eq!(number("wgpu_device_lost"), (2, 4));
    assert_eq!(number("audio_output device=SECRET"), (3, 0));
    assert_eq!(number("SECRET"), (0, 0));
}
