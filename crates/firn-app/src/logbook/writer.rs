//! Background writer thread, bounded event queue, PNG encoder for note pictures,
//! and storage pruner (`Firn/sessions/`, `Firn/marks/`, `Firn/notes.log`).

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::format::{
    KEEP_MARKS, KEEP_SESSIONS, MAX_SESSION_BYTES, files_to_prune, protected_by_notes, push_kv,
    scrub_privacy,
};
use super::note::{CapturedMoment, CapturedPicture};

/// Bounded writer queue depth. Non-critical events drop and increment `dropped` when full.
pub const QUEUE_CAPACITY: usize = 1024;

pub enum Msg {
    Line {
        ms: u64,
        text: String,
        flush: bool,
    },
    RunStarted {
        ms: u64,
        start: u64,
        again: bool,
        clean: bool,
        place: String,
        drop_index: usize,
        tick: u64,
    },
    SaveNote {
        moment: Box<CapturedMoment>,
        text: String,
    },
    Flush {
        ack: SyncSender<()>,
    },
    Shutdown {
        ms: u64,
        omitted_hitches: u64,
        ack: SyncSender<()>,
    },
}

pub struct DirectFile {
    pub out: Option<BufWriter<File>>,
    pub bytes: usize,
    pub capped: bool,
}

impl DirectFile {
    pub fn write_raw(&mut self, ms: u64, line: &str, force_even_if_capped: bool, flush: bool) {
        let Some(out) = self.out.as_mut() else {
            return;
        };
        if self.capped && !force_even_if_capped {
            return;
        }
        if !self.capped && self.bytes + line.len() > MAX_SESSION_BYTES && !force_even_if_capped {
            self.capped = true;
            let cap_line = format!("{ms} limit max_mb=20\n");
            let _ = out.write_all(cap_line.as_bytes());
            let _ = out.flush();
            self.bytes += cap_line.len();
            return;
        }
        if out.write_all(line.as_bytes()).is_ok() {
            self.bytes += line.len();
            if flush {
                let _ = out.flush();
            }
        }
    }

    pub fn flush(&mut self) {
        if let Some(out) = self.out.as_mut() {
            let _ = out.flush();
        }
    }
}

pub struct SinkHandle {
    pub start: Instant,
    pub unix_start_ms: u64,
    pub home: Option<String>,
    pub tx: SyncSender<Msg>,
    pub dropped: Arc<AtomicU64>,
    pub direct: Arc<Mutex<DirectFile>>,
    pub last_audio_err_ms: AtomicU64,
}

impl SinkHandle {
    pub fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn now_unix_ms(&self) -> u64 {
        self.unix_start_ms.saturating_add(self.elapsed_ms())
    }

    pub fn send_normal(&self, ms: u64, text: String) {
        match self.tx.try_send(Msg::Line {
            ms,
            text,
            flush: false,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn send_critical(&self, ms: u64, text: String) {
        match self.tx.try_send(Msg::Line {
            ms,
            text,
            flush: true,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(Msg::Line { text, .. }))
            | Err(TrySendError::Disconnected(Msg::Line { text, .. })) => {
                if let Ok(mut d) = self.direct.lock() {
                    d.write_raw(ms, &text, true, true);
                }
            }
            Err(_) => {}
        }
    }

    pub fn record_panic(&self, location: Option<(&str, u32, u32)>, payload: &str, backtrace: &str) {
        let ms = self.elapsed_ms();
        let home = self.home.as_deref();
        let mut line = String::with_capacity(512);
        let _ = write!(line, "{ms} panic");
        if let Some((file, row, col)) = location {
            let clean_file = scrub_privacy(file, home);
            push_kv(&mut line, "at", &format!("{clean_file}:{row}:{col}"));
        }
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        push_kv(&mut line, "thread", &scrub_privacy(&thread, home));
        push_kv(&mut line, "message", &scrub_privacy(payload, home));
        let bt_clean = compact_backtrace(backtrace, home);
        if !bt_clean.is_empty() {
            push_kv(&mut line, "backtrace", &bt_clean);
        }
        line.push('\n');

        // Write directly so a panic unwind or abort never loses the crash line waiting on a thread.
        if let Ok(mut d) = self.direct.lock() {
            d.write_raw(ms, &line, true, true);
            if let Some(out) = d.out.as_mut() {
                let _ = out.get_ref().sync_data();
            }
        }
    }
}

fn compact_backtrace(bt: &str, home: Option<&str>) -> String {
    let mut frames = Vec::new();
    for raw in bt.lines() {
        let t = raw.trim();
        if t.is_empty() || t == "disabled backtrace" || t.starts_with("stack backtrace:") {
            continue;
        }
        frames.push(scrub_privacy(t, home));
        if frames.len() >= 28 {
            break;
        }
    }
    frames.join(" | ")
}

pub fn writer_loop(
    rx: Receiver<Msg>,
    root: PathBuf,
    running_path: PathBuf,
    direct: Arc<Mutex<DirectFile>>,
    dropped: Arc<AtomicU64>,
    home: Option<String>,
) {
    let mut current_run: Option<String> = None;
    let mut pending_notes: Vec<(Box<CapturedMoment>, String, Instant)> = Vec::new();
    let mut last_flush = Instant::now();

    loop {
        drain_ready_notes(&root, &direct, &mut current_run, &mut pending_notes, home.as_deref(), false);

        let timeout = if pending_notes.is_empty() {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(25)
        };
        let msg = match rx.recv_timeout(timeout) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                drain_dropped(&direct, &dropped);
                if let Ok(mut d) = direct.lock() {
                    d.flush();
                }
                last_flush = Instant::now();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                drain_ready_notes(
                    &root,
                    &direct,
                    &mut current_run,
                    &mut pending_notes,
                    home.as_deref(),
                    true,
                );
                if let Ok(mut d) = direct.lock() {
                    d.flush();
                }
                break;
            }
        };
        drain_dropped(&direct, &dropped);
        match msg {
            Msg::Line { ms, text, flush } => {
                let do_flush = flush || last_flush.elapsed() >= Duration::from_millis(500);
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &text, flush, do_flush);
                }
                if do_flush {
                    last_flush = Instant::now();
                }
            }
            Msg::RunStarted {
                ms,
                start,
                again,
                clean,
                place,
                drop_index,
                tick,
            } => {
                if !again || current_run.is_none() {
                    current_run = newest_run_file(&root.join("runs"));
                }
                let run_name = current_run.as_deref().unwrap_or("none");
                let mut line = String::with_capacity(112);
                let _ = write!(line, "{ms} run");
                push_kv(&mut line, "file", run_name);
                push_kv(&mut line, "start", &start.to_string());
                push_kv(&mut line, "again", &again.to_string());
                push_kv(&mut line, "clean", &clean.to_string());
                push_kv(&mut line, "place", &place);
                push_kv(&mut line, "drop", &drop_index.to_string());
                push_kv(&mut line, "tick", &tick.to_string());
                line.push('\n');
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &line, false, true);
                }
                last_flush = Instant::now();
            }
            Msg::SaveNote { moment, text } => {
                // If the async GPU readback already completed, write immediately; otherwise wait
                // up to 350 ms on the writer thread without blocking the game loop.
                pending_notes.push((moment, text, Instant::now()));
                drain_ready_notes(
                    &root,
                    &direct,
                    &mut current_run,
                    &mut pending_notes,
                    home.as_deref(),
                    false,
                );
            }
            Msg::Flush { ack } => {
                drain_ready_notes(
                    &root,
                    &direct,
                    &mut current_run,
                    &mut pending_notes,
                    home.as_deref(),
                    true,
                );
                drain_dropped(&direct, &dropped);
                if let Ok(mut d) = direct.lock() {
                    d.flush();
                }
                let _ = ack.send(());
            }
            Msg::Shutdown {
                ms,
                omitted_hitches,
                ack,
            } => {
                drain_ready_notes(
                    &root,
                    &direct,
                    &mut current_run,
                    &mut pending_notes,
                    home.as_deref(),
                    true,
                );
                drain_dropped(&direct, &dropped);
                let end_line =
                    format!("{ms} end reason=clean hitches_omitted={omitted_hitches}\n");
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &end_line, true, true);
                }
                let _ = fs::remove_file(&running_path);
                let _ = ack.send(());
                break;
            }
        }
    }
}

fn drain_ready_notes(
    root: &Path,
    direct: &Arc<Mutex<DirectFile>>,
    current_run: &mut Option<String>,
    pending: &mut Vec<(Box<CapturedMoment>, String, Instant)>,
    home: Option<&str>,
    force_all: bool,
) {
    let mut i = 0;
    while i < pending.len() {
        let ready = force_all
            || pending[i].2.elapsed() >= Duration::from_millis(350)
            || pending[i]
                .0
                .picture
                .lock()
                .is_ok_and(|guard| guard.is_some());
        if !ready {
            i += 1;
            continue;
        }
        let (mut moment, raw_text, _) = pending.remove(i);
        if current_run.is_none() {
            *current_run = newest_run_file(&root.join("runs"));
        }
        let pic_opt = moment.picture.lock().ok().and_then(|mut g| g.take());
        let has_pic = if let Some(pic) = pic_opt {
            write_png(&root.join("marks").join(&moment.picture_name), &pic)
        } else {
            false
        };
        if !has_pic {
            moment.picture_name = String::from("none");
        }
        // Protect the referenced run file against `runlog.rs`'s 40-file pruning via a zero-cost hard link.
        if moment.active_run_tick.is_some()
            && let Some(run_name) = current_run.as_deref()
        {
            let src = root.join("runs").join(run_name);
            let backup_dir = root.join("marks").join("runs");
            if src.exists() && fs::create_dir_all(&backup_dir).is_ok() {
                let dst = backup_dir.join(run_name);
                if !dst.exists() && fs::hard_link(&src, &dst).is_err() {
                    let _ = fs::copy(&src, &dst);
                }
            }
        }

        // Scrub home paths or IP addresses if accidentally pasted into a note, keeping emoji & accents intact.
        let clean_text = scrub_privacy(&raw_text, home);
        let notes_line = moment.format_log_line(current_run.as_deref(), &clean_text, true);
        let session_line = moment.format_log_line(current_run.as_deref(), &clean_text, false);

        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join("notes.log"))
        {
            let _ = f.write_all(notes_line.as_bytes());
            let _ = f.flush();
            let _ = f.sync_data();
        }
        if let Ok(mut d) = direct.lock() {
            d.write_raw(moment.session_ms, &session_line, true, true);
        }
        prune_marks_only(root);
    }
}

fn write_png(path: &Path, pic: &CapturedPicture) -> bool {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(file) = File::create(path) else {
        return false;
    };
    let mut enc = png::Encoder::new(BufWriter::with_capacity(64 * 1024, file), pic.width, pic.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let Ok(mut writer) = enc.write_header() else {
        return false;
    };
    writer.write_image_data(&pic.rgba).is_ok() && writer.finish().is_ok()
}

fn drain_dropped(direct: &Arc<Mutex<DirectFile>>, dropped: &AtomicU64) {
    let n = dropped.swap(0, Ordering::Relaxed);
    if n > 0
        && let Ok(mut d) = direct.lock()
    {
        d.write_raw(0, &format!("0 dropped count={n}\n"), false, false);
    }
}

pub fn newest_run_file(runs_dir: &Path) -> Option<String> {
    let entries = fs::read_dir(runs_dir).ok()?;
    entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("run-") && n.ends_with(".csv"))
        .max()
}

pub fn prune_storage(root: &Path) {
    let notes_text = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let (prot_sessions, prot_pics, prot_runs) = protected_by_notes(&notes_text, KEEP_MARKS);

    prune_dir(
        &root.join("sessions"),
        KEEP_SESSIONS.saturating_sub(1),
        &prot_sessions,
        |name| name.starts_with("session-") && name.ends_with(".log"),
    );
    prune_dir(&root.join("marks"), KEEP_MARKS, &prot_pics, |name| {
        name.starts_with("mark-") && name.ends_with(".png")
    });
    let noted_runs_dir = root.join("marks").join("runs");
    if noted_runs_dir.exists() {
        prune_dir(&noted_runs_dir, KEEP_MARKS, &prot_runs, |name| {
            name.starts_with("run-") && name.ends_with(".csv")
        });
    }
}

fn prune_marks_only(root: &Path) {
    let notes_text = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let (_, prot_pics, prot_runs) = protected_by_notes(&notes_text, KEEP_MARKS);
    prune_dir(&root.join("marks"), KEEP_MARKS, &prot_pics, |name| {
        name.starts_with("mark-") && name.ends_with(".png")
    });
    let noted_runs_dir = root.join("marks").join("runs");
    if noted_runs_dir.exists() {
        prune_dir(&noted_runs_dir, KEEP_MARKS, &prot_runs, |name| {
            name.starts_with("run-") && name.ends_with(".csv")
        });
    }
}

fn prune_dir(
    dir: &Path,
    keep: usize,
    protected: &std::collections::BTreeSet<String>,
    accept: impl Fn(&str) -> bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| accept(n))
        .collect();
    names.sort();
    for old in files_to_prune(&names, keep, protected) {
        let _ = fs::remove_file(dir.join(old));
    }
}
