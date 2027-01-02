//! The end of a song in Afterglow: how the ride went and what comes next. The
//! ridge stays paused behind it.
use super::*;

/// What a song came to.
#[derive(Clone, Debug)]
pub(crate) struct Results {
    pub title: String,
    pub artist: String,
    pub score: usize,
    /// The best on this song before this ride.
    pub best: Option<usize>,
    /// Moves that scored, and the most of them in one chain.
    pub moves: usize,
    pub chain: usize,
    pub seconds: f64,
    /// Title of the song that "Next song" starts.
    pub next: Option<String>,
    /// The player is still skiing in their mind. Until this runs out nothing
    /// they press counts, s.
    pub wait: f32,
    /// Seconds until the next song of a playlist starts by itself.
    pub(crate) countdown: Option<f32>,
}

impl Results {
    pub(crate) const WAIT: f32 = 0.5;
    /// From the results to the next song of a playlist.
    pub(crate) const COUNTDOWN: f32 = 5.;

    pub(crate) fn ready(&self) -> bool {
        self.wait <= 0.
    }

    /// How far the results have faded in over the ridge.
    pub(crate) fn shown(&self) -> f32 {
        hints::ease(1. - self.wait / Self::WAIT)
    }

    /// Whether this ride is the best on its song so far.
    pub(crate) fn beaten(&self) -> bool {
        self.score > self.best.unwrap_or(0)
    }

    /// Seconds since the results of a new best appeared.
    pub(crate) fn won(&self) -> Option<f32> {
        let age = Self::WAIT - self.wait;
        (self.beaten() && age > 0.).then_some(age)
    }

    /// Open for presses, with nothing about to start by itself.
    pub(crate) fn settled(&self) -> bool {
        self.ready() && self.countdown.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encore {
    Next,
    Again,
}

/// A stick still held from the ride only repeats, so it is not a press.
fn pressed(a: &MenuActions) -> bool {
    (a.up || a.down || a.left || a.right) && !a.nav_repeat
        || a.confirm
        || a.back
        || a.pause
        || a.tab_prev
        || a.tab_next
        || a.camera_cycle
        || a.look_behind
        || a.action_x
        || a.action_y
        || a.action_g
        || a.outfit_prev
        || a.outfit_next
        || a.photo.open
        || a.mountain_map
}

impl GameSession {
    pub(crate) fn finish_song(&mut self, results: Results) {
        self.apply_command(UiCommand::Pause);
        if self.screen == Screen::Pause {
            self.results = Some(Box::new(results));
        }
    }

    /// Counts down the wait and then to the next song of a playlist. Returns
    /// whether the menu takes presses. The press that stops the countdown
    /// does nothing else, or Back would also leave the results.
    pub(super) fn results_ready(&mut self, dt: f64, actions: &MenuActions) -> bool {
        let Some(results) = &mut self.results else {
            return true;
        };
        results.wait -= dt as f32;
        if !results.ready() {
            return false;
        }
        let Some(left) = &mut results.countdown else {
            return true;
        };
        *left -= dt as f32;
        if pressed(actions) {
            results.countdown = None;
        } else if *left <= 0. {
            results.countdown = None;
            self.ask_encore(Encore::Next);
        }
        false
    }

    pub(super) fn ask_encore(&mut self, encore: Encore) {
        if self.results.is_some() {
            self.encore = Some(encore);
            self.play_ui(UiSound::Select);
        }
    }

    pub(super) fn finish_items(&self, results: &Results) -> Vec<MenuItem> {
        let normal = |label, command| MenuItem::new(label, command, Tone::Normal);
        let mut items = Vec::with_capacity(8);
        if let Some(next) = &results.next {
            let left = results.countdown.map(|left| left.ceil().max(1.));
            let detail = match left {
                // The picture of a note can be sent, and the names of songs stay here.
                _ if self.note_open => left.map_or_else(String::new, |s| format!("In {s:.0} s")),
                Some(left) => format!("In {left:.0} s   ·   {next}"),
                None => next.clone(),
            };
            items.push(normal("Next song", UiCommand::Encore(Encore::Next)).detail(detail));
        }
        items.extend([
            normal("Choose a song", UiCommand::OpenAfterglow),
            normal("Ride it again", UiCommand::Encore(Encore::Again)).detail("On a new ridge"),
            normal("Watch replay", UiCommand::EnterReplay),
            normal("Photo mode", UiCommand::Photo(photo::Command::Open)),
            normal("Settings", UiCommand::OpenSettings),
            normal("Main menu", UiCommand::QuitToTitle),
        ]);
        items
    }
}
