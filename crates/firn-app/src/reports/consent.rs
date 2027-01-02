//! One choice covers everything that can leave this computer: play
//! statistics and feedback notes. Until the player says yes, nothing does.
use crate::controls::MenuActions;

/// The choice as this copy of the game knows it. It has a file of its own
/// and is never saved with the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prefs {
    /// `None` until the player has answered.
    pub share_reports: Option<bool>,
}

impl Prefs {
    /// Whether anything may be collected for sending or sent.
    pub fn sharing(self) -> bool {
        self.share_reports == Some(true)
    }
}

pub(crate) const KEEP: usize = 0;
pub(crate) const SHARE: usize = 1;

/// The question on the first launch. It has no way out but an answer, and
/// starts on the one that shares nothing.
#[derive(Default)]
pub(crate) struct Question {
    pub(crate) focus: usize,
    answer: Option<bool>,
}

impl Question {
    pub(crate) fn choose(&mut self, button: usize) {
        self.answer = Some(button == SHARE);
    }

    pub(crate) fn input(&mut self, actions: MenuActions) {
        if actions.confirm {
            self.choose(self.focus);
        } else if actions.left || actions.up {
            self.focus = KEEP;
        } else if actions.right || actions.down {
            self.focus = SHARE;
        }
    }

    pub(crate) fn answer(&self) -> Option<bool> {
        self.answer
    }
}
