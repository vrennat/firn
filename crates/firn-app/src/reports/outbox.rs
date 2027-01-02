//! Reports wait on disk until they are sent, for a day at most. When the
//! player stops sharing they are deleted and a transfer under way hangs up.
use super::{
    choice::{self, Choice},
    local, packet, picture,
    send::Reply,
};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const LONGEST: Duration = Duration::from_secs(24 * 3600);
const MOST: usize = 40;
/// How often one report is tried in one session.
const TRIES: u32 = 6;
const FIRST_WAIT: Duration = Duration::from_secs(60);
/// How long a note waits for its picture.
const PICTURE: Duration = Duration::from_secs(5);
const LAST_WAIT: Duration = Duration::from_secs(900);
/// The statistics so far, for a session that never ends properly.
const OPEN: &str = "session.part";

enum Msg {
    Report(Vec<u8>),
    Note(Box<Job>),
    Open {
        receipt: String,
        metrics: String,
    },
    /// The player chose again. What belongs to an earlier yes goes.
    Chosen,
}

/// A note to pack once its picture is written.
pub(super) struct Job {
    pub(super) receipt: String,
    pub(super) text: String,
    pub(super) log: String,
    /// The numbers, given what is missing: 1 for the run, 2 for the picture.
    pub(super) metrics: Box<dyn Fn(u8) -> String + Send>,
    pub(super) run: Option<u128>,
    /// Within the profile.
    pub(super) picture: Option<String>,
}

impl Job {
    /// Reads what belongs to the note. The picture is written by another
    /// thread, so it may take a moment.
    fn pack(self, root: &Path, build: &str, stop: &dyn Fn() -> bool) -> Option<Vec<u8>> {
        let tape = self.run.and_then(|stamp| local::recording(root, stamp));
        let picture = self.picture.and_then(|name| {
            let path = root.join(name);
            let until = Instant::now() + PICTURE;
            while !path.exists() && !stop() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            local::local(&path, false).ok()?;
            picture::small(&fs::read(path).ok()?)
        });
        let missing = u8::from(tape.is_none()) + 2 * u8::from(picture.is_none());
        let note = packet::Note {
            text: self.text,
            log: self.log,
            tape: tape.unwrap_or_default(),
            picture: picture.unwrap_or_default(),
        };
        packet::pack(build, &self.receipt, &(self.metrics)(missing), Some(&note))
    }
}

#[derive(Default)]
struct State {
    /// The yes this copy of the game works under.
    token: Mutex<Option<String>>,
    /// A yes that the file no longer says, so another copy took it back.
    revoked: Mutex<Option<String>>,
    closing: AtomicBool,
}

impl State {
    fn token(&self) -> Option<String> {
        self.token.lock().ok()?.clone()
    }

    /// Whether `token` is still what the player said, here and in the file.
    fn holds(&self, root: &Path, token: &str) -> bool {
        if self.token().as_deref() != Some(token) {
            return false;
        }
        // The file can be out of reach for a moment.
        for pause in [0, 20, 80] {
            std::thread::sleep(Duration::from_millis(pause));
            match choice::read(root) {
                Choice::Yes(t) if t == token => return true,
                Choice::Open => {}
                _ => break,
            }
        }
        if let Ok(mut revoked) = self.revoked.lock() {
            *revoked = Some(token.into());
        }
        false
    }
}

pub(super) type Post = Box<dyn Fn(Vec<u8>, &dyn Fn() -> bool) -> Reply + Send>;

pub(super) struct Outbox {
    state: Arc<State>,
    messages: Option<Sender<(Option<String>, Msg)>>,
    worker: Option<JoinHandle<()>>,
}

impl Outbox {
    pub(super) fn start(
        root: PathBuf,
        build: &'static str,
        token: Option<String>,
        post: Post,
    ) -> Self {
        let state = Arc::new(State {
            token: Mutex::new(token),
            ..Default::default()
        });
        let (messages, received) = channel();
        let shared = state.clone();
        let worker = std::thread::Builder::new()
            .name("firn-reports".into())
            .spawn(move || work(&root, build, &shared, &received, &post))
            .ok();
        Self {
            state,
            messages: Some(messages),
            worker,
        }
    }

    fn tell(&self, msg: Msg) {
        if let Some(messages) = &self.messages {
            let _ = messages.send((self.state.token(), msg));
        }
    }

    /// Works under this yes from now on, or not at all.
    pub(super) fn allow(&self, token: Option<String>) {
        if let Ok(mut now) = self.state.token.lock() {
            *now = token;
        }
        self.tell(Msg::Chosen);
    }

    pub(super) fn revoked(&self) -> bool {
        let token = self.state.token();
        token.is_none() || self.state.revoked.lock().is_ok_and(|r| *r == token)
    }

    pub(super) fn put(&self, report: Vec<u8>) {
        self.tell(Msg::Report(report));
    }

    pub(super) fn note(&self, job: Job) {
        self.tell(Msg::Note(Box::new(job)));
    }

    pub(super) fn keep_open(&self, receipt: String, metrics: String) {
        self.tell(Msg::Open { receipt, metrics });
    }

    /// Writes what is still to be sent for the next launch. Never waits for
    /// the network.
    pub(super) fn close(&mut self) {
        self.state.closing.store(true, SeqCst);
        self.messages.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.close();
    }
}

/// Older than a day, or from a day that has not come yet.
fn stale(written: SystemTime) -> bool {
    match written.elapsed() {
        Ok(age) => age > LONGEST,
        Err(ahead) => ahead.duration() > Duration::from_secs(3600),
    }
}

/// The reports of this yes, the oldest first. Too old or too many go.
fn waiting(dir: &Path, token: &str) -> Vec<PathBuf> {
    clear(dir, Some(token));
    if local::local(dir, true).is_err() {
        return Vec::new();
    }
    // Only this thread writes here, so one half written is from a crash.
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|x| x == "tmp") {
            let _ = fs::remove_file(entry.path());
        }
    }
    let mut found: Vec<_> = (fs::read_dir(dir).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "firn"))
        .filter(|e| ours(e, token) && local::local(&e.path(), false).is_ok())
        .map(|e| {
            let written = e.metadata().and_then(|m| m.modified());
            (written.unwrap_or(SystemTime::UNIX_EPOCH), e.path())
        })
        .collect();
    found.sort();
    let extra = found.len().saturating_sub(MOST);
    let mut left = Vec::new();
    for (i, (written, path)) in found.into_iter().enumerate() {
        if i < extra || stale(written) {
            let _ = fs::remove_file(path);
        } else {
            left.push(path);
        }
    }
    left
}

fn ours(entry: &fs::DirEntry, token: &str) -> bool {
    entry.file_name().to_string_lossy().starts_with(token)
}

/// Deletes everything that does not belong to the yes to keep.
pub(super) fn clear(dir: &Path, keep: Option<&str>) {
    if local::local(dir, true).is_err() {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if keep.is_none_or(|token| !ours(&entry, token)) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if let Err(e) = local::folder(dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    local::local(dir, true)?;
    let temp = dir.join(format!("{name}.tmp"));
    let _ = fs::remove_file(&temp);
    local::write_new(&temp, bytes)?;
    fs::rename(&temp, dir.join(name))
}

fn open_file(token: &str) -> String {
    format!("{token}.{OPEN}")
}

fn store(dir: &Path, token: &str, report: &[u8]) {
    if let Some(receipt) = packet::receipt(report)
        && let Err(e) = write(dir, &format!("{token}.{receipt}.firn"), report)
    {
        log::warn!("could not keep a report: {e}");
    }
}

/// The last session ended without closing its report.
fn reopen(dir: &Path, token: &str, build: &str) {
    let path = dir.join(open_file(token));
    if local::local(dir, true).is_err() || local::local(&path, false).is_err() {
        return;
    }
    let old = fs::metadata(&path)
        .and_then(|m| m.modified())
        .map_or(true, stale);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    let Some((head, metrics)) = text.split_once('\n').filter(|_| !old) else {
        return;
    };
    let last = metrics.lines().last().and_then(|l| l.split(' ').next());
    if let Some((of, receipt)) = head.split_once(' ')
        && of == build
        && let Some(last) = last
        && let Some(report) = packet::pack(
            build,
            receipt,
            &format!("{metrics}{last} fault {} 0\n", super::fault::UNCLEAN),
            None,
        )
    {
        store(dir, token, &report);
    }
}

fn work(
    root: &Path,
    build: &str,
    state: &State,
    messages: &Receiver<(Option<String>, Msg)>,
    post: &Post,
) {
    let dir = &root.join("outbox");
    let current = || state.token().filter(|token| state.holds(root, token));
    let first = current();
    clear(dir, first.as_deref());
    if let Some(token) = &first {
        reopen(dir, token, build);
    }
    let mut tries = HashMap::<PathBuf, u32>::new();
    let mut wait = FIRST_WAIT;
    let mut due = first.is_some().then(Instant::now);
    loop {
        let left = due.map(|at| at.saturating_duration_since(Instant::now()));
        let got = match left {
            Some(left) => messages.recv_timeout(left),
            None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let token = current();
        if matches!(got, Err(RecvTimeoutError::Disconnected)) {
            clear(dir, token.as_deref());
            break;
        }
        let Some(token) = token else {
            clear(dir, None);
            due = None;
            continue;
        };
        match got {
            // Handed over under another yes, or before any.
            Ok((under, _)) if under.as_ref() != Some(&token) => {}
            Ok((_, Msg::Chosen)) => clear(dir, Some(&token)),
            Ok((_, Msg::Report(report))) => {
                // The session is over, and so is what was kept of it.
                let _ = fs::remove_file(dir.join(open_file(&token)));
                store(dir, &token, &report);
                due.get_or_insert_with(Instant::now);
            }
            Ok((_, Msg::Note(job))) => {
                let stop = || !state.holds(root, &token) || state.closing.load(SeqCst);
                if let Some(report) = job.pack(root, build, &stop)
                    && state.holds(root, &token)
                {
                    store(dir, &token, &report);
                    due.get_or_insert_with(Instant::now);
                }
            }
            Ok((_, Msg::Open { receipt, metrics })) => {
                let text = format!("{build} {receipt}\n{metrics}");
                let _ = write(dir, &open_file(&token), text.as_bytes());
            }
            Err(_) => {
                due = None;
                let stop = || !state.holds(root, &token) || state.closing.load(SeqCst);
                let mut left = waiting(dir, &token);
                // One that keeps failing must not hold back the others.
                let tried = |path: &PathBuf| tries.get(path).copied().unwrap_or(0);
                left.retain(|path| tried(path) < TRIES);
                left.sort_by_key(tried);
                let mut late = 0;
                for path in left {
                    if stop() {
                        break;
                    }
                    let Ok(body) = fs::read(&path) else { continue };
                    if post(body, &stop) == Reply::Later {
                        *tries.entry(path).or_default() += 1;
                        late += 1;
                        due = Some(Instant::now() + wait);
                        wait = (wait * 2).min(LAST_WAIT);
                        // Twice in a row is the line or the receiver.
                        if late == 2 {
                            break;
                        }
                        continue;
                    }
                    let _ = fs::remove_file(path);
                    late = 0;
                    wait = FIRST_WAIT;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
