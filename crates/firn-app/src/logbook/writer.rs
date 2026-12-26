//! Background writer thread, bounded event queue, PNG encoder for note pictures,
//! and storage pruner (`Firn/sessions/`, `Firn/marks/`, `Firn/notes.log`).

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::time::Instant;

use super::format::{
    KEEP_MARKS, KEEP_SESSIONS, MAX_SESSION_BYTES, files_to_prune, protected_by_notes, push_kv,
    scrub_privacy,
};
use super::note::{CapturedMoment, CapturedPicture};

pub const QUEUE_CAPACITY: usize = 1024;

pub enum Msg {
    Line {
        ms: u64,
        text: String,
        force: bool,
    },
    RunStarted {
        ms: u64,
        again: bool,
        tail: String,
    },
    SaveNote {
        moment: Box<CapturedMoment>,
        picture: Option<CapturedPicture>,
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

pub struct SinkHandle {
    pub start: Instant,
    pub unix_start_ms: u64,
    pub session_path: PathBuf,
    pub home: Option<String>,
    pub tx: SyncSender<Msg>,
    pub dropped: Arc<AtomicU64>,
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
        if let Err(TrySendError::Full(_)) = self.tx.try_send(Msg::Line {
            ms,
            text,
            force: false,
        }) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn send_critical(&self, ms: u64, text: String) {
        match self.tx.try_send(Msg::Line {
            ms,
            text,
            force: true,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(Msg::Line { text, .. }))
            | Err(TrySendError::Disconnected(Msg::Line { text, .. })) => {
                self.append_direct(&text);
            }
            Err(_) => {}
        }
    }

    fn append_direct(&self, line: &str) {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.session_path)
        {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
            let _ = f.sync_data();
        }
    }

    pub fn record_panic(&self, location: Option<(&str, u32, u32)>, payload: &str, backtrace: &str) {
        let ms = self.elapsed_ms();
        let home = self.home.as_deref();
        let mut line = format!("{ms} panic");
        if let Some((file, row, col)) = location {
            push_kv(
                &mut line,
                "at",
                &format!("{}:{row}:{col}", scrub_privacy(file, home)),
            );
        }
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        push_kv(&mut line, "thread", &scrub_privacy(&thread, home));
        push_kv(&mut line, "message", &scrub_privacy(payload, home));
        let bt: Vec<String> = backtrace
            .lines()
            .map(str::trim)
            .filter(|t| {
                !t.is_empty() && *t != "disabled backtrace" && !t.starts_with("stack backtrace:")
            })
            .take(28)
            .map(|t| scrub_privacy(t, home))
            .collect();
        if !bt.is_empty() {
            push_kv(&mut line, "backtrace", &bt.join(" | "));
        }
        line.push('\n');
        self.append_direct(&line);
    }
}

pub fn writer_loop(
    rx: Receiver<Msg>,
    root: PathBuf,
    running_path: PathBuf,
    mut file: Option<BufWriter<File>>,
    mut bytes: usize,
    dropped: Arc<AtomicU64>,
    home: Option<String>,
) {
    let mut capped = false;
    let mut current_run: Option<String> = None;

    let mut write_line = |file: &mut Option<BufWriter<File>>, ms: u64, line: &str, force: bool| {
        let Some(out) = file.as_mut() else { return };
        if capped && !force {
            return;
        }
        if !capped && bytes + line.len() > MAX_SESSION_BYTES && !force {
            capped = true;
            let cap_line = format!("{ms} limit max_mb=20\n");
            let _ = out.write_all(cap_line.as_bytes());
            bytes += cap_line.len();
            return;
        }
        if out.write_all(line.as_bytes()).is_ok() {
            bytes += line.len();
        }
    };

    while let Ok(first) = rx.recv() {
        let mut batch = Some(first);
        let mut should_exit = false;
        while let Some(msg) = batch.take().or_else(|| rx.try_recv().ok()) {
            let n_dropped = dropped.swap(0, Ordering::Relaxed);
            if n_dropped > 0 {
                write_line(&mut file, 0, &format!("0 dropped count={n_dropped}\n"), false);
            }
            match msg {
                Msg::Line { ms, text, force } => write_line(&mut file, ms, &text, force),
                Msg::RunStarted { ms, again, tail } => {
                    if !again || current_run.is_none() {
                        current_run = newest_run_file(&root.join("runs"));
                    }
                    let mut line = format!("{ms} run");
                    push_kv(&mut line, "file", current_run.as_deref().unwrap_or("none"));
                    line.push(' ');
                    line.push_str(&tail);
                    line.push('\n');
                    write_line(&mut file, ms, &line, false);
                }
                Msg::SaveNote {
                    mut moment,
                    picture,
                    text,
                } => {
                    if current_run.is_none() {
                        current_run = newest_run_file(&root.join("runs"));
                    }
                    if !picture.is_some_and(|pic| {
                        write_png(&root.join("marks").join(&moment.picture_name), &pic)
                    }) {
                        moment.picture_name = String::from("none");
                    }
                    if moment.active_run_tick.is_some()
                        && let Some(run_name) = current_run.as_deref()
                    {
                        let src = root.join("runs").join(run_name);
                        let backup = root.join("marks").join("runs");
                        if src.exists() && fs::create_dir_all(&backup).is_ok() {
                            let dst = backup.join(run_name);
                            if !dst.exists() && fs::hard_link(&src, &dst).is_err() {
                                let _ = fs::copy(&src, &dst);
                            }
                        }
                    }
                    let clean_text = scrub_privacy(&text, home.as_deref());
                    let notes_line =
                        moment.format_log_line(current_run.as_deref(), &clean_text, true);
                    let session_line =
                        moment.format_log_line(current_run.as_deref(), &clean_text, false);
                    if let Ok(mut f) = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(root.join("notes.log"))
                    {
                        let _ = f.write_all(notes_line.as_bytes());
                        let _ = f.flush();
                        let _ = f.sync_data();
                    }
                    write_line(&mut file, moment.session_ms, &session_line, true);
                    prune_storage(&root, false);
                }
                Msg::Flush { ack } => {
                    if let Some(out) = file.as_mut() {
                        let _ = out.flush();
                    }
                    let _ = ack.send(());
                }
                Msg::Shutdown {
                    ms,
                    omitted_hitches,
                    ack,
                } => {
                    write_line(
                        &mut file,
                        ms,
                        &format!("{ms} end reason=clean hitches_omitted={omitted_hitches}\n"),
                        true,
                    );
                    if let Some(out) = file.as_mut() {
                        let _ = out.flush();
                    }
                    let _ = fs::remove_file(&running_path);
                    let _ = ack.send(());
                    should_exit = true;
                    break;
                }
            }
        }
        if let Some(out) = file.as_mut() {
            let _ = out.flush();
        }
        if should_exit {
            break;
        }
    }
}

pub(super) fn write_png(path: &Path, pic: &CapturedPicture) -> bool {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(file) = File::create(path) else {
        return false;
    };
    let mut enc = png::Encoder::new(
        BufWriter::with_capacity(64 * 1024, file),
        pic.width,
        pic.height,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()
        .ok()
        .is_some_and(|mut w| w.write_image_data(&pic.rgba).is_ok() && w.finish().is_ok())
}

fn newest_run_file(runs_dir: &Path) -> Option<String> {
    fs::read_dir(runs_dir)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("run-") && n.ends_with(".csv"))
        .max()
}

pub fn prune_storage(root: &Path, include_sessions: bool) {
    let notes_text = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let (prot_sessions, prot_pics, prot_runs) = protected_by_notes(&notes_text, KEEP_MARKS);
    if include_sessions {
        prune_dir(
            &root.join("sessions"),
            KEEP_SESSIONS.saturating_sub(1),
            &prot_sessions,
            |n| n.starts_with("session-") && n.ends_with(".log"),
        );
    }
    prune_dir(&root.join("marks"), KEEP_MARKS, &prot_pics, |n| {
        n.starts_with("mark-") && n.ends_with(".png")
    });
    prune_dir(&root.join("marks").join("runs"), KEEP_MARKS, &prot_runs, |n| {
        n.starts_with("run-") && n.ends_with(".csv")
    });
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
