//! Never wait for disk on a skiing frame, or for a picture on the log writer.
use super::{
    hitch::{Frame, Tracker},
    note::Note,
};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub enum Msg {
    Line(String),
    Run(u64, String),
    Frame(Frame),
    Mark(u64, Arc<std::sync::OnceLock<(String, String)>>),
    Save(Box<Note>, mpsc::SyncSender<bool>),
    Flush(mpsc::SyncSender<()>),
    End(u64),
}

pub struct Sink {
    wake: mpsc::SyncSender<()>,
    queue: Arc<Mutex<VecDeque<Msg>>>,
    dropped: Arc<AtomicU64>,
    start: Instant,
    pub unix: u64,
}

static CURRENT: Mutex<Weak<Sink>> = Mutex::new(Weak::new());

impl Sink {
    pub fn start(root: PathBuf, header: String) -> (Arc<Self>, std::thread::JoinHandle<()>) {
        let (wake, rx) = mpsc::sync_channel(1);
        let queue = Arc::new(Mutex::new(VecDeque::with_capacity(1024)));
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let dropped = Arc::new(AtomicU64::new(0));
        let sink = Arc::new(Self {
            wake,
            queue: queue.clone(),
            dropped: dropped.clone(),
            start: Instant::now(),
            unix,
        });
        *CURRENT.lock().unwrap() = Arc::downgrade(&sink);
        let worker = std::thread::spawn(move || {
            let messages = std::iter::from_fn(|| {
                loop {
                    if let Some(msg) = queue.lock().unwrap().pop_front() {
                        return Some(msg);
                    }
                    rx.recv().ok()?;
                }
            });
            write_session(root, unix, header, messages, dropped);
        });
        (sink, worker)
    }
    pub fn ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    pub fn send(&self, msg: Msg) {
        // Keep mark, run and save in order even at capacity. Only frames can
        // crowd out other frames. The writer never holds this lock during I/O.
        let mut queue = self.queue.lock().unwrap();
        if queue.len() >= 1024 && matches!(msg, Msg::Frame(_)) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let wake = queue.is_empty();
        queue.push_back(msg);
        drop(queue);
        if wake {
            let _ = self.wake.try_send(());
        }
    }
    pub fn flush(&self) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.send(Msg::Flush(tx));
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

pub fn event(message: String, panic: bool) {
    if let Some(s) = CURRENT.lock().ok().and_then(|g| g.upgrade()) {
        s.send(Msg::Line(format!("{} {message}\n", s.ms())));
        if panic {
            s.flush();
        }
    }
}

fn names(dir: &Path, prefix: &str, suffix: &str) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| {
            n.strip_prefix(prefix)
                .and_then(|n| n.strip_suffix(suffix))
                .is_some_and(|id| id.chars().all(|c| c.is_ascii_digit() || c == '-'))
        })
        .collect();
    names.sort();
    names
}

fn prune(root: &Path) {
    let notes = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let protected: std::collections::HashSet<_> = notes
        .lines()
        .rev()
        .take(200)
        .flat_map(|l| l.split(" text=").next().unwrap().split_whitespace())
        .filter_map(|w| w.split_once('=')?.1.rsplit('/').next())
        .collect();
    for (dir, prefix, suffix, keep) in [
        ("sessions", "session-", ".log", 40),
        ("marks", "mark-", ".png", 200),
        ("marks/runs", "run-", ".csv", 0),
    ] {
        let dir = root.join(dir);
        for old in names(&dir, prefix, suffix).into_iter().rev().skip(keep) {
            if !protected.contains(old.as_str()) {
                let _ = fs::remove_file(dir.join(old));
            }
        }
    }
}

fn picture(
    path: &Path,
    gpu: &crate::render::Gpu,
    tex: &wgpu::Texture,
    closing: &AtomicBool,
) -> Result<(), String> {
    let mut rgba =
        crate::capture::try_read_pixels(gpu, tex, tex.size(), || closing.load(Ordering::Relaxed))?;
    if tex.format().remove_srgb_suffix() == wgpu::TextureFormat::Bgra8Unorm {
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    let temp = path.with_extension("part");
    let file = File::create_new(&temp).map_err(|e| e.to_string())?;
    let result = crate::capture::encode_png(file, tex.size(), &rgba, png::Compression::Fast)
        .and_then(|()| fs::rename(&temp, path).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn write_session(
    root: PathBuf,
    unix: u64,
    header: String,
    messages: impl Iterator<Item = Msg>,
    dropped: Arc<AtomicU64>,
) {
    let dir = root.join("sessions");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(root.join("marks/runs"));
    let running = dir.join("running");
    let session = format!("session-{unix}-{}.log", std::process::id());
    let mut file = File::create(dir.join(&session)).ok();
    let mut out = format!(
        "0 session unix_ms={unix} version={} {header}\n",
        env!("CARGO_PKG_VERSION")
    );
    if running.exists() {
        out.push_str("0 prev_session status=unclean\n");
    }
    let _ = fs::write(&running, &session);
    prune(&root);
    let mut left = 20_000_000usize;
    let mut tracker = Tracker::default();
    let mut run = String::from("none");
    let (pictures, jobs) =
        mpsc::sync_channel::<(u64, PathBuf, crate::render::Gpu, wgpu::Texture)>(2);
    let (failed, failures) = mpsc::channel();
    let closing = Arc::new(AtomicBool::new(false));
    let stop = closing.clone();
    let mut encoder = Some(std::thread::spawn(move || {
        for (ms, path, gpu, tex) in jobs {
            if picture(&path, &gpu, &tex, &stop).is_err() {
                let _ = failed.send(ms);
            }
        }
    }));
    let mut pictures = Some(pictures);
    for msg in messages {
        if matches!(msg, Msg::End(_)) {
            closing.store(true, Ordering::Relaxed);
            pictures.take();
            if encoder.take().unwrap().join().is_err() {
                out.push_str("0 error source=picture_worker\n");
            }
        }
        for ms in failures.try_iter() {
            let _ = writeln!(out, "{ms} error source=picture");
        }
        let lost = dropped.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let _ = writeln!(out, "0 dropped count={lost}");
        }
        let mut clean = false;
        match msg {
            Msg::Line(s) => out.push_str(&s),
            Msg::Run(ms, tail) => {
                tracker.start_run(&run, &mut out);
                run = names(&root.join("runs"), "run-", ".csv")
                    .pop()
                    .unwrap_or_else(|| "none".into());
                let _ = writeln!(out, "{ms} run file={run} {tail}");
            }
            Msg::Frame(f) => tracker.record(f, &run, &mut out),
            Msg::Mark(ms, context) => {
                tracker.flush(&mut out);
                let _ = context.set((run.clone(), tracker.before(ms)));
            }
            Msg::Save(note, ack) => {
                // A retry may follow another mark or a new run.
                let (run, before) = note.context.get().expect("mark precedes save");
                let line = note.line(&session, run, before);
                let saved = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(root.join("notes.log"))
                    .and_then(|mut f| {
                        f.write_all(line.as_bytes())?;
                        f.sync_data()
                    });
                let _ = ack.send(saved.is_ok());
                if saved.is_err() {
                    let _ = writeln!(out, "{} error source=notes", note.ms);
                } else {
                    out.push_str(&line);
                    if note.tick.is_some() && run != "none" {
                        let _ = fs::hard_link(
                            root.join("runs").join(run),
                            root.join("marks/runs").join(run),
                        );
                    }
                    let path = root.join(note.path());
                    if let Some((gpu, tex)) = note.picture
                        && pictures
                            .as_ref()
                            .unwrap()
                            .try_send((note.ms, path, gpu, tex))
                            .is_err()
                    {
                        let _ = writeln!(out, "{} error source=picture_queue", note.ms);
                    }
                    prune(&root);
                }
            }
            Msg::Flush(ack) => {
                let _ = ack.send(());
            }
            Msg::End(ms) => {
                tracker.close(&run, &mut out);
                tracker.flush(&mut out);
                let _ = writeln!(
                    out,
                    "{ms} end reason=clean hitches_omitted={}",
                    tracker.omitted
                );
                clean = true;
            }
        }
        if let Some(f) = file.as_mut()
            && !out.is_empty()
        {
            if out.len() + 64 > left && !clean {
                let _ = writeln!(f, "0 limit max_mb=20");
                file = None;
            } else {
                let _ = f.write_all(out.as_bytes());
                left = left.saturating_sub(out.len());
            }
        }
        out.clear();
        if clean {
            let _ = fs::remove_file(running);
            break;
        }
    }
    closing.store(true, Ordering::Relaxed);
}

#[test]
fn errors_survive_frame_backlog() {
    let (wake, _rx) = mpsc::sync_channel(1);
    let sink = Sink {
        wake,
        queue: Arc::default(),
        dropped: Arc::default(),
        start: Instant::now(),
        unix: 0,
    };
    for _ in 0..1100 {
        sink.send(Msg::Frame(Frame::default()));
    }
    sink.send(Msg::Line("0 error source=test".into()));
    assert_eq!(sink.dropped.load(Ordering::Relaxed), 76);
    assert!(matches!(
        sink.queue.lock().unwrap().back(),
        Some(Msg::Line(_))
    ));
}
