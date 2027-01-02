//! Local report chooser. Scan and export away from the render loop.
use super::local::{self, Saved, Session};
use crate::controls::MenuActions;
use std::{io, path::Path, thread::JoinHandle};

enum ResultOf {
    List(Vec<Session>),
    Saved(Saved),
}

#[derive(Default)]
pub(crate) struct Archive {
    pub(crate) focus: usize,
    sessions: Vec<Session>,
    current: u64,
    index: usize,
    pub(crate) include: bool,
    pub(crate) back: bool,
    job: Option<JoinHandle<io::Result<ResultOf>>>,
    loaded: bool,
    requested: bool,
    saved: Option<Saved>,
    error: Option<&'static str>,
}

impl Archive {
    pub(crate) fn busy(&self) -> bool {
        !self.loaded || self.job.is_some() || self.requested
    }

    pub(crate) fn has_log(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub(crate) fn session(&self) -> String {
        let Some(s) = self.sessions.get(self.index) else {
            return if self.loaded {
                "No sessions found"
            } else {
                "Finding sessions…"
            }
            .to_owned();
        };
        let label = if s.ms == self.current {
            "This session".to_string()
        } else {
            let minutes = crate::logbook::unix_ms().saturating_sub(s.ms) / 60_000;
            match minutes {
                0 => "Less than a minute ago".into(),
                1 => "1 minute ago".into(),
                2..60 => format!("{minutes} minutes ago"),
                _ => format!("{} h {} min ago", minutes / 60, minutes % 60),
            }
        };
        format!(
            "{label}    ·    {} of {}",
            self.index + 1,
            self.sessions.len()
        )
    }

    pub(crate) fn status(&self) -> &'static str {
        if let Some(error) = self.error {
            return error;
        }
        if self.busy() && self.loaded {
            return "Saving a local copy…";
        }
        match &self.saved {
            Some(saved) if saved.tape => "Saved session.txt and run.csv together.",
            Some(_) if self.include => "Saved session.txt. No complete run was available.",
            Some(_) => "Saved session.txt on this computer.",
            None if self.include => {
                "Adds the last run’s ski inputs and snow changes when available."
            }
            None => "Only the session log will be copied.",
        }
    }

    pub(crate) fn action(&self) -> &'static str {
        if self.saved.is_some() {
            "Show in folder"
        } else {
            "Save a copy"
        }
    }

    pub(crate) fn choose(&mut self, row: usize, previous: bool) {
        if row == 3 {
            self.back = true;
            return;
        }
        if !self.has_log() || self.busy() {
            return;
        }
        self.focus = row;
        match row {
            0 => {
                let n = self.sessions.len();
                self.index = (self.index + if previous { n - 1 } else { 1 }) % n;
                self.include = false;
            }
            1 => self.include = !self.include,
            2 => {
                if let Some(saved) = &self.saved {
                    if crate::clips::reveal(&saved.path).is_err() {
                        self.error =
                            Some("The copy is in Firn’s Reports folder. Couldn’t open it.");
                    }
                } else {
                    self.requested = true;
                    self.error = None;
                }
                return;
            }
            _ => return,
        }
        self.error = None;
        self.saved = None;
    }

    pub(crate) fn input(&mut self, actions: MenuActions) {
        if actions.back {
            self.back = true;
        } else if actions.up || actions.down {
            self.focus = (self.focus + if actions.up { 3 } else { 1 }) % 4;
        } else if actions.confirm
            || self.focus < 2
                && (actions.left || actions.right)
                && (!actions.nav_repeat || self.focus == 0)
        {
            self.choose(self.focus, actions.left);
        }
    }

    pub(crate) fn poll(&mut self, root: &Path, current: u64, runs: &mut crate::runlog::RunLog) {
        if let Some(job) = &self.job {
            if !job.is_finished() {
                return;
            }
            let result = self.job.take().unwrap().join();
            self.loaded = true;
            match result {
                Ok(Ok(ResultOf::List(items))) => self.sessions = items,
                Ok(Ok(ResultOf::Saved(saved))) => self.saved = Some(saved),
                _ => self.error = Some("Couldn’t read or save this session."),
            }
            return;
        }
        let saving = std::mem::take(&mut self.requested);
        if self.loaded && !saving {
            return;
        }
        let session = self.sessions.get(self.index).copied().filter(|_| saving);
        let include = self.include;
        self.current = current;
        if include && session.is_some_and(|s| s.ms == current) {
            runs.flush();
        }
        let root = root.to_owned();
        match std::thread::Builder::new()
            .name("firn-report".into())
            .spawn(move || match session {
                Some(s) => local::save(&root, s, include).map(ResultOf::Saved),
                None => local::recent(&root).map(ResultOf::List),
            }) {
            Ok(task) => self.job = Some(task),
            Err(_) => {
                self.loaded = true;
                self.error = Some("Couldn’t start the local report.");
            }
        }
    }
}
