//! What a player can pass on about their game. Sharing is one choice, and
//! a copy saved for a bug report is separate from it.
mod archive;
mod choice;
mod consent;
mod fault;
mod local;
mod names;
mod outbox;
mod packet;
mod picture;
mod reporter;
mod send;
mod stats;
pub(crate) use archive::Archive;
pub use consent::Prefs;
pub(crate) use consent::{KEEP, Question, SHARE};
pub(crate) use fault::note as note_fault;
pub(crate) use reporter::{Noted, Reporter};
pub(crate) use stats::{Device, place};

/// Whether this build has somewhere to send a report. Without that there is
/// nothing to ask the player.
pub(crate) fn offered() -> bool {
    (send::HOST.is_some() && packet::build().is_some()) || cfg!(test)
}
