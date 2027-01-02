//! Collects while the player shares and hands over what is ready to go.
//! Without a yes there is nothing here to send: no numbers are kept.
use super::{
    Prefs,
    choice::{self, Choice},
    fault, names,
    outbox::{self, Job, Outbox},
    packet, send,
    stats::{Device, Stats},
};
use crate::game::GameSession;
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::Instant,
};

/// How often the numbers so far are written down in case of a crash, ms.
const KEEP: u64 = 60_000;

/// A note that was saved on this computer, for a report.
pub(crate) struct Noted {
    pub(crate) text: String,
    pub(crate) mark: [i32; 7],
    /// The player was already sharing when the note was opened.
    pub(crate) shared: bool,
    /// Nobody else can be in the picture.
    pub(crate) alone: bool,
    pub(crate) run: Option<u128>,
    pub(crate) picture: Option<String>,
}

struct Session {
    stats: Stats,
    began: Instant,
    receipt: String,
    kept: u64,
}

pub(crate) struct Reporter {
    root: PathBuf,
    device: Device,
    /// None in a build that cannot send. It does nothing at all.
    build: Option<&'static str>,
    prefs: Prefs,
    /// None in a second copy of the game. It keeps the player's choice, and
    /// the first one does the rest.
    outbox: Option<Outbox>,
    _lock: Option<File>,
    /// What a second copy needs to take over, and when it tries next.
    waiting: Option<(outbox::Post, Instant)>,
    session: Option<Session>,
    /// Recordings with other players in them, whose tracks are not this
    /// player's to share, or with what came before the yes.
    private: Vec<u128>,
    /// Names of friends met in this session.
    friends: Vec<String>,
    /// A no that could not be written yet, and when to try again.
    unsaved: Option<Instant>,
}

/// Held for as long as this copy of the game runs.
fn lock(root: &Path) -> Option<File> {
    let path = root.join("sharing.lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

impl Reporter {
    pub(crate) fn start(root: &Path, device: Device) -> Self {
        let to = send::HOST.zip(packet::build());
        let post =
            |host| -> outbox::Post { Box::new(move |body, stop| send::post(host, body, stop)) };
        Self::with(root, device, to.map(|(host, build)| (build, post(host))))
    }

    fn with(root: &Path, device: Device, to: Option<(&'static str, outbox::Post)>) -> Self {
        let mut new = Self {
            root: root.to_owned(),
            device,
            build: to.as_ref().map(|(build, _)| *build),
            prefs: Prefs::default(),
            outbox: None,
            _lock: None,
            waiting: None,
            session: None,
            private: Vec::new(),
            friends: Vec::new(),
            unsaved: None,
        };
        let Some((_, post)) = to else { return new };
        // On a first launch nothing else may have made it yet.
        let _ = std::fs::create_dir_all(root);
        new.prefs.share_reports = match choice::read(root) {
            Choice::Open => None,
            Choice::No => Some(false),
            Choice::Yes(_) => Some(true),
        };
        new.take_over(post);
        new
    }

    /// Becomes the copy that counts and sends, unless another one is.
    fn take_over(&mut self, post: outbox::Post) {
        let Some(build) = self.build else { return };
        self._lock = lock(&self.root);
        if self._lock.is_none() {
            self.waiting = Some((post, Instant::now()));
            return;
        }
        let token = match choice::read(&self.root) {
            Choice::Yes(token) if self.prefs.sharing() => Some(token),
            _ => None,
        };
        self.outbox = Some(Outbox::start(self.root.clone(), build, token, post));
    }

    /// What the player answered in an earlier session.
    pub(crate) fn prefs(&self) -> Prefs {
        self.prefs
    }

    /// Whether this copy of the game counts and sends.
    pub(crate) fn sharing(&self) -> bool {
        self.session.is_some()
    }

    fn choose(&mut self, prefs: Prefs) {
        self.prefs = prefs;
        self.session = None;
        if let Some(outbox) = &self.outbox {
            outbox.allow(None);
        }
        let choice = match prefs.share_reports {
            None => Choice::Open,
            Some(false) => Choice::No,
            Some(true) => send::random().map_or(Choice::Open, Choice::Yes),
        };
        let written = choice::write(&self.root, &choice);
        self.unsaved = None;
        if let Err(e) = &written {
            log::warn!("could not save the sharing choice: {e}");
        }
        match (choice, &self.outbox) {
            (Choice::Yes(token), Some(outbox)) => {
                if written.is_ok() {
                    outbox.allow(Some(token));
                }
            }
            (Choice::Yes(_), None) => {}
            (_, outbox) => {
                if outbox.is_none() {
                    outbox::clear(&self.root.join("outbox"), None);
                }
                self.unsaved = written.is_err().then(Instant::now);
            }
        }
    }

    /// Follows one frame of `real` seconds. `recording` is the run file that
    /// is open, and `noted` the notes saved since the last frame.
    pub(crate) fn frame(
        &mut self,
        real: f64,
        game: &GameSession,
        [pad, ridge]: [bool; 2],
        recording: Option<u128>,
        noted: Vec<Noted>,
    ) {
        if self.build.is_none() {
            return;
        }
        let faults = fault::take();
        let again = self.unsaved.is_some_and(|at| at.elapsed().as_secs() >= 1);
        if game.settings.reports != self.prefs || again {
            self.choose(game.settings.reports);
        }
        if let Some((post, _)) = self.waiting.take_if(|(_, at)| at.elapsed().as_secs() >= 5) {
            self.take_over(post);
        }
        if game.company.is_some() {
            self.keep_private(recording);
            if let Some(friend) = &game.lobby.friend
                && !self.friends.contains(&friend.name)
            {
                self.friends.push(friend.name.clone());
            }
        }
        if !self.prefs.sharing() || self.outbox.as_ref().is_none_or(Outbox::revoked) {
            // What was counted before is forgotten with it.
            self.session = None;
            return;
        }
        if self.session.is_none() {
            self.keep_private(recording);
            self.session = send::random().map(|receipt| Session {
                stats: Stats::new(self.device),
                began: Instant::now(),
                receipt,
                kept: 0,
            });
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let ms = session.began.elapsed().as_millis() as u64;
        for (category, reason) in faults {
            session.stats.fault(ms, category, reason);
        }
        session.stats.frame(ms, real, game, pad, ridge);
        self.hand_over(game, noted);
        let (Some(session), Some(outbox)) = (&mut self.session, &self.outbox) else {
            return;
        };
        if ms >= session.kept + KEEP {
            session.kept = ms;
            let so_far = session.stats.clone().finish(ms);
            outbox.keep_open(session.receipt.clone(), so_far);
        }
    }

    /// Passes on the notes that were opened while the player was sharing.
    fn hand_over(&self, game: &GameSession, noted: Vec<Noted>) {
        let (Some(session), Some(outbox)) = (&self.session, &self.outbox) else {
            return;
        };
        let ms = session.began.elapsed().as_millis() as u64;
        for note in noted.into_iter().filter(|note| note.shared) {
            let Some(receipt) = send::random() else {
                continue;
            };
            let stats = session.stats.clone();
            let mark = note.mark;
            let system = names::of_system();
            let known = [&game.settings.run.skier_name]
                .into_iter()
                .chain(&self.friends)
                .chain(&system);
            outbox.note(Job {
                receipt,
                text: names::hide(&note.text, known.map(String::as_str)),
                log: stats.log(),
                metrics: Box::new(move |missing| stats.note(ms, mark, missing)),
                run: note.run.filter(|run| !self.private.contains(run)),
                picture: note.picture.filter(|_| note.alone),
            });
        }
    }

    fn keep_private(&mut self, recording: Option<u128>) {
        if let Some(run) = recording
            && !self.private.contains(&run)
        {
            self.private.push(run);
        }
    }

    /// Whether the player said no and the file does not say so yet.
    pub(crate) fn unsaved(&self) -> bool {
        self.unsaved.is_some()
    }

    /// Hands over the session, and the notes saved since the last frame, and
    /// leaves them for the next launch if need be. An answer that is not
    /// saved yet gets its last try.
    pub(crate) fn close(&mut self, game: &GameSession, noted: Vec<Noted>) {
        if self.build.is_some() && (game.settings.reports != self.prefs || self.unsaved()) {
            self.choose(game.settings.reports);
        }
        self.hand_over(game, noted);
        let Some(outbox) = &mut self.outbox else {
            return;
        };
        if let Some(session) = self.session.take() {
            let ms = session.began.elapsed().as_millis() as u64;
            let metrics = session.stats.finish(ms);
            if let Some(build) = self.build
                && let Some(report) = packet::pack(build, &session.receipt, &metrics, None)
            {
                outbox.put(report);
            }
        }
        outbox.close();
    }
}

#[cfg(test)]
#[path = "reporter_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "journey_tests.rs"]
mod journey;
